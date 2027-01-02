//! The window: shows what the session reports and passes answers back.

use std::{
    cmp::Ordering,
    net::{Ipv4Addr, SocketAddrV4},
    path::PathBuf,
};

use borderust_core::{
    VERSION, autostart,
    config::{Config, Feel, Settings, Shortcut},
    device,
    device::Step,
    engine::Place,
    files,
    firewall::Help,
    identity::Fingerprint,
    journal,
    plan::{Plan, Way},
    protocol::Edge,
    screen::is_inner,
    selftest::{Check, Outcome},
    session::{Command, DEFAULT_PORT, Status},
    share::{Computer, LinkState, Overview},
    tr,
    update::{self, Next, Update, newer},
};
use iced::{
    Alignment, Element, Font, Length, Task, Theme,
    keyboard::{self, Key, key::Named},
    widget::{
        Column, button, column, container, image, operation, row, scrollable, space, text,
        text_input,
    },
};
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    computer,
    desk::Desk,
    focus, frame,
    keys::{self, Recorded},
    settings::{self, Area},
    shell::State,
    style::{self, BOLD},
};

pub struct Window {
    status: Status,
    page: Page,
    pub area: Area,
    pub config: Config,
    pub autostart: bool,
    pub updates: Updates,
    /// Another computer is updating and asked this one to follow.
    follow: bool,
    /// The newest version seen on another computer.
    seen: Option<String>,
    /// The answers of the last self-test. Nothing while it runs.
    checks: Option<Vec<Check>>,
    /// The report about them is in the clipboard.
    copied: bool,
    /// Asks once more before it is removed.
    pub removing: Option<Fingerprint>,
    /// The computer whose settings are shown.
    pub open: Option<Fingerprint>,
    /// The shortcut that gets the next keys.
    pub recording: Option<Shortcut>,
    /// Why the firewall could not be opened.
    firewall_error: Option<String>,
    /// An address typed by hand, in case the search finds nothing.
    address: String,
    bad_address: bool,
    commands: UnboundedSender<Command>,
    /// For downloaded updates.
    downloads: PathBuf,
    logo: image::Handle,
    pub maximized: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Main,
    Settings,
    Check,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Updates {
    Unknown,
    Checking,
    None,
    Found(Update),
    Loading(Update),
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum Message {
    Status(Status),
    Send(Command),
    Page(Page),
    /// Of the settings.
    Area(Area),
    /// Shows a value while it is still changing.
    Draft(Box<Settings>),
    /// Keeps what is shown.
    Save,
    /// The same for the mouse on one computer.
    DraftFeel(Fingerprint, Feel),
    SaveFeel(Fingerprint),
    /// The screens were put into other places.
    Arrange(Plan),
    Open(Option<Fingerprint>),
    Record(Option<Shortcut>),
    /// Asks for files for this computer.
    ChooseFiles(Fingerprint),
    Chosen(Fingerprint, Result<Vec<PathBuf>, String>),
    Key(keyboard::Event),
    Autostart(bool),
    Removing(Option<Fingerprint>),
    CopyReport,
    CopyCommand(String),
    #[cfg(windows)]
    AllowInFirewall,
    #[cfg(windows)]
    Allowed(Result<(), String>),
    Address(String),
    Connect,
    LookForUpdate,
    /// Whether nobody asked for it, and the answer.
    Checked(bool, Result<Option<Update>, String>),
    Install(Update),
    Frame(frame::Action),
    Prepared(Result<Next, String>),
}

impl Window {
    pub fn new(commands: UnboundedSender<Command>, downloads: PathBuf) -> Self {
        Self {
            status: Status::Preparing {
                step: Step::Connect,
                slow: false,
            },
            page: Page::Main,
            area: Area::Switching,
            config: Config::default(),
            autostart: autostart::enabled(),
            updates: Updates::Unknown,
            follow: false,
            seen: None,
            checks: None,
            copied: false,
            removing: None,
            open: None,
            recording: None,
            firewall_error: None,
            address: String::new(),
            bad_address: false,
            commands,
            downloads,
            logo: frame::logo(),
            maximized: false,
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Status(Status::Config(config)) => {
                style::set(&config.settings.look, &config.settings.accent);
                self.config = *config;
            }
            Message::Status(Status::Checked(checks)) => self.checks = Some(checks),
            Message::Status(Status::UpdateWanted) => {
                if let Updates::Found(update) = &self.updates {
                    return self.install(update.clone());
                }
                self.follow = !matches!(self.updates, Updates::Loading(_));
                return self.look_for_update(true);
            }
            Message::Status(status) => {
                self.status = status;
                return self.look_after_others();
            }
            Message::Send(command) => {
                self.removing = None;
                self.send(command);
            }
            Message::Page(page) => {
                self.page = page;
                self.recording = None;
                if page == Page::Check {
                    self.checks = None;
                    self.firewall_error = None;
                    self.copied = false;
                    self.send(Command::Check);
                }
            }
            Message::Area(area) => {
                self.area = area;
                self.recording = None;
            }
            Message::Draft(settings) => self.config.settings = *settings,
            Message::Save => self.send(Command::Settings(self.config.settings.clone().into())),
            Message::DraftFeel(who, feel) => {
                if let Some(peer) = self.config.peer_mut(who) {
                    peer.feel = feel;
                }
            }
            Message::SaveFeel(who) => {
                if let Some(peer) = self.config.peer(who) {
                    self.send(Command::Feel(who, peer.feel));
                }
            }
            Message::Arrange(plan) => {
                // Nothing jumps back until the answer comes.
                self.config.plan = plan.clone();
                self.send(Command::Arrange(plan));
            }
            Message::Record(shortcut) => self.recording = shortcut,
            Message::Key(event) if self.recording.is_none() => {
                return self.operated(&event);
            }
            Message::Key(event) => match (self.recording, keys::record(&event)) {
                (Some(_), Recorded::Cancelled) => self.recording = None,
                (Some(which), Recorded::Keys(keys)) => {
                    self.recording = None;
                    self.send(Command::Shortcut(which, Some(keys)));
                }
                _ => {}
            },
            Message::Open(who) => {
                self.recording = None;
                self.open = who;
                self.removing = None;
            }
            Message::Autostart(on) => {
                if let Err(error) = autostart::set(on) {
                    journal::note(format!("{error:#}"));
                }
                self.autostart = autostart::enabled();
            }
            Message::CopyReport => {
                self.copied = true;
                let checks = self.checks.as_deref().unwrap_or_default();
                let report = journal::report(VERSION, &self.config.settings, checks);
                return iced::clipboard::write(report);
            }
            Message::CopyCommand(command) => return iced::clipboard::write(command),
            #[cfg(windows)]
            Message::AllowInFirewall => {
                self.firewall_error = None;
                let work = async { borderust_core::firewall::allow() };
                return Task::perform(work, |done| {
                    Message::Allowed(done.map_err(|error| format!("{error:#}")))
                });
            }
            #[cfg(windows)]
            Message::Allowed(Ok(())) => return self.update(Message::Page(Page::Check)),
            #[cfg(windows)]
            Message::Allowed(Err(error)) => self.firewall_error = Some(error),
            Message::ChooseFiles(who) => {
                return Task::perform(async { files::choose() }, move |chosen| {
                    Message::Chosen(who, chosen.map_err(|error| format!("{error:#}")))
                });
            }
            Message::Chosen(who, Ok(paths)) => {
                if !paths.is_empty() {
                    self.send(Command::SendFiles(who, paths));
                }
            }
            Message::Chosen(_, Err(error)) => journal::note(error),
            Message::Removing(who) => self.removing = who,
            Message::Address(address) => {
                self.address = address;
                self.bad_address = false;
            }
            Message::Connect => match parse_address(&self.address) {
                Some(address) => self.send(Command::Pair {
                    address: Some(address),
                }),
                None => self.bad_address = true,
            },
            Message::LookForUpdate => return self.look_for_update(false),
            Message::Checked(quietly, answer) => {
                let follow = std::mem::take(&mut self.follow);
                if let (true, Ok(Some(update))) = (follow, &answer) {
                    return self.install(update.clone());
                }
                self.updates = match answer {
                    Ok(Some(update)) => Updates::Found(update),
                    Ok(None) => Updates::None,
                    Err(_) if quietly => Updates::Unknown,
                    Err(error) => Updates::Failed(error),
                }
            }
            Message::Install(update) => {
                self.send(Command::UpdateOthers);
                return self.install(update);
            }
            Message::Prepared(Err(error)) => self.updates = Updates::Failed(error),
            // The program takes care of these.
            Message::Prepared(Ok(_)) | Message::Frame(_) => {}
        }
        Task::none()
    }

    fn install(&mut self, update: Update) -> Task<Message> {
        self.updates = Updates::Loading(update.clone());
        let folder = self.downloads.clone();
        let work = async move { update::prepare(&update, &folder) };
        Task::perform(work, |next| {
            Message::Prepared(next.map_err(|error| format!("{error:#}")))
        })
    }

    /// A newer version on another computer means there is one for this
    /// computer, too. Looks once for each version.
    fn look_after_others(&mut self) -> Task<Message> {
        let Status::Sharing(overview) = &self.status else {
            return Task::none();
        };
        let known = self.seen.as_deref().unwrap_or(VERSION);
        let versions = overview.computers.iter().filter_map(|c| c.version.clone());
        let Some(version) = versions.into_iter().find(|v| newer(v, known)) else {
            return Task::none();
        };
        self.seen = Some(version);
        self.look_for_update(true)
    }

    /// Keys that nothing in the window has taken.
    fn operated(&mut self, event: &keyboard::Event) -> Task<Message> {
        let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
            return Task::none();
        };
        match key {
            Key::Named(Named::Tab) if modifiers.shift() => operation::focus_previous(),
            Key::Named(Named::Tab) => operation::focus_next(),
            Key::Named(Named::Escape) if self.page != Page::Main => {
                let back = self.back();
                self.update(Message::Page(back))
            }
            _ => Task::none(),
        }
    }

    fn back(&self) -> Page {
        match self.page {
            Page::Main | Page::Settings => Page::Main,
            Page::Check => Page::Settings,
        }
    }

    /// A window that opens again starts from the beginning.
    pub fn go_home(&mut self) {
        self.page = Page::Main;
        self.removing = None;
        self.open = None;
        self.recording = None;
    }

    /// Failures of a check nobody asked for are not worth a word.
    pub fn look_for_update(&mut self, quietly: bool) -> Task<Message> {
        let busy = matches!(
            self.updates,
            Updates::Checking | Updates::Loading(_) | Updates::Found(_)
        );
        if busy {
            return Task::none();
        }
        self.updates = Updates::Checking;
        let test_versions = self.config.settings.test_versions;
        let work = async move { update::check(VERSION, test_versions) };
        Task::perform(work, move |answer| {
            Message::Checked(quietly, answer.map_err(|error| format!("{error:#}")))
        })
    }

    /// For the tray.
    pub fn state(&self) -> State {
        let connected = |o: &Overview| o.computers.iter().any(|c| c.state == LinkState::Linked);
        let (title, connected) = match &self.status {
            Status::Sharing(overview) => {
                (headline(overview, &self.config.plan).0, connected(overview))
            }
            Status::Paused => (tr!("Pausiert", "Paused"), false),
            Status::Failed(_) => (tr!("Das hat nicht geklappt", "That did not work"), false),
            Status::Preparing { .. } => (tr!("Einen Moment …", "One moment …"), false),
            _ => (tr!("Nicht gekoppelt", "Not paired"), false),
        };
        State {
            title,
            connected,
            paused: self.status == Status::Paused,
            can_pause: matches!(self.status, Status::Sharing(_) | Status::Paused),
        }
    }

    pub fn pause_or_resume(&self) {
        match self.status {
            Status::Sharing(_) => self.send(Command::Pause),
            Status::Paused => self.send(Command::Start),
            _ => {}
        }
    }

    fn send(&self, command: Command) {
        // Fails only while the program is closing.
        let _ = self.commands.send(command);
    }

    pub fn view(&self) -> Element<'_, Message> {
        let (label, target) = match self.page {
            Page::Main => (tr!("Einstellungen", "Settings"), Page::Settings),
            Page::Settings => (tr!("Fertig", "Done"), self.back()),
            Page::Check => (tr!("Zurück", "Back"), self.back()),
        };
        let choice = small_button(label, Message::Page(target));
        let bar = frame::title_bar(&self.logo, choice, self.maximized);
        let content = match self.page {
            Page::Main => self.content(),
            Page::Settings => settings::view(self),
            Page::Check => self.check_page(),
        };
        let content = container(content)
            .padding(20)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::background(style::colors().background));
        frame::around(column![bar, content].into(), self.maximized)
    }

    fn content(&self) -> Element<'_, Message> {
        match &self.status {
            Status::Searching => self.searching(),
            Status::CompareCode { peer, code } => compare_code(peer, code),
            Status::ChooseEdge { peer } => choose_edge(peer),
            Status::AwaitPeer { peer } => page(
                tr!("Fast fertig", "Almost done"),
                tr!(
                    "Beantworte jetzt noch die Fragen auf {peer}.",
                    "Now answer the questions on {peer}, too."
                ),
                vec![],
            ),
            Status::Preparing { step, slow } => preparing(*step, *slow),
            Status::Sharing(overview) => self.sharing(overview),
            Status::Paused => page(
                tr!("Pausiert", "Paused"),
                tr!(
                    "Maus und Tastatur bleiben auf diesem Rechner.",
                    "Mouse and keyboard stay on this computer."
                ),
                vec![main_button(tr!("Fortsetzen", "Resume"), Command::Start)],
            ),
            Status::Failed(error) => page(
                tr!("Das hat nicht geklappt", "That did not work"),
                error.clone(),
                vec![
                    main_button(tr!("Erneut versuchen", "Try again"), Command::Start),
                    side_button(tr!("Neu koppeln", "Pair again"), PAIR),
                ],
            ),
            // Kept elsewhere.
            Status::Config(_) | Status::Checked(_) | Status::UpdateWanted => space().into(),
        }
    }

    fn searching(&self) -> Element<'_, Message> {
        let c = style::colors();
        let example = tr!("z. B. 192.168.1.20", "e.g. 192.168.1.20");
        let input = text_input(&example, &self.address)
            .on_input(Message::Address)
            .on_submit(Message::Connect)
            .style(style::input)
            .padding(9)
            .size(14);
        let connect = button(text(tr!("Verbinden", "Connect")).size(14).font(BOLD))
            .style(style::secondary)
            .padding([9, 14]);
        let typed = !self.address.trim().is_empty();
        let connect = focus::press(connect, typed.then_some(Message::Connect));
        let hint = if self.bad_address {
            text(tr!(
                "Das ist keine gültige Adresse.",
                "This is not a valid address."
            ))
            .color(c.danger)
        } else {
            text(tr!(
                "Nur nötig, wenn der andere Rechner nicht gefunden wird.",
                "Only needed if the other computer is not found."
            ))
            .color(c.muted)
        };
        // Nothing to go back to before the first pairing.
        let choices = if self.config.peers.is_empty() {
            vec![]
        } else {
            vec![side_button(tr!("Abbrechen", "Cancel"), Command::Start)]
        };
        column![
            page(
                tr!("Suche läuft …", "Searching …"),
                tr!(
                    "Starte Borderust jetzt auch auf dem anderen Rechner oder Handy. War es \
                     schon gekoppelt, wähle dort „Rechner hinzufügen“.",
                    "Now start Borderust on the other computer or phone, too. If it was paired \
                     before, choose “Add computer” there."
                ),
                choices,
            ),
            space::vertical(),
            card(column![
                section(tr!(
                    "ADRESSE DES ANDEREN RECHNERS",
                    "ADDRESS OF THE OTHER COMPUTER"
                )),
                row![input, connect].spacing(8),
                hint.size(12),
            ]),
        ]
        .into()
    }

    fn sharing<'a>(&'a self, overview: &'a Overview) -> Element<'a, Message> {
        let (title, hint) = headline(overview, &self.config.plan);
        let mut rows = column![].spacing(8);
        if let Updates::Found(update) = &self.updates {
            rows = rows.push(settings::offer(update));
        }
        // The open one gets the room of the others.
        let open = |c: &&Computer| Some(c.fingerprint) == self.open;
        let alone = overview.computers.iter().find(open);
        let shown = alone.map_or(&overview.computers[..], std::slice::from_ref);
        for computer in shown {
            rows = rows.push(computer::view(self, computer));
        }
        let desk = Desk {
            overview,
            config: &self.config,
        };
        let title = page(title, hint, vec![]);
        // The settings of one computer need most of the room.
        if alone.is_some() {
            let desk = container(desk.view()).height(Length::FillPortion(2));
            let rows = scrollable(rows).spacing(8).height(Length::FillPortion(5));
            return column![title, desk, rows].spacing(14).into();
        }
        let page = column![title, desk.view()].spacing(14);
        let monitors = &overview.monitors;
        let is_blocked =
            |way: &Way| way.from.is_none() && is_inner(monitors, way.exit.edge, &way.exit.monitor);
        // KDE only lets the own mouse out at the outermost edges.
        let blocked = cfg!(target_os = "linux") && self.config.plan.ways().iter().any(is_blocked);
        let tip = text(if blocked {
            tr!(
                "KDE lässt die Maus dieses Rechners nur am äußeren Rand hinaus, nicht zwischen zwei eigenen Bildschirmen.",
                "KDE lets the mouse of this computer out at the outer edges only, not between two screens of its own."
            )
        } else {
            tr!(
                "Zieh jeden Bildschirm dorthin, wo er steht. Mit Umschalt bewegst du den ganzen Rechner.",
                "Drag every screen to where it stands. Shift moves the whole computer."
            )
        });
        let tip = tip.size(12).color(style::colors().muted);
        page.push(tip.width(Length::Fill).center())
            .push(rows)
            .push(buttons(vec![
                side_button(tr!("Pausieren", "Pause"), Command::Pause),
                side_button(tr!("Rechner hinzufügen", "Add computer"), PAIR),
            ]))
            .into()
    }

    /// What to do about a firewall that keeps the computers apart.
    fn firewall<'a>(&self, help: &Help) -> Element<'a, Message> {
        let c = style::colors();
        let (words, name, message) = match help {
            #[cfg(windows)]
            Help::Allow => (
                text(tr!(
                    "Windows fragt danach, ob Borderust etwas ändern darf.",
                    "Windows will ask whether a change is allowed."
                )),
                tr!("Firewall freigeben", "Allow in firewall"),
                Message::AllowInFirewall,
            ),
            Help::Command(command) => (
                text(command.clone()).font(Font::MONOSPACE),
                tr!("Befehl kopieren", "Copy command"),
                Message::CopyCommand(command.clone()),
            ),
        };
        let words = match &self.firewall_error {
            Some(error) => text(error.clone()).color(c.danger),
            None => words,
        };
        column![
            text(tr!(
                "Falls die Firewall sperrt, auf beiden Rechnern:",
                "If a firewall is in the way, on both computers:"
            ))
            .size(12)
            .color(c.muted),
            words.size(12),
            small_button(name, message),
        ]
        .spacing(6)
        .into()
    }

    fn check_page(&self) -> Element<'_, Message> {
        let c = style::colors();
        let head = page(
            tr!("Selbsttest", "Self-test"),
            tr!(
                "Prüft, woran es liegen kann, wenn etwas nicht geht.",
                "Looks for the reason when something does not work."
            ),
            vec![],
        );
        let Some(checks) = &self.checks else {
            let busy = text(tr!("Prüfung läuft …", "Checking …")).size(14);
            return column![head, busy].spacing(18).into();
        };
        let line = |check: &Check| {
            let color = match check.outcome {
                Outcome::Good => c.signal,
                Outcome::Limited => c.accent,
                Outcome::Bad => c.danger,
            };
            let mut words = column![
                text(check.title.clone()).size(14).font(BOLD),
                text(check.detail.clone()).size(12).color(c.muted),
            ];
            if let Some(help) = &check.help {
                words = words.push(self.firewall(help));
            }
            row![text("●").size(12).color(color), words.spacing(3)]
                .spacing(10)
                .into()
        };
        let list = Column::with_children(checks.iter().map(line)).spacing(14);
        let action = |label: String, message| {
            let button = button(text(label).size(14).font(BOLD))
                .style(style::secondary)
                .padding([9, 14]);
            focus::press(button, message)
        };
        let copy = if self.copied {
            tr!("Kopiert", "Copied")
        } else {
            tr!("Diagnose kopieren", "Copy report")
        };
        let actions = row![
            action(
                tr!("Noch einmal prüfen", "Check again"),
                Message::Page(Page::Check)
            ),
            action(copy, Message::CopyReport),
        ]
        .spacing(10);
        let hint = text(tr!(
            "Die Diagnose hilft bei der Fehlersuche. Sie nennt Rechnernamen und lokale \
             Adressen, aber nichts, was du getippt oder kopiert hast.",
            "The report helps to find mistakes. It names computers and local addresses, \
             but nothing you typed or copied."
        ));
        column![
            head,
            scrollable(card(list)).height(Length::Shrink),
            actions,
            hint.size(12).color(c.muted),
        ]
        .spacing(18)
        .into()
    }
}

