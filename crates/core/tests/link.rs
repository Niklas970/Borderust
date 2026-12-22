use std::net::{Ipv4Addr, SocketAddrV4};

use borderust_core::{
    identity::Identity,
    link::Port,
    protocol::{Message, Motion},
    tls::Trust,
};

fn open(identity: &Identity, trust: Trust) -> (Port, SocketAddrV4) {
    let port = Port::open(0, identity, trust).unwrap();
    let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port.number().unwrap());
    (port, addr)
}

fn only(identity: &Identity) -> Trust {
    Trust::Only(identity.fingerprint())
}

fn identity() -> Identity {
    Identity::generate().unwrap()
}

#[tokio::test]
async fn paired_computers_exchange_data() {
    let (a, b) = (identity(), identity());
    let (port_a, addr) = open(&a, only(&b));
    let (port_b, addr_b) = open(&b, only(&a));
    let (server, client) = tokio::join!(port_a.accept(), port_b.connect(addr));
    let (mut server, mut client) = (server.unwrap(), client.unwrap());
    assert_eq!(server.peer, b.fingerprint());
    assert_eq!(client.peer, a.fingerprint());
    // The peer can be called back at the address it called from.
    assert_eq!(server.address, addr_b);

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

    client.motion.close();
    assert!(server.receiver.receive().await.is_err());
}

#[tokio::test]
async fn strangers_are_refused() {
    let (a, b, stranger) = (identity(), identity(), identity());
    // The caller, the called or both expect somebody else.
    for (trust_a, trust_b) in [
        (only(&stranger), only(&a)),
        (only(&b), only(&stranger)),
        (only(&stranger), only(&stranger)),
        // One is pairing, the other is not.
        (Trust::Anyone, only(&a)),
        (only(&b), Trust::Anyone),
    ] {
        let (port_a, addr) = open(&a, trust_a);
        let (port_b, _) = open(&b, trust_b);
        tokio::select! {
            _ = port_a.accept() => panic!("{trust_a:?} accepted {trust_b:?}"),
            link = port_b.connect(addr) => assert!(link.is_err()),
        }
    }
}
