use std::{
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use grenzmaus::{
    identity::{Fingerprint, Identity},
    link::{self, Link},
    protocol::{Message, Motion},
};

const DEFAULT_PORT: u16 = 24850;
const PINGS: u64 = 20;
const MOTIONS: u16 = 200;

/// Eine Maus und Tastatur für Windows und Linux.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Ordner für Schlüssel und Einstellungen
    #[arg(long, global = true)]
    config_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Zeigt den Fingerabdruck dieses Rechners
    Id,
    /// Wartet auf den anderen Rechner
    Listen {
        /// Fingerabdruck des anderen Rechners
        #[arg(long)]
        trust: Fingerprint,
        #[arg(long, default_value_t = DEFAULT_PORT)]
        port: u16,
    },
    /// Prüft die Verbindung zum anderen Rechner
    Check {
        /// Adresse mit Port, zum Beispiel 192.168.1.20:24850
        addr: SocketAddr,
        /// Fingerabdruck des anderen Rechners
        #[arg(long)]
        trust: Fingerprint,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let dir = match cli.config_dir {
        Some(dir) => dir,
        None => dirs::config_dir()
            .context("Kein Konfigurationsordner gefunden, bitte --config-dir angeben")?
            .join("grenzmaus"),
    };
    let identity = Identity::load_or_create(&dir)?;
    match cli.command {
        Command::Id => println!("{}", identity.fingerprint()),
        Command::Listen { trust, port } => listen(port, &identity, trust).await?,
        Command::Check { addr, trust } => check(addr, &identity, trust).await?,
    }
    Ok(())
}

async fn listen(port: u16, identity: &Identity, trust: Fingerprint) -> Result<()> {
    let endpoint = link::listen((Ipv4Addr::UNSPECIFIED, port).into(), identity, trust)?;
    println!("Warte auf Port {port}, Abbruch mit Strg+C");
    loop {
        tokio::select! {
            incoming = endpoint.accept() => {
                let Some(incoming) = incoming else { break };
                tokio::spawn(async move {
                    let addr = incoming.remote_address();
                    match link::accept(incoming).await {
                        Ok(link) => answer(link).await,
                        Err(error) => eprintln!("{addr}: {error:#}"),
                    }
                });
            }
            result = tokio::signal::ctrl_c() => {
                result?;
                break;
            }
        }
    }
    endpoint.close(0u32.into(), b"");
    endpoint.wait_idle().await;
    Ok(())
}

/// Answers pings until the peer hangs up, then reports what arrived.
async fn answer(mut link: Link) {
    println!("Verbunden mit {}", link.peer_name);
    let motion = link.motion.clone();
    let counter = tokio::spawn(async move {
        let mut count = 0;
        while motion.receive().await.is_ok() {
            count += 1;
        }
        count
    });
    while let Ok(message) = link.receiver.receive().await {
        if let Message::Ping { nonce } = message
            && link.sender.send(&Message::Pong { nonce }).await.is_err()
        {
            break;
        }
    }
    link.motion.close();
    let count = counter.await.unwrap_or(0);
    println!(
        "{} getrennt, {count} Testbewegungen empfangen",
        link.peer_name
    );
}

async fn check(addr: SocketAddr, identity: &Identity, trust: Fingerprint) -> Result<()> {
    let (endpoint, mut link) = link::connect(addr, identity, trust).await?;
    println!("Verschlüsselt verbunden mit {}", link.peer_name);

    for _ in 0..MOTIONS {
        link.motion.send(Motion {
            turn: 0,
            dx: 1.0,
            dy: 0.0,
        })?;
        tokio::time::sleep(Duration::from_millis(1)).await;
    }

    let mut slowest = Duration::ZERO;
    let mut total = Duration::ZERO;
    for nonce in 0..PINGS {
        let start = Instant::now();
        link.sender.send(&Message::Ping { nonce }).await?;
        let reply = link.receiver.receive().await?;
        ensure!(reply == Message::Pong { nonce }, "Unerwartete Antwort");
        let elapsed = start.elapsed();
        total += elapsed;
        slowest = slowest.max(elapsed);
    }
    println!(
        "Antwortzeit im Mittel {:.2} ms, höchstens {:.2} ms",
        total.as_secs_f64() * 1000.0 / PINGS as f64,
        slowest.as_secs_f64() * 1000.0
    );
    link.motion.close();
    endpoint.wait_idle().await;
    Ok(())
}
