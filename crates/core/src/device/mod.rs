//! Access to the real mouse and keyboard, one implementation per operating
//! system.

use std::{path::Path, time::Duration};

use anyhow::Result;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::{
    config::{Settings, SwitchKey},
    protocol::{Button, Edge, Key},
    screen::{Point, Screen},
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
    /// The keyboard goes along.
    pub keyboard: bool,
    /// How long the mouse has to push against the edge.
    pub delay: Duration,
    /// Distance to the corners, in pixels, in which nothing happens.
    pub corner: u16,
    pub fullscreen_lock: bool,
    pub switch_key: SwitchKey,
}

impl Watch {
    pub fn new(edges: Vec<Edge>, settings: &Settings) -> Self {
        Self {
            edges,
            keyboard: settings.keyboard,
            delay: Duration::from_millis(settings.edge_delay_ms.into()),
            corner: settings.corner,
            fullscreen_lock: settings.fullscreen_lock,
            switch_key: settings.switch_key,
        }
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
