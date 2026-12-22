//! Finds the other computer in the local network over mDNS, which most
//! firewalls let through. What is found here is only a hint about the address.
//! Whether it is the right computer is decided by the encrypted connection.

use std::{collections::HashMap, net::SocketAddrV4};

use anyhow::{Context, Result};
use mdns_sd::{Receiver, ServiceDaemon, ServiceEvent, ServiceInfo};

use crate::{identity::Fingerprint, link::host_name};

const SERVICE: &str = "_borderust._udp.local.";
const ID: &str = "id";
const PAIRING: &str = "pairing";

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub fingerprint: Fingerprint,
    /// Whether that computer is waiting to be paired.
    pub pairing: bool,
    pub addresses: Vec<SocketAddrV4>,
}

pub struct Discovery {
    daemon: ServiceDaemon,
    events: Receiver<ServiceEvent>,
    own: Fingerprint,
    found: HashMap<String, Found>,
}

impl Discovery {
    /// Announces this computer and starts looking for others.
    pub fn start(own: Fingerprint, port: u16, pairing: bool) -> Result<Self> {
        let daemon = ServiceDaemon::new().context("Suche im Netzwerk nicht möglich")?;
        // The names must be unique in the network, host names are not always.
        let instance: String = own.as_bytes()[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let properties = [
            (ID, own.to_string()),
            (PAIRING, u8::from(pairing).to_string()),
            ("name", host_name()),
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
        Ok(Self {
            daemon,
            events,
            own,
            found: HashMap::new(),
        })
    }

    /// Waits until something changes. Pending forever if the search broke.
    pub async fn changed(&mut self) {
        loop {
            match self.events.recv_async().await {
                Ok(ServiceEvent::ServiceResolved(service)) => {
                    let text = |key| service.get_property_val_str(key);
                    let Some(Ok(fingerprint)) = text(ID).map(str::parse) else {
                        continue;
                    };
                    if fingerprint == self.own {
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
                    };
                    let old = self.found.insert(service.fullname.clone(), found.clone());
                    if old != Some(found) {
                        return;
                    }
                }
                Ok(ServiceEvent::ServiceRemoved(_, name)) => {
                    if self.found.remove(&name).is_some() {
                        return;
                    }
                }
                Ok(_) => {}
                Err(_) => std::future::pending().await,
            }
        }
    }

    pub fn found(&self) -> impl Iterator<Item = &Found> {
        self.found.values()
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        // Says goodbye to the network, so nobody tries a dead address.
        let _ = self.daemon.shutdown();
    }
}
