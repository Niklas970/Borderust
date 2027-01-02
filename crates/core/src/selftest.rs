//! Looks for the usual reasons why something does not work.

use std::net::{Ipv4Addr, UdpSocket};

use crate::{
    config::Config,
    discovery::Found,
    firewall::{self, Help},
    share::{LinkState, Overview},
    tr,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Good,
    /// Works, but something is missing.
    Limited,
    Bad,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub outcome: Outcome,
    pub title: String,
    pub detail: String,
    /// What the user can do about it.
    pub help: Option<Help>,
}

impl Check {
    fn new(outcome: Outcome, title: String, detail: String) -> Self {
        Self {
            outcome,
            title,
            detail,
            help: None,
        }
    }
}

/// What the running session knows.
pub struct Facts {
    pub config: Config,
    pub port: u16,
    /// Missing while nothing is shared.
    pub overview: Option<Overview>,
    pub found: Vec<Found>,
    pub clipboard: bool,
}

pub async fn run(facts: Facts) -> Vec<Check> {
    let mut checks = vec![network(facts.port)];
    checks.extend(computers(&facts));
    if facts.overview.is_some() {
        checks.push(clipboard(facts.clipboard));
    }
    #[cfg(target_os = "linux")]
    checks.extend(desktop().await);
    checks
}

/// The address other computers in the network see. Nothing is sent.
fn own_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // Reserved for documentation. Only its direction matters.
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) => Some(ip),
        std::net::IpAddr::V6(_) => None,
    }
}

fn network(port: u16) -> Check {
    let title = tr!("Netzwerk", "Network");
    match own_address() {
        Some(ip) => Check::new(
            Outcome::Good,
            title,
            tr!(
                "Dieser Rechner hat die Adresse {ip}, Port {port}.",
                "This computer has the address {ip}, port {port}."
            ),
        ),
        None => Check::new(
            Outcome::Bad,
            title,
            tr!(
                "Keine Verbindung zum Netzwerk.",
                "Not connected to a network."
            ),
        ),
    }
}

fn computers(facts: &Facts) -> Vec<Check> {
    let state = |who| {
        let overview = facts.overview.as_ref()?;
        let computer = overview.computers.iter().find(|c| c.fingerprint == who)?;
        Some((computer.state, computer.latency))
    };
    let check = |peer: &crate::config::Peer| {
        let found = facts
            .found
            .iter()
            .any(|f| f.fingerprint == peer.fingerprint);
        let state = state(peer.fingerprint);
        let is_missing = matches!(state, Some((LinkState::Waiting, _)));
        let (outcome, detail) = match state {
            Some((LinkState::Linked, latency)) => {
                let latency = latency.unwrap_or_default().as_millis();
                let good = latency < 20;
                let outcome = if good {
                    Outcome::Good
                } else {
                    Outcome::Limited
                };
                let detail = if good {
                    tr!("Verbunden, {latency} ms.", "Connected, {latency} ms.")
                } else {
                    tr!(
                        "Verbunden, aber langsam: {latency} ms. Ein Kabel hilft.",
                        "Connected, but slow: {latency} ms. A cable helps."
                    )
                };
                (outcome, detail)
            }
            Some((LinkState::Outdated, _)) => (
                Outcome::Bad,
                tr!(
                    "Dort läuft eine andere Version von Borderust.",
                    "It runs another version of Borderust."
                ),
            ),
            Some((LinkState::Waiting, _)) if found => (
                Outcome::Bad,
                tr!(
                    "Gefunden, aber keine Verbindung. Meist sperrt eine Firewall UDP-Port {}.",
                    "Found, but no connection. Usually a firewall blocks UDP port {}.",
                    facts.port
                ),
            ),
            Some((LinkState::Waiting, _)) => (
                Outcome::Bad,
                tr!(
                    "Nicht gefunden. Läuft Borderust dort, im selben Netzwerk?",
                    "Not found. Is Borderust running there, in the same network?"
                ),
            ),
            None => (
                Outcome::Limited,
                tr!("Gerade nicht aktiv.", "Not active right now."),
            ),
        };
        Check {
            help: is_missing.then(|| firewall::help(facts.port)).flatten(),
            ..Check::new(outcome, peer.name.clone(), detail)
        }
    };
    facts.config.peers.iter().map(check).collect()
}

