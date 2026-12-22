//! What surrounds the window: the tray icon and a single running program.

use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    thread,
    time::Duration,
};

use tokio::sync::mpsc::UnboundedSender;

pub use tray::Tray;

/// What the user wants from outside the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Show,
    Quit,
    /// Now and then it is time to look for updates.
    Update,
}

const SHOW: &[u8; 14] = b"borderust-show";
const PATIENCE: Duration = Duration::from_secs(1);
const UPDATE_INTERVAL: Duration = Duration::from_hours(6);

/// False if the program is already running. That one then shows its window.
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
        // Something else may use the port.
        return !told.unwrap_or(false);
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

#[cfg(target_os = "linux")]
mod tray {
    use borderust_core::{desktop_entry, tr};
    use ksni::{
        Icon, MenuItem,
        blocking::{Handle, TrayMethods},
        menu::StandardItem,
    };
    use tokio::sync::mpsc::UnboundedSender;

    use super::Wish;
    use crate::{ICON, ICON_SIZE};

    struct Item(UnboundedSender<Wish>);

    impl Item {
        fn wish(&self, wish: Wish) {
            let _ = self.0.send(wish);
        }

        fn entry(label: String, wish: Wish) -> MenuItem<Self> {
            StandardItem {
                label,
                activate: Box::new(move |item: &mut Self| item.wish(wish)),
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
            let mut data = ICON.to_vec();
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

        fn activate(&mut self, _: i32, _: i32) {
            self.wish(Wish::Show);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            vec![
                Self::entry(tr!("Öffnen", "Open"), Wish::Show),
                Self::entry(tr!("Beenden", "Quit"), Wish::Quit),
            ]
        }
    }

    pub struct Tray(Handle<Item>);

    impl Tray {
        /// Nothing on a desktop without a tray. Right after signing in, the
        /// desktop may still be busy starting it (`wait`).
        pub fn new(wishes: UnboundedSender<Wish>, wait: bool) -> Option<Self> {
            let item = Item(wishes).assume_sni_available(wait);
            item.spawn().ok().map(Self)
        }

        /// After the language has changed.
        pub fn refresh(&self) {
            self.0.update(|_| ());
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

    use super::Wish;
    use crate::{ICON, ICON_SIZE};

    pub struct Tray {
        show: MenuItem,
        quit: MenuItem,
        _icon: TrayIcon,
    }

    impl Tray {
        pub fn new(wishes: UnboundedSender<Wish>, _wait: bool) -> Option<Self> {
            let show = MenuItem::new(open_label(), true, None);
            let quit = MenuItem::new(quit_label(), true, None);
            let menu = Menu::with_items(&[&show, &quit]).ok()?;
            let icon = TrayIconBuilder::new()
                .with_tooltip("Borderust")
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .with_icon(Icon::from_rgba(ICON.to_vec(), ICON_SIZE, ICON_SIZE).ok()?)
                .build()
                .ok()?;

            let (show_id, quit_id) = (show.id().clone(), quit.id().clone());
            let clicks = wishes.clone();
            MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
                let wish = if event.id == show_id {
                    Wish::Show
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
                show,
                quit,
                _icon: icon,
            })
        }

        /// After the language has changed.
        pub fn refresh(&self) {
            self.show.set_text(open_label());
            self.quit.set_text(quit_label());
        }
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
        assert!(!is_first(port, &wishes));
        assert_eq!(heard.blocking_recv(), Some(Wish::Show));
    }
}
