//! Brings the two computers together. Both listen and both call, because a
//! firewall often lets only one direction through.

use std::{net::SocketAddrV4, time::Duration};

use anyhow::Result;
use tokio::sync::mpsc::Sender;

use crate::{
    config::Peer,
    discovery::{Discovery, Found},
    identity::Fingerprint,
    link::{Link, Port, VersionMismatch},
};

/// How long the computer with the larger fingerprint leaves the call to the
/// other one. Otherwise both would often call at once and end up with two links.
const PATIENCE: Duration = Duration::from_secs(3);
const RETRY_DELAY: Duration = Duration::from_secs(2);

/// Finds a computer that also wants to be paired. Returns true if this side
/// opened the link.
pub async fn meet_stranger(
    port: &Port,
    own: Fingerprint,
    mut discovery: Option<Discovery>,
    address: Option<SocketAddrV4>,
) -> Result<(Link, bool)> {
    meet(port, own, &mut discovery, address, |found| found.pairing).await
}

/// Connects to the paired computer whenever there is no link to it.
pub async fn stay_connected(
    port: &Port,
    own: Fingerprint,
    mut discovery: Option<Discovery>,
    peer: &Peer,
    links: Sender<Link>,
) -> Result<()> {
    loop {
        let address = Some(peer.address);
        let is_peer = |found: &Found| found.fingerprint == peer.fingerprint;
        let (link, _) = meet(port, own, &mut discovery, address, is_peer).await?;
        let connection = link.motion.clone();
        links.send(link).await?;
        connection.closed().await;
    }
}

async fn meet(
    port: &Port,
    own: Fingerprint,
    discovery: &mut Option<Discovery>,
    address: Option<SocketAddrV4>,
    wanted: impl Fn(&Found) -> bool,
) -> Result<(Link, bool)> {
    tokio::select! {
        link = port.accept() => Ok((link?, false)),
        link = call(port, own, discovery, address, wanted) => Ok((link?, true)),
    }
}

async fn call(
    port: &Port,
    own: Fingerprint,
    discovery: &mut Option<Discovery>,
    address: Option<SocketAddrV4>,
    wanted: impl Fn(&Found) -> bool,
) -> Result<Link> {
    let mut patient = false;
    loop {
        let found = discovery.iter().flat_map(Discovery::found);
        let (mut targets, mut goes_first) = (vec![], false);
        for found in found.filter(|found| wanted(found)) {
            targets.extend(&found.addresses);
            goes_first |= own < found.fingerprint;
        }
        targets.extend(address.filter(|address| !targets.contains(address)));
        if !targets.is_empty() && !goes_first && !patient {
            patient = true;
            tokio::time::sleep(PATIENCE).await;
        }
        for target in targets {
            match port.connect(target).await {
                Ok(link) => return Ok(link),
                Err(error) if error.is::<VersionMismatch>() => return Err(error),
                // Unreachable or somebody else. The peer may still turn up.
                Err(_) => {}
            }
        }
        let changed = async {
            match discovery {
                Some(discovery) => discovery.changed().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = changed => {}
            () = tokio::time::sleep(RETRY_DELAY) => {}
        }
    }
}
