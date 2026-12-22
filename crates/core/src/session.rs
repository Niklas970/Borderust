//! Everything between the window and the network: pairs if needed, then shares
//! the mouse, and tells the window what is going on.

use std::{
    net::SocketAddrV4,
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
    time::Duration,
};

use anyhow::{Context, Result};
use tokio::{
    sync::{
        Notify,
        mpsc::{self, UnboundedReceiver, UnboundedSender, unbounded_channel},
    },
    time::{sleep, timeout},
};

use crate::{
    config::Peer,
    device,
    discovery::Discovery,
    identity::Identity,
    link::Port,
    meeting,
    pairing::{self, Ask},
    protocol::Edge,
    share::{self, Sharing},
    tls::Trust,
};

pub const DEFAULT_PORT: u16 = 24850;

/// The system frees a port a moment after its last use.
const PORT_ATTEMPTS: u32 = 20;
const PORT_DELAY: Duration = Duration::from_millis(100);
const STOP_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// Looking for a computer to pair with.
    Searching,
    /// The user has to compare the codes.
    CompareCode {
        peer: String,
        code: String,
    },
    /// The user has to say where the peer's screen is.
    ChooseEdge {
        peer: String,
    },
    /// The user of the peer still has to answer.
    AwaitPeer {
        peer: String,
    },
    /// The desktop may be asking for permission.
    Preparing {
        peer: String,
        edge: Edge,
    },
    Sharing {
        peer: String,
        edge: Edge,
        state: Sharing,
    },
    Paused,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Shares the mouse, after pairing if there is no peer yet.
    Start,
    /// Pairs again and replaces the peer.
    Pair {
        address: Option<SocketAddrV4>,
    },
    Pause,
    SameCode(bool),
    Edge(Edge),
    Quit,
}

pub struct Session {
    pub commands: UnboundedSender<Command>,
    pub status: UnboundedReceiver<Status>,
    pub thread: JoinHandle<()>,
}

/// Starts right away. `dir` holds the key and the settings.
pub fn start(dir: PathBuf, port: u16) -> Result<Session> {
    let (commands, commands_out) = unbounded_channel();
    let (status_in, status) = unbounded_channel();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let thread = thread::Builder::new()
        .name("borderust-session".into())
        .spawn(move || runtime.block_on(run(&dir, port, commands_out, &status_in)))?;
    Ok(Session {
        commands,
        status,
        thread,
    })
}

async fn run(
    dir: &Path,
    port: u16,
    mut commands: UnboundedReceiver<Command>,
    status: &UnboundedSender<Status>,
) {
    let mut job = Command::Start;
    while job != Command::Quit {
        let (answers_in, answers) = unbounded_channel();
        let stop = Notify::new();
        let context = Job {
            dir,
            port,
            status,
            stop: &stop,
        };
        let mut work = Box::pin(context.run(job, answers));
        let mut done = false;
        job = loop {
            tokio::select! {
                () = &mut work, if !done => done = true,
                command = commands.recv() => match command {
                    Some(answer @ (Command::SameCode(_) | Command::Edge(_))) => {
                        let _ = answers_in.send(answer);
                    }
                    Some(next) => break next,
                    None => break Command::Quit,
                },
            }
        };
        if !done {
            stop.notify_one();
            let _ = timeout(STOP_TIMEOUT, work).await;
        }
    }
}

struct Job<'a> {
    dir: &'a Path,
    port: u16,
    status: &'a UnboundedSender<Status>,
    stop: &'a Notify,
}

