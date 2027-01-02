//! The phone as one more computer: paired like the others, but without a
//! screen for their mice. Its own mouse is the finger on the touchpad.

use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    net::{Ipv4Addr, SocketAddrV4},
    panic,
    path::{Path, PathBuf},
    pin::pin,
    sync::{Arc, Mutex, Once, PoisonError, mpsc as blocking},
    thread,
    time::Duration,
};

use anyhow::{Context, Result};
use borderust_core::{
    clipboard::{Clipboard, Content, Mark, Request},
    config::{Config, Language},
    device::{CaptureEvent, Mouse},
    discovery::Discovery,
    engine::Place,
    identity::{Fingerprint, Identity},
    journal, lang,
    link::{self, Port},
    meeting::{self, Everyone},
    pairing::{self, Ask},
    protocol::{Button, Edge, Key},
    screen::Screen,
    share::{self, Computer, Event, LinkState, Order, Overview, Tools},
    tls::Trust,
    tr, transfer,
};
use serde::{Deserialize, Serialize};
use tokio::{
    sync::{
        mpsc::{self, UnboundedReceiver, UnboundedSender, unbounded_channel},
        watch,
    },
    time::{Instant, sleep_until, timeout},
};

use crate::typing::{self, Layout};

/// The same as on the computers.
const PORT: u16 = 24850;
const STOP_TIMEOUT: Duration = Duration::from_secs(2);
/// A computer that is busy with another mouse refuses. Asking again and again
/// would not help.
const TAKE_AGAIN: Duration = Duration::from_millis(500);
/// A computer does not answer if it has nothing new.
const FETCH_TIMEOUT: Duration = Duration::from_secs(2);

/// Where the app keeps things, and what it knows about the phone.
#[derive(Debug, Clone, Deserialize)]
pub struct Setup {
    /// The key and the paired computers.
    pub config: PathBuf,
    /// What arrives with the clipboard. Emptied at every start.
    pub received: PathBuf,
    /// What a computer sends directly. The app moves it on.
    pub downloads: PathBuf,
    pub name: String,
    pub german: bool,
    /// Another one is only good for tests.
    #[serde(default = "usual_port")]
    pub port: u16,
}

