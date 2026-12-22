//! Two complete programs without their windows, paired over the local network
//! stack.

use std::{net::UdpSocket, path::Path, time::Duration};

use borderust_core::{
    config::Peer,
    protocol::Edge,
    session::{self, Command, Session, Status},
};
use tokio::time::timeout;

fn free_port() -> u16 {
    let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
    socket.local_addr().unwrap().port()
}

async fn next(session: &mut Session) -> Status {
    timeout(Duration::from_secs(20), session.status.recv())
        .await
        .expect("the session is stuck")
        .expect("the session ended")
}

/// Answers like a user until the pairing is over.
async fn pair(session: &mut Session, edge: Edge) -> String {
    let mut seen = String::new();
    loop {
        match next(session).await {
            Status::CompareCode { code, .. } => {
                seen = code;
                session.commands.send(Command::SameCode(true)).unwrap();
            }
            Status::ChooseEdge { .. } => session.commands.send(Command::Edge(edge)).unwrap(),
            Status::Preparing { .. } => return seen,
            Status::Failed(error) => panic!("{error}"),
            _ => {}
        }
    }
}

fn edge(dir: &Path) -> Edge {
    Peer::load(dir).unwrap().unwrap().edge
}

#[tokio::test]
async fn two_computers_pair() {
    let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let ports = [free_port(), free_port()];
    let [mut a, mut b] = [0, 1].map(|i| session::start(dirs[i].path().into(), ports[i]).unwrap());
    assert_eq!(next(&mut a).await, Status::Searching);
    let address = format!("127.0.0.1:{}", ports[1]).parse().unwrap();
    let pair_again = Command::Pair {
        address: Some(address),
    };
    a.commands.send(pair_again).unwrap();

    let codes = tokio::join!(pair(&mut a, Edge::Top), pair(&mut b, Edge::Top));
    assert_eq!(codes.0, codes.1);
    assert_eq!(codes.0.len(), 7);
    // Whoever was asked said "top", so the other one is below.
    let edges = [edge(dirs[0].path()), edge(dirs[1].path())];
    assert!(edges.contains(&Edge::Top) && edges.contains(&Edge::Bottom));

    for session in [a, b] {
        session.commands.send(Command::Quit).unwrap();
        session.thread.join().unwrap();
    }
}
