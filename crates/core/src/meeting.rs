//! Brings the computers together. All of them listen and call, because a
//! firewall often lets only one direction through.

use std::{
    collections::HashMap,
    net::SocketAddrV4,
    pin::pin,
    time::{Duration, Instant},
};

use anyhow::Result;
use tokio::{
    sync::{mpsc::Sender, watch},
    task::JoinSet,
    time::sleep,
};

use crate::{
    awake,
    config::Peer,
    discovery::Found,
    identity::Fingerprint,
    journal,
    link::{Channel, Link, Port, VersionMismatch},
};

/// How long the computer with the larger fingerprint leaves the call to the
/// other one. Otherwise both would often call at once and end up with two links.
const PATIENCE: Duration = Duration::from_secs(3);
const RETRY_DELAY: Duration = Duration::from_secs(2);
const UPDATE_DELAY: Duration = Duration::from_secs(15);
/// For so long after waking up, everything goes faster. The network may need a
/// moment itself.
const HURRY: Duration = Duration::from_secs(20);
const HURRIED_PATIENCE: Duration = Duration::from_millis(500);
const HURRIED_DELAY: Duration = Duration::from_millis(300);

/// Who is there, as far as the search knows. Never changes without a search.
pub type Everyone = watch::Receiver<Vec<Found>>;

#[derive(Debug)]
pub enum Arrival {
    Link(Link),
    /// This peer runs another version, if known this one.
    Outdated(Fingerprint, Option<String>),
    /// A peer with another version asks this computer to update.
    UpdateWanted,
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
        link = call(port, own, everyone, address, wanted, watch::channel(None).1) => {
            Ok((link?, true))
        }
    }
}

/// The current link to each peer.
type Linked = watch::Sender<HashMap<Fingerprint, Channel>>;

/// When this computer woke up last.
type Woke = watch::Receiver<Option<Instant>>;

/// Connects to every peer whenever there is no link to it. Runs until `links`
/// closes or the port fails. Every change of `follow` asks the peers that run
/// another version to update.
pub async fn stay_connected(
    port: &Port,
    own: Fingerprint,
    everyone: Everyone,
    peers: &[Peer],
    follow: watch::Receiver<()>,
    links: Sender<Arrival>,
) -> Result<()> {
    let linked = Linked::default();
    let (woke_in, woke) = watch::channel(None);
    let mut callers = JoinSet::new();
    let caller = Caller {
        port: port.clone(),
        own,
        everyone,
        linked: linked.clone(),
        woke,
        follow,
        links: links.clone(),
    };
    for peer in peers {
        callers.spawn(caller.clone().keep_calling(peer.clone()));
    }
    let mut slept = pin!(awake::after_sleep());
    loop {
        tokio::select! {
            link = port.accept() => {
                if !welcome(link?, &linked, &links).await {
                    return Ok(());
                }
            }
            () = port.update_wanted() => {
                if links.send(Arrival::UpdateWanted).await.is_err() {
                    return Ok(());
                }
            }
            () = &mut slept => {
                journal::note("woke up, connecting again");
                // The peers gave them up long ago.
                for channel in linked.borrow().values() {
                    channel.close();
                }
                woke_in.send_replace(Some(Instant::now()));
                slept.set(awake::after_sleep());
            }
        }
    }
}

/// Calls one peer again and again.
#[derive(Clone)]
struct Caller {
    port: Port,
    own: Fingerprint,
    everyone: Everyone,
    linked: Linked,
    woke: Woke,
    follow: watch::Receiver<()>,
    links: Sender<Arrival>,
}

impl Caller {
    async fn keep_calling(mut self, peer: Peer) {
        let mut changes = self.linked.subscribe();
        let who = peer.fingerprint;
        loop {
            if changes.wait_for(|l| !l.contains_key(&who)).await.is_err() {
                return;
            }
            let wanted = |found: &Found| found.fingerprint == who;
            let (everyone, woke) = (self.everyone.clone(), self.woke.clone());
            let address = Some(peer.address);
            let link = tokio::select! {
                link = call(&self.port, self.own, everyone, address, wanted, woke) => link,
                // The peer was faster.
                _ = changes.wait_for(|l| l.contains_key(&who)) => continue,
            };
            let open = match link {
                // Somebody else may have got the old address.
                Ok(link) if link.peer != who => {
                    link.channel.close();
                    sleep(RETRY_DELAY).await;
                    !self.links.is_closed()
                }
                Ok(link) => welcome(link, &self.linked, &self.links).await,
                Err(VersionMismatch { at }) => {
                    let found = self.everyone.borrow().iter().find(|f| wanted(f)).cloned();
                    let version = found.and_then(|found| found.version);
                    let told = self.links.send(Arrival::Outdated(who, version)).await;
                    tokio::select! {
                        () = sleep(UPDATE_DELAY) => {}
                        Ok(()) = self.follow.changed() => {
                            if let Err(error) = self.port.ask_for_update(at).await {
                                journal::note(format!("cannot ask for an update: {error:#}"));
                            }
                        }
                    }
                    told.is_ok()
                }
            };
            if !open {
                return;
            }
        }
    }
}

/// Returns false once nobody waits for links any more.
async fn welcome(link: Link, linked: &Linked, links: &Sender<Arrival>) -> bool {
    let (who, channel) = (link.peer, link.channel.clone());
    linked.send_modify(|l| {
        l.insert(who, channel.clone());
    });
    let linked = linked.clone();
    tokio::spawn(async move {
        channel.closed().await;
        linked.send_if_modified(|l| {
            let is_current = l.get(&who).is_some_and(|c| c.id() == channel.id());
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
    mut woke: Woke,
) -> Result<Link, VersionMismatch> {
    let mut patient = false;
    loop {
        let hurries = woke
            .borrow_and_update()
            .is_some_and(|w| w.elapsed() < HURRY);
        let (patience, delay) = if hurries {
            (HURRIED_PATIENCE, HURRIED_DELAY)
        } else {
            (PATIENCE, RETRY_DELAY)
        };
        let (mut targets, mut goes_first) = (vec![], false);
        for found in everyone.borrow_and_update().iter().filter(|f| wanted(f)) {
            targets.extend(&found.addresses);
            goes_first |= own < found.fingerprint;
        }
        targets.extend(address.filter(|address| !targets.contains(address)));
        if !targets.is_empty() && !goes_first && !patient {
            patient = true;
            sleep(patience).await;
        }
        for target in targets {
            match port.connect(target).await {
                Ok(link) => return Ok(link),
                // Everything else means unreachable or somebody else. The peer
                // may still turn up.
                Err(error) => {
                    if let Ok(mismatch) = error.downcast() {
                        return Err(mismatch);
                    }
                }
            }
        }
        tokio::select! {
            Ok(()) = everyone.changed() => {}
            Ok(()) = woke.changed() => {}
            () = sleep(delay) => {}
        }
    }
}
