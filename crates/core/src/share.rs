//! Connects mouse, keyboard and clipboard, the handover logic and the network.

use std::{
    net::SocketAddrV4,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use tokio::{
    sync::{
        mpsc::{Receiver, UnboundedReceiver, UnboundedSender, unbounded_channel},
        watch,
    },
    task::{AbortHandle, JoinHandle},
    time::{MissedTickBehavior, interval, sleep},
};

use crate::{
    VERSION, awake,
    clipboard::{Clipboard, Content, Mark},
    config::{Config, Settings},
    device::{CaptureEvent, DeviceCommand, Mouse, Watch},
    discovery,
    engine::{Engine, Input, Output, Place},
    identity::Fingerprint,
    journal::{self, Station},
    link::{Channel, Link, Receiver as LinkReceiver, Sender},
    lock,
    meeting::Arrival,
    protocol::{Edge, Message, Motion},
    screen::Rect,
    tr,
    transfer::{self, Progress},
};

/// While files are on their way.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(300);
/// Smaller transfers are over before anyone could read about them.
const WORTH_SHOWING: u64 = 16 << 20;
const LATENCY_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState {
    Waiting,
    /// Runs another version of this program.
    Outdated,
    Linked,
}

/// A paired computer as the window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Computer {
    pub fingerprint: Fingerprint,
    pub name: String,
    pub edge: Edge,
    pub state: LinkState,
    /// Empty until the peer has told.
    pub monitors: Vec<Rect>,
    pub latency: Option<Duration>,
    pub can_wake: bool,
    /// Files on their way to or from it.
    pub transfer: Option<Transfer>,
    /// Of the program there, if it differs from this one.
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Overview {
    pub monitors: Vec<Rect>,
    pub place: Place,
    pub computers: Vec<Computer>,
}

impl Overview {
    fn name(&self, edge: Edge) -> &str {
        let computer = self.computers.iter().find(|c| c.edge == edge);
        computer.map_or("?", |c| &c.name)
    }

    /// What to tell the user about where the mouse went since `last`.
    pub fn notice(&self, last: &Self) -> Option<String> {
        if self.place == last.place {
            return None;
        }
        Some(match (self.place, last.place) {
            (Place::Away(edge), _) => {
                let name = self.name(edge);
                tr!("Maus auf {name}", "Mouse on {name}")
            }
            (Place::Visited(edge), _) => {
                let name = self.name(edge);
                tr!(
                    "{name} steuert diesen Rechner",
                    "{name} controls this computer"
                )
            }
            (Place::Home, Place::Away(_)) => tr!("Maus wieder hier", "Mouse is back"),
            (Place::Home, _) => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Overview(Overview),
    /// The peer wants to stand on this side.
    Arrange(Fingerprint, Edge),
    /// The peer was seen at this address.
    Seen(Fingerprint, SocketAddrV4),
    /// A peer asks this computer to update.
    Update,
    /// Files from a peer are in the clipboard.
    FilesArrived,
    /// Why something copied did not reach the peer.
    NotSent(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transfer {
    /// To the peer.
    pub sending: bool,
    pub done: u64,
    pub total: u64,
}

/// What the rest of the program wants while the mouse is shared.
#[derive(Debug)]
pub enum Order {
    /// The settings have changed.
    Configure(Config),
    /// Asks all peers to update.
    UpdateOthers,
    /// Ends the transfers from and to this peer.
    CancelTransfer(Fingerprint),
}

/// What sharing works with, apart from the mouse and the links.
pub struct Tools {
    /// Missing where the desktop does not allow it.
    pub clipboard: Option<Clipboard>,
    /// Reports when this computer gets locked.
    pub locked: UnboundedReceiver<()>,
    /// Whether somebody uses this computer.
    pub active: watch::Receiver<bool>,
    /// How dark the screens of this computer are, in percent.
    pub dim: watch::Sender<u8>,
    /// Somebody uses this computer although it is dark.
    pub used: UnboundedReceiver<()>,
    /// Keeps this computer awake for a while.
    pub keep_awake: UnboundedSender<()>,
    /// For files that arrive with the clipboard.
    pub folder: PathBuf,
}

enum News {
    Message(Message),
    Motion(Motion),
    /// Something new in the own clipboard.
    Copied(Mark, Content),
    /// The peer's clipboard is now ours as well, or the other way round.
    Clipboard(Mark),
    FilesArrived(Mark),
    NotSent(Mark, String),
    Lost,
}

struct Active {
    who: Fingerprint,
    edge: Edge,
    sender: Sender,
    channel: Channel,
    monitors: Vec<Rect>,
    /// What both clipboards held last.
    mark: Option<Mark>,
    /// What is on its way to the peer.
    sending: Option<(Mark, AbortHandle)>,
    outgoing: Arc<Progress>,
    incoming: Arc<Progress>,
    version: Option<String>,
    tasks: Vec<JoinHandle<()>>,
}

impl Active {
    fn transfer(&self) -> Option<Transfer> {
        let transfer = |sending, progress: &Progress| {
            let (done, total) = progress
                .now()
                .filter(|(_, total)| *total >= WORTH_SHOWING)?;
            Some(Transfer {
                sending,
                done,
                total,
            })
        };
        transfer(false, &self.incoming).or_else(|| transfer(true, &self.outgoing))
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        self.channel.close();
        for task in &self.tasks {
            task.abort();
        }
        if let Some((_, task)) = &self.sending {
            task.abort();
        }
    }
}

/// News from all links, marked with the link they belong to.
type Inbox = UnboundedSender<(usize, News)>;

async fn read_messages(id: usize, mut receiver: LinkReceiver, inbox: Inbox) {
    while let Ok(message) = receiver.receive().await {
        if inbox.send((id, News::Message(message))).is_err() {
            return;
        }
    }
    let _ = inbox.send((id, News::Lost));
}

async fn read_motions(id: usize, channel: Channel, inbox: Inbox) {
    while let Ok(motion) = channel.receive_motion().await {
        if inbox.send((id, News::Motion(motion))).is_err() {
            return;
        }
    }
}

async fn read_clipboard(
    id: usize,
    channel: Channel,
    clipboard: Clipboard,
    folder: PathBuf,
    progress: Arc<Progress>,
    inbox: Inbox,
) {
    while let Ok(received) = transfer::receive(&channel, &folder, &progress).await {
        let content = match received {
            Ok(content) => content,
            Err(error) => {
                journal::note(format!("{error:#}"));
                continue;
            }
        };
        let news = match content {
            Content::Files(_) => News::FilesArrived,
            _ => News::Clipboard,
        };
        if let Some(mark) = clipboard.write(content).await
            && inbox.send((id, news(mark))).is_err()
        {
            return;
        }
    }
}

struct Share<W> {
    engine: Engine,
    commands: UnboundedSender<DeviceCommand>,
    config: Config,
    tools: Tools,
    links: Vec<Active>,
    /// They run another version, maybe a known one.
    outdated: Vec<(Fingerprint, Option<String>)>,
    inbox: Inbox,
    watcher: W,
    last: Option<Overview>,
    /// The mouse went from here to another computer.
    elsewhere: bool,
    /// The last use of the mouse that came through the capture. While it is
    /// away, the desktop may not count it.
    used: Option<Instant>,
    /// When the others last heard that somebody uses this computer.
    told_active: Option<Instant>,
}

/// Shares the mouse until `arrivals` closes, or until the access to it is
/// lost, which is an error. `orders` come from the rest of the
/// program.
pub async fn run(
    mut mouse: Mouse,
    mut tools: Tools,
    config: Config,
    mut arrivals: Receiver<Arrival>,
    mut orders: UnboundedReceiver<Order>,
    watcher: impl FnMut(Event),
) -> Result<()> {
    let (inbox, mut news) = unbounded_channel();
    // The original stays here, `tools` only needs the rest.
    let (_, nothing) = unbounded_channel();
    let mut locked = std::mem::replace(&mut tools.locked, nothing);
    let (_, nothing) = unbounded_channel();
    let mut used = std::mem::replace(&mut tools.used, nothing);
    let mut share = Share {
        engine: Engine::new(mouse.screen),
        commands: mouse.commands,
        config: Config::default(),
        tools,
        links: vec![],
        outdated: vec![],
        inbox,
        watcher,
        last: None,
        elsewhere: false,
        used: None,
        told_active: None,
    };
    share.configure(config).await;
    let mut clock = interval(LATENCY_INTERVAL);
    clock.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            event = mouse.events.recv() => match event {
                Some(event) => {
                    if let CaptureEvent::Key { pressed, .. } = event {
                        journal::count_key(Station::Read, pressed);
                    }
                    let moved = matches!(event, CaptureEvent::ScreenChanged(_));
                    if !moved {
                        share.used = Some(Instant::now());
                    }
                    share.handle(Input::Capture(event)).await;
                    if moved {
                        share.tell_screens().await;
                    }
                }
                None => bail!(tr!(
                    "Zugriff auf Maus und Tastatur verloren",
                    "Lost access to mouse and keyboard"
                )),
            },
            Some((id, news)) = news.recv() => share.heard(id, news).await,
            arrival = arrivals.recv() => match arrival {
                Some(Arrival::Link(link)) => share.linked(link).await,
                Some(Arrival::Outdated(who, version)) => {
                    share.outdated.retain(|(known, _)| *known != who);
                    share.outdated.push((who, version));
                }
                None => {
                    // Leaves neither a hidden mouse nor a held key behind.
                    while let Some(link) = share.links.first() {
                        let id = link.channel.id();
                        share.unlink(id).await;
                    }
                    return Ok(());
                }
            },
            Some(order) = orders.recv() => match order {
                Order::Configure(config) => share.configure(config).await,
                Order::CancelTransfer(who) => share.cancel_transfer(who),
                Order::UpdateOthers => share.send_all(&Message::Update).await,
            },
            // While the mouse is away, this is only its own movement.
            Some(()) = used.recv(), if share.engine.place() == Place::Home => {
                share.elsewhere = false;
            }
            Some(()) = locked.recv() => {
                if share.config.settings.lock_together {
                    share.send_all(&Message::Lock).await;
                }
            }
            () = sleep(PROGRESS_INTERVAL), if share.is_transferring() => {}
            _ = clock.tick() => share.tell_active().await,
        }
        share.dim();
        share.report();
    }
}

impl<W: FnMut(Event)> Share<W> {
    fn settings(&self) -> &Settings {
        &self.config.settings
    }

    fn link(&mut self, edge: Edge) -> Option<&mut Active> {
        self.links.iter_mut().find(|link| link.edge == edge)
    }

    async fn handle(&mut self, input: Input) {
        let before = self.engine.place();
        for output in self.engine.handle(input) {
            // Failures need no handling here: a dead link reports itself
            // through the inbox, a dead mouse through its event channel.
            match output {
                Output::Device(command) => {
                    let _ = self.commands.send(command);
                }
                Output::Send(edge, message) => {
                    if let Some(link) = self.link(edge) {
                        let _ = link.sender.send(&message).await;
                    }
                }
                Output::SendMotion(edge, motion) => {
                    if let Some(link) = self.link(edge) {
                        let _ = link.channel.send_motion(motion);
                    }
                }
            }
        }
        // Whoever moves on wants to paste over there what was copied here.
        let after = self.engine.place();
        match (before, after) {
            (_, Place::Away(_)) | (Place::Visited(_), Place::Home) => self.elsewhere = true,
            (_, Place::Visited(_)) | (Place::Away(_), Place::Home) => self.elsewhere = false,
            (Place::Home, Place::Home) => {}
        }
        match (before, after) {
            (_, Place::Away(edge)) | (Place::Visited(edge), Place::Home) if before != after => {
                self.send_clipboard(edge);
            }
            _ => {}
        }
    }

    fn send_clipboard(&mut self, edge: Edge) {
        let settings = self.settings();
        let (enabled, files) = (settings.clipboard, settings.files);
        let (inbox, clipboard) = (self.inbox.clone(), self.tools.clipboard.clone());
        let (Some(clipboard), Some(link), true) = (clipboard, self.link(edge), enabled) else {
            return;
        };
        let sending = link.sending.as_ref().map(|(mark, _)| *mark);
        let (id, known) = (link.channel.id(), sending.or(link.mark));
        tokio::spawn(async move {
            if let Some((mark, content)) = clipboard.read(known, files).await {
                let _ = inbox.send((id, News::Copied(mark, content)));
            }
        });
    }

    /// Whatever was copied before is not worth sending any more.
    fn send_content(&mut self, id: usize, mark: Mark, content: Content) {
        let limit = u64::from(self.settings().largest_copy) << 20;
        let inbox = self.inbox.clone();
        let Some(link) = self.links.iter_mut().find(|l| l.channel.id() == id) else {
            return;
        };
        match link.sending.take() {
            Some((same, task)) if same == mark => {
                link.sending = Some((same, task));
                return;
            }
            Some((_, task)) => task.abort(),
            None => {}
        }
        // The old one may still count for a moment.
        let progress = Arc::new(Progress::default());
        link.outgoing = progress.clone();
        let channel = link.channel.clone();
        let task = tokio::spawn(async move {
            let sent = transfer::send(&channel, &content, limit, &progress).await;
            let news = match sent {
                Ok(()) => News::Clipboard(mark),
                Err(error) => News::NotSent(mark, format!("{error:#}")),
            };
            let _ = inbox.send((id, news));
        });
        link.sending = Some((mark, task.abort_handle()));
    }

    fn cancel_transfer(&mut self, who: Fingerprint) {
        let Some(link) = self.links.iter_mut().find(|l| l.who == who) else {
            return;
        };
        link.incoming.cancel();
        if let Some((mark, task)) = link.sending.take() {
            task.abort();
            link.outgoing = Arc::default();
            // Only another copy starts a new transfer.
            link.mark = Some(mark);
        }
    }

    async fn heard(&mut self, id: usize, news: News) {
        let Some(link) = self.links.iter_mut().find(|l| l.channel.id() == id) else {
            // Left over from a link that was replaced.
            return;
        };
        let edge = link.edge;
        match news {
            News::Lost => self.unlink(id).await,
            News::Copied(mark, content) => self.send_content(id, mark, content),
            News::Clipboard(mark) => {
                link.sending.take_if(|(sending, _)| *sending == mark);
                link.mark = Some(mark);
            }
            News::FilesArrived(mark) => {
                link.mark = Some(mark);
                (self.watcher)(Event::FilesArrived);
            }
            News::NotSent(mark, reason) => {
                link.sending.take_if(|(sending, _)| *sending == mark);
                // Trying the same again would fail again.
                link.mark = Some(mark);
                journal::note(&reason);
                (self.watcher)(Event::NotSent(reason));
            }
            News::Motion(motion) => self.handle(Input::Motion(edge, motion)).await,
            News::Message(Message::Screens(monitors)) => link.monitors = monitors,
            News::Message(Message::Arrange { edge: wish }) => {
                let who = link.who;
                if wish != edge {
                    (self.watcher)(Event::Arrange(who, wish));
                }
            }
            News::Message(Message::Program { version }) => {
                link.version = discovery::plain_version(&version).filter(|v| v != VERSION);
            }
            News::Message(Message::Update) => (self.watcher)(Event::Update),
            News::Message(Message::Active) => {
                if self.settings().keep_awake {
                    let _ = self.tools.keep_awake.send(());
                }
            }
            News::Message(Message::Lock) => {
                if self.settings().lock_together {
                    tokio::spawn(async {
                        if let Err(error) = lock::lock().await {
                            journal::note(format!("{error:#}"));
                        }
                    });
                }
            }
            News::Message(message) => {
                if let Message::Key { pressed, .. } = message {
                    journal::count_key(Station::Received, pressed);
                }
                self.handle(Input::Message(edge, message)).await;
            }
        }
    }

    async fn linked(&mut self, link: Link) {
        let Some(peer) = self.config.peer(link.peer) else {
            // Removed a moment ago.
            link.channel.close();
            return;
        };
        let edge = peer.edge;
        // The peer only connects again when the old link is dead.
        if let Some(old) = self.link(edge) {
            let id = old.channel.id();
            self.unlink(id).await;
        }
        self.outdated.retain(|(who, _)| *who != link.peer);
        journal::note(format!("connected at the {edge:?} edge"));
        (self.watcher)(Event::Seen(link.peer, link.address));

        let (id, channel) = (link.channel.id(), link.channel.clone());
        let incoming = Arc::new(Progress::default());
        let mut tasks = vec![
            tokio::spawn(read_messages(id, link.receiver, self.inbox.clone())),
            tokio::spawn(read_motions(id, channel.clone(), self.inbox.clone())),
        ];
        if let Some(clipboard) = self.tools.clipboard.clone() {
            let folder = self.tools.folder.clone();
            let inbox = self.inbox.clone();
            tasks.push(tokio::spawn(read_clipboard(
                id,
                channel,
                clipboard,
                folder,
                incoming.clone(),
                inbox,
            )));
        }
        self.links.push(Active {
            who: link.peer,
            edge,
            sender: link.sender,
            channel: link.channel,
            monitors: vec![],
            mark: None,
            sending: None,
            outgoing: Arc::default(),
            incoming,
            version: None,
            tasks,
        });
        self.handle(Input::LinkUp(edge)).await;
        if let Some(link) = self.link(edge) {
            let version = VERSION.to_owned();
            let _ = link.sender.send(&Message::Program { version }).await;
        }
        self.told_active = None;
        self.tell_screens().await;
    }

    async fn unlink(&mut self, id: usize) {
        if let Some(at) = self.links.iter().position(|l| l.channel.id() == id) {
            let link = self.links.swap_remove(at);
            journal::note(format!("connection lost at the {:?} edge", link.edge));
            self.handle(Input::LinkLost(link.edge)).await;
            // Nobody else is left who could have the mouse.
            self.elsewhere &= !self.links.is_empty();
        }
    }

    async fn send_all(&mut self, message: &Message) {
        for link in &mut self.links {
            let _ = link.sender.send(message).await;
        }
    }

    fn dim(&self) {
        let percent = if self.elsewhere {
            self.settings().dim
        } else {
            0
        };
        self.tools.dim.send_if_modified(|now| {
            let changes = *now != percent;
            *now = percent;
            changes
        });
    }

    fn is_transferring(&self) -> bool {
        self.links.iter().any(|link| link.transfer().is_some())
    }

    async fn tell_active(&mut self) {
        let since = |then: Option<Instant>| then.map_or(Duration::MAX, |then| then.elapsed());
        let active = *self.tools.active.borrow() || since(self.used) < awake::REPEAT;
        if active && self.settings().keep_awake && since(self.told_active) >= awake::REPEAT {
            self.told_active = Some(Instant::now());
            self.send_all(&Message::Active).await;
        }
    }

    async fn tell_screens(&mut self) {
        let monitors = self.engine.screen().monitors().to_vec();
        self.send_all(&Message::Screens(monitors)).await;
    }

    async fn configure(&mut self, config: Config) {
        self.engine.set_passages(config.passages());
        self.engine.feels = config.peers.iter().map(|p| (p.edge, p.feel)).collect();
        // Everyone leaves the old place before anyone takes a new one.
        let mut moved = vec![];
        for link in &mut self.links {
            let new = config.peer(link.who).map(|peer| peer.edge);
            if let Some(new) = new.filter(|new| *new != link.edge) {
                moved.push((link.edge, new));
            }
        }
        for (old, _) in &moved {
            self.handle(Input::LinkLost(*old)).await;
        }
        for link in &mut self.links {
            if let Some((_, new)) = moved.iter().find(|(old, _)| *old == link.edge) {
                link.edge = *new;
                let edge = new.opposite();
                let _ = link.sender.send(&Message::Arrange { edge }).await;
            }
        }
        for (_, new) in &moved {
            self.handle(Input::LinkUp(*new)).await;
        }
        let watch = Watch::new(&config);
        if watch != Watch::new(&self.config) {
            let _ = self.commands.send(DeviceCommand::Watch(watch));
        }
        self.config = config;
    }

    fn report(&mut self) {
        let computers = self.config.peers.iter().map(|peer| {
            let link = self.links.iter().find(|l| l.who == peer.fingerprint);
            let outdated = self
                .outdated
                .iter()
                .find(|(who, _)| *who == peer.fingerprint);
            let (state, version) = match (link, outdated) {
                (Some(link), _) => (LinkState::Linked, link.version.clone()),
                (None, Some((_, version))) => (LinkState::Outdated, version.clone()),
                (None, None) => (LinkState::Waiting, None),
            };
            Computer {
                fingerprint: peer.fingerprint,
                name: peer.name.clone(),
                edge: peer.edge,
                state,
                monitors: link.map(|l| l.monitors.clone()).unwrap_or_default(),
                // The window shows whole milliseconds.
                latency: link.map(|l| {
                    let latency = l.channel.latency().as_micros().div_ceil(1000);
                    Duration::from_millis(latency as u64)
                }),
                can_wake: peer.mac.is_some(),
                transfer: link.and_then(Active::transfer),
                version,
            }
        });
        let overview = Overview {
            monitors: self.engine.screen().monitors().to_vec(),
            place: self.engine.place(),
            computers: computers.collect(),
        };
        if self.last.as_ref() != Some(&overview) {
            self.last = Some(overview.clone());
            (self.watcher)(Event::Overview(overview));
        }
    }
}

/// Removes files that arrived in an earlier run. While the program runs they
/// stay, because a paste may still be reading them.
pub fn clean(folder: &std::path::Path) {
    let _ = std::fs::remove_dir_all(folder);
}
