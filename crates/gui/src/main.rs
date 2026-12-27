#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod computer;
mod desk;
mod focus;
mod frame;
mod keys;
mod settings;
mod shell;
mod style;
mod window;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use borderust_core::{
    VERSION,
    session::{self, Command, DEFAULT_PORT, Folders, Session, Status},
    tr,
    update::Next,
};
use clap::Parser;
use iced::{
    Element, Size, Subscription, Task,
    futures::stream,
    window::{Id, icon},
};
use shell::{Tray, Wish};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use window::{Message, Window};

const WINDOW_SIZE: Size = Size::new(540.0, 660.0);
const SMALLEST_WINDOW: Size = Size::new(460.0, 520.0);
const ICON: &[u8] = include_bytes!("../assets/icon.rgba");
const ICON_SIZE: u32 = 64;
const QUIT_TIMEOUT: Duration = Duration::from_secs(2);

/// One mouse for Windows and Linux.
#[derive(Parser)]
#[command(version = VERSION)]
struct Options {
    /// Folder for the key and the settings
    #[arg(long)]
    config_dir: Option<PathBuf>,
    /// UDP port of this computer
    #[arg(long, default_value_t = DEFAULT_PORT)]
    port: u16,
    /// Start in the tray, without a window
    #[arg(long)]
    hidden: bool,
}

/// Where this user's programs keep their settings, and where they keep what
/// may be deleted.
#[cfg(windows)]
fn user_dirs() -> Option<(PathBuf, PathBuf)> {
    Some((std::env::var_os("APPDATA")?.into(), std::env::temp_dir()))
}

#[cfg(target_os = "linux")]
fn user_dirs() -> Option<(PathBuf, PathBuf)> {
    use borderust_core::desktop_entry::user_dir;
    Some((
        user_dir("XDG_CONFIG_HOME", ".config")?,
        user_dir("XDG_CACHE_HOME", ".cache")?,
    ))
}

fn main() -> Result<()> {
    let options = Options::parse();
    let (config, cache) = match options.config_dir {
        Some(dir) => (dir.clone(), dir.join("cache")),
        None => {
            let (config, cache) =
                user_dirs().context("no home folder found, please pass --config-dir")?;
            (config.join("borderust"), cache.join("borderust"))
        }
    };
    let (wishes, wishes_out) = unbounded_channel();
    if !shell::is_first(options.port, &wishes) {
        return Ok(());
    }
    borderust_core::journal::watch_crashes(config.join("crash.txt"));
    // KDE needs it for the picture of the window, for its questions and for the
    // keyboard shortcut. Builds from the source code leave the menu alone.
    #[cfg(target_os = "linux")]
    if !cfg!(debug_assertions)
        && let Err(error) = borderust_core::desktop_entry::install()
            .and_then(|()| borderust_core::autostart::refresh())
    {
        borderust_core::journal::note(format!("{error:#}"));
    }
    let folders = Folders {
        config,
        received: cache.join("received"),
        downloads: borderust_core::files::downloads(),
    };
    let Session {
        commands,
        status,
        thread: session,
    } = session::start(folders, options.port)?;
    let quit = commands.clone();
    let next = Arc::new(Mutex::new(None));

    // iced may only borrow what the program starts with.
    let once = Mutex::new(Some((status, wishes_out)));
    let boot = {
        let next = next.clone();
        move || {
            let (status, wishes_out) = once
                .lock()
                .ok()
                .and_then(|mut once| once.take())
                .expect("starts only once");
            let app = App {
                window: Window::new(commands.clone(), cache.join("update")),
                open: None,
                hold: frame::Hold::default(),
                tray: Tray::new(wishes.clone(), options.hidden),
                shown: shell::State::default(),
                next: next.clone(),
            };
            if !cfg!(debug_assertions) {
                shell::remind_of_updates(wishes.clone());
            }
            app.start(options.hidden, status, wishes_out)
        }
    };
    let result = iced::daemon(boot, App::update, App::view)
        .title("Borderust")
        .theme(|_: &App, _: Id| style::theme())
        .subscription(App::subscription)
        .run();

    // Gives the mouse back and tells the peers before the program ends.
    let _ = quit.send(Command::Quit);
    wait_for(&session);
    if let Some(next) = next.lock().ok().and_then(|mut next| next.take()) {
        next.start()?;
    }
    result.with_context(|| {
        tr!(
            "Das Fenster lässt sich nicht öffnen",
            "Cannot open the window"
        )
    })
}

fn wait_for(session: &JoinHandle<()>) {
    let started = Instant::now();
    while !session.is_finished() && started.elapsed() < QUIT_TIMEOUT {
        thread::sleep(Duration::from_millis(20));
    }
}

