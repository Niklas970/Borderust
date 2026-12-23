use std::net::{Ipv4Addr, SocketAddrV4};

use borderust_core::{
    clipboard::Content,
    identity::Identity,
    link::Port,
    protocol::{Key, Message, Motion},
    tls::Trust,
    transfer,
};

fn open(identity: &Identity, trust: Trust) -> (Port, SocketAddrV4) {
    let port = Port::open(0, identity, trust).unwrap();
    let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port.number().unwrap());
    (port, addr)
}

fn only(identity: &Identity) -> Trust {
    Trust::Only([identity.fingerprint()].into())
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
        key: Key(30),
        pressed: true,
    };
    client.sender.send(&key).await.unwrap();
    assert!(server.receiver.receive().await.unwrap() == key);

    let motion = Motion {
        turn: 1,
        dx: 2.5,
        dy: -1.0,
    };
    server.channel.send_motion(motion).unwrap();
    assert_eq!(client.channel.receive_motion().await.unwrap(), motion);

    client.channel.close();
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
        let (port_a, addr) = open(&a, trust_a.clone());
        let (port_b, _) = open(&b, trust_b.clone());
        tokio::select! {
            _ = port_a.accept() => panic!("{trust_a:?} accepted {trust_b:?}"),
            link = port_b.connect(addr) => assert!(link.is_err()),
        }
    }
}

#[tokio::test]
async fn the_clipboard_travels() {
    let (a, b) = (identity(), identity());
    let (port_a, addr) = open(&a, only(&b));
    let (port_b, _) = open(&b, only(&a));
    let (server, client) = tokio::join!(port_a.accept(), port_b.connect(addr));
    let (server, client) = (server.unwrap(), client.unwrap());
    let (source, target) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let file = |name: &str, content: &[u8]| {
        let path = source.path().join(name);
        std::fs::write(&path, content).unwrap();
        path
    };
    let big = vec![7; 3_000_000];
    let files = vec![file("a.bin", &big), file("leer ü.txt", b"")];

    for content in [
        Content::Text("Grüße".repeat(10_000)),
        Content::Image(vec![1; 500_000]),
    ] {
        let receive = transfer::receive(&server.channel, target.path());
        let (sent, received) = tokio::join!(transfer::send(&client.channel, &content), receive);
        sent.unwrap();
        assert_eq!(received.unwrap().unwrap(), content);
    }
    for folder in ["1", "2"] {
        let content = Content::Files(files.clone());
        let receive = transfer::receive(&server.channel, target.path());
        let (sent, received) = tokio::join!(transfer::send(&client.channel, &content), receive);
        sent.unwrap();
        let folder = target.path().join(folder);
        let expected = vec![folder.join("a.bin"), folder.join("leer ü.txt")];
        assert_eq!(received.unwrap().unwrap(), Content::Files(expected.clone()));
        assert_eq!(std::fs::read(&expected[0]).unwrap(), big);
    }
    let folder = Content::Files(vec![source.path().to_owned()]);
    assert!(transfer::send(&client.channel, &folder).await.is_err());
}
