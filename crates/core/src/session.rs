//! Everything between the window and the network: pairs if needed, then shares
//! the mouse, and tells the window what is going on.

use std::{
    cell::RefCell,
    net::SocketAddrV4,
    path::{Path, PathBuf},
    pin::pin,
    sync::Arc,
    thread::{self, JoinHandle},
    time::Duration,
};

use anyhow::{Context, Result};
use tokio::{
    sync::{
        Notify,
        mpsc::{self, UnboundedReceiver, UnboundedSender, unbounded_channel},
        watch,
    },
    time::{Instant, sleep, sleep_until, timeout},
};

use crate::{
    awake,
    clipboard::Clipboard,
    config::{Config, Feel, Peer, Settings, Shortcut},
    desktop::Desktop,
    device::{self, Mouse, Step, Watch},
    dim,
    discovery::Discovery,
    identity::{Fingerprint, Identity},
    journal,
    keys::Combination,
    lang,
    link::Port,
    lock,
    meeting::{self, Everyone},
    notice,
    pairing::{self, Ask},
    plan::Plan,
    protocol::Edge,
    ring,
    selftest::{self, Check, Facts},
    share::{self, Event, Order, Overview, Tools},
    tls::Trust,
    touched, tr, transfer, wake,
};

pub const DEFAULT_PORT: u16 = 24850;

/// The system frees a port a moment after its last use.
const PORT_ATTEMPTS: u32 = 20;
const PORT_DELAY: Duration = Duration::from_millis(100);
/// After this time in one step the window helps.
const SLOW: Duration = Duration::from_secs(10);
const STOP_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// Comes first and after every change.
    Config(Box<Config>),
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
    /// The desktop may be asking for permission. `slow` once it takes long.
    Preparing {
        step: Step,
        slow: bool,
    },
    Sharing(Overview),
    Paused,
    Failed(String),
    /// Another computer asks this one to update.
    UpdateWanted,
    /// The answer to [`Command::Check`].
    Checked(Vec<Check>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Shares the mouse, after pairing if there is no peer yet.
    Start,
    /// Pairs one more computer.
    Pair {
        address: Option<SocketAddrV4>,
    },
    Pause,
    SameCode(bool),
    Edge(Edge),
    Settings(Box<Settings>),
    /// The user has moved screens on the desk.
    Arrange(Plan),
    /// Moves all screens of a peer to one side.
    Side(Fingerprint, Edge),
    /// How the own mouse behaves on a peer.
    Feel(Fingerprint, Feel),
    Shortcut(Shortcut, Option<Combination>),
    /// Whether copied things go to a peer and come from it.
    ShareClipboard(Fingerprint, bool),
    /// Sends these files to a peer.
    SendFiles(Fingerprint, Vec<PathBuf>),
    Remove(Fingerprint),
    Wake(Fingerprint),
    /// This computer is updating, the others should follow.
    UpdateOthers,
    /// Ends the transfer of files from or to a peer.
    CancelTransfer(Fingerprint),
    /// Looks for problems.
    Check,
    Quit,
}

pub struct Session {
    pub commands: UnboundedSender<Command>,
    pub status: UnboundedReceiver<Status>,
    pub thread: JoinHandle<()>,
}

/// Where a session keeps its things.
#[derive(Debug, Clone)]
pub struct Folders {
    /// The key and the settings.
    pub config: PathBuf,
    /// Files that arrive with the clipboard. Emptied at every start.
    pub received: PathBuf,
    /// Files that a peer sends directly.
    pub downloads: PathBuf,
}

/// Starts right away.
pub fn start(folders: Folders, port: u16) -> Result<Session> {
    let (commands, commands_out) = unbounded_channel();
    let (status_in, status) = unbounded_channel();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let thread = thread::Builder::new()
        .name("borderust-session".into())
        .spawn(move || runtime.block_on(run(&folders, port, commands_out, &status_in)))?;
    Ok(Session {
        commands,
        status,
        thread,
    })
}

