use std::net::{Ipv4Addr, SocketAddrV4};

use borderust_core::{
    clipboard::Content,
    identity::Identity,
    link::Port,
    protocol::{Key, Message, Motion},
    tls::Trust,
    transfer::{self, Progress},
};

/// Large enough for all tests.
const LIMIT: u64 = 1 << 30;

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
    let progress = Progress::default();
    let big = vec![7; 3_000_000];
    let files = vec![file("a.bin", &big), file("leer ü.txt", b"")];

    for content in [
        Content::Text("Grüße".repeat(10_000)),
        Content::Image(vec![1; 500_000]),
    ] {
        let receive = transfer::receive(&server.channel, target.path(), &progress);
        let (sent, received) = tokio::join!(
            transfer::send(&client.channel, &content, LIMIT, &progress),
            receive
        );
        sent.unwrap();
        assert_eq!(received.unwrap().unwrap(), content);
    }
    for folder in ["1", "2"] {
        let content = Content::Files(files.clone());
        let receive = transfer::receive(&server.channel, target.path(), &progress);
        let (sent, received) = tokio::join!(
            transfer::send(&client.channel, &content, LIMIT, &progress),
            receive
        );
        sent.unwrap();
        let folder = target.path().join(folder);
        let expected = vec![folder.join("a.bin"), folder.join("leer ü.txt")];
        assert_eq!(received.unwrap().unwrap(), Content::Files(expected.clone()));
        assert_eq!(std::fs::read(&expected[0]).unwrap(), big);
    }

    // Whole folders keep their shape.
    let inner = source.path().join("Fotos").join("Urlaub");
    std::fs::create_dir_all(&inner).unwrap();
    std::fs::create_dir(source.path().join("Fotos").join("leer")).unwrap();
    std::fs::write(inner.join("a.jpg"), &big).unwrap();
    let content = Content::Files(vec![source.path().join("Fotos")]);
    let receive = transfer::receive(&server.channel, target.path(), &progress);
    let (sent, received) = tokio::join!(
        transfer::send(&client.channel, &content, LIMIT, &progress),
        receive
    );
    sent.unwrap();
    let folder = target.path().join("3").join("Fotos");
    let expected = Content::Files(vec![folder.clone()]);
    assert_eq!(received.unwrap().unwrap(), expected);
    let arrived = std::fs::read(folder.join("Urlaub").join("a.jpg"));
    assert_eq!(arrived.unwrap(), big);
    assert!(folder.join("leer").is_dir());

    let sent = transfer::send(&client.channel, &content, 1000, &progress).await;
    assert!(sent.is_err(), "larger than allowed");
}

#[tokio::test]
async fn a_cancelled_transfer_leaves_nothing_behind() {
    let (a, b) = (identity(), identity());
    let (port_a, addr) = open(&a, only(&b));
    let (port_b, _) = open(&b, only(&a));
    let (server, client) = tokio::join!(port_a.accept(), port_b.connect(addr));
    let (server, client) = (server.unwrap(), client.unwrap());
    let (source, target) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let path = source.path().join("big");
    // Takes no room on the disk, but time to send.
    std::fs::File::create(&path)
        .unwrap()
        .set_len(LIMIT)
        .unwrap();
    let content = Content::Files(vec![path]);
    let (outgoing, incoming) = (Progress::default(), Progress::default());
    let cancel = async {
        while incoming.now().is_none_or(|(done, _)| done == 0) {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        incoming.cancel();
    };
    let (sent, received, ()) = tokio::join!(
        transfer::send(&client.channel, &content, LIMIT, &outgoing),
        transfer::receive(&server.channel, target.path(), &incoming),
        cancel
    );
    assert!(sent.is_err() && received.unwrap().is_err());
    assert!(outgoing.now().is_none() && incoming.now().is_none());
    for _ in 0..100 {
        if std::fs::read_dir(target.path()).unwrap().next().is_none() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the unfinished copy is still there");
}
