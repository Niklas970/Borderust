use std::{
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use grenzmaus::{
    device,
    identity::{Fingerprint, Identity},
    link::{self, Link},
    protocol::{Edge, Message, Motion},
    share,
};
use tokio::sync::mpsc;

const DEFAULT_PORT: u16 = 24850;
const PINGS: u64 = 20;
const MOTIONS: u16 = 200;
const RECONNECT_DELAY: Duration = Duration::from_secs(2);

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
    /// Teilt die Maus mit dem anderen Rechner
    Share {
        /// Seite, auf der der andere Bildschirm steht: links, rechts, oben oder unten
        #[arg(long, value_parser = parse_edge)]
        edge: Edge,
        /// Fingerabdruck des anderen Rechners
        #[arg(long)]
        trust: Fingerprint,
        /// Adresse des wartenden Rechners mit Port. Ohne sie wartet dieser hier
        #[arg(long)]
        connect: Option<SocketAddr>,
        #[arg(long, default_value_t = DEFAULT_PORT, conflicts_with = "connect")]
        port: u16,
    },
    /// Wartet auf eine Verbindungsprüfung, ohne die Maus zu teilen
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

fn parse_edge(text: &str) -> Result<Edge> {
    Ok(match text {
        "links" => Edge::Left,
        "rechts" => Edge::Right,
        "oben" => Edge::Top,
        "unten" => Edge::Bottom,
        _ => bail!("erlaubt sind links, rechts, oben und unten"),
    })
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
        Command::Share {
            edge,
            trust,
            connect,
            port,
        } => {
            let mouse = device::open(edge, &dir).await?;
            let (links_in, links) = mpsc::channel(1);
            tokio::select! {
                result = share::run(mouse, edge, links) => result?,
                result = async {
                    match connect {
                        Some(addr) => keep_connected(addr, &identity, trust, links_in).await,
                        None => accept_links(port, &identity, trust, links_in).await,
                    }
                } => result?,
                result = tokio::signal::ctrl_c() => result?,
            }
        }
        Command::Listen { trust, port } => listen(port, &identity, trust).await?,
        Command::Check { addr, trust } => check(addr, &identity, trust).await?,
    }
    Ok(())
}

async fn accept_links(
    port: u16,
    identity: &Identity,
    trust: Fingerprint,
    links: mpsc::Sender<Link>,
) -> Result<()> {
    let endpoint = link::listen((Ipv4Addr::UNSPECIFIED, port).into(), identity, trust)?;
    println!("Warte auf Port {port}, Abbruch mit Strg+C");
    while let Some(incoming) = endpoint.accept().await {
        let addr = incoming.remote_address();
        let links = links.clone();
        // A stranger who connects slowly must not block the real peer.
        tokio::spawn(async move {
            match link::accept(incoming).await {
                Ok(link) => drop(links.send(link).await),
                Err(error) => eprintln!("{addr}: {error:#}"),
            }
        });
    }
    Ok(())
}

async fn keep_connected(
    addr: SocketAddr,
    identity: &Identity,
    trust: Fingerprint,
    links: mpsc::Sender<Link>,
) -> Result<()> {
    println!("Verbinde mit {addr}, Abbruch mit Strg+C");
    let mut last_error = String::new();
    loop {
        match link::connect(addr, identity, trust).await {
            Ok((_endpoint, link)) => {
                last_error.clear();
                let connection = link.motion.clone();
                links.send(link).await?;
                connection.closed().await;
            }
            Err(error) => {
                // Once is enough while the other computer is switched off.
                let error = format!("{error:#}");
                if error != last_error {
                    eprintln!("{error}. Neuer Versuch läuft.");
                    last_error = error;
                }
            }
        }
        tokio::time::sleep(RECONNECT_DELAY).await;
    }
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
