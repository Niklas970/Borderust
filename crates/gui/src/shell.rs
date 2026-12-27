//! What surrounds the window: the tray icon and a single running program.

use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    thread,
    time::Duration,
};

use borderust_core::tr;
use tokio::sync::mpsc::UnboundedSender;

use crate::ICON;

pub use tray::Tray;

/// What the user wants from outside the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Show,
    /// Stops sharing, or goes on with it.
    Pause,
    Quit,
    /// Now and then it is time to look for updates.
    Update,
}

/// What the tray icon shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub title: String,
    /// The icon has colours only while a computer is connected.
    pub connected: bool,
    pub paused: bool,
    /// There is something to pause or to go on with.
    pub can_pause: bool,
}

impl State {
    fn pause_label(&self) -> String {
        if self.paused {
            tr!("Fortsetzen", "Resume")
        } else {
            tr!("Pausieren", "Pause")
        }
    }

    /// The pixels of the icon.
    fn icon(&self) -> Vec<u8> {
        let mut data = ICON.to_vec();
        if !self.connected {
            for [red, green, blue, _] in data.as_chunks_mut::<4>().0 {
                let grey = (u16::from(*red) + u16::from(*green) + u16::from(*blue)) / 3;
                let grey = u8::try_from(grey).unwrap_or(u8::MAX);
                [*red, *green, *blue] = [grey; 3];
            }
        }
        data
    }
}

const SHOW: &[u8; 14] = b"borderust-show";
const PATIENCE: Duration = Duration::from_secs(1);
const UPDATE_INTERVAL: Duration = Duration::from_hours(6);

/// False if the program is already running. That one then shows its window.
/// Another version gives way to this one instead.
pub fn is_first(port: u16, wishes: &UnboundedSender<Wish>) -> bool {
    // The mouse uses the same number, but over UDP.
    let address = (Ipv4Addr::LOCALHOST, port);
    let Ok(listener) = TcpListener::bind(address) else {
        let told = TcpStream::connect(address).and_then(|mut other| {
            other.set_read_timeout(Some(PATIENCE))?;
            other.write_all(SHOW)?;
            let mut answer = [0; SHOW.len()];
            other.read_exact(&mut answer)?;
            Ok(answer == *SHOW)
        });
        if !told.unwrap_or(false) {
            // Something else uses the port.
            return true;
        }
        #[cfg(target_os = "linux")]
        if other_version::stop(port) {
            return is_first(port, wishes);
        }
        return false;
    };
    let wishes = wishes.clone();
    thread::spawn(move || {
        for mut other in listener.incoming().flatten() {
            let mut asked = [0; SHOW.len()];
            let _ = other.set_read_timeout(Some(PATIENCE));
            if other.read_exact(&mut asked).is_ok() && asked == *SHOW {
                let _ = other.write_all(SHOW);
                let _ = wishes.send(Wish::Show);
            }
        }
    });
    true
}

pub fn remind_of_updates(wishes: UnboundedSender<Wish>) {
    thread::spawn(move || {
        while wishes.send(Wish::Update).is_ok() {
            thread::sleep(UPDATE_INTERVAL);
        }
    });
}

/// On Linux the bare program can run from any folder, so an old version may
/// still be running when a new one starts. The Windows setup takes care of that.
#[cfg(target_os = "linux")]
mod other_version {
    use std::{
        fs,
        net::{Ipv4Addr, TcpListener},
        path::{Path, PathBuf},
        process::Command,
        thread,
        time::Duration,
    };

    /// Stops the program that listens on the port, if it is a different file
    /// than this one. True once the port is free.
    pub fn stop(port: u16) -> bool {
        let Some(process) = listener(port) else {
            return false;
        };
        if same_program(&process.join("exe")).unwrap_or(true) {
            return false;
        }
        let Some(id) = process.file_name() else {
            return false;
        };
        if !Command::new("kill")
            .arg(id)
            .status()
            .is_ok_and(|s| s.success())
        {
            return false;
        }
        (0..30).any(|_| {
            thread::sleep(Duration::from_millis(100));
            TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
        })
    }

    /// The folder in `/proc` of the process that listens on the port. Only
    /// finds processes of this user.
    pub fn listener(port: u16) -> Option<PathBuf> {
        let table = fs::read_to_string("/proc/net/tcp").ok()?;
        let address = format!("{:08X}:{port:04X}", u32::from_ne_bytes([127, 0, 0, 1]));
        let socket = table.lines().find_map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            // 0A: listening
            let found = *fields.get(1)? == address && *fields.get(3)? == "0A";
            found.then(|| format!("socket:[{}]", fields.get(9).unwrap_or(&"")))
        })?;
        fs::read_dir("/proc").ok()?.flatten().find_map(|process| {
            // Leaves out names such as `self`.
            process.file_name().to_str()?.parse::<u32>().ok()?;
            let files = fs::read_dir(process.path().join("fd")).ok()?;
            files
                .flatten()
                .any(|file| fs::read_link(file.path()).is_ok_and(|to| to == Path::new(&socket)))
                .then(|| process.path())
        })
    }

    /// Reads the files, because an old one may be replaced or deleted.
    fn same_program(other: &Path) -> std::io::Result<bool> {
        let own = Path::new("/proc/self/exe");
        Ok(fs::metadata(own)?.len() == fs::metadata(other)?.len()
            && fs::read(own)? == fs::read(other)?)
    }
}

#[cfg(target_os = "linux")]
mod tray {
    use borderust_core::{desktop_entry, tr};
    use ksni::{
        Icon, MenuItem, ToolTip,
        blocking::{Handle, TrayMethods},
        menu::StandardItem,
    };
    use tokio::sync::mpsc::UnboundedSender;

