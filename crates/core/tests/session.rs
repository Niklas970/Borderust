//! Two complete programs without their windows, paired over the local network
//! stack.

use std::{net::UdpSocket, path::Path, time::Duration};

use borderust_core::{
    config::{Config, Settings},
    protocol::Edge,
    session::{self, Command, Folders, Session, Status},
};
use tokio::time::timeout;

/// Only one test at a time may look for strangers, or they find each other.
static SEARCH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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

fn start(dir: &Path, port: u16) -> Session {
    let folders = Folders {
        config: dir.into(),
        received: dir.join("received"),
        downloads: dir.join("downloads"),
    };
    session::start(folders, port).unwrap()
}

fn edge(dir: &Path) -> Edge {
    Config::load(dir).unwrap().peers[0].edge
}

#[tokio::test]
async fn two_computers_pair() {
    let _alone = SEARCH.lock().await;
    let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let ports = [free_port(), free_port()];
    let [mut a, mut b] = [0, 1].map(|i| start(dirs[i].path(), ports[i]));
    assert_eq!(next(&mut a).await, Status::Config(Box::default()));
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

#[tokio::test]
async fn settings_are_kept() {
    let _alone = SEARCH.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let mut session = start(dir.path(), free_port());
    let settings = Settings {
        corner: 20,
        ..Settings::default()
    };
    let change = Command::Settings(settings.clone().into());
    session.commands.send(change).unwrap();
    loop {
        if let Status::Config(config) = next(&mut session).await
            && config.settings == settings
        {
            break;
        }
    }
    assert_eq!(Config::load(dir.path()).unwrap().settings, settings);
    session.commands.send(Command::Quit).unwrap();
    session.thread.join().unwrap();
}