const PAIR: Command = Command::Pair { address: None };

fn parse_address(text: &str) -> Option<SocketAddrV4> {
    let text = text.trim();
    let ip = text.parse::<Ipv4Addr>();
    ip.map(|ip| SocketAddrV4::new(ip, DEFAULT_PORT))
        .or_else(|_| text.parse())
        .ok()
}

/// What is going on, and what to do next.
fn headline(overview: &Overview, plan: &Plan) -> (String, String) {
    let emergency_key = if cfg!(windows) {
        tr!("Win+Umschalt+Esc", "Win+Shift+Esc")
    } else {
        tr!("Meta+Umschalt+Esc", "Meta+Shift+Esc")
    };
    let name = |who| {
        let computer = overview.computers.iter().find(|c| c.fingerprint == who);
        computer.map_or("?", |c| c.name.as_str())
    };
    let typing = overview.typing_elsewhere().filter(|_| device::SPLITS);
    let typing = typing.map(|computer| match computer {
        Some(Computer { name, .. }) => tr!(
            "Du tippst auf {name}. {emergency_key} holt die Tastatur zurück.",
            "You type on {name}. {emergency_key} brings the keyboard back."
        ),
        None => tr!(
            "Du tippst auf diesem Rechner.",
            "You type on this computer."
        ),
    });
    if overview.stay && overview.place == Place::Home {
        return (
            tr!("Maus bleibt hier", "Mouse stays here"),
            typing.unwrap_or_else(|| {
                tr!(
                    "Das Tastenkürzel zum Festhalten gibt sie wieder frei.",
                    "The shortcut for keeping it lets it go again."
                )
            }),
        );
    }
    match overview.place {
        Place::Away(who) => {
            let name = name(who);
            return (
                tr!("Du steuerst {name}", "You control {name}"),
                typing.unwrap_or_else(|| {
                    tr!(
                        "{emergency_key} holt die Maus sofort zurück.",
                        "{emergency_key} brings the mouse back at once."
                    )
                }),
            );
        }
        Place::Visited(who) => {
            let computer = overview.computers.iter().find(|c| c.fingerprint == who);
            let hint = if computer.is_some_and(|c| c.phone) {
                tr!(
                    "Das Touchpad auf dem Handy bewegt gerade die Maus.",
                    "The touchpad on the phone moves the mouse right now."
                )
            } else {
                tr!(
                    "Die Maus geht über den Rand wieder zurück.",
                    "The mouse goes back over the edge."
                )
            };
            let name = name(who);
            return (
                tr!(
                    "{name} steuert diesen Rechner",
                    "{name} controls this computer"
                ),
                typing.unwrap_or(hint),
            );
        }
        Place::Home => {}
    }
    let in_state = |state| overview.computers.iter().filter(move |c| c.state == state);
    let (phones, linked): (Vec<_>, Vec<_>) = in_state(LinkState::Linked).partition(|c| c.phone);
    if let [computer] = linked[..] {
        let name = &computer.name;
        let mut edges: Vec<_> = plan.ways();
        edges.retain(|way| way.from.is_none() && way.to == Some(computer.fingerprint));
        let is_single = edges.iter().all(|way| way.exit.edge == computer.edge);
        let way = match computer.edge {
            _ if !is_single => tr!("über den Rand daneben", "over the edge next to it"),
            Edge::Left => tr!("über den linken Rand", "over the left edge"),
            Edge::Right => tr!("über den rechten Rand", "over the right edge"),
            Edge::Top => tr!("über den oberen Rand", "over the top edge"),
            Edge::Bottom => tr!("über den unteren Rand", "over the bottom edge"),
        };
        return (
            tr!("Verbunden mit {name}", "Connected to {name}"),
            typing.unwrap_or_else(|| {
                tr!(
                    "Schieb die Maus {way}, um zu wechseln.",
                    "Move the mouse {way} to switch."
                )
            }),
        );
    }
    if !linked.is_empty() {
        let count = linked.len();
        return (
            tr!(
                "Verbunden mit {count} Rechnern",
                "Connected to {count} computers"
            ),
            typing.unwrap_or_else(|| {
                tr!(
                    "Schieb die Maus über einen Rand, um zu wechseln.",
                    "Move the mouse over an edge to switch."
                )
            }),
        );
    }
    if let Some(Computer { name, .. }) = phones.first() {
        return (
            tr!("Verbunden mit {name}", "Connected to {name}"),
            tr!(
                "Das Handy kann diesen Rechner steuern und Dateien schicken.",
                "The phone can control this computer and send files."
            ),
        );
    }
    if let Some(computer) = in_state(LinkState::Outdated).next() {
        let name = &computer.name;
        let hint = match &computer.version {
            Some(version) if newer(version, VERSION) => tr!(
                "Hier läuft {VERSION}, dort {version}. Installiere das Update auf diesem Rechner.",
                "This is {VERSION}, over there is {version}. Install the update on this computer."
            ),
            Some(version) => tr!(
                "Hier läuft {VERSION}, dort {version}. „Aktualisieren“ holt dort das Update.",
                "This is {VERSION}, over there is {version}. “Update” gets the update there."
            ),
            None => tr!(
                "Beide Rechner brauchen dieselbe Version. Hier läuft {VERSION}.",
                "Both computers need the same version. This is {VERSION}."
            ),
        };
        let title = tr!(
            "{name} hat eine andere Version",
            "{name} runs another version"
        );
        return (title, hint);
    }
    let title = match &overview.computers[..] {
        [computer] => {
            let name = &computer.name;
            tr!("Warte auf {name}", "Waiting for {name}")
        }
        _ => tr!("Warte auf andere Rechner", "Waiting for other computers"),
    };
    let hint = tr!(
        "Starte Borderust auf dem anderen Rechner.",
        "Start Borderust on the other computer."
    );
    (title, hint)
}