/// The window comes and goes, the program stays.
struct App {
    window: Window,
    open: Option<Id>,
    hold: frame::Hold,
    /// Missing on desktops without a tray. Then closing the window ends the
    /// program.
    tray: Option<Tray>,
    /// What the tray shows.
    shown: shell::State,
    /// What to start once this program has ended.
    next: Arc<Mutex<Option<Next>>>,
}

#[derive(Debug, Clone)]
enum Event {
    Window(Message),
    Wish(Wish),
    Closed(Id),
    Resized(Id),
    Maximized(bool),
    Opened,
}

/// Everything that comes out of `receiver`.
fn listen<T: Send + 'static>(receiver: UnboundedReceiver<T>, event: fn(T) -> Event) -> Task<Event> {
    let items = stream::unfold(receiver, async |mut receiver| {
        let item = receiver.recv().await?;
        Some((item, receiver))
    });
    Task::run(items, event)
}

impl App {
    fn start(
        mut self,
        hidden: bool,
        status: UnboundedReceiver<Status>,
        wishes: UnboundedReceiver<Wish>,
    ) -> (Self, Task<Event>) {
        let mut tasks = vec![
            listen(status, |status| Event::Window(Message::Status(status))),
            listen(wishes, Event::Wish),
        ];
        if !hidden || self.tray.is_none() {
            tasks.push(self.show());
        }
        (self, Task::batch(tasks))
    }

    fn show(&mut self) -> Task<Event> {
        if let Some(id) = self.open {
            return Task::batch([
                iced::window::minimize(id, false),
                iced::window::gain_focus(id),
            ]);
        }
        let (id, task) = iced::window::open(iced::window::Settings {
            size: WINDOW_SIZE,
            min_size: Some(SMALLEST_WINDOW),
            // The window draws its own title bar.
            decorations: false,
            // Wayland finds the picture in the desktop entry of this name.
            #[cfg(target_os = "linux")]
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: borderust_core::desktop_entry::ID.into(),
                ..Default::default()
            },
            icon: icon::from_rgba(ICON.to_vec(), ICON_SIZE, ICON_SIZE).ok(),
            ..iced::window::Settings::default()
        });
        self.open = Some(id);
        self.window.go_home();
        task.map(|_| Event::Opened)
    }

    fn update(&mut self, event: Event) -> Task<Event> {
        match event {
            Event::Opened => Task::none(),
            Event::Resized(id) => iced::window::is_maximized(id).map(Event::Maximized),
            Event::Maximized(maximized) => {
                self.window.maximized = maximized;
                Task::none()
            }
            Event::Window(Message::Frame(action)) => self.open.map_or_else(Task::none, |id| {
                use frame::Action;
                if self.hold.update(action) {
                    return iced::window::drag(id);
                }
                match action {
                    Action::Press | Action::Move(_) | Action::LetGo => Task::none(),
                    Action::Resize(direction) => iced::window::drag_resize(id, direction),
                    Action::Minimize => iced::window::minimize(id, true),
                    Action::Maximize => iced::window::toggle_maximize(id),
                    Action::Close => iced::window::close(id),
                }
            }),
            Event::Wish(Wish::Show) => self.show(),
            Event::Wish(Wish::Pause) => {
                self.window.pause_or_resume();
                Task::none()
            }
            Event::Wish(Wish::Quit) => iced::exit(),
            Event::Wish(Wish::Update) => self.window.look_for_update(true).map(Event::Window),
            Event::Closed(id) => {
                if self.open == Some(id) {
                    self.open = None;
                }
                if self.tray.is_none() {
                    return iced::exit();
                }
                Task::none()
            }
            Event::Window(Message::Prepared(Ok(next))) => {
                if let Ok(mut place) = self.next.lock() {
                    *place = Some(next);
                }
                iced::exit()
            }
            Event::Window(message) => {
                // The language is part of the settings.
                let is_config = matches!(message, Message::Status(Status::Config(_)));
                let task = self.window.update(message);
                let state = self.window.state();
                if let Some(tray) = &self.tray
                    && (is_config || state != self.shown)
                {
                    tray.show(state.clone());
                    self.shown = state;
                }
                task.map(Event::Window)
            }
        }
    }

    fn subscription(_: &Self) -> Subscription<Event> {
        Subscription::batch([
            iced::window::close_events().map(Event::Closed),
            iced::window::resize_events().map(|(id, _)| Event::Resized(id)),
            iced::keyboard::listen().map(|event| Event::Window(Message::Key(event))),
        ])
    }

    fn view(&self, _: Id) -> Element<'_, Event> {
        self.window.view().map(Event::Window)
    }
}
