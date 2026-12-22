//! Access to the real mouse, one implementation per operating system.

use std::path::Path;

use anyhow::Result;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::{
    protocol::{Button, Edge},
    screen::{Point, Screen},
};

#[cfg(target_os = "linux")]
mod portal;
#[cfg(windows)]
mod windows;

/// What the mouse of this computer does.
#[derive(Debug)]
pub enum CaptureEvent {
    /// The pointer was pushed out through the watched edge. From now on the
    /// desktop no longer sees the mouse, until [`DeviceCommand::Release`].
    Crossed {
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
}

pub struct Mouse {
    pub screen: Screen,
    /// Ends when the access to the mouse is lost.
    pub events: UnboundedReceiver<CaptureEvent>,
    pub commands: UnboundedSender<DeviceCommand>,
}

/// Starts watching `edge`. `dir` keeps permissions between starts.
pub async fn open(edge: Edge, dir: &Path) -> Result<Mouse> {
    #[cfg(target_os = "linux")]
    return portal::open(edge, dir).await;
    #[cfg(windows)]
    {
        let _ = dir;
        windows::open(edge)
    }
}