/// On Linux the desktop asks the user, so say what it is waiting for.
fn preparing<'a>(now: Step, slow: bool) -> Element<'a, Message> {
    let c = style::colors();
    let title = tr!("Einen Moment …", "One moment …");
    if cfg!(windows) {
        let hint = tr!(
            "Maus und Tastatur werden vorbereitet.",
            "Preparing mouse and keyboard."
        );
        return page(title, hint, vec![]);
    }
    let line = |step, name: String| {
        let (mark, mark_color, color) = match now.cmp(&step) {
            Ordering::Greater => ("✓", c.signal, c.muted),
            Ordering::Equal => ("●", c.accent, c.text),
            Ordering::Less => ("○", c.muted, c.muted),
        };
        row![
            text(mark).size(14).color(mark_color).width(16),
            text(name).size(14).color(color),
        ]
        .spacing(8)
        .into()
    };
    let steps = Column::with_children([
        line(
            Step::Connect,
            tr!("Mit dem Desktop verbinden", "Connect to the desktop"),
        ),
        line(
            Step::Read,
            tr!("Maus und Tastatur lesen", "Read mouse and keyboard"),
        ),
        line(
            Step::Control,
            tr!("Maus und Tastatur steuern", "Control mouse and keyboard"),
        ),
    ]);
    let mut body = column![
        page(
            title,
            tr!(
                "KDE fragt beim ersten Mal, ob Borderust das darf.",
                "The first time, KDE asks whether Borderust may do this."
            ),
            vec![],
        ),
        card(steps),
    ]
    .spacing(18);
    if slow {
        let tip = if now == Step::Connect {
            tr!(
                "KDE antwortet nicht. Meist hilft es, sich ab- und wieder anzumelden.",
                "KDE does not answer. Signing out and in again usually helps."
            )
        } else {
            tr!(
                "KDE wartet wohl auf deine Antwort. Das Fenster mit der Frage kann hinter \
                 anderen oder auf einem anderen Bildschirm liegen.",
                "KDE is probably waiting for your answer. The window with the question may be \
                 behind others or on another screen."
            )
        };
        let tip = text(tip).size(14).width(Length::Fill);
        body = body.push(
            container(tip)
                .padding(14)
                .style(style::framed(c.card, c.accent)),
        );
    }
    let again = tr!("Noch einmal fragen", "Ask again");
    body.push(buttons(vec![side_button(again, Command::Start)]))
        .into()
}