fn usual_port() -> u16 {
    PORT
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Command {
    /// Connects to the paired computers, after a pairing that went wrong.
    Start,
    Pair {
        address: Option<String>,
    },
    SameCode {
        same: bool,
    },
    Remove {
        id: String,
    },
    SendFiles {
        id: String,
        paths: Vec<PathBuf>,
    },
    CancelTransfer {
        id: String,
    },
    SendText {
        id: String,
        text: String,
    },
    /// Gets what was copied on a computer.
    Fetch {
        id: String,
    },
    /// The touchpad and the keyboard belong to this computer from now on, or
    /// to none.
    Control {
        id: Option<String>,
    },
    Move {
        x: f32,
        y: f32,
    },
    Press {
        button: Click,
        down: bool,
    },
    /// In 1/120 of a notch.
    Scroll {
        x: i32,
        y: i32,
    },
    /// Writes `text` while the keys `held` are down.
    Type {
        text: String,
        layout: Layout,
        #[serde(default)]
        held: Vec<u16>,
    },
    /// Ends everything.
    #[serde(skip)]
    Stop,
    /// A key without a letter.
    Key {
        key: u16,
        #[serde(default)]
        held: Vec<u16>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Click {
    Left,
    Right,
    Middle,
}

impl From<Click> for Button {
    fn from(click: Click) -> Self {
        match click {
            Click::Left => Self::Left,
            Click::Right => Self::Right,
            Click::Middle => Self::Middle,
        }
    }
}

/// What the app hears.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "news", rename_all = "camelCase")]
pub enum News {
    State(State),
    /// This was copied on a computer.
    Text {
        text: String,
    },
    /// The same with a picture or with files.
    Files {
        paths: Vec<PathBuf>,
    },
    /// Files that a computer sent are in [`Setup::downloads`].
    Saved,
    /// Nothing is on its way to a computer any more. Says what went wrong.
    Sent {
        error: Option<String>,
    },
    /// Something the user should know.
    Notice {
        text: String,
    },
    /// Nothing new was copied on the computer.
    NothingNew,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct State {
    pub stage: Stage,
    pub computers: Vec<Pc>,
    /// The computer that the finger controls right now.
    pub controls: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "is", rename_all = "camelCase")]
pub enum Stage {
    /// Not paired yet.
    Alone,
    Searching,
    CompareCode {
        peer: String,
        code: String,
    },
    /// The user still has to confirm on the computer.
    AwaitPeer {
        peer: String,
    },
    Sharing,
    Failed {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pc {
    pub id: String,
    pub name: String,
    pub linked: bool,
    /// Runs a version that does not fit this one.
    pub outdated: bool,
    pub version: Option<String>,
    pub transfer: Option<Transfer>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Transfer {
    pub sending: bool,
    pub done: u64,
    pub total: u64,
}

impl From<&Computer> for Pc {
    fn from(computer: &Computer) -> Self {
        let transfer = computer.transfer.map(|t| Transfer {
            sending: t.sending,
            done: t.done,
            total: t.total,
        });
        Self {
            id: computer.fingerprint.to_string(),
            name: computer.name.clone(),
            linked: computer.state == LinkState::Linked,
            outdated: computer.state == LinkState::Outdated,
            version: computer.version.clone(),
            transfer,
        }
    }
}

/// Runs until it is stopped or dropped.
pub struct Phone {
    commands: UnboundedSender<Command>,
    news: Mutex<blocking::Receiver<News>>,
}

impl Phone {
    pub fn start(setup: Setup) -> Result<Self> {
        link::set_host_name(setup.name.clone());
        report_panics();
        lang::set(if setup.german {
            Language::German
        } else {
            Language::English
        });
        let (commands, commands_out) = unbounded_channel();
        let (news_in, news) = blocking::channel();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        thread::Builder::new()
            .name("borderust-phone".into())
            .spawn(move || {
                let result = runtime.block_on(run(&setup, commands_out, &news_in));
                if let Err(error) = result {
                    let reason = format!("{error:#}");
                    journal::note(&reason);
                    let _ = news_in.send(News::State(State {
                        stage: Stage::Failed { reason },
                        computers: vec![],
                        controls: None,
                    }));
                }
            })?;
        Ok(Self {
            commands,
            news: Mutex::new(news),
        })
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// Waits for the next news.
    pub fn next(&self, longest: Duration) -> Option<News> {
        let news = self.news.lock().unwrap_or_else(PoisonError::into_inner);
        let next = news.recv_timeout(longest);
        // Nothing will ever come. Whoever asks again must not do so at once.
        if next == Err(blocking::RecvTimeoutError::Disconnected) {
            thread::sleep(longest);
        }
        next.ok()
    }
}

/// Nobody sees the standard error of an app.
fn report_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let usual = panic::take_hook();
        panic::set_hook(Box::new(move |panic| {
            journal::note(panic.to_string());
            usual(panic);
        }));
    });
}

/// What to do next.
enum Job {
    Start,
    Pair(Option<String>),
    Stop,
}

struct Session<'a> {
    setup: &'a Setup,
    identity: Identity,
    config: Config,
    commands: UnboundedReceiver<Command>,
    news: &'a blocking::Sender<News>,
}

async fn run(
    setup: &Setup,
    commands: UnboundedReceiver<Command>,
    news: &blocking::Sender<News>,
) -> Result<()> {
    share::clean(&setup.received);
    transfer::clean_unfinished(&setup.downloads);
    let mut config = Config::load(&setup.config)?;
    // No computer may lock the phone or the other way round.
    config.settings.lock_together = false;
    let mut session = Session {
        setup,
        identity: Identity::load_or_create(&setup.config)?,
        config,
        commands,
        news,
    };
    let mut job = Job::Start;
    loop {
        let next = match job {
            Job::Start if session.config.peers.is_empty() => {
                session.tell(Stage::Alone);
                Ok(session.wait().await)
            }
            Job::Start => session.share().await,
            Job::Pair(address) => session.pair(address).await,
            Job::Stop => return Ok(()),
        };
        job = match next {
            Ok(next) => next,
            Err(error) => {
                let reason = format!("{error:#}");
                journal::note(&reason);
                session.tell(Stage::Failed { reason });
                session.wait().await
            }
        };
    }
}

impl Session<'_> {
    fn tell(&self, stage: Stage) {
        let computers = self.config.peers.iter().map(|peer| Pc {
            id: peer.fingerprint.to_string(),
            name: peer.name.clone(),
            linked: false,
            outdated: false,
            version: None,
            transfer: None,
        });
        let _ = self.news.send(News::State(State {
            stage,
            computers: computers.collect(),
            controls: None,
        }));
    }

    fn change(&mut self, change: impl FnOnce(&mut Config)) {
        let before = self.config.clone();
        change(&mut self.config);
        if self.config != before
            && let Err(error) = self.config.save(&self.setup.config)
        {
            journal::note(format!("{error:#}"));
        }
    }

    /// Until the user wants something that works without a link.
    async fn wait(&mut self) -> Job {
        loop {
            match self.commands.recv().await {
                Some(Command::Start) => return Job::Start,
                Some(Command::Pair { address }) => return Job::Pair(address),
                Some(Command::Remove { id }) => {
                    self.remove(&id);
                    return Job::Start;
                }
                None | Some(Command::Stop) => return Job::Stop,
                Some(_) => {}
            }
        }
    }

    fn remove(&mut self, id: &str) {
        if let Ok(who) = id.parse() {
            self.change(|config| config.remove(who));
        }
    }

    fn open_port(&self, trust: Trust) -> Result<Port> {
        // Somebody else may have it. The computers hear which one it is.
        Port::open(self.setup.port, &self.identity, trust.clone())
            .or_else(|_| Port::open(0, &self.identity, trust))
    }

    /// Never says that it wants to be paired: the computer would call and then
    /// ask its user where the phone stands.
    fn discover(&self, port: &Port) -> (Option<Discovery>, Everyone) {
        let started = port
            .number()
            .and_then(|number| Discovery::start(self.identity.fingerprint(), number, false))
            .inspect_err(|error| journal::note(format!("{error:#}")));
        match started {
            Ok(discovery) => {
                let everyone = discovery.found.clone();
                (Some(discovery), everyone)
            }
            Err(_) => (None, watch::channel(vec![]).1),
        }
    }

    async fn pair(&mut self, address: Option<String>) -> Result<Job> {
        let address = address.filter(|a| !a.trim().is_empty());
        let address = address.map(|a| read_address(&a)).transpose()?;
        self.tell(Stage::Searching);
        let own = self.identity.fingerprint();
        let port = self.open_port(Trust::Anyone)?;
        let (discovery, everyone) = self.discover(&port);
        let (questions_in, mut questions) = unbounded_channel();
        let (answers_in, answers) = unbounded_channel();
        let mut asker = Asker {
            questions: questions_in,
            answers,
        };
        let result = {
            let mut pairing = pin!(async {
                let (link, is_caller) =
                    meeting::meet_stranger(&port, own, everyone, address).await?;
                pairing::pair(link, own, is_caller, &mut asker).await
            });
            loop {
                tokio::select! {
                    peer = &mut pairing => break peer.map(Ok),
                    Some(stage) = questions.recv() => self.tell(stage),
                    command = self.commands.recv() => match command {
                        Some(Command::SameCode { same }) => {
                            let _ = answers_in.send(same);
                        }
                        Some(Command::Start) => break Ok(Err(Job::Start)),
                        Some(Command::Pair { address }) => break Ok(Err(Job::Pair(address))),
                        None | Some(Command::Stop) => break Ok(Err(Job::Stop)),
                        Some(_) => {}
                    },
                }
            }
        };
        drop(discovery);
        port.close().await;
        Ok(match result? {
            Ok(peer) => {
                self.change(|config| config.add(peer));
                Job::Start
            }
            Err(job) => job,
        })
    }

    async fn share(&mut self) -> Result<Job> {
        let peers = self.config.peers.clone();
        let trusted = peers.iter().map(|p| p.fingerprint).collect();
        let port = self.open_port(Trust::Only(trusted))?;
        let (discovery, everyone) = self.discover(&port);
        let (finger, events) = unbounded_channel();
        // Nobody controls the phone, so nobody reads the commands.
        let (commands, _unused) = unbounded_channel();
        let mouse = Mouse {
            screen: Screen::none(),
            events,
            commands,
        };
        let (copied_in, mut copied) = unbounded_channel();
        let draft = Draft::default();
        let clipboard = clipboard(draft.clone(), self.setup.received.clone(), copied_in)?;
        let tools = Tools {
            clipboard: Some(clipboard),
            locked: unbounded_channel().1,
            active: watch::channel(false).1,
            touched: watch::channel(()).1,
            dim: watch::channel(0).0,
            used: unbounded_channel().1,
            keep_awake: unbounded_channel().0,
            folder: self.setup.received.clone(),
            downloads: self.setup.downloads.clone(),
        };
        let (orders, orders_out) = unbounded_channel();
        let (heard_in, mut heard) = unbounded_channel();
        let own = self.identity.fingerprint();
        let watcher = move |event| {
            let _ = heard_in.send(event);
        };
        let (links_in, links) = mpsc::channel(4);
        let config = self.config.clone();
        let mut sharing = pin!(share::run(
            own, mouse, tools, config, links, orders_out, watcher
        ));
        let (_follow, follow) = watch::channel(());
        let mut connecting = Box::pin(meeting::stay_connected(
            &port, own, everyone, &peers, follow, links_in,
        ));
        let mut control = Control {
            finger,
            orders,
            draft,
            news: self.news,
            overview: None,
            wish: None,
            asked: None,
            fetching: None,
        };
        self.tell(Stage::Sharing);
        let job = loop {
            tokio::select! {
                result = &mut sharing => break result.map(|()| Job::Stop),
                result = &mut connecting => break result.map(|()| Job::Stop),
                Some(event) = heard.recv() => {
                    if let Event::Seen(who, address) = event {
                        self.change(|config| {
                            if let Some(peer) = config.peer_mut(who) {
                                peer.address = address;
                            }
                        });
                    } else {
                        control.heard(event);
                    }
                }
                Some(news) = copied.recv() => control.copied(news),
                () = until(control.fetching) => {
                    control.fetching = None;
                    let _ = self.news.send(News::NothingNew);
                }
                command = self.commands.recv() => match command {
                    Some(Command::Pair { address }) => break Ok(Job::Pair(address)),
                    Some(Command::Remove { id }) => {
                        self.remove(&id);
                        break Ok(Job::Start);
                    }
                    None | Some(Command::Stop) => break Ok(Job::Stop),
                    Some(command) => control.carry_out(command),
                },
            }
        };
        if job.is_ok() {
            // Ends the links, and with them everything that is still held down.
            drop(connecting);
            let _ = timeout(STOP_TIMEOUT, sharing).await;
        }
        drop(discovery);
        port.close().await;
        job
    }
}

fn read_address(text: &str) -> Result<SocketAddrV4> {
    let text = text.trim();
    let ip = text.parse::<Ipv4Addr>();
    ip.map(|ip| SocketAddrV4::new(ip, PORT))
        .or_else(|_| text.parse())
        .ok()
        .with_context(|| {
            tr!(
                "Das ist keine gültige Adresse.",
                "This is not a valid address."
            )
        })
}

async fn until(then: Option<Instant>) {
    match then {
        Some(then) => sleep_until(then).await,
        None => std::future::pending().await,
    }
}

/// Passes the questions of the pairing on to the app.
struct Asker {
    questions: UnboundedSender<Stage>,
    answers: UnboundedReceiver<bool>,
}

impl Ask for Asker {
    async fn same_code(&mut self, peer: &str, code: &str) -> Result<bool> {
        let (peer, code) = (peer.to_owned(), code.to_owned());
        let _ = self.questions.send(Stage::CompareCode { peer, code });
        self.answers
            .recv()
            .await
            .with_context(|| tr!("Kopplung abgebrochen", "Pairing cancelled"))
    }

    /// Does not matter, because no mouse goes to the phone.
    async fn edge(&mut self, _: &str) -> Result<Edge> {
        Ok(Edge::Left)
    }

    fn wait_for_peer(&mut self, peer: &str) {
        let peer = peer.to_owned();
        let _ = self.questions.send(Stage::AwaitPeer { peer });
    }
}

/// Turns what the user does into what the mouse and the keyboard of a computer
/// would do.
struct Control<'a> {
    finger: UnboundedSender<CaptureEvent>,
    orders: UnboundedSender<Order>,
    draft: Draft,
    news: &'a blocking::Sender<News>,
    overview: Option<Overview>,
    /// The computer whose touchpad is open.
    wish: Option<Fingerprint>,
    /// When it was asked last.
    asked: Option<Instant>,
    /// When to stop waiting for a clipboard.
    fetching: Option<Instant>,
}

impl Control<'_> {
    fn notice(&self, text: String) {
        let _ = self.news.send(News::Notice { text });
    }

    fn heard(&mut self, event: Event) {
        match event {
            Event::Overview(overview) => {
                let controls = match overview.place {
                    Place::Away(who) => Some(who.to_string()),
                    _ => None,
                };
                let _ = self.news.send(News::State(State {
                    stage: Stage::Sharing,
                    computers: overview.computers.iter().map(Pc::from).collect(),
                    controls,
                }));
                self.overview = Some(overview);
            }
            Event::FilesSaved => {
                let _ = self.news.send(News::Saved);
            }
            Event::FilesSent => {
                let _ = self.news.send(News::Sent { error: None });
            }
            Event::NotSent(reason) => {
                let error = Some(reason);
                let _ = self.news.send(News::Sent { error });
            }
            Event::Update => self.notice(tr!(
                "Der Rechner wurde aktualisiert. Aktualisiere auch diese App.",
                "The computer was updated. Update this app, too."
            )),
            // The phone has no place on the desk.
            _ => {}
        }
    }

    fn copied(&mut self, news: News) {
        self.fetching = None;
        let _ = self.news.send(news);
    }

    fn order(&self, id: &str, order: impl FnOnce(Fingerprint) -> Order) {
        if let Ok(who) = id.parse() {
            let _ = self.orders.send(order(who));
        }
    }

    fn act(&self, event: CaptureEvent) {
        let _ = self.finger.send(event);
    }

    /// Brings the mouse to the computer, if it is not there.
    fn take(&mut self) {
        let (Some(who), Some(overview)) = (self.wish, &self.overview) else {
            return;
        };
        let asked = self.asked.is_some_and(|at| at.elapsed() < TAKE_AGAIN);
        if overview.place == Place::Away(who) || asked {
            return;
        }
        let computer = overview.computers.iter().find(|c| c.fingerprint == who);
        let linked = computer.filter(|c| c.state == LinkState::Linked);
        let Some(screen) = linked.and_then(|c| c.monitors.first()) else {
            return;
        };
        self.asked = Some(Instant::now());
        let at = screen.center();
        self.act(CaptureEvent::Crossed { to: who, at });
    }

    fn press(&self, keys: impl IntoIterator<Item = (Key, bool)>) {
        for (key, pressed) in keys {
            self.act(CaptureEvent::Key { key, pressed });
        }
    }

    fn carry_out(&mut self, command: Command) {
        match command {
            Command::SendFiles { id, paths } => {
                self.order(&id, |who| Order::SendFiles(who, paths));
            }
            Command::CancelTransfer { id } => self.order(&id, Order::CancelTransfer),
            Command::SendText { id, text } => {
                put(&self.draft, Content::Text(text));
                self.order(&id, Order::SendClipboard);
            }
            Command::Fetch { id } => {
                self.fetching = Some(Instant::now() + FETCH_TIMEOUT);
                self.order(&id, Order::FetchClipboard);
            }
            Command::Control { id } => {
                let wish = id.and_then(|id| id.parse().ok());
                if self.wish.is_some() && self.wish != wish {
                    self.act(CaptureEvent::Stopped);
                }
                self.wish = wish;
                self.asked = None;
                self.take();
            }
            Command::Move { x, y } => {
                self.take();
                self.act(CaptureEvent::Motion { dx: x, dy: y });
            }
            Command::Press { button, down } => {
                self.take();
                let (button, pressed) = (button.into(), down);
                self.act(CaptureEvent::Button { button, pressed });
            }
            Command::Scroll { x, y } => {
                self.take();
                self.act(CaptureEvent::Scroll { x, y });
            }
            Command::Type { text, layout, held } => {
                self.take();
                let held: Vec<_> = held.into_iter().map(Key).collect();
                let (keys, missing) = layout.write(&text, &held);
                self.press(keys);
                if !missing.is_empty() {
                    self.notice(tr!(
                        "Dafür hat die Tastatur keine Taste: {missing}",
                        "The keyboard has no key for this: {missing}"
                    ));
                }
            }
            Command::Key { key, held } => {
                self.take();
                let held: Vec<_> = held.into_iter().map(Key).collect();
                self.press(typing::press(Key(key), &held));
            }
            // Only mean something while nothing is shared.
            Command::Start
            | Command::Stop
            | Command::Pair { .. }
            | Command::SameCode { .. }
            | Command::Remove { .. } => {}
        }
    }
}

