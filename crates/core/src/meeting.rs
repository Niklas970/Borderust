//! Brings the computers together. All of them listen and call, because a
//! firewall often lets only one direction through.

use std::{collections::HashMap, net::SocketAddrV4, time::Duration};

use anyhow::Result;
use tokio::{
    sync::{mpsc::Sender, watch},
    task::JoinSet,
    time::sleep,
};

use crate::{
    config::Peer,
    discovery::Found,
    identity::Fingerprint,
    link::{Link, Port, VersionMismatch},
};

/// How long the computer with the larger fingerprint leaves the call to the
/// other one. Otherwise both would often call at once and end up with two links.
const PATIENCE: Duration = Duration::from_secs(3);
const RETRY_DELAY: Duration = Duration::from_secs(2);
const UPDATE_DELAY: Duration = Duration::from_secs(15);

/// Who is there, as far as the search knows. Never changes without a search.
pub type Everyone = watch::Receiver<Vec<Found>>;

#[derive(Debug)]
pub enum Arrival {
    Link(Link),
    /// This peer runs another version, if known this one.
    Outdated(Fingerprint, Option<String>),
}

/// Finds a computer that also wants to be paired. Returns true if this side
/// opened the link.
pub async fn meet_stranger(
    port: &Port,
    own: Fingerprint,
    everyone: Everyone,
    address: Option<SocketAddrV4>,
) -> Result<(Link, bool)> {
    let wanted = |found: &Found| found.pairing;
    tokio::select! {
        link = port.accept() => Ok((link?, false)),
        link = call(port, own, everyone, address, wanted) => Ok((link?, true)),
    }
}

/// The current link to each peer.
type Linked = watch::Sender<HashMap<Fingerprint, usize>>;

/// Connects to every peer whenever there is no link to it. Runs until `links`
/// closes or the port fails.
pub async fn stay_connected(
    port: &Port,
    own: Fingerprint,
    everyone: Everyone,
    peers: &[Peer],
    links: Sender<Arrival>,
) -> Result<()> {
    let linked = Linked::default();
    let mut callers = JoinSet::new();
    for peer in peers {
        callers.spawn(keep_calling(
            port.clone(),
            own,
            everyone.clone(),
            peer.clone(),
            linked.clone(),
            links.clone(),
        ));
    }
    loop {
        let link = port.accept().await?;
        if !welcome(link, &linked, &links).await {
            return Ok(());
        }
    }
}

async fn keep_calling(
    port: Port,
    own: Fingerprint,
    everyone: Everyone,
    peer: Peer,
    linked: Linked,
    links: Sender<Arrival>,
) {
    let mut changes = linked.subscribe();
    let who = peer.fingerprint;
    loop {
        if changes.wait_for(|l| !l.contains_key(&who)).await.is_err() {
            return;
        }
        let wanted = |found: &Found| found.fingerprint == who;
        let link = tokio::select! {
            link = call(&port, own, everyone.clone(), Some(peer.address), wanted) => link,
            // The peer was faster.
            _ = changes.wait_for(|l| l.contains_key(&who)) => continue,
        };
        let open = match link {
            // Somebody else may have got the old address.
            Ok(link) if link.peer != who => {
                link.channel.close();
                sleep(RETRY_DELAY).await;
                !links.is_closed()
            }
            Ok(link) => welcome(link, &linked, &links).await,
            Err(_) => {
                let found = everyone.borrow().iter().find(|f| wanted(f)).cloned();
                let version = found.and_then(|found| found.version);
                let told = links.send(Arrival::Outdated(who, version)).await;
                sleep(UPDATE_DELAY).await;
                told.is_ok()
            }
        };
        if !open {
            return;
        }
    }
}

/// Returns false once nobody waits for links any more.
async fn welcome(link: Link, linked: &Linked, links: &Sender<Arrival>) -> bool {
    let (who, channel) = (link.peer, link.channel.clone());
    linked.send_modify(|l| {
        l.insert(who, channel.id());
    });
    let linked = linked.clone();
    tokio::spawn(async move {
        channel.closed().await;
        linked.send_if_modified(|l| {
            let is_current = l.get(&who) == Some(&channel.id());
            is_current && l.remove(&who).is_some()
        });
    });
    links.send(Arrival::Link(link)).await.is_ok()
}

/// Fails only if the peer runs another version.
async fn call(
    port: &Port,
    own: Fingerprint,
    mut everyone: Everyone,
    address: Option<SocketAddrV4>,
    wanted: impl Fn(&Found) -> bool,
) -> Result<Link> {
    let mut patient = false;
    loop {
        let (mut targets, mut goes_first) = (vec![], false);
        for found in everyone.borrow_and_update().iter().filter(|f| wanted(f)) {
            targets.extend(&found.addresses);
            goes_first |= own < found.fingerprint;
        }
        targets.extend(address.filter(|address| !targets.contains(address)));
        if !targets.is_empty() && !goes_first && !patient {
            patient = true;
            sleep(PATIENCE).await;
        }
        for target in targets {
            match port.connect(target).await {
                Ok(link) => return Ok(link),
                Err(error) if error.is::<VersionMismatch>() => return Err(error),
                // Unreachable or somebody else. The peer may still turn up.
                Err(_) => {}
            }
        }
        tokio::select! {
            Ok(()) = everyone.changed() => {}
            () = sleep(RETRY_DELAY) => {}
        }
    }
}