fn compare_code<'a>(peer: &str, code: &'a str) -> Element<'a, Message> {
    let c = style::colors();
    let digits = container(
        text(code)
            .size(52)
            .font(Font {
                weight: BOLD.weight,
                ..Font::MONOSPACE
            })
            .color(c.accent),
    )
    .center_x(Length::Fill)
    .padding(22)
    .style(style::framed(c.well, c.border));
    column![
        page(
            tr!("{peer} gefunden", "Found {peer}"),
            tr!(
                "Zeigen beide Rechner denselben Code?",
                "Do both computers show the same code?"
            ),
            vec![],
        ),
        digits,
        buttons(vec![
            main_button(tr!("Ja, gleich", "Yes, the same"), Command::SameCode(true)),
            side_button(tr!("Nein", "No"), Command::SameCode(false)),
        ]),
    ]
    .spacing(18)
    .into()
}

fn choose_edge<'a>(peer: &str) -> Element<'a, Message> {
    let c = style::colors();
    let side = |label: String, edge| {
        let button = button(text(label).size(15).font(BOLD).center().width(Length::Fill))
            .width(110)
            .padding([20, 8])
            .style(style::secondary);
        focus::press(button, Message::Send(Command::Edge(edge)))
    };
    let own = tr!("Dieser Rechner", "This computer");
    let own = container(text(own).size(14).font(BOLD))
        .center(Length::Fixed(140.0))
        .height(90)
        .style(style::framed(c.well, c.signal));
    let choice = column![
        side(tr!("Oben", "Above"), Edge::Top),
        row![
            side(tr!("Links", "Left"), Edge::Left),
            own,
            side(tr!("Rechts", "Right"), Edge::Right)
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        side(tr!("Unten", "Below"), Edge::Bottom),
    ]
    .spacing(12)
    .width(Length::Fill)
    .align_x(Alignment::Center);
    column![
        page(
            tr!("Wo steht {peer}?", "Where is {peer}?"),
            tr!(
                "Von diesem Bildschirm aus gesehen.",
                "As seen from this screen."
            ),
            vec![],
        ),
        choice,
    ]
    .spacing(24)
    .into()
}

/// Title, explanation and buttons.
fn page<'a>(
    title: String,
    explanation: String,
    choices: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let head = column![
        text(title).size(24).font(BOLD),
        text(explanation).size(14).color(style::colors().muted),
    ]
    .spacing(8);
    if choices.is_empty() {
        head.into()
    } else {
        column![head, buttons(choices)].spacing(22).into()
    }
}

