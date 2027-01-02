//! Access to the real mouse and keyboard, one implementation per operating
//! system.

#[cfg(not(target_os = "android"))]
use std::path::Path;
use std::time::Duration;

#[cfg(not(target_os = "android"))]
use anyhow::Result;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::{
    config::{Config, HoldKey},
    identity::Fingerprint,
    keys::Combination,
    plan::Way,
    protocol::{Button, Key},
    screen::{Point, Rect, Screen},
};

#[cfg(not(target_os = "android"))]
use crate::keys::Held;

#[cfg(target_os = "linux")]
mod portal;
#[cfg(windows)]
mod windows;

/// What [`open`] is waiting for. The desktop on Linux takes them in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Connect,
    /// The user may have to allow reading mouse and keyboard.
    Read,
    /// The user may have to allow imitating them.
    Control,
}

/// Whether the keyboard can type on another computer than the one with the
/// mouse. Linux desktops only hand out both together.
pub const SPLITS: bool = cfg!(windows);

/// Where the keyboard goes, seen from the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keyboard {
    /// Along with the mouse.
    WithMouse,
    /// This computer gets every key, even while the mouse is away.
    Here,
    /// A peer gets every key, even while the mouse is here.
    Away,
}

/// When and how the mouse may leave this computer.
#[derive(Debug, Clone, PartialEq)]
pub struct Watch {
    /// From this computer to its peers.
    pub ways: Vec<Way>,
    /// Where a shortcut puts the pointer on each peer.
    pub peers: Vec<(Fingerprint, Point)>,
    pub names: Vec<(Fingerprint, String)>,
    pub keyboard: Keyboard,
    /// How long the mouse has to push against the edge.
    pub delay: Duration,
    /// Distance to the corners, in pixels, in which nothing happens.
    pub corner: u16,
    /// Has to be held meanwhile.
    pub hold_key: HoldKey,
    pub fullscreen_lock: bool,
    /// The mouse stays, unless a shortcut sends it away.
    pub stay: bool,
    pub shortcuts: Vec<(Combination, Action)>,
}

/// What a shortcut does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Brings the mouse to this peer, or to the one visited last, and back
    /// again.
    Switch(Option<Fingerprint>),
    /// Keeps the mouse where it is, or lets it go again.
    Stay,
    /// Sends the keyboard to another computer than the mouse, or back again.
    Type,
}

impl Watch {
    pub fn new(config: &Config) -> Self {
        let settings = &config.settings;
        let last = settings.switch_key.clone();
        let last = last.map(|keys| (keys, Action::Switch(None)));
        let stay = settings.stay_key.clone().map(|keys| (keys, Action::Stay));
        let typing = settings.typing_key.clone().filter(|_| SPLITS);
        let typing = typing.map(|keys| (keys, Action::Type));
        let peers = config.peers.iter();
        let peers =
            peers.filter_map(|p| Some((p.shortcut.clone()?, Action::Switch(Some(p.fingerprint)))));
        let ways = config.plan.ways();
        let ways: Vec<_> = ways.into_iter().filter(|w| w.from.is_none()).collect();
        // Next to this computer it comes in where the edge would bring it.
        let arrival = |who: Fingerprint| {
            let way = ways.iter().find(|w| w.to == Some(who));
            let monitors = config.plan.monitors(Some(who));
            way.map(|way| way.entrance.entry(0.5))
                .or(monitors.first().map(Rect::center))
        };
        let homes = config.peers.iter().map(|p| p.fingerprint);
        let homes = homes.filter_map(|who| Some((who, arrival(who)?)));
        let names = config.peers.iter();
        let names = names.map(|p| (p.fingerprint, p.name.clone()));
        Self {
            peers: homes.collect(),
            names: names.collect(),
            ways,
            keyboard: Keyboard::WithMouse,
            delay: Duration::from_millis(settings.edge_delay_ms.into()),
            corner: settings.corner,
            hold_key: settings.hold_key,
            fullscreen_lock: settings.fullscreen_lock,
            stay: false,
            shortcuts: last
                .into_iter()
                .chain(stay)
                .chain(typing)
                .chain(peers)
                .collect(),
        }
    }

    #[cfg(not(target_os = "android"))]
    /// The peer that a shortcut means, and where the pointer appears there.
    fn target(
        &self,
        wish: Option<Fingerprint>,
        last: Option<Fingerprint>,
    ) -> Option<(Fingerprint, Point)> {
        let known = |who: Fingerprint| self.peers.iter().find(|(peer, _)| *peer == who);
        let target = match wish {
            Some(wish) => known(wish),
            None => last.and_then(known).or(self.peers.first()),
        };
        target.copied()
    }

    #[cfg(not(target_os = "android"))]
    /// What the shortcut that was just completed does.
    fn shortcut(&self, held: &Held, pressed: Key) -> Option<Action> {
        let mut shortcuts = self.shortcuts.iter();
        let used = shortcuts.find(|(keys, _)| held.is(keys, pressed));
        used.map(|(_, action)| *action)
    }
}

/// What the mouse and the keyboard of this computer do.
#[derive(Debug)]
pub enum CaptureEvent {
    /// The pointer was pushed out through a watched edge. From now on the
    /// desktop sees neither mouse nor keyboard, until
    /// [`DeviceCommand::Release`].
    Crossed {
        to: Fingerprint,
        /// Where it appears there.
        at: Point,
    },
    Motion {
        dx: f32,
        dy: f32,
    },
    Button {
        button: Button,
        pressed: bool,
    },
    Scroll {
        x: i32,
        y: i32,
    },
    Key {
        key: Key,
        pressed: bool,
    },
    /// The mouse was released without a command, for example because someone
    /// pressed the emergency key.
    Stopped,
    /// The shortcut for [`Action::Stay`] was pressed.
    Stay,
    /// The shortcut for [`Action::Type`] was pressed.
    Type,
    /// A click here with the own mouse, or a touch.
    Clicked,
    /// The emergency key: from now on the keyboard types here.
    TypeHere,
    ScreenChanged(Screen),
}

#[derive(Debug, PartialEq)]
pub enum DeviceCommand {
    /// Gives the mouse back to this computer. Without a place the pointer
    /// stays where it left.
    Release {
        at: Option<Point>,
    },
    MoveTo(Point),
    Button {
        button: Button,
        pressed: bool,
    },
    Scroll {
        x: i32,
        y: i32,
    },
    Key {
        key: Key,
        pressed: bool,
    },
    /// Replaces what is watched.
    Watch(Watch),
}

pub struct Mouse {
    pub screen: Screen,
    /// Ends when the access to the mouse is lost.
    pub events: UnboundedReceiver<CaptureEvent>,
    pub commands: UnboundedSender<DeviceCommand>,
}

/// Starts watching. `dir` keeps permissions between starts, `steps` hears what
/// happens meanwhile.
#[cfg(not(target_os = "android"))]
pub async fn open(watch: Watch, dir: &Path, steps: UnboundedSender<Step>) -> Result<Mouse> {
    #[cfg(target_os = "linux")]
    return portal::open(watch, dir, steps).await;
    #[cfg(windows)]
    {
        let _ = (dir, steps);
        windows::open(watch)
    }
}
