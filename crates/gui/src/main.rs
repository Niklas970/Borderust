#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desk;
mod style;
mod window;

use std::{
    path::PathBuf,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use borderust_core::session::{self, Command, DEFAULT_PORT, Session};
use clap::Parser;
use iced::{Size, Task, futures::stream, window::icon};
use window::{Message, Window};

const WINDOW_SIZE: Size = Size::new(440.0, 480.0);
const ICON: &[u8] = include_bytes!("../assets/icon.rgba");
const ICON_SIZE: u32 = 64;
/// Test builds carry a fourth part that counts the changes since the release.
const VERSION: &str = match option_env!("BORDERUST_BUILD_NAME") {
    Some(name) => name,
    None => env!("CARGO_PKG_VERSION"),
};
const QUIT_TIMEOUT: Duration = Duration::from_secs(2);

/// Eine Maus für Windows und Linux.
#[derive(Parser)]
#[command(version = VERSION)]
struct Options {
    /// Ordner für Schlüssel und Einstellungen
    #[arg(long)]
    config_dir: Option<PathBuf>,
    /// UDP-Port dieses Rechners
    #[arg(long, default_value_t = DEFAULT_PORT)]
    port: u16,
}

/// Where programs of the user keep their settings.
fn settings_dir() -> Option<PathBuf> {
    let absolute = |name| {
        let path = PathBuf::from(std::env::var_os(name)?);
        path.is_absolute().then_some(path)
    };
    if cfg!(windows) {
        return absolute("APPDATA");
    }
    absolute("XDG_CONFIG_HOME").or_else(|| Some(absolute("HOME")?.join(".config")))
}

fn main() -> Result<()> {
    let options = Options::parse();
    let dir = match options.config_dir {
        Some(dir) => dir,
        None => settings_dir()
            .context("Kein Konfigurationsordner gefunden, bitte --config-dir angeben")?
            .join("borderust"),
    };
    let Session {
        commands,
        status,
        thread: session,
    } = session::start(dir, options.port)?;
    let quit = commands.clone();
    // iced may only borrow what the window starts with.
    let status = Mutex::new(Some(status));
    let boot = move || {
        let receiver = status.lock().ok().and_then(|mut status| status.take());
        let changes = stream::unfold(receiver, async |receiver| {
            let mut receiver = receiver?;
            let status = receiver.recv().await?;
            Some((Message::Status(status), Some(receiver)))
        });
        (Window::new(commands.clone()), Task::stream(changes))
    };
    let result = iced::application(boot, Window::update, Window::view)
        .title("Borderust")
        .theme(|_: &Window| style::theme())
        .settings(iced::Settings {
            // Wayland finds the matching desktop entry by this name.
            id: Some("borderust".into()),
            ..iced::Settings::default()
        })
        .window(iced::window::Settings {
            size: WINDOW_SIZE,
            resizable: false,
            icon: icon::from_rgba(ICON.to_vec(), ICON_SIZE, ICON_SIZE).ok(),
            ..iced::window::Settings::default()
        })
        .run();

    // Gives the mouse back and tells the peer before the program ends.
    let _ = quit.send(Command::Quit);
    let started = Instant::now();
    while !session.is_finished() && started.elapsed() < QUIT_TIMEOUT {
        thread::sleep(Duration::from_millis(20));
    }
    result.context("Das Fenster lässt sich nicht öffnen")
}
