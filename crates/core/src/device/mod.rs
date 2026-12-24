//! Access to the real mouse and keyboard, one implementation per operating
//! system.

use std::{path::Path, time::Duration};

use anyhow::Result;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::{
    config::{Config, HoldKey},
    keys::{Combination, Held},
    protocol::{Button, Edge, Key},
    screen::{Passage, Point, Screen},
};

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

/// When and how the mouse may leave this computer.
#[derive(Debug, Clone, PartialEq)]
pub struct Watch {
    /// The sides on which a peer stands.
    pub edges: Vec<Edge>,
    /// Those that only partly lead to the peer.
    pub passages: Vec<(Edge, Passage)>,
    /// The keyboard goes along.
    pub keyboard: bool,
    /// How long the mouse has to push against the edge.
    pub delay: Duration,
    /// Distance to the corners, in pixels, in which nothing happens.
    pub corner: u16,
    /// Has to be held meanwhile.
    pub hold_key: HoldKey,
    pub fullscreen_lock: bool,
    /// What these keys bring the mouse to: the peer at this side, or the one
    /// visited last.
    pub shortcuts: Vec<(Combination, Option<Edge>)>,
}

impl Watch {
    pub fn new(config: &Config) -> Self {
        let settings = &config.settings;
        let last = settings.switch_key.clone().map(|keys| (keys, None));
        let peers = config.peers.iter();
        let peers = peers.filter_map(|p| Some((p.shortcut.clone()?, Some(p.edge))));
        Self {
            edges: config.peers.iter().map(|p| p.edge).collect(),
            passages: config.passages(),
            keyboard: settings.keyboard,
            delay: Duration::from_millis(settings.edge_delay_ms.into()),
            corner: settings.corner,
            hold_key: settings.hold_key,
            fullscreen_lock: settings.fullscreen_lock,
            shortcuts: last.into_iter().chain(peers).collect(),
        }
    }

    /// Where the shortcut that was just completed leads to.
    fn shortcut(&self, held: &Held, pressed: Key) -> Option<Option<Edge>> {
        let mut shortcuts = self.shortcuts.iter();
        let used = shortcuts.find(|(keys, _)| held.is(keys, pressed));
        used.map(|(_, edge)| *edge)
    }
}

/// What the mouse and the keyboard of this computer do.
#[derive(Debug)]
pub enum CaptureEvent {
    /// The pointer was pushed out through a watched edge. From now on the
    /// desktop sees neither mouse nor keyboard, until
    /// [`DeviceCommand::Release`].
    Crossed {
        edge: Edge,
        position: f32,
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
pub async fn open(watch: Watch, dir: &Path, steps: UnboundedSender<Step>) -> Result<Mouse> {
    #[cfg(target_os = "linux")]
    return portal::open(watch, dir, steps).await;
    #[cfg(windows)]
    {
        let _ = (dir, steps);
        windows::open(watch)
    }
}