    use super::{State, Wish};
    use crate::ICON_SIZE;

    struct Item {
        wishes: UnboundedSender<Wish>,
        state: State,
    }

    impl Item {
        fn wish(&self, wish: Wish) {
            let _ = self.wishes.send(wish);
        }

        fn entry(label: String, wish: Wish) -> MenuItem<Self> {
            StandardItem {
                label,
                activate: Box::new(move |item: &mut Self, _| item.wish(wish)),
                ..StandardItem::default()
            }
            .into()
        }
    }

    impl ksni::Tray for Item {
        fn id(&self) -> String {
            desktop_entry::ID.into()
        }

        fn title(&self) -> String {
            "Borderust".into()
        }

        fn icon_pixmap(&self) -> Vec<Icon> {
            // It wants the opacity first.
            let mut data = self.state.icon();
            for pixel in data.as_chunks_mut::<4>().0 {
                pixel.rotate_right(1);
            }
            let (width, height) = (ICON_SIZE.cast_signed(), ICON_SIZE.cast_signed());
            vec![Icon {
                width,
                height,
                data,
            }]
        }

        fn tool_tip(&self) -> ToolTip {
            ToolTip {
                title: "Borderust".into(),
                description: self.state.title.clone(),
                ..ToolTip::default()
            }
        }

        fn activate(&mut self, _: i32, _: i32, _: Option<String>) {
            self.wish(Wish::Show);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let state = StandardItem {
                label: self.state.title.clone(),
                enabled: false,
                ..StandardItem::default()
            };
            let pause = StandardItem {
                label: self.state.pause_label(),
                enabled: self.state.can_pause,
                activate: Box::new(|item: &mut Self, _| item.wish(Wish::Pause)),
                ..StandardItem::default()
            };
            vec![
                state.into(),
                MenuItem::Separator,
                Self::entry(tr!("Öffnen", "Open"), Wish::Show),
                pause.into(),
                Self::entry(tr!("Beenden", "Quit"), Wish::Quit),
            ]
        }
    }

    pub struct Tray(Handle<Item>);

    impl Tray {
        /// Nothing on a desktop without a tray. Right after signing in, the
        /// desktop may still be busy starting it (`wait`).
        pub fn new(wishes: UnboundedSender<Wish>, wait: bool) -> Option<Self> {
            let state = State::default();
            let item = Item { wishes, state }.assume_sni_available(wait);
            item.spawn().ok().map(Self)
        }

        /// Also needed after the language has changed.
        pub fn show(&self, state: State) {
            self.0.update(|item| item.state = state);
        }
    }
}

#[cfg(windows)]
mod tray {
    use std::sync::Arc;

    use borderust_core::tr;
    use tokio::sync::mpsc::UnboundedSender;
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem},
    };

    use super::{State, Wish};
    use crate::ICON_SIZE;

    pub struct Tray {
        title: MenuItem,
        show: MenuItem,
        pause: MenuItem,
        quit: MenuItem,
        icon: TrayIcon,
    }

    impl Tray {
        pub fn new(wishes: UnboundedSender<Wish>, _wait: bool) -> Option<Self> {
            let state = State::default();
            let title = MenuItem::new("Borderust", false, None);
            let show = MenuItem::new(open_label(), true, None);
            let pause = MenuItem::new(state.pause_label(), false, None);
            let quit = MenuItem::new(quit_label(), true, None);
            let menu = Menu::with_items(&[&title, &show, &pause, &quit]).ok()?;
            let tray = TrayIconBuilder::new()
                .with_tooltip("Borderust")
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .with_icon(icon(&state)?)
                .build()
                .ok()?;

            let (show_id, quit_id) = (show.id().clone(), quit.id().clone());
            let pause_id = pause.id().clone();
            let clicks = wishes.clone();
            MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
                let wish = if event.id == show_id {
                    Wish::Show
                } else if event.id == pause_id {
                    Wish::Pause
                } else if event.id == quit_id {
                    Wish::Quit
                } else {
                    return;
                };
                let _ = wishes.send(wish);
            })));
            TrayIconEvent::set_event_handler(Some(move |event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    let _ = clicks.send(Wish::Show);
                }
            }));
            Some(Self {
                title,
                show,
                pause,
                quit,
                icon: tray,
            })
        }

        /// Also needed after the language has changed.
        pub fn show(&self, state: State) {
            self.title.set_text(&state.title);
            self.pause.set_text(state.pause_label());
            self.pause.set_enabled(state.can_pause);
            // The old picture stays if this fails.
            let _ = self.icon.set_icon(icon(&state));
            let _ = self
                .icon
                .set_tooltip(Some(format!("Borderust: {}", state.title)));
            self.show.set_text(open_label());
            self.quit.set_text(quit_label());
        }
    }

    fn icon(state: &State) -> Option<Icon> {
        Icon::from_rgba(state.icon(), ICON_SIZE, ICON_SIZE).ok()
    }

    fn open_label() -> String {
        tr!("Öffnen", "Open")
    }

    fn quit_label() -> String {
        tr!("Beenden", "Quit")
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc::unbounded_channel;

    use super::*;

    #[test]
    fn the_second_start_shows_the_first() {
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let (wishes, mut heard) = unbounded_channel();
        assert!(is_first(port, &wishes));
        #[cfg(target_os = "linux")]
        assert_eq!(
            other_version::listener(port),
            Some(format!("/proc/{}", std::process::id()).into())
        );
        assert!(!is_first(port, &wishes));
        assert_eq!(heard.blocking_recv(), Some(Wish::Show));
    }
}
