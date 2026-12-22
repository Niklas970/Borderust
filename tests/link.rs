use std::net::{Ipv4Addr, SocketAddr};

use anyhow::Result;
use grenzmaus::{
    identity::{Fingerprint, Identity},
    link::{self, Link},
    protocol::{Message, Motion},
};
use tokio::task::JoinHandle;

/// Accepts one connection from the computer with the `trusted` fingerprint.
fn serve(identity: &Identity, trusted: Fingerprint) -> (SocketAddr, JoinHandle<Result<Link>>) {
    let endpoint = link::listen((Ipv4Addr::LOCALHOST, 0).into(), identity, trusted).unwrap();
    let addr = endpoint.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let incoming = endpoint.accept().await.expect("endpoint closed");
        link::accept(incoming).await
    });
    (addr, task)
}

#[tokio::test]
async fn paired_computers_exchange_data() {
    let (a, b) = (Identity::generate().unwrap(), Identity::generate().unwrap());
    let (addr, server) = serve(&a, b.fingerprint());
    let (_endpoint, mut client) = link::connect(addr, &b, a.fingerprint()).await.unwrap();
    let mut server = server.await.unwrap().unwrap();

    let key = Message::Key {
        code: 30,
        pressed: true,
    };
    client.sender.send(&key).await.unwrap();
    assert!(server.receiver.receive().await.unwrap() == key);

    let motion = Motion {
        turn: 1,
        dx: 2.5,
        dy: -1.0,
    };
    server.motion.send(motion).unwrap();
    assert_eq!(client.motion.receive().await.unwrap(), motion);
}

#[tokio::test]
async fn client_refuses_an_unknown_server() {
    let (a, b) = (Identity::generate().unwrap(), Identity::generate().unwrap());
    let stranger = Identity::generate().unwrap();
    let (addr, _server) = serve(&stranger, b.fingerprint());
    assert!(link::connect(addr, &b, a.fingerprint()).await.is_err());
}

#[tokio::test]
async fn server_refuses_an_unknown_client() {
    let (a, b) = (Identity::generate().unwrap(), Identity::generate().unwrap());
    let stranger = Identity::generate().unwrap();
    let (addr, server) = serve(&a, b.fingerprint());
    let client = link::connect(addr, &stranger, a.fingerprint()).await;
    assert!(client.is_err());
    assert!(server.await.unwrap().is_err());
}

#[tokio::test]
async fn a_closed_link_ends_the_receiver() {
    let (a, b) = (Identity::generate().unwrap(), Identity::generate().unwrap());
    let (addr, server) = serve(&a, b.fingerprint());
    let (_endpoint, client) = link::connect(addr, &b, a.fingerprint()).await.unwrap();
    let mut server = server.await.unwrap().unwrap();
    client.motion.close();
    assert!(server.receiver.receive().await.is_err());
}
