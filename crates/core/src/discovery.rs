//! Finds the other computer in the local network over mDNS, which most
//! firewalls let through. What is found here is only a hint about the address.
//! Whether it is the right computer is decided by the encrypted connection.

use std::{collections::HashMap, net::SocketAddrV4};

use anyhow::{Context, Result};
use mdns_sd::{Receiver, ServiceDaemon, ServiceEvent, ServiceInfo};
use tokio::{sync::watch, task::JoinHandle};

use crate::{VERSION, identity::Fingerprint, link::host_name, tr};

const SERVICE: &str = "_borderust._udp.local.";
const ID: &str = "id";
const PAIRING: &str = "pairing";
const PROGRAM: &str = "version";

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub fingerprint: Fingerprint,
    /// Whether that computer is waiting to be paired.
    pub pairing: bool,
    pub addresses: Vec<SocketAddrV4>,
    /// The version of the program there. Only good for showing it.
    pub version: Option<String>,
}

/// Others may claim anything, so only what looks like a version is shown.
pub fn plain_version(version: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_digit() || c == '.';
    let fits = (1..=20).contains(&version.len());
    (fits && version.chars().all(plain)).then(|| version.to_owned())
}

pub struct Discovery {
    daemon: ServiceDaemon,
    listener: JoinHandle<()>,
    /// Everyone who is there right now.
    pub found: watch::Receiver<Vec<Found>>,
}

impl Discovery {
    /// Announces this computer and starts looking for others.
    pub fn start(own: Fingerprint, port: u16, pairing: bool) -> Result<Self> {
        let daemon = ServiceDaemon::new().context(tr!(
            "Suche im Netzwerk nicht möglich",
            "Cannot search the network"
        ))?;
        // The names must be unique in the network, host names are not always.
        let instance: String = own.as_bytes()[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let properties = [
            (ID, own.to_string()),
            (PAIRING, u8::from(pairing).to_string()),
            ("name", host_name()),
            (PROGRAM, VERSION.to_owned()),
        ];
        let service = ServiceInfo::new(
            SERVICE,
            &instance,
            &format!("{instance}.local."),
            "",
            port,
            &properties[..],
        )?
        .enable_addr_auto();
        daemon.register(service)?;
        let events = daemon.browse(SERVICE)?;
        let (found_in, found) = watch::channel(vec![]);
        let listener = tokio::spawn(listen(events, own, found_in));
        Ok(Self {
            daemon,
            listener,
            found,
        })
    }
}

async fn listen(
    events: Receiver<ServiceEvent>,
    own: Fingerprint,
    everyone: watch::Sender<Vec<Found>>,
) {
    let mut known = HashMap::new();
    while let Ok(event) = events.recv_async().await {
        match event {
            ServiceEvent::ServiceResolved(service) => {
                let text = |key| service.get_property_val_str(key);
                let Some(Ok(fingerprint)) = text(ID).map(str::parse) else {
                    continue;
                };
                if fingerprint == own {
                    continue;
                }
                let mut addresses: Vec<_> = service
                    .get_addresses_v4()
                    .into_iter()
                    .map(|ip| SocketAddrV4::new(ip, service.port))
                    .collect();
                addresses.sort();
                let found = Found {
                    fingerprint,
                    pairing: text(PAIRING) == Some("1"),
                    addresses,
                    version: text(PROGRAM).and_then(plain_version),
                };
                known.insert(service.fullname.clone(), found);
            }
            ServiceEvent::ServiceRemoved(_, name) => {
                known.remove(&name);
            }
            _ => continue,
        }
        let now: Vec<_> = known.values().cloned().collect();
        everyone.send_if_modified(|old| {
            let changed = now.len() != old.len() || !now.iter().all(|f| old.contains(f));
            if changed {
                *old = now;
            }
            changed
        });
    }
    // The search broke. Whoever waits for news keeps waiting.
    everyone.closed().await;
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.listener.abort();
        // Says goodbye to the network, so nobody tries a dead address.
        let _ = self.daemon.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_versions_are_shown() {
        assert_eq!(plain_version("0.1.3.12").as_deref(), Some("0.1.3.12"));
        for strange in ["", "1.0 <b>", "\u{1b}[31m", &"1".repeat(21)] {
            assert_eq!(plain_version(strange), None);
        }
    }
}
