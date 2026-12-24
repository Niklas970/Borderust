//! What this computer remembers between starts.

use std::{fs, net::SocketAddrV4, path::Path};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{identity::Fingerprint, protocol::Edge, tr};

const FILE: &str = "config.toml";

/// A computer this one is paired with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Peer {
    pub name: String,
    #[serde(with = "as_text")]
    pub fingerprint: Fingerprint,
    /// The side of this computer's screen on which the peer's screen lies.
    /// No two peers share a side.
    pub edge: Edge,
    /// Where the peer was last seen, in case the search finds nothing.
    pub address: SocketAddrV4,
    /// Hardware address of its network card, to wake it up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<[u8; 6]>,
}

/// Brings the mouse over without the edge, and back again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SwitchKey {
    #[default]
    Off,
    /// Win+Shift+Space
    SuperShiftSpace,
    /// Ctrl+Alt+Space
    CtrlAltSpace,
    ScrollLock,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    /// Like the system.
    #[default]
    System,
    German,
    English,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The keyboard goes where the mouse is.
    pub keyboard: bool,
    pub clipboard: bool,
    /// Copied files travel with the clipboard.
    pub files: bool,
    /// How long the mouse has to push against the edge.
    pub edge_delay_ms: u16,
    /// No handover this close to a corner, in pixels.
    pub corner: u16,
    /// No handover while a game or a film fills the screen. Windows only.
    pub fullscreen_lock: bool,
    /// Factor for the mouse on the other computer.
    pub speed: f32,
    pub invert_scroll: bool,
    pub switch_key: SwitchKey,
    pub lock_together: bool,
    /// Working on one computer keeps the others awake.
    pub keep_awake: bool,
    /// Say on the screen where the mouse went.
    pub notice: bool,
    pub language: Language,
    /// Name of the look and of the accent colour. Empty for the usual one.
    pub look: String,
    pub accent: String,
    /// Offer test versions as updates.
    pub test_versions: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            keyboard: true,
            clipboard: true,
            files: true,
            edge_delay_ms: 0,
            corner: 0,
            fullscreen_lock: true,
            speed: 1.0,
            invert_scroll: false,
            switch_key: SwitchKey::Off,
            lock_together: false,
            keep_awake: true,
            notice: true,
            language: Language::System,
            look: String::new(),
            accent: String::new(),
            test_versions: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    pub peers: Vec<Peer>,
}

impl Config {
    /// The defaults before the first start.
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(FILE);
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(&path).with_context(|| {
            let path = path.display();
            tr!("{path} nicht lesbar", "Cannot read {path}")
        })?;
        toml::from_str(&text).with_context(|| {
            let path = path.display();
            tr!("Fehler in {path}", "Error in {path}")
        })
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        let path = dir.join(FILE);
        let failed = || {
            let path = path.display();
            tr!("{path} nicht schreibbar", "Cannot write {path}")
        };
        fs::create_dir_all(dir).with_context(failed)?;
        // A crash in between must not cost the pairing.
        let draft = path.with_extension("new");
        fs::write(&draft, toml::to_string(self)?).with_context(failed)?;
        fs::rename(&draft, &path).with_context(failed)
    }

    /// Adds a freshly paired computer. If its side is taken, it moves to a free
    /// one. Only with all four taken it replaces the one that was there.
    pub fn add(&mut self, mut peer: Peer) {
        self.peers.retain(|p| p.fingerprint != peer.fingerprint);
        if let Some(free) = self.free_edge(peer.edge) {
            peer.edge = free;
        }
        self.peers.retain(|p| p.edge != peer.edge);
        self.peers.push(peer);
    }

    fn free_edge(&self, wish: Edge) -> Option<Edge> {
        let taken = |edge: Edge| self.peers.iter().any(|p| p.edge == edge);
        [wish].into_iter().chain(Edge::ALL).find(|e| !taken(*e))
    }

    /// Moves a peer to another side. Whoever stands there takes its place.
    pub fn arrange(&mut self, who: Fingerprint, edge: Edge) {
        let Some(old) = self.peer(who).map(|p| p.edge) else {
            return;
        };
        for peer in &mut self.peers {
            if peer.fingerprint == who {
                peer.edge = edge;
            } else if peer.edge == edge {
                peer.edge = old;
            }
        }
    }

    pub fn peer(&self, who: Fingerprint) -> Option<&Peer> {
        self.peers.iter().find(|p| p.fingerprint == who)
    }

    pub fn peer_mut(&mut self, who: Fingerprint) -> Option<&mut Peer> {
        self.peers.iter_mut().find(|p| p.fingerprint == who)
    }
}

mod as_text {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    use super::Fingerprint;

    pub fn serialize<S: Serializer>(value: &Fingerprint, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(value)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Fingerprint, D::Error> {
        String::deserialize(from)?.parse().map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::Identity;

    fn peer(name: &str, edge: Edge) -> Peer {
        Peer {
            name: name.into(),
            fingerprint: Identity::generate().unwrap().fingerprint(),
            edge,
            address: "192.168.1.20:24850".parse().unwrap(),
            mac: Some([1, 2, 3, 4, 5, 6]),
        }
    }

    fn sides(config: &Config) -> Vec<(&str, Edge)> {
        let sides = config.peers.iter().map(|p| (p.name.as_str(), p.edge));
        sides.collect()
    }

    #[test]
    fn everything_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Config::load(dir.path()).unwrap(), Config::default());
        let mut config = Config::default();
        config.settings.speed = 1.5;
        config.settings.switch_key = SwitchKey::CtrlAltSpace;
        config.add(peer("Büro \"PC\"", Edge::Left));
        config.add(peer("laptop", Edge::Top));
        config.save(dir.path()).unwrap();
        assert_eq!(Config::load(dir.path()).unwrap(), config);
    }

    #[test]
    fn a_damaged_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE), "peers = 1").unwrap();
        assert!(Config::load(dir.path()).is_err());
    }

    #[test]
    fn every_side_has_room_for_one() {
        let mut config = Config::default();
        config.add(peer("a", Edge::Left));
        config.add(peer("b", Edge::Left));
        assert_eq!(sides(&config), [("a", Edge::Left), ("b", Edge::Right)]);
        config.add(peer("c", Edge::Top));
        config.add(peer("d", Edge::Bottom));
        config.add(peer("e", Edge::Left));
        assert!(config.peers.iter().all(|p| p.name != "a"));

        let again = Peer {
            edge: Edge::Top,
            ..config.peers[0].clone()
        };
        let count = config.peers.len();
        config.add(again);
        assert_eq!(config.peers.len(), count);
    }

    #[test]
    fn moving_swaps_places() {
        let mut config = Config::default();
        config.add(peer("a", Edge::Left));
        config.add(peer("b", Edge::Right));
        let a = config.peers[0].fingerprint;
        config.arrange(a, Edge::Right);
        assert_eq!(sides(&config), [("a", Edge::Right), ("b", Edge::Left)]);
        config.arrange(a, Edge::Top);
        assert_eq!(sides(&config), [("a", Edge::Top), ("b", Edge::Left)]);
    }
}
