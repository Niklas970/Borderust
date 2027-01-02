//! Connects mouse, keyboard and clipboard, the handover logic and the network.

use std::{
    net::SocketAddrV4,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use tokio::{
    sync::{
        mpsc::{Receiver, UnboundedReceiver, UnboundedSender, unbounded_channel},
        watch,
    },
    task::{AbortHandle, JoinHandle, JoinSet},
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
    plan::{Plan, Who},
    protocol::{Desk, Edge, Message, Motion},
    screen::{Point, Rect, Side},
    tr,
    transfer::{self, Incoming, Progress},
};

/// While files are on their way.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(300);
/// Smaller transfers are over before anyone could read about them.
const WORTH_SHOWING: u64 = 16 << 20;
const LATENCY_INTERVAL: Duration = Duration::from_secs(2);
/// The desktop tells a little later about what this program did itself.
const ECHO: Duration = Duration::from_millis(300);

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
    /// Has no screen for the mouse.
    pub phone: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Overview {
    pub monitors: Vec<Rect>,
    pub place: Place,
    /// The peer on which the own keyboard types.
    pub typing: Option<Fingerprint>,
    pub computers: Vec<Computer>,
    /// The mouse does not leave the computer on which it is.
    pub stay: bool,
}

impl Overview {
    /// Where the own keyboard types, unless that is where the mouse is.
    pub fn typing_elsewhere(&self) -> Option<Option<&Computer>> {
        let mouse = match self.place {
            Place::Away(who) => Some(who),
            _ => None,
        };
        let find = |who| self.computers.iter().find(|c| c.fingerprint == who);
        (self.typing != mouse).then(|| self.typing.and_then(find))
    }

    fn name(&self, who: Fingerprint) -> &str {
        let computer = self.computers.iter().find(|c| c.fingerprint == who);
        computer.map_or("?", |c| &c.name)
    }

    /// What to tell the user about where the mouse went since `last`.
    pub fn notice(&self, last: &Self) -> Option<String> {
        if self.stay != last.stay {
            return Some(if self.stay {
                tr!("Maus wird festgehalten", "Mouse is kept here")
            } else {
                tr!("Maus darf wieder wechseln", "Mouse may leave again")
            });
        }
        if self.place == last.place {
            return (self.typing != last.typing).then(|| match self.typing {
                Some(who) => {
                    let name = self.name(who);
                    tr!("Tastatur auf {name}", "Keyboard on {name}")
                }
                None => tr!("Tastatur wieder hier", "Keyboard is back"),
            });
        }
        Some(match (self.place, last.place) {
            (Place::Away(who), _) => {
                let name = self.name(who);
                tr!("Maus auf {name}", "Mouse on {name}")
            }
            (Place::Visited(who), _) => {
                let name = self.name(who);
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
    /// A peer knows how the screens stand on the desk.
    Arrange(Plan),
    /// These are the monitors of a computer.
    Screens(Who, Vec<Rect>),
    /// The peer was seen at this address.
    Seen(Fingerprint, SocketAddrV4),
    /// A peer asks this computer to update.
    Update,
    /// Files from a peer are in the clipboard.
    FilesArrived,
    /// Files a peer has sent are on the disk.
    FilesSaved,
    /// The peer has all files that were sent to it.
    FilesSent,
    /// The mouse arrived here.
    Shown(Point),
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
    Configure(Box<Config>),
    /// Asks all peers to update.
    UpdateOthers,
    /// Ends the transfers from and to this peer.
    CancelTransfer(Fingerprint),
    /// Sends these files to a peer.
    SendFiles(Fingerprint, Vec<PathBuf>),
    /// Sends the clipboard to a peer, although the mouse does not go there.
    SendClipboard(Fingerprint),
    /// Asks a peer for its clipboard.
    FetchClipboard(Fingerprint),
}

/// What sharing works with, apart from the mouse and the links.
pub struct Tools {
    /// Missing where the desktop does not allow it.
    pub clipboard: Option<Clipboard>,
    /// Reports when this computer gets locked.
    pub locked: UnboundedReceiver<()>,
    /// Whether somebody uses this computer.
    pub active: watch::Receiver<bool>,
    /// Changes when somebody uses this computer after a pause.
    pub touched: watch::Receiver<()>,
    /// How dark the screens of this computer are, in percent.
    pub dim: watch::Sender<u8>,
    /// Somebody uses this computer although it is dark.
    pub used: UnboundedReceiver<()>,
    /// Keeps this computer awake for a while.
    pub keep_awake: UnboundedSender<()>,
    /// For files that arrive with the clipboard.
    pub folder: PathBuf,
    /// For files that a peer sends directly.
    pub downloads: PathBuf,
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
    FilesSaved,
    /// Whether the files sent directly have left, or why not.
    Sent(Result<(), String>),
    Lost,
}

struct Active {
    who: Fingerprint,
    sender: Sender,
    channel: Channel,
    monitors: Vec<Rect>,
    /// What the peer heard last about the desk, and where the mouse leaves it.
    desk: Option<Desk>,
    exits: Option<Vec<Side>>,
    /// What both clipboards held last.
    mark: Option<Mark>,
    /// What is on its way to the peer.
    sending: Option<(Mark, AbortHandle)>,
    outgoing: Arc<Progress>,
    incoming: Arc<Progress>,
    /// Files that do not belong to the clipboard.
    direct: Option<AbortHandle>,
    direct_outgoing: Arc<Progress>,
    direct_incoming: Arc<Progress>,
    /// The peer takes what is copied here.
    wanted: bool,
    /// This computer takes what is copied there.
    accepts: Arc<AtomicBool>,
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
        transfer(false, &self.direct_incoming)
            .or_else(|| transfer(true, &self.direct_outgoing))
            .or_else(|| transfer(false, &self.incoming))
            .or_else(|| transfer(true, &self.outgoing))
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
        if let Some(task) = &self.direct {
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

/// Takes what a peer copied and what it sends directly.
struct Intake {
    id: usize,
    channel: Channel,
    clipboard: Option<Clipboard>,
    accepts: Arc<AtomicBool>,
    folder: PathBuf,
    progress: Arc<Progress>,
    downloads: PathBuf,
    direct_progress: Arc<Progress>,
    inbox: Inbox,
}

impl Intake {
    async fn run(self) {
        // Large files must not hold up the clipboard. Ends with this task.
        let mut direct = JoinSet::new();
        loop {
            let incoming = tokio::select! {
                incoming = transfer::next(&self.channel) => incoming,
                Some(_) = direct.join_next() => continue,
            };
            let Ok(incoming) = incoming else {
                return;
            };
            let read = match incoming {
                Ok(incoming) if incoming.is_direct() => {
                    direct.spawn(self.save(incoming));
                    continue;
                }
                Ok(incoming) if self.accepts.load(Ordering::Relaxed) => {
                    incoming.read(&self.folder, &self.progress).await
                }
                // Copied before the peer knew that nobody wants it.
                Ok(_) => continue,
                Err(error) => Err(error),
            };
            let content = match read {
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
            let Some(clipboard) = &self.clipboard else {
                continue;
            };
            if let Some(mark) = clipboard.write(content).await
                && self.inbox.send((self.id, news(mark))).is_err()
            {
                return;
            }
        }
    }

    fn save(&self, incoming: Incoming) -> impl Future<Output = ()> + use<> {
        let (id, inbox) = (self.id, self.inbox.clone());
        let (folder, progress) = (self.downloads.clone(), self.direct_progress.clone());
        async move {
            match incoming.read(&folder, &progress).await {
                Ok(_) => {
                    let _ = inbox.send((id, News::FilesSaved));
                }
                Err(error) => journal::note(format!("{error:#}")),
            }
        }
    }
}

struct Share<W> {
    own: Fingerprint,
    engine: Engine,
    /// What the device watches.
    watch: Watch,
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
    /// When another computer last did something here.
    imitated: Option<Instant>,
    /// When the others last heard that somebody uses this computer.
    told_active: Option<Instant>,
}

/// Shares the mouse until `arrivals` closes, or until the access to it is
/// lost, which is an error. `orders` come from the rest of the
/// program.
pub async fn run(
    own: Fingerprint,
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
    let mut touched = tools.touched.clone();
    touched.mark_unchanged();
    let mut share = Share {
        own,
        engine: Engine::new(mouse.screen),
        watch: Watch::new(&config),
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
        imitated: None,
        told_active: None,
    };
    share.configure(config).await;
    share.tell_screens().await;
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
                Some(Arrival::UpdateWanted) => (share.watcher)(Event::Update),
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
                Order::Configure(config) => share.configure(*config).await,
                Order::CancelTransfer(who) => share.cancel_transfer(who),
                Order::SendFiles(who, paths) => share.send_files(who, paths),
                Order::SendClipboard(who) => share.push_clipboard(who),
                Order::FetchClipboard(who) => share.fetch_clipboard(who).await,
                Order::UpdateOthers => share.send_all(&Message::Update).await,
            },
            // While the mouse is away, this is only its own movement.
            Some(()) = used.recv(), if share.engine.place() == Place::Home => {
                share.elsewhere = false;
            }
            Ok(()) = touched.changed() => share.touched().await,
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

    fn link(&mut self, who: Fingerprint) -> Option<&mut Active> {
        self.links.iter_mut().find(|link| link.who == who)
    }

    async fn carry_out(&mut self, before: Place, outputs: Vec<Output>) {
        for output in outputs {
            // Failures need no handling here: a dead link reports itself
            // through the inbox, a dead mouse through its event channel.
            match output {
                Output::Device(command) => {
                    let arrives = match (before, &command) {
                        (Place::Away(_), DeviceCommand::Release { at }) => *at,
                        (Place::Home, DeviceCommand::MoveTo(at)) => Some(*at),
                        _ => None,
                    };
                    if let Some(at) = arrives {
                        (self.watcher)(Event::Shown(at));
                    }
                    self.imitated = Some(Instant::now());
                    let _ = self.commands.send(command);
                }
                Output::Send(who, message) => {
                    if let Some(link) = self.link(who) {
                        let _ = link.sender.send(&message).await;
                    }
                }
                Output::SendMotion(who, motion) => {
                    if let Some(link) = self.link(who) {
                        let _ = link.channel.send_motion(motion);
                    }
                }
            }
        }
    }

    /// Somebody did something here, maybe from another computer.
    async fn touched(&mut self) {
        let echo = self.imitated.is_some_and(|at| at.elapsed() < ECHO);
        if self.engine.is_alone() && !echo {
            self.handle(Input::Capture(CaptureEvent::Clicked)).await;
        }
    }

    async fn handle(&mut self, input: Input) {
        let before = self.engine.place();
        let typed = self.engine.types_on();
        let watched = (self.engine.stays(), self.engine.keyboard());
        let outputs = self.engine.handle(input);
        self.carry_out(before, outputs).await;
        if watched != (self.engine.stays(), self.engine.keyboard()) {
            self.update_watch();
        }
        // Whoever moves on wants to paste over there what was copied here.
        let after = self.engine.place();
        match (before, after) {
            (_, Place::Away(_)) => self.elsewhere = true,
            // Nobody looks at another screen after using a phone.
            (Place::Visited(who), Place::Home) => {
                self.elsewhere = self.config.peer(who).is_none_or(|peer| !peer.phone);
            }
            (_, Place::Visited(_)) | (Place::Away(_), Place::Home) => self.elsewhere = false,
            (Place::Home, Place::Home) => {}
        }
        match (before, after) {
            (_, Place::Away(who)) | (Place::Visited(who), Place::Home) if before != after => {
                self.send_clipboard(who);
            }
            _ => {}
        }
        // The same goes for the keyboard on its own.
        let types = self.engine.types_on();
        if let Some(who) = types
            && types != typed
            && after != Place::Away(who)
        {
            self.send_clipboard(who);
        }
    }

    /// Tells the device what to watch. Where a peer stands that is not there,
    /// the edge is an ordinary one.
    fn update_watch(&mut self) {
        let mut watch = Watch {
            stay: self.engine.stays(),
            keyboard: self.engine.keyboard(),
            ..Watch::new(&self.config)
        };
        let is_there = |who| self.engine.is_linked(who);
        watch.ways.retain(|way| way.to.is_some_and(is_there));
        watch.peers.retain(|(who, _)| is_there(*who));
        if watch != self.watch {
            self.watch = watch.clone();
            let _ = self.commands.send(DeviceCommand::Watch(watch));
        }
    }

    /// Everyone learns how the screens stand and where the mouse of this
    /// computer leaves them.
    async fn tell_desk(&mut self) {
        for link in &mut self.links {
            // Its own monitors are not on the desk yet.
            if self.config.plan.knows(Some(link.who)) {
                let desk = Desk::new(&self.config.plan, link.who, self.own);
                if link.desk.as_ref() != Some(&desk) {
                    let _ = link.sender.send(&Message::Arrange(desk.clone())).await;
                    link.desk = Some(desk);
                }
            }
            let exits = self.engine.exits(link.who);
            if link.exits.as_ref() != Some(&exits) {
                let _ = link.sender.send(&Message::Exits(exits.clone())).await;
                link.exits = Some(exits);
            }
        }
    }

    fn send_clipboard(&mut self, who: Fingerprint) {
        let files = self.settings().files;
        let (inbox, clipboard) = (self.inbox.clone(), self.tools.clipboard.clone());
        let (Some(clipboard), Some(link)) = (clipboard, self.link(who)) else {
            return;
        };
        // Who gives nothing takes nothing, and the other way round.
        if !link.wanted || !link.accepts.load(Ordering::Relaxed) {
            return;
        }
        let sending = link.sending.as_ref().map(|(mark, _)| *mark);
        let (id, known) = (link.channel.id(), sending.or(link.mark));
        tokio::spawn(async move {
            if let Some((mark, content)) = clipboard.read(known, files).await {
                let _ = inbox.send((id, News::Copied(mark, content)));
            }
        });
    }

    /// Sends the clipboard again even if the peer had it before.
    fn push_clipboard(&mut self, who: Fingerprint) {
        let Some(link) = self.link(who) else {
            return;
        };
        if !link.wanted || !link.accepts.load(Ordering::Relaxed) {
            (self.watcher)(Event::NotSent(tr!(
                "Die Zwischenablage ist für diese Verbindung ausgeschaltet",
                "The clipboard is turned off for this connection"
            )));
            return;
        }
        link.mark = None;
        self.send_clipboard(who);
    }

    /// The clipboard follows the keyboard, so this comes and goes at once.
    async fn fetch_clipboard(&mut self, who: Fingerprint) {
        if self.engine.types_on() == Some(who) {
            return;
        }
        if let Some(link) = self.link(who) {
            for on in [true, false] {
                let _ = link.sender.send(&Message::Typing { on }).await;
            }
        }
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

    fn send_files(&mut self, who: Fingerprint, paths: Vec<PathBuf>) {
        let inbox = self.inbox.clone();
        let link = self.links.iter_mut().find(|l| l.who == who);
        let Some(link) = link.filter(|_| !paths.is_empty()) else {
            return;
        };
        if link.direct.is_some() {
            (self.watcher)(Event::NotSent(tr!(
                "Es sind noch Dateien unterwegs",
                "Other files are still on their way"
            )));
            return;
        }
        let progress = Arc::new(Progress::default());
        link.direct_outgoing = progress.clone();
        let (id, channel) = (link.channel.id(), link.channel.clone());
        let task = tokio::spawn(async move {
            let sent = transfer::send_directly(&channel, paths, &progress).await;
            let sent = sent.map_err(|error| format!("{error:#}"));
            let _ = inbox.send((id, News::Sent(sent)));
        });
        link.direct = Some(task.abort_handle());
    }

    fn cancel_transfer(&mut self, who: Fingerprint) {
        let Some(link) = self.links.iter_mut().find(|l| l.who == who) else {
            return;
        };
        link.incoming.cancel();
        link.direct_incoming.cancel();
        if let Some(task) = link.direct.take() {
            task.abort();
            link.direct_outgoing = Arc::default();
        }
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
        let who = link.who;
        match news {
            News::Lost => self.unlink(id).await,
            News::Copied(mark, content) => self.send_content(id, mark, content),
            News::Clipboard(mark) => {
                link.sending.take_if(|(sending, _)| *sending == mark);
                link.mark = Some(mark);
                self.pass_on(who);
            }
            News::FilesArrived(mark) => {
                link.mark = Some(mark);
                (self.watcher)(Event::FilesArrived);
                self.pass_on(who);
            }
            News::NotSent(mark, reason) => {
                link.sending.take_if(|(sending, _)| *sending == mark);
                // Trying the same again would fail again.
                link.mark = Some(mark);
                journal::note(&reason);
                (self.watcher)(Event::NotSent(reason));
            }
            News::FilesSaved => (self.watcher)(Event::FilesSaved),
            News::Sent(sent) => {
                link.direct = None;
                (self.watcher)(match sent {
                    Ok(()) => Event::FilesSent,
                    Err(reason) => {
                        journal::note(&reason);
                        Event::NotSent(reason)
                    }
                });
            }
            News::Motion(motion) => self.handle(Input::Motion(who, motion)).await,
            News::Message(Message::Screens(mut monitors)) => {
                monitors.retain(Rect::is_sane);
                link.monitors.clone_from(&monitors);
                (self.watcher)(Event::Screens(Some(who), monitors));
            }
            News::Message(Message::Arrange(desk)) => {
                (self.watcher)(Event::Arrange(desk.into_plan()));
            }
            News::Message(Message::Program { version }) => {
                link.version = discovery::plain_version(&version).filter(|v| v != VERSION);
            }
            News::Message(Message::Clipboard { wanted }) => link.wanted = wanted,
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
                let left = message == Message::Typing { on: false };
                self.handle(Input::Message(who, message)).await;
                // What was copied with this keyboard goes along with it.
                if left && self.engine.place() == Place::Home {
                    self.send_clipboard(who);
                }
            }
        }
    }

    async fn linked(&mut self, link: Link) {
        if self.config.peer(link.peer).is_none() {
            // Removed a moment ago.
            link.channel.close();
            return;
        }
        let who = link.peer;
        // The peer only connects again when the old link is dead.
        if let Some(old) = self.link(who) {
            let id = old.channel.id();
            self.unlink(id).await;
        }
        self.outdated.retain(|(who, _)| *who != link.peer);
        journal::note("connected");
        (self.watcher)(Event::Seen(link.peer, link.address));

        let (id, channel) = (link.channel.id(), link.channel.clone());
        let incoming = Arc::new(Progress::default());
        let direct_incoming = Arc::new(Progress::default());
        let wanted = self.config.shares_clipboard(link.peer);
        let accepts = Arc::new(AtomicBool::new(wanted));
        let intake = Intake {
            id,
            channel: channel.clone(),
            clipboard: self.tools.clipboard.clone(),
            accepts: accepts.clone(),
            folder: self.tools.folder.clone(),
            progress: incoming.clone(),
            downloads: self.tools.downloads.clone(),
            direct_progress: direct_incoming.clone(),
            inbox: self.inbox.clone(),
        };
        let tasks = vec![
            tokio::spawn(read_messages(id, link.receiver, self.inbox.clone())),
            tokio::spawn(read_motions(id, channel, self.inbox.clone())),
            tokio::spawn(intake.run()),
        ];
        self.links.push(Active {
            who,
            sender: link.sender,
            channel: link.channel,
            monitors: vec![],
            desk: None,
            exits: None,
            mark: None,
            sending: None,
            outgoing: Arc::default(),
            incoming,
            direct: None,
            direct_outgoing: Arc::default(),
            direct_incoming,
            wanted: true,
            accepts,
            version: None,
            tasks,
        });
        self.handle(Input::LinkUp(who)).await;
        if let Some(link) = self.link(who) {
            let version = VERSION.to_owned();
            let _ = link.sender.send(&Message::Program { version }).await;
            let _ = link.sender.send(&Message::Clipboard { wanted }).await;
        }
        self.told_active = None;
        self.tell_screens().await;
        self.tell_desk().await;
        self.update_watch();
    }

    async fn unlink(&mut self, id: usize) {
        if let Some(at) = self.links.iter().position(|l| l.channel.id() == id) {
            let link = self.links.swap_remove(at);
            journal::note("connection lost");
            self.handle(Input::LinkLost(link.who)).await;
            self.tell_desk().await;
            self.update_watch();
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
        self.send_all(&Message::Screens(monitors.clone())).await;
        (self.watcher)(Event::Screens(None, monitors));
    }

    /// What was copied on one peer is wanted on the next one, too, if the mouse
    /// is already there.
    fn pass_on(&mut self, from: Fingerprint) {
        if let Place::Away(now) = self.engine.place()
            && now != from
        {
            self.send_clipboard(now);
        }
    }

    async fn configure(&mut self, config: Config) {
        self.engine.set_ways(config.plan.ways());
        let peers = config.peers.iter();
        self.engine.feels = peers.map(|p| (p.fingerprint, p.feel)).collect();
        for link in &mut self.links {
            let wanted = config.shares_clipboard(link.who);
            if link.accepts.swap(wanted, Ordering::Relaxed) != wanted {
                let _ = link.sender.send(&Message::Clipboard { wanted }).await;
            }
        }
        self.config = config;
        let outputs = self.engine.set_typing(self.config.settings.typing);
        self.carry_out(self.engine.place(), outputs).await;
        self.tell_desk().await;
        self.update_watch();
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
                phone: peer.phone,
            }
        });
        let overview = Overview {
            monitors: self.engine.screen().monitors().to_vec(),
            place: self.engine.place(),
            typing: self.engine.types_on(),
            computers: computers.collect(),
            stay: self.engine.stays(),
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
