use std::{
    io::{self, Write},
    net::{Ipv4Addr, SocketAddrV4},
    path::{Path, PathBuf},
    process::ExitCode,
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use borderust::{
    config::Peer,
    device,
    discovery::Discovery,
    identity::Identity,
    link::Port,
    meeting,
    pairing::{self, Ask},
    protocol::Edge,
    share,
    tls::Trust,
};
use clap::{Parser, Subcommand};
use tokio::sync::mpsc;

const DEFAULT_PORT: u16 = 24850;
const HINT_DELAY: Duration = Duration::from_secs(15);

/// Eine Maus für Windows und Linux. Ohne Befehl: koppeln, falls nötig, und
/// dann die Maus teilen.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Ordner für Schlüssel und Einstellungen
    #[arg(long, global = true)]
    config_dir: Option<PathBuf>,
    /// UDP-Port dieses Rechners
    #[arg(long, global = true, default_value_t = DEFAULT_PORT)]
    port: u16,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Koppelt neu und ersetzt den bisherigen Rechner
    Pair {
        /// Adresse des anderen Rechners, falls er nicht gefunden wird
        #[arg(long, value_parser = parse_address)]
        address: Option<SocketAddrV4>,
    },
}

fn parse_address(text: &str) -> Result<SocketAddrV4> {
    if let Ok(ip) = text.parse::<Ipv4Addr>() {
        return Ok(SocketAddrV4::new(ip, DEFAULT_PORT));
    }
    text.parse()
        .context("erwartet wird eine Adresse wie 192.168.1.20")
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = tokio::select! {
        result = run(cli) => result,
        result = tokio::signal::ctrl_c() => result.map_err(Into::into),
    };
    let Err(error) = result else {
        return ExitCode::SUCCESS;
    };
    eprintln!("Fehler: {error:#}");
    #[cfg(windows)]
    keep_window_open();
    ExitCode::FAILURE
}

/// After a double click the window would vanish together with the message.
#[cfg(windows)]
fn keep_window_open() {
    use windows_sys::Win32::System::Console::GetConsoleProcessList;
    let mut list = [0u32; 2];
    // SAFETY: the list is valid for writing and its length is correct.
    if unsafe { GetConsoleProcessList(list.as_mut_ptr(), 2) } == 1 {
        eprintln!("Zum Schließen Enter drücken");
        let _ = io::stdin().read_line(&mut String::new());
    }
}

async fn run(cli: Cli) -> Result<()> {
    let dir = match cli.config_dir {
        Some(dir) => dir,
        None => dirs::config_dir()
            .context("Kein Konfigurationsordner gefunden, bitte --config-dir angeben")?
            .join("borderust"),
    };
    let identity = Identity::load_or_create(&dir)?;
    let known = Peer::load(&dir)?;
    let peer = match (cli.command, known) {
        (None, Some(peer)) => peer,
        (None, None) => pair(cli.port, &identity, None, &dir).await?,
        (Some(Command::Pair { address }), _) => pair(cli.port, &identity, address, &dir).await?,
    };
    share_mouse(cli.port, &identity, &peer, &dir).await
}

fn discover(identity: &Identity, port: &Port, pairing: bool) -> Result<Option<Discovery>> {
    match Discovery::start(identity.fingerprint(), port.number()?, pairing) {
        Ok(discovery) => Ok(Some(discovery)),
        // The other computer may still find us, or we know its address.
        Err(error) => {
            eprintln!("{error:#}");
            Ok(None)
        }
    }
}

async fn pair(
    port: u16,
    identity: &Identity,
    address: Option<SocketAddrV4>,
    dir: &Path,
) -> Result<Peer> {
    let own = identity.fingerprint();
    let port = Port::open(port, identity, Trust::Anyone)?;
    let discovery = discover(identity, &port, true)?;
    println!("Suche den anderen Rechner. Starte Borderust jetzt auch dort.");
    let hint = async {
        tokio::time::sleep(HINT_DELAY).await;
        println!(
            "Noch nichts gefunden. War der andere Rechner schon gekoppelt, starte dort \
             \"borderust pair\".\nSonst hilft \"borderust pair --address ADRESSE\" mit der \
             Adresse des anderen Rechners."
        );
        std::future::pending().await
    };
    let (link, is_caller) = tokio::select! {
        met = meeting::meet_stranger(&port, own, discovery, address) => met?,
        () = hint => bail!("Suche abgebrochen"),
    };
    let peer = pairing::pair(link, own, is_caller, &mut Console::start()).await?;
    peer.save(dir)?;
    port.close().await;
    println!("Gekoppelt mit {}", peer.name);
    Ok(peer)
}

async fn share_mouse(port: u16, identity: &Identity, peer: &Peer, dir: &Path) -> Result<()> {
    let port = Port::open(port, identity, Trust::Only(peer.fingerprint))?;
    let mouse = device::open(peer.edge, dir).await?;
    let discovery = discover(identity, &port, false)?;
    println!(
        "{} steht {}. Warte auf die Verbindung, Ende mit Strg+C.",
        peer.name,
        edge_name(peer.edge)
    );
    let (links_in, links) = mpsc::channel(1);
    let own = identity.fingerprint();
    tokio::select! {
        result = share::run(mouse, peer.edge, links) => result,
        result = meeting::stay_connected(&port, own, discovery, peer, links_in) => result,
    }
}

fn edge_name(edge: Edge) -> &'static str {
    match edge {
        Edge::Left => "links",
        Edge::Right => "rechts",
        Edge::Top => "oben",
        Edge::Bottom => "unten",
    }
}

/// Asks questions in the terminal.
struct Console {
    lines: mpsc::Receiver<String>,
}

impl Console {
    fn start() -> Self {
        let (lines_in, lines) = mpsc::channel(1);
        // Reading blocks and cannot be cancelled, so it gets its own thread.
        thread::spawn(move || {
            for line in io::stdin().lines() {
                let Ok(line) = line else { break };
                if lines_in.blocking_send(line).is_err() {
                    break;
                }
            }
        });
        Self { lines }
    }

    async fn ask<T>(&mut self, question: &str, parse: impl Fn(&str) -> Option<T>) -> Result<T> {
        loop {
            print!("{question} ");
            io::stdout().flush()?;
            let line = self.lines.recv().await.context("Keine Eingabe möglich")?;
            if let Some(answer) = parse(line.trim().to_lowercase().as_str()) {
                return Ok(answer);
            }
        }
    }
}

impl Ask for Console {
    async fn same_code(&mut self, peer: &str, code: &str) -> Result<bool> {
        println!("\nGefunden: {peer}\n\n    Code: {code}\n");
        self.ask(
            "Zeigen beide Rechner denselben Code? [j/n]",
            |line| match line {
                "j" | "ja" | "y" | "yes" => Some(true),
                "n" | "nein" | "no" => Some(false),
                _ => None,
            },
        )
        .await
    }

    async fn edge(&mut self, peer: &str) -> Result<Edge> {
        let question = format!(
            "Wo steht der Bildschirm von {peer}, von diesem Rechner aus? \
             [links/rechts/oben/unten]"
        );
        self.ask(&question, |line| match line {
            "l" | "links" => Some(Edge::Left),
            "r" | "rechts" => Some(Edge::Right),
            "o" | "oben" => Some(Edge::Top),
            "u" | "unten" => Some(Edge::Bottom),
            _ => None,
        })
        .await
    }
}