async fn run(
    folders: &Folders,
    port: u16,
    mut commands: UnboundedReceiver<Command>,
    status: &UnboundedSender<Status>,
) {
    share::clean(&folders.received);
    transfer::clean_unfinished(&folders.downloads);
    let store = Store {
        dir: &folders.config,
        status,
        config: RefCell::default(),
        sharing: RefCell::default(),
        overview: RefCell::default(),
    };
    let mut job = Command::Start;
    // Never overwrites settings that only have a typo.
    match Config::load(&folders.config) {
        Ok(config) => {
            lang::set(config.settings.language);
            store.config.replace(config);
        }
        Err(error) => {
            store.report(Status::Failed(format!("{error:#}")));
            while !matches!(commands.recv().await, None | Some(Command::Quit)) {}
            return;
        }
    }
    store.report(Status::Config(store.config().into()));
    while job != Command::Quit {
        let (answers_in, answers) = unbounded_channel();
        let stop = Notify::new();
        let context = Job {
            folders,
            port,
            store: &store,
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
                    Some(Command::Settings(settings)) => {
                        lang::set(settings.language);
                        store.change(|config| config.settings = *settings);
                    }
                    Some(Command::Arrange(plan)) => {
                        store.change(|config| config.arrange(plan));
                    }
                    Some(Command::Side(who, edge)) => {
                        store.change(|config| config.move_to(who, edge));
                    }
                    Some(Command::Feel(who, feel)) => store.change(|config| {
                        if let Some(peer) = config.peer_mut(who) {
                            peer.feel = feel;
                        }
                    }),
                    Some(Command::Shortcut(which, keys)) => {
                        store.change(|config| config.set_shortcut(which, keys));
                    }
                    Some(Command::ShareClipboard(who, on)) => store.change(|config| {
                        if let Some(peer) = config.peer_mut(who) {
                            peer.clipboard = on;
                        }
                    }),
                    Some(Command::SendFiles(who, paths)) => {
                        store.order(Order::SendFiles(who, paths));
                    }
                    Some(Command::Wake(who)) => store.wake(who),
                    Some(Command::UpdateOthers) => {
                        store.order(Order::UpdateOthers);
                        if let Some(sharing) = &*store.sharing.borrow() {
                            sharing.follow.send_replace(());
                        }
                    }
                    Some(Command::CancelTransfer(who)) => {
                        store.order(Order::CancelTransfer(who));
                    }
                    Some(Command::Check) => store.check(port),
                    Some(Command::Remove(who)) => {
                        store.change(|config| config.remove(who));
                        break Command::Start;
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

/// The settings, on disk, in the window and in the running job.
struct Store<'a> {
    dir: &'a Path,
    status: &'a UnboundedSender<Status>,
    config: RefCell<Config>,
    sharing: RefCell<Option<Running>>,
    overview: RefCell<Option<Overview>>,
}

/// The running job, as far as others need it.
struct Running {
    orders: UnboundedSender<Order>,
    everyone: Everyone,
    clipboard: bool,
    /// Asks the peers that run another version to update.
    follow: watch::Sender<()>,
}

impl Store<'_> {
    fn report(&self, status: Status) {
        // Fails only while the program is closing.
        let _ = self.status.send(status);
    }

    fn config(&self) -> Config {
        self.config.borrow().clone()
    }

    fn change(&self, change: impl FnOnce(&mut Config)) {
        let before = self.config();
        change(&mut self.config.borrow_mut());
        let config = self.config();
        if config == before {
            return;
        }
        if let Err(error) = config.save(self.dir) {
            journal::note(format!("{error:#}"));
        }
        self.report(Status::Config(config.clone().into()));
        self.order(Order::Configure(config.into()));
    }

    fn notice(&self, text: String) {
        if self.config.borrow().settings.notice {
            notice::show(text);
        }
    }

    /// Nobody hears it while nothing is shared.
    fn order(&self, order: Order) {
        if let Some(sharing) = &*self.sharing.borrow() {
            let _ = sharing.orders.send(order);
        }
    }

    fn wake(&self, who: Fingerprint) {
        let config = self.config();
        let Some(peer) = config.peer(who) else {
            return;
        };
        if let Some(mac) = peer.mac
            && let Err(error) = wake::wake(mac, *peer.address.ip())
        {
            journal::note(format!("{error:#}"));
        }
    }

    fn check(&self, port: u16) {
        let sharing = self.sharing.borrow();
        let facts = Facts {
            config: self.config(),
            port,
            overview: self.overview.borrow().clone(),
            found: sharing
                .as_ref()
                .map(|s| s.everyone.borrow().clone())
                .unwrap_or_default(),
            clipboard: sharing.as_ref().is_some_and(|s| s.clipboard),
        };
        let status = self.status.clone();
        tokio::spawn(async move {
            let _ = status.send(Status::Checked(selftest::run(facts).await));
        });
    }

    fn heard(&self, event: Event) {
        match event {
            Event::Overview(overview) => {
                let last = self.overview.replace(Some(overview.clone()));
                if let Some(text) = last.and_then(|last| overview.notice(&last)) {
                    self.notice(text);
                }
                self.report(Status::Sharing(overview));
            }
            Event::Update => self.report(Status::UpdateWanted),
            Event::FilesArrived => {
                self.notice(tr!("Kopierte Dateien sind da", "The copied files are here"))
            }
            Event::FilesSaved => self.notice(tr!(
                "Neue Dateien sind im Ordner Downloads",
                "New files are in the Downloads folder"
            )),
            Event::FilesSent => {
                self.notice(tr!("Dateien sind angekommen", "The files have arrived"))
            }
            Event::Shown(at) => {
                if self.config.borrow().settings.ring && Desktop::current().has_overlays() {
                    ring::show(at);
                }
            }
            Event::NotSent(reason) => self.notice(reason),
            Event::Arrange(plan) => self.change(|config| config.follow(&plan)),
            Event::Screens(who, monitors) => self.change(|config| config.see(who, &monitors)),
            Event::Seen(who, address) => self.change(|config| {
                if let Some(peer) = config.peer_mut(who) {
                    peer.address = address;
                    peer.mac = wake::mac_of(*address.ip()).or(peer.mac);
                }
            }),
        }
    }
}

struct Job<'a> {
    folders: &'a Folders,
    port: u16,
    store: &'a Store<'a>,
    stop: &'a Notify,
}

impl Job<'_> {
    async fn run(&self, command: Command, answers: UnboundedReceiver<Command>) {
        let result = match command {
            Command::Start => self.start(None, false, answers).await,
            Command::Pair { address } => self.start(address, true, answers).await,
            _ => {
                self.store.report(Status::Paused);
                Ok(())
            }
        };
        if let Err(error) = result {
            journal::note(format!("{error:#}"));
            self.store.report(Status::Failed(format!("{error:#}")));
        }
    }

    async fn start(
        &self,
        address: Option<SocketAddrV4>,
        pair: bool,
        answers: UnboundedReceiver<Command>,
    ) -> Result<()> {
        let identity = Identity::load_or_create(&self.folders.config)?;
        if pair || self.store.config().peers.is_empty() {
            let port = self.open_port(&identity, Trust::Anyone).await?;
            let paired = tokio::select! {
                paired = self.pair(&port, &identity, address, answers) => Some(paired),
                () = self.stop.notified() => None,
            };
            port.close().await;
            match paired {
                Some(peer) => {
                    let peer = peer?;
                    self.store.change(|config| config.add(peer));
                }
                None => return Ok(()),
            }
        }
        let peers = self.store.config().peers;
        let trusted: Arc<[_]> = peers.iter().map(|p| p.fingerprint).collect();
        let port = self.open_port(&identity, Trust::Only(trusted)).await?;
        let result = self.share(&port, &identity, &peers).await;
        self.store.sharing.take();
        self.store.overview.take();
        port.close().await;
        result
    }

    async fn open_port(&self, identity: &Identity, trust: Trust) -> Result<Port> {
        for _ in 1..PORT_ATTEMPTS {
            if let Ok(port) = Port::open(self.port, identity, trust.clone()) {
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
        self.store.report(Status::Searching);
        let own = identity.fingerprint();
        let (_discovery, everyone) = discover(identity, port, true);
        let (link, is_caller) = meeting::meet_stranger(port, own, everyone, address).await?;
        let mut window = Window { job: self, answers };
        pairing::pair(link, own, is_caller, &mut window).await
    }

    /// Tells the window meanwhile what the desktop is doing.
    async fn open_mouse(&self, watch: Watch) -> Result<Mouse> {
        let (steps_in, mut steps) = unbounded_channel();
        let mut opening = pin!(device::open(watch, &self.folders.config, steps_in));
        let mut step = Step::Connect;
        let mut slow = false;
        let mut slow_at = Instant::now() + SLOW;
        loop {
            self.store.report(Status::Preparing { step, slow });
            tokio::select! {
                mouse = &mut opening => return mouse,
                Some(next) = steps.recv() => {
                    journal::note(format!("asking the desktop: {next:?}"));
                    (step, slow, slow_at) = (next, false, Instant::now() + SLOW);
                }
                () = sleep_until(slow_at), if !slow => slow = true,
            }
        }
    }

    async fn share(&self, port: &Port, identity: &Identity, peers: &[Peer]) -> Result<()> {
        let config = self.store.config();
        let watch = Watch::new(&config);
        let mouse = tokio::select! {
            mouse = self.open_mouse(watch) => mouse?,
            () = self.stop.notified() => return Ok(()),
        };
        let clipboard = Clipboard::open().inspect_err(|error| journal::note(format!("{error:#}")));
        let (dim, used) = dim::start();
        let tools = Tools {
            dim,
            used,
            clipboard: clipboard.ok(),
            locked: lock::watch(),
            active: awake::active(),
            touched: touched::touched(),
            keep_awake: awake::keeper(),
            folder: self.folders.received.clone(),
            downloads: self.folders.downloads.clone(),
        };
        let (follow_in, follow) = watch::channel(());
        let (orders_in, orders) = unbounded_channel();
        // The settings may have changed while the desktop was asking.
        let config = self.store.config();

        let (_discovery, everyone) = discover(identity, port, false);
        self.store.sharing.replace(Some(Running {
            orders: orders_in,
            everyone: everyone.clone(),
            clipboard: tools.clipboard.is_some(),
            follow: follow_in,
        }));
        let (links_in, links) = mpsc::channel(4);
        let own = identity.fingerprint();
        let watcher = |event| self.store.heard(event);
        let mut sharing = Box::pin(share::run(
            own, mouse, tools, config, links, orders, watcher,
        ));
        // Ends the links with it, so sharing can put everything back in place.
        let connecting = async {
            tokio::select! {
                result = meeting::stay_connected(port, own, everyone, peers, follow, links_in) => result,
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
fn discover(identity: &Identity, port: &Port, pairing: bool) -> (Option<Discovery>, Everyone) {
    let started = port
        .number()
        .and_then(|number| Discovery::start(identity.fingerprint(), number, pairing))
        .inspect_err(|error| journal::note(format!("{error:#}")));
    match started {
        Ok(discovery) => {
            let everyone = discovery.found.clone();
            (Some(discovery), everyone)
        }
        Err(_) => (None, watch::channel(vec![]).1),
    }
}

/// Asks the questions in the window.
struct Window<'a> {
    job: &'a Job<'a>,
    answers: UnboundedReceiver<Command>,
}

impl Window<'_> {
    async fn answer<T>(&mut self, pick: impl Fn(Command) -> Option<T>) -> Result<T> {
        loop {
            let answer = self
                .answers
                .recv()
                .await
                .with_context(|| tr!("Kopplung abgebrochen", "Pairing cancelled"))?;
            if let Some(answer) = pick(answer) {
                return Ok(answer);
            }
        }
    }
}

impl Ask for Window<'_> {
    async fn same_code(&mut self, peer: &str, code: &str) -> Result<bool> {
        self.job.store.report(Status::CompareCode {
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
        self.job.store.report(Status::ChooseEdge {
            peer: peer.to_owned(),
        });
        self.answer(|answer| match answer {
            Command::Edge(edge) => Some(edge),
            _ => None,
        })
        .await
    }

    fn wait_for_peer(&mut self, peer: &str) {
        self.job.store.report(Status::AwaitPeer {
            peer: peer.to_owned(),
        });
    }
}
