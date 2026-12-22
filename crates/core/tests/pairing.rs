use std::{
    net::{Ipv4Addr, SocketAddrV4},
    time::Duration,
};

use anyhow::Result;
use borderust_core::{
    config::Peer,
    identity::Identity,
    link::{Link, Port},
    pairing::{Ask, pair},
    protocol::{Edge, Message},
    tls::Trust,
};
use tokio::time::sleep;

#[derive(Default)]
struct User {
    agrees: bool,
    thinks: Duration,
    seen: String,
    asked_for_edge: bool,
}

impl User {
    fn new(agrees: bool, thinks_ms: u64) -> Self {
        Self {
            agrees,
            thinks: Duration::from_millis(thinks_ms),
            ..Self::default()
        }
    }
}

impl Ask for User {
    async fn same_code(&mut self, _peer: &str, code: &str) -> Result<bool> {
        self.seen = code.to_owned();
        sleep(self.thinks).await;
        Ok(self.agrees)
    }

    async fn edge(&mut self, _peer: &str) -> Result<Edge> {
        self.asked_for_edge = true;
        Ok(Edge::Right)
    }

    fn wait_for_peer(&mut self, _peer: &str) {}
}

struct Pair {
    ids: [Identity; 2],
    ports: [Port; 2],
}

impl Pair {
    fn new() -> Self {
        let ids = [Identity::generate().unwrap(), Identity::generate().unwrap()];
        let ports = [0, 1].map(|i| Port::open(0, &ids[i], Trust::Anyone).unwrap());
        Self { ids, ports }
    }

    /// Links of caller and called.
    async fn link(&self) -> (Link, Link) {
        let number = self.ports[1].number().unwrap();
        let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, number);
        let (called, caller) = tokio::join!(self.ports[1].accept(), self.ports[0].connect(addr));
        (caller.unwrap(), called.unwrap())
    }

    async fn run(&self, caller: &mut User, called: &mut User) -> (Result<Peer>, Result<Peer>) {
        let (caller_link, called_link) = self.link().await;
        tokio::join!(
            pair(caller_link, self.ids[0].fingerprint(), true, caller),
            pair(called_link, self.ids[1].fingerprint(), false, called),
        )
    }
}

#[tokio::test]
async fn both_users_agree() {
    // Whoever is faster must not matter.
    for (first, second) in [(0, 100), (100, 0)] {
        let setup = Pair::new();
        let (mut caller, mut called) = (User::new(true, first), User::new(true, second));
        let (a, b) = setup.run(&mut caller, &mut called).await;
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!(caller.seen, called.seen);
        assert_eq!(a.fingerprint, setup.ids[1].fingerprint());
        assert_eq!(b.fingerprint, setup.ids[0].fingerprint());
        assert_eq!((a.edge, b.edge), (Edge::Right, Edge::Left));
        assert!(caller.asked_for_edge && !called.asked_for_edge);
    }
}

#[tokio::test]
async fn one_refusal_stops_both() {
    for (first, second) in [(true, false), (false, true)] {
        let (mut caller, mut called) = (User::new(first, 0), User::new(second, 50));
        let (a, b) = Pair::new().run(&mut caller, &mut called).await;
        assert!(a.is_err() && b.is_err(), "{first} {second}");
    }
}

#[tokio::test]
async fn a_changed_random_number_is_noticed() {
    let setup = Pair::new();
    let (mut caller, called) = setup.link().await;
    let attack = async {
        let hash = [1; 32];
        caller.sender.send(&Message::PairCommit { hash }).await?;
        caller.receiver.receive().await?;
        let nonce = [2; 32];
        caller.sender.send(&Message::PairNonce { nonce }).await
    };
    let mut user = User::new(true, 0);
    let own = setup.ids[1].fingerprint();
    let (sent, result) = tokio::join!(attack, pair(called, own, false, &mut user));
    sent.unwrap();
    assert!(result.is_err());
    assert!(user.seen.is_empty(), "the user saw a code");
}