fn clipboard(works: bool) -> Check {
    let title = tr!("Zwischenablage", "Clipboard");
    if works {
        Check::new(Outcome::Good, title, tr!("Bereit.", "Ready."))
    } else {
        Check::new(
            Outcome::Limited,
            title,
            tr!(
                "Der Desktop erlaubt keinen Zugriff.",
                "The desktop does not allow access."
            ),
        )
    }
}

#[cfg(target_os = "linux")]
async fn desktop() -> Vec<Check> {
    use ashpd::desktop::{
        global_shortcuts::GlobalShortcuts, input_capture::InputCapture,
        remote_desktop::RemoteDesktop,
    };
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let capture = InputCapture::new().await.is_ok();
    let control = RemoteDesktop::new().await.is_ok();
    let shortcuts = GlobalShortcuts::new().await.is_ok();
    let check = |works: bool, missing: Outcome, title: String| {
        let (outcome, detail) = if works {
            (Outcome::Good, tr!("Bereit.", "Ready."))
        } else {
            (
                missing,
                tr!(
                    "Der Desktop bietet das nicht an.",
                    "The desktop does not offer this."
                ),
            )
        };
        Check::new(outcome, title, detail)
    };
    vec![
        check(wayland, Outcome::Bad, "Wayland".into()),
        check(
            capture,
            Outcome::Bad,
            tr!("Maus und Tastatur lesen", "Read mouse and keyboard"),
        ),
        check(
            control,
            Outcome::Bad,
            tr!("Maus und Tastatur steuern", "Control mouse and keyboard"),
        ),
        check(
            shortcuts,
            Outcome::Limited,
            tr!("Tastenkürzel", "Keyboard shortcut"),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::{Feel, Peer},
        engine::Place,
        identity::Identity,
        protocol::Edge,
        share::Computer,
    };

    #[test]
    fn a_blocked_port_is_recognized() {
        let peer = Peer {
            name: "b".into(),
            fingerprint: Identity::generate().unwrap().fingerprint(),
            edge: Edge::Left,
            address: "192.168.1.20:24850".parse().unwrap(),
            mac: None,
            feel: Feel::default(),
            phone: false,
            passage: None,
            shortcut: None,
            clipboard: true,
        };
        let computer = |state| Computer {
            fingerprint: peer.fingerprint,
            name: peer.name.clone(),
            edge: peer.edge,
            state,
            monitors: vec![],
            latency: None,
            can_wake: false,
            transfer: None,
            version: None,
            phone: false,
        };
        let facts = |state, found| Facts {
            config: Config {
                peers: vec![peer.clone()],
                ..Config::default()
            },
            port: 1234,
            overview: Some(Overview {
                monitors: vec![],
                place: Place::Home,
                typing: None,
                computers: vec![computer(state)],
                stay: false,
            }),
            found: if found {
                vec![Found {
                    fingerprint: peer.fingerprint,
                    pairing: false,
                    addresses: vec![],
                    version: None,
                }]
            } else {
                vec![]
            },
            clipboard: true,
        };
        let blocked = &computers(&facts(LinkState::Waiting, true))[0];
        assert!(blocked.outcome == Outcome::Bad && blocked.detail.contains("1234"));
        let away = &computers(&facts(LinkState::Waiting, false))[0];
        assert!(!away.detail.contains("1234"));
        let linked = &computers(&facts(LinkState::Linked, true))[0];
        assert_eq!(linked.outcome, Outcome::Good);
    }
}
