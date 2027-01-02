//! The clipboard of this computer. Reading and writing can take a while, so a
//! thread of its own does it.

use std::{path::PathBuf, sync::mpsc};

use tokio::sync::oneshot;

/// A phone only hands out its clipboard to the app in front, so the app does
/// this itself.
#[cfg(not(target_os = "android"))]
mod desktop;

#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Text(String),
    /// A PNG file.
    Image(Vec<u8>),
    Files(Vec<PathBuf>),
}

/// Recognizes content without keeping it.
pub type Mark = u64;

pub enum Request {
    /// Answers with nothing if the clipboard still holds what `known` marks, or
    /// a secret.
    Read {
        known: Option<Mark>,
        files: bool,
        reply: oneshot::Sender<Option<(Mark, Content)>>,
    },
    Write {
        content: Content,
        reply: oneshot::Sender<Option<Mark>>,
    },
}

#[derive(Clone)]
pub struct Clipboard(pub mpsc::Sender<Request>);

impl Clipboard {
    pub async fn read(&self, known: Option<Mark>, files: bool) -> Option<(Mark, Content)> {
        let (reply, answer) = oneshot::channel();
        let request = Request::Read {
            known,
            files,
            reply,
        };
        self.0.send(request).ok()?;
        answer.await.ok()?
    }

    pub async fn write(&self, content: Content) -> Option<Mark> {
        let (reply, answer) = oneshot::channel();
        self.0.send(Request::Write { content, reply }).ok()?;
        answer.await.ok()?
    }
}