impl Job<'_> {
    async fn run(&self, command: Command, answers: UnboundedReceiver<Command>) {
        let result = match command {
            Command::Start => self.start(None, false, answers).await,
            Command::Pair { address } => self.start(address, true, answers).await,
            _ => {
                self.report(Status::Paused);
                Ok(())
            }
        };
        if let Err(error) = result {
            self.report(Status::Failed(format!("{error:#}")));
        }
    }

    fn report(&self, status: Status) {
        // Fails only while the program is closing.
        let _ = self.status.send(status);
    }

    async fn start(
        &self,
        address: Option<SocketAddrV4>,
        pair: bool,
        answers: UnboundedReceiver<Command>,
    ) -> Result<()> {
        let identity = Identity::load_or_create(self.dir)?;
        let known = if pair { None } else { Peer::load(self.dir)? };
        let peer = match known {
            Some(peer) => peer,
            None => {
                let port = self.open_port(&identity, Trust::Anyone).await?;
                let paired = tokio::select! {
                    paired = self.pair(&port, &identity, address, answers) => Some(paired),
                    () = self.stop.notified() => None,
                };
                port.close().await;
                match paired {
                    Some(peer) => peer?,
                    None => return Ok(()),
                }
            }
        };
        let trust = Trust::Only(peer.fingerprint);
        let port = self.open_port(&identity, trust).await?;
        let result = self.share(&port, &identity, &peer).await;
        port.close().await;
        result
    }

    async fn open_port(&self, identity: &Identity, trust: Trust) -> Result<Port> {
        for _ in 1..PORT_ATTEMPTS {
            if let Ok(port) = Port::open(self.port, identity, trust) {
                return Ok(port);
            }
            sleep(PORT_DELAY).await;
        }
        Port::open(self.port, identity, trust)
    }

    async fn pair(
        &self,
        port: &Port,
        identity: &Identity,
        address: Option<SocketAddrV4>,
        answers: UnboundedReceiver<Command>,
    ) -> Result<Peer> {
        self.report(Status::Searching);
        let own = identity.fingerprint();
        let discovery = discover(identity, port, true);
        let (link, is_caller) = meeting::meet_stranger(port, own, discovery, address).await?;
        let mut window = Window { job: self, answers };
        let peer = pairing::pair(link, own, is_caller, &mut window).await?;
        peer.save(self.dir)?;
        Ok(peer)
    }

    async fn share(&self, port: &Port, identity: &Identity, peer: &Peer) -> Result<()> {
        let (name, edge) = (peer.name.clone(), peer.edge);
        self.report(Status::Preparing {
            peer: name.clone(),
            edge,
        });
        let mouse = tokio::select! {
            mouse = device::open(edge, self.dir) => mouse?,
            () = self.stop.notified() => return Ok(()),
        };
        let discovery = discover(identity, port, false);
        let (links_in, links) = mpsc::channel(1);
        let own = identity.fingerprint();
        let mut sharing = Box::pin(share::run(mouse, edge, links, |state| {
            self.report(Status::Sharing {
                peer: name.clone(),
                edge,
                state,
            });
        }));
        // Ends the links with it, so sharing can put everything back in place.
        let connecting = async {
            tokio::select! {
                result = meeting::stay_connected(port, own, discovery, peer, links_in) => result,
                () = self.stop.notified() => Ok(()),
            }
        };
        tokio::select! {
            result = &mut sharing => return result,
            result = connecting => result?,
        }
        sharing.await
    }
}

/// Without the search the other computer may still find us, or we know its
/// address.
fn discover(identity: &Identity, port: &Port, pairing: bool) -> Option<Discovery> {
    let number = port.number().ok()?;
    Discovery::start(identity.fingerprint(), number, pairing)
        .inspect_err(|error| eprintln!("{error:#}"))
        .ok()
}

/// Asks the questions in the window.
struct Window<'a> {
    job: &'a Job<'a>,
    answers: UnboundedReceiver<Command>,
}

impl Window<'_> {
    async fn answer<T>(&mut self, pick: impl Fn(Command) -> Option<T>) -> Result<T> {
        loop {
            let answer = self.answers.recv().await.context("Kopplung abgebrochen")?;
            if let Some(answer) = pick(answer) {
                return Ok(answer);
            }
        }
    }
}

impl Ask for Window<'_> {
    async fn same_code(&mut self, peer: &str, code: &str) -> Result<bool> {
        self.job.report(Status::CompareCode {
            peer: peer.to_owned(),
            code: code.to_owned(),
        });
        self.answer(|answer| match answer {
            Command::SameCode(same) => Some(same),
            _ => None,
        })
        .await
    }

    async fn edge(&mut self, peer: &str) -> Result<Edge> {
        self.job.report(Status::ChooseEdge {
            peer: peer.to_owned(),
        });
        self.answer(|answer| match answer {
            Command::Edge(edge) => Some(edge),
            _ => None,
        })
        .await
    }

    fn wait_for_peer(&mut self, peer: &str) {
        self.job.report(Status::AwaitPeer {
            peer: peer.to_owned(),
        });
    }
}