fn buttons(choices: Vec<Element<'_, Message>>) -> Element<'_, Message> {
    row(choices).spacing(10).into()
}

fn main_button<'a>(label: String, command: Command) -> Element<'a, Message> {
    choice(label, command, style::primary)
}

fn side_button<'a>(label: String, command: Command) -> Element<'a, Message> {
    choice(label, command, style::secondary)
}

fn choice<'a>(
    label: String,
    command: Command,
    style: impl Fn(&Theme, button::Status) -> button::Style + 'a,
) -> Element<'a, Message> {
    let choice = button(text(label).size(14).font(BOLD).center().width(Length::Fill))
        .width(Length::Fill)
        .padding(11)
        .style(style);
    focus::press(choice, Message::Send(command))
}

pub fn small_button<'a>(label: String, message: Message) -> Element<'a, Message> {
    styled_button(label, message, style::secondary)
}

pub fn styled_button<'a>(
    label: String,
    message: Message,
    style: impl Fn(&Theme, button::Status) -> button::Style + 'a,
) -> Element<'a, Message> {
    let button = button(text(label).size(12).font(BOLD));
    focus::press(button.style(style).padding([5, 10]), message)
}

pub fn card(body: Column<'_, Message>) -> Element<'_, Message> {
    let c = style::colors();
    container(body.spacing(12).width(Length::Fill))
        .padding(14)
        .style(style::framed(c.card, c.border))
        .into()
}

pub fn section<'a>(title: String) -> Element<'a, Message> {
    text(title)
        .size(12)
        .font(BOLD)
        .color(style::colors().muted)
        .into()
}

#[cfg(test)]
mod tests {
    use std::{path::Path, time::Duration};

    use borderust_core::{config::Peer, identity::Identity, lang, share::Transfer};
    use iced::advanced::{
        renderer::Headless,
        widget::operation::{Operation, Outcome as After, focusable},
    };
    use iced_test::{
        Simulator,
        runtime::{UserInterface, user_interface},
        simulator,
    };
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use super::*;

    const PEER: &str = "wohnzimmer";

    fn window() -> (Window, UnboundedReceiver<Command>) {
        lang::set(borderust_core::config::Language::German);
        let (commands, commands_out) = unbounded_channel();
        (Window::new(commands, PathBuf::new()), commands_out)
    }

    fn show(window: &mut Window, status: Status) {
        let _ = window.update(Message::Status(status));
    }

    fn click(window: &mut Window, label: &str) {
        let size = iced::Size::new(crate::WINDOW_SIZE.width, 2000.0);
        let mut ui = Simulator::with_size(iced::Settings::default(), size, window.view());
        ui.click(label).unwrap();
        for message in ui.into_messages().collect::<Vec<_>>() {
            let _ = window.update(message);
        }
    }

    fn monitor(x: i32, y: i32, width: i32, height: i32) -> borderust_core::screen::Rect {
        borderust_core::screen::Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn fingerprint() -> Fingerprint {
        Identity::generate().unwrap().fingerprint()
    }

    fn computer(name: &str, edge: Edge) -> Computer {
        Computer {
            fingerprint: fingerprint(),
            name: name.into(),
            edge,
            state: LinkState::Linked,
            monitors: vec![monitor(0, 0, 1920, 1080)],
            latency: Some(Duration::from_micros(1400)),
            can_wake: true,
            transfer: None,
            version: None,
            phone: false,
        }
    }

    fn sharing(place: Place, computers: Vec<Computer>) -> Status {
        Status::Sharing(Overview {
            monitors: vec![monitor(0, 0, 2560, 1440), monitor(2560, 200, 1920, 1080)],
            place,
            typing: match place {
                Place::Away(who) => Some(who),
                _ => None,
            },
            computers,
            stay: false,
        })
    }

    /// The settings that belong to `computer`.
    fn known(computer: &Computer) -> Status {
        let peer = Peer {
            name: computer.name.clone(),
            fingerprint: computer.fingerprint,
            edge: computer.edge,
            address: "192.168.1.20:24850".parse().unwrap(),
            mac: None,
            feel: Feel::default(),
            phone: false,
            passage: None,
            shortcut: None,
            clipboard: true,
        };
        Status::Config(Box::new(Config {
            peers: vec![peer],
            ..Config::default()
        }))
    }

    fn away() -> Computer {
        Computer {
            state: LinkState::Waiting,
            monitors: vec![],
            latency: None,
            ..computer("laptop", Edge::Top)
        }
    }

    #[test]
    fn every_button_does_what_it_says() {
        let peer = || PEER.to_owned();
        let code = || Status::CompareCode {
            peer: peer(),
            code: "002 754".into(),
        };
        let edge = || Status::ChooseEdge { peer: peer() };
        let sleeping = away();
        let who = sleeping.fingerprint;
        let home = || sharing(Place::Home, vec![sleeping.clone()]);
        let failed = || Status::Failed("Kaputt".into());
        for (status, label, command) in [
            (code(), "Ja, gleich", Command::SameCode(true)),
            (code(), "Nein", Command::SameCode(false)),
            (edge(), "Oben", Command::Edge(Edge::Top)),
            (edge(), "Links", Command::Edge(Edge::Left)),
            (edge(), "Rechts", Command::Edge(Edge::Right)),
            (edge(), "Unten", Command::Edge(Edge::Bottom)),
            (home(), "Pausieren", Command::Pause),
            (home(), "Rechner hinzufügen", PAIR),
            (home(), "Aufwecken", Command::Wake(who)),
            (Status::Paused, "Fortsetzen", Command::Start),
            (failed(), "Erneut versuchen", Command::Start),
        ] {
            let (mut window, mut commands) = window();
            show(&mut window, status);
            click(&mut window, label);
            assert_eq!(commands.try_recv(), Ok(command), "{label}");
        }
    }

    #[test]
    fn the_tray_shows_the_state_and_pauses() {
        let (mut window, mut commands) = window();
        assert!(!window.state().can_pause);
        window.pause_or_resume();
        assert!(commands.try_recv().is_err());

        show(&mut window, sharing(Place::Home, vec![away()]));
        assert!(!window.state().connected);
        let computers = vec![computer(PEER, Edge::Left)];
        show(&mut window, sharing(Place::Home, computers));
        let state = window.state();
        assert!(state.connected && state.can_pause && !state.paused);
        assert_eq!(state.title, "Verbunden mit wohnzimmer");
        window.pause_or_resume();
        assert_eq!(commands.try_recv(), Ok(Command::Pause));

        show(&mut window, Status::Paused);
        assert!(window.state().paused && !window.state().connected);
        window.pause_or_resume();
        assert_eq!(commands.try_recv(), Ok(Command::Start));
    }

    #[test]
    fn updates_reach_every_computer() {
        let update = || {
            let mut update = Update::default();
            update.version = "99.0.0".into();
            update
        };
        // Asking for it here passes it on.
        let (mut window, mut commands) = window();
        let _ = window.update(Message::Install(update()));
        assert_eq!(commands.try_recv(), Ok(Command::UpdateOthers));

        // Being asked installs it without passing it on again.
        let (mut window, mut commands) = self::window();
        show(&mut window, Status::UpdateWanted);
        assert_eq!(window.updates, Updates::Checking);
        let _ = window.update(Message::Checked(true, Ok(Some(update()))));
        assert_eq!(window.updates, Updates::Loading(update()));
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn a_newer_version_elsewhere_starts_one_search() {
        let (mut window, _commands) = window();
        let mut computer = away();
        computer.state = LinkState::Outdated;
        computer.version = Some("0.0.1".into());
        show(&mut window, sharing(Place::Home, vec![computer.clone()]));
        assert_eq!(window.updates, Updates::Unknown);
        computer.version = Some("99.0.0".into());
        let status = sharing(Place::Home, vec![computer]);
        show(&mut window, status.clone());
        assert_eq!(window.updates, Updates::Checking);
        let _ = window.update(Message::Checked(true, Ok(None)));
        show(&mut window, status);
        assert_eq!(window.updates, Updates::None);
    }

    #[test]
    fn removing_asks_once_more() {
        let (mut window, mut commands) = window();
        let computer = computer(PEER, Edge::Left);
        let who = computer.fingerprint;
        show(&mut window, known(&computer));
        show(&mut window, sharing(Place::Home, vec![computer]));
        click(&mut window, "Anpassen");
        click(&mut window, "Entfernen");
        click(&mut window, "Behalten");
        click(&mut window, "Entfernen");
        assert!(commands.try_recv().is_err());
        click(&mut window, "Wirklich entfernen");
        assert_eq!(commands.try_recv(), Ok(Command::Remove(who)));
    }

    #[test]
    fn every_computer_has_its_own_feel() {
        let (mut window, mut commands) = window();
        let computer = computer(PEER, Edge::Left);
        let who = computer.fingerprint;
        show(&mut window, known(&computer));
        let feel = Feel {
            speed: 2.0,
            ..Feel::default()
        };
        let _ = window.update(Message::DraftFeel(who, feel));
        assert!(commands.try_recv().is_err());
        let _ = window.update(Message::SaveFeel(who));
        assert_eq!(commands.try_recv(), Ok(Command::Feel(who, feel)));
    }

    #[test]
    fn chosen_files_go_to_their_computer() {
        let (mut window, mut commands) = window();
        let who = computer(PEER, Edge::Left).fingerprint;
        let _ = window.update(Message::Chosen(who, Ok(vec![])));
        assert!(commands.try_recv().is_err());
        let files = vec![PathBuf::from("a.txt")];
        let _ = window.update(Message::Chosen(who, Ok(files.clone())));
        assert_eq!(commands.try_recv(), Ok(Command::SendFiles(who, files)));
    }

    #[test]
    fn only_an_older_computer_can_be_updated_from_here() {
        let (mut window, mut commands) = window();
        let mut old = away();
        old.state = LinkState::Outdated;
        old.version = Some("0.0.1".into());
        show(&mut window, sharing(Place::Home, vec![old]));
        click(&mut window, "Aktualisieren");
        assert_eq!(commands.try_recv(), Ok(Command::UpdateOthers));
    }

    #[test]
    fn a_shortcut_is_set_by_pressing_it() {
        use iced::keyboard::{
            Event, Location, Modifiers,
            key::{Code, Physical},
        };
        let press = || {
            Message::Key(Event::KeyPressed {
                key: Key::Named(Named::F9),
                modified_key: Key::Named(Named::F9),
                physical_key: Physical::Code(Code::F9),
                location: Location::Standard,
                modifiers: Modifiers::empty(),
                text: None,
                repeat: false,
            })
        };
        let (mut window, mut commands) = window();
        click(&mut window, "Einstellungen");
        let _ = window.update(press());
        assert!(commands.try_recv().is_err());
        click(&mut window, "Festlegen");
        let _ = window.update(press());
        let Ok(Command::Shortcut(Shortcut::Last, Some(keys))) = commands.try_recv() else {
            panic!("no shortcut");
        };
        assert_eq!(keys.label(), "F9");
        assert_eq!(window.recording, None);
    }

    #[test]
    fn the_keyboard_reaches_every_button() {
        let (mut window, mut commands) = window();
        show(&mut window, Status::Paused);
        let size = crate::WINDOW_SIZE;
        let new = <iced::Renderer as Headless>::new(Font::DEFAULT, 16.0.into(), None);
        let mut renderer = iced::futures::executor::block_on(new).unwrap();
        let cache = user_interface::Cache::default();
        let mut ui = UserInterface::build(window.view(), size, cache, &mut renderer);
        let mut messages = vec![];
        let mut enter = |ui: &mut UserInterface<'_, Message, Theme, _>, renderer: &mut _| {
            let events: Vec<_> = iced_test::simulator::tap_key(Named::Enter, None).collect();
            let clipboard = &mut iced::advanced::clipboard::Null;
            let cursor = iced::mouse::Cursor::Unavailable;
            let _ = ui.update(&events, cursor, renderer, clipboard, &mut messages);
        };
        // Nothing has the focus yet.
        enter(&mut ui, &mut renderer);
        // The first button leads to the settings.
        for _ in 0..2 {
            let mut next: Option<Box<dyn Operation>> = Some(Box::new(focusable::focus_next()));
            while let Some(mut operation) = next.take() {
                ui.operate(&renderer, operation.as_mut());
                if let After::Chain(more) = operation.finish() {
                    next = Some(more);
                }
            }
        }
        enter(&mut ui, &mut renderer);
        drop(ui);
        for message in messages {
            let _ = window.update(message);
        }
        assert_eq!(commands.try_recv(), Ok(Command::Start));
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn a_started_pairing_can_be_cancelled() {
        let (mut window, mut commands) = window();
        show(&mut window, Status::Searching);
        assert!(simulator(window.view()).click("Abbrechen").is_err());
        show(&mut window, known(&computer(PEER, Edge::Left)));
        click(&mut window, "Abbrechen");
        assert_eq!(commands.try_recv(), Ok(Command::Start));
    }

    #[test]
    fn the_self_test_starts_with_its_page() {
        let (mut window, mut commands) = window();
        click(&mut window, "Einstellungen");
        click(&mut window, "Programm");
        click(&mut window, "Prüfen");
        assert_eq!(commands.try_recv(), Ok(Command::Check));
        simulator(window.view()).find("Prüfung läuft …").unwrap();
        show(
            &mut window,
            Status::Checked(vec![Check {
                outcome: Outcome::Bad,
                title: "Netzwerk".into(),
                detail: "Kein Kabel".into(),
                help: None,
            }]),
        );
        simulator(window.view()).find("Kein Kabel").unwrap();
        click(&mut window, "Diagnose kopieren");
        simulator(window.view()).find("Kopiert").unwrap();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_slow_desktop_gets_an_explanation() {
        const TIP: &str = "KDE antwortet nicht. Meist hilft es, sich ab- und wieder anzumelden.";
        let (mut window, mut commands) = window();
        let step = Step::Connect;
        show(&mut window, Status::Preparing { step, slow: false });
        assert!(simulator(window.view()).find(TIP).is_err());
        show(&mut window, Status::Preparing { step, slow: true });
        simulator(window.view()).find(TIP).unwrap();
        click(&mut window, "Noch einmal fragen");
        assert_eq!(commands.try_recv(), Ok(Command::Start));
    }

    #[test]
    fn a_typed_address_is_used() {
        let (mut window, mut commands) = window();
        let _ = window.update(Message::Address("192.168.1".into()));
        let _ = window.update(Message::Connect);
        assert!(window.bad_address && commands.try_recv().is_err());

        for (typed, expected) in [
            (" 192.168.1.20 ", "192.168.1.20:24850"),
            ("192.168.1.20:5000", "192.168.1.20:5000"),
        ] {
            let _ = window.update(Message::Address(typed.into()));
            let _ = window.update(Message::Connect);
            let address = Some(expected.parse().unwrap());
            assert_eq!(commands.try_recv(), Ok(Command::Pair { address }));
        }
    }

    /// Draws the pictures for the README into the folder `BORDERUST_PICTURES`,
    /// in the language `BORDERUST_LANGUAGE`.
    #[test]
    #[ignore = "writes files"]
    fn pictures() {
        let folder = std::env::var("BORDERUST_PICTURES").unwrap();
        let german = std::env::var("BORDERUST_LANGUAGE").is_ok_and(|l| l == "de");
        let peer = || PEER.to_owned();
        let one = || vec![computer(PEER, Edge::Right)];
        let on = |place: fn(Fingerprint) -> Place, computers: Vec<Computer>| {
            sharing(place(computers[0].fingerprint), computers)
        };
        let three = || {
            vec![
                computer(PEER, Edge::Right),
                away(),
                computer("werkstatt", Edge::Left),
            ]
        };
        let with_phone = || {
            let phone = Computer {
                phone: true,
                monitors: vec![],
                can_wake: false,
                ..computer("Pixel 9", Edge::Left)
            };
            vec![computer(PEER, Edge::Right), phone]
        };
        let check = |outcome, title: &str, detail: &str| Check {
            outcome,
            title: title.into(),
            detail: detail.into(),
            help: None,
        };
        let outdated = Computer {
            state: LinkState::Outdated,
            version: Some("99.0.0".into()),
            ..away()
        };
        let receiving = Computer {
            transfer: Some(Transfer {
                sending: false,
                done: 1_300_000_000,
                total: 3_400_000_000,
            }),
            ..computer(PEER, Edge::Right)
        };
        let checks = vec![
            check(Outcome::Good, PEER, "Verbunden, 1 ms."),
            Check {
                help: Some(Help::Command("sudo ufw allow 24850/udp".into())),
                ..check(Outcome::Bad, "laptop", "Nicht gefunden.")
            },
        ];
        for (name, look, accent, page, status) in [
            ("search", "", "", Page::Main, Status::Searching),
            (
                "code",
                "",
                "",
                Page::Main,
                Status::CompareCode {
                    peer: peer(),
                    code: "002 754".into(),
                },
            ),
            (
                "side",
                "",
                "",
                Page::Main,
                Status::ChooseEdge { peer: peer() },
            ),
            (
                "preparing",
                "",
                "",
                Page::Main,
                Status::Preparing {
                    step: Step::Read,
                    slow: true,
                },
            ),
            ("home", "", "", Page::Main, sharing(Place::Home, one())),
            ("away", "light", "", Page::Main, on(Place::Away, three())),
            (
                "outdated",
                "",
                "",
                Page::Main,
                sharing(Place::Home, vec![outdated]),
            ),
            (
                "transfer",
                "",
                "",
                Page::Main,
                sharing(Place::Home, vec![receiving]),
            ),
            ("between", "", "", Page::Main, sharing(Place::Home, one())),
            ("adjust", "", "", Page::Main, sharing(Place::Home, three())),
            ("settings", "", "", Page::Settings, Status::Paused),
            ("settings-sharing", "", "", Page::Settings, Status::Paused),
            ("settings-program", "", "", Page::Settings, Status::Paused),
            (
                "settings-paper",
                "paper",
                "",
                Page::Settings,
                Status::Paused,
            ),
            (
                "midnight",
                "midnight",
                "blue",
                Page::Main,
                on(Place::Visited, three()),
            ),
            (
                "phone",
                "",
                "",
                Page::Main,
                sharing(Place::Home, with_phone()),
            ),
            ("check", "github", "", Page::Check, Status::Checked(checks)),
        ] {
            let (mut window, _commands) = window();
            lang::set(if german {
                borderust_core::config::Language::German
            } else {
                borderust_core::config::Language::English
            });
            let mut config = Config::default();
            config.settings.look = look.into();
            config.settings.accent = accent.into();
            show(&mut window, Status::Config(config.into()));
            show(&mut window, status);
            window.page = page;
            window.area = match name {
                "settings-paper" => Area::Looks,
                "settings-sharing" => Area::Sharing,
                "settings-program" => Area::Program,
                _ => Area::Switching,
            };
            if name == "between" {
                let plan = &mut window.config.plan;
                let Status::Sharing(overview) = &window.status else {
                    unreachable!()
                };
                let (own, peer) = (&overview.monitors, &overview.computers[0]);
                plan.place(None, own, Edge::Right, None);
                let who = Some(peer.fingerprint);
                plan.place(who, &peer.monitors, Edge::Right, Some(&own[0]));
            }
            if name == "adjust" {
                let Status::Sharing(overview) = &window.status else {
                    unreachable!()
                };
                let first = overview.computers[0].clone();
                show(&mut window, known(&first));
                window.open = Some(first.fingerprint);
            }
            let view = window.view();
            let mut ui = Simulator::with_size(iced::Settings::default(), crate::WINDOW_SIZE, view);
            let picture = ui.snapshot(&style::theme()).unwrap();
            let path = Path::new(&folder).join(name);
            assert!(picture.matches_image(path).unwrap());
        }
    }
}
