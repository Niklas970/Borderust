//! What this computer remembers between starts.

use std::{fs, net::SocketAddrV4, path::Path};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{identity::Fingerprint, protocol::Edge};

const FILE: &str = "config.toml";

/// The computer this one is paired with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Peer {
    pub name: String,
    #[serde(with = "as_text")]
    pub fingerprint: Fingerprint,
    /// The side of this computer's screen on which the peer's screen lies.
    pub edge: Edge,
    /// Where the peer was last seen, in case the search finds nothing.
    pub address: SocketAddrV4,
}

#[derive(Serialize, Deserialize)]
struct Config {
    peer: Peer,
}

impl Peer {
    /// Returns `None` before the first pairing.
    pub fn load(dir: &Path) -> Result<Option<Self>> {
        let path = dir.join(FILE);
        if !path.exists() {
            return Ok(None);
        }
        let text = fs::read_to_string(&path)
            .with_context(|| format!("{} nicht lesbar", path.display()))?;
        let config: Config =
            toml::from_str(&text).with_context(|| format!("Fehler in {}", path.display()))?;
        Ok(Some(config.peer))
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        let path = dir.join(FILE);
        let text = toml::to_string(&Config { peer: self.clone() })?;
        fs::write(&path, text).with_context(|| format!("{} nicht schreibbar", path.display()))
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

    #[test]
    fn a_peer_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Peer::load(dir.path()).unwrap(), None);
        let peer = Peer {
            name: "Büro \"PC\"".into(),
            fingerprint: Identity::generate().unwrap().fingerprint(),
            edge: Edge::Left,
            address: "192.168.1.20:24850".parse().unwrap(),
        };
        peer.save(dir.path()).unwrap();
        assert_eq!(Peer::load(dir.path()).unwrap(), Some(peer));
    }

    #[test]
    fn a_damaged_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE), "peer = 1").unwrap();
        assert!(Peer::load(dir.path()).is_err());
    }
}