/// Stands in for the clipboard, because the phone only gives its own to the app
/// in front. Holds what was sent or received last.
type Draft = Arc<Mutex<Option<(Mark, Content)>>>;

fn put(draft: &Draft, content: Content) -> Mark {
    let mut hasher = DefaultHasher::new();
    match &content {
        Content::Text(text) => text.hash(&mut hasher),
        Content::Image(png) => png.hash(&mut hasher),
        Content::Files(paths) => paths.hash(&mut hasher),
    }
    let mark = hasher.finish();
    *draft.lock().unwrap_or_else(PoisonError::into_inner) = Some((mark, content));
    mark
}

fn clipboard(draft: Draft, folder: PathBuf, arrived: UnboundedSender<News>) -> Result<Clipboard> {
    let (requests_in, requests) = blocking::channel();
    let answer = move |request| match request {
        Request::Read { known, reply, .. } => {
            let now = draft.lock().unwrap_or_else(PoisonError::into_inner).clone();
            let _ = reply.send(now.filter(|(mark, _)| known != Some(*mark)));
        }
        Request::Write { content, reply } => {
            let news = match &content {
                Content::Text(text) => Ok(News::Text { text: text.clone() }),
                Content::Image(png) => {
                    save(png, &folder).map(|path| News::Files { paths: vec![path] })
                }
                Content::Files(paths) => Ok(News::Files {
                    paths: paths.clone(),
                }),
            };
            match news {
                Ok(news) => {
                    let _ = arrived.send(news);
                }
                Err(error) => journal::note(format!("{error:#}")),
            }
            let _ = reply.send(Some(put(&draft, content)));
        }
    };
    thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || requests.into_iter().for_each(answer))?;
    Ok(Clipboard(requests_in))
}

/// A copied picture has no name of its own.
fn save(png: &[u8], folder: &Path) -> Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let name = tr!("Bild", "Picture");
    let free = (1..).map(|number| folder.join(format!("{name} {number}.png")));
    let path = free.into_iter().find(|path| !path.exists());
    let path = path.context("no free name")?;
    fs::write(&path, png)?;
    Ok(path)
}
