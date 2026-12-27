//! The clipboard of this computer. Reading and writing can take a while, so a
//! thread of its own does it.

use std::{
    borrow::Cow,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::mpsc,
    thread,
};

use anyhow::{Context, Result, ensure};
use arboard::ImageData;
use tokio::sync::oneshot;

use crate::journal;

/// Larger pictures are not worth the wait.
const MAX_PIXELS: usize = 64_000_000;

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
    pub fn open() -> Result<Self> {
        let (requests_in, requests) = mpsc::channel();
        let (ready_in, ready) = mpsc::channel();
        thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || {
                // On Linux the content disappears with this value.
                let opened = arboard::Clipboard::new();
                let mut clipboard = match opened {
                    Ok(clipboard) => {
                        let _ = ready_in.send(Ok(()));
                        clipboard
                    }
                    Err(error) => {
                        let _ = ready_in.send(Err(error));
                        return;
                    }
                };
                for request in requests {
                    answer(&mut clipboard, request);
                }
            })?;
        ready.recv()??;
        Ok(Self(requests_in))
    }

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

fn answer(clipboard: &mut arboard::Clipboard, request: Request) {
    match request {
        Request::Read {
            known,
            files,
            reply,
        } => {
            let _ = reply.send(read(clipboard, known, files));
        }
        Request::Write { content, reply } => {
            let mark = write(clipboard, content)
                .inspect_err(|error| journal::note(format!("{error:#}")))
                .ok();
            let _ = reply.send(mark);
        }
    }
}

fn mark(content: impl Hash) -> Mark {
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

/// Copying a file again after a change counts as something new.
fn mark_files(paths: &[PathBuf]) -> Mark {
    let state = |path: &PathBuf| {
        let info = std::fs::metadata(path).ok()?;
        Some((info.len(), info.modified().ok()?))
    };
    mark((paths, paths.iter().map(state).collect::<Vec<_>>()))
}

/// Password managers mark what must not be kept or passed on.
#[cfg(target_os = "linux")]
fn is_secret() -> bool {
    use wl_clipboard_rs::paste::{ClipboardType, Seat, get_mime_types};
    // Set by KeePassXC and others, read by KDE.
    const HINT: &str = "x-kde-passwordManagerHint";
    get_mime_types(ClipboardType::Regular, Seat::Unspecified)
        .is_ok_and(|kinds| kinds.contains(HINT))
}

#[cfg(windows)]
fn is_secret() -> bool {
    use windows_sys::{
        Win32::System::{
            DataExchange::{
                CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
                RegisterClipboardFormatW,
            },
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        },
        w,
    };
    // SAFETY: the names are constant strings with an end mark.
    let (hidden, ignored, history) = unsafe {
        (
            RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
            RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")),
            RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
        )
    };
    // SAFETY: plain function call without pointers.
    let offers = |format| unsafe { IsClipboardFormatAvailable(format) != 0 };
    if offers(hidden) || offers(ignored) {
        return true;
    }
    if !offers(history) {
        return false;
    }
    // SAFETY: the memory belongs to the clipboard, which stays open while it is
    // read, and it is at least as large as what is read.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            // Better not sent than given away.
            return true;
        }
        let data = GetClipboardData(history);
        let mut allowed = false;
        if !data.is_null() && GlobalSize(data) >= size_of::<u32>() {
            let value = GlobalLock(data).cast::<u32>();
            if !value.is_null() {
                allowed = value.read_unaligned() != 0;
                GlobalUnlock(data);
            }
        }
        CloseClipboard();
        !allowed
    }
}

fn read(
    clipboard: &mut arboard::Clipboard,
    known: Option<Mark>,
    files: bool,
) -> Option<(Mark, Content)> {
    if is_secret() {
        return None;
    }
    let content = read_content(clipboard, known, files)?;
    // It may have been copied just now.
    (!is_secret()).then_some(content)
}

fn read_content(
    clipboard: &mut arboard::Clipboard,
    known: Option<Mark>,
    files: bool,
) -> Option<(Mark, Content)> {
    if let Ok(paths) = clipboard.get().file_list()
        && !paths.is_empty()
    {
        let mark = mark_files(&paths);
        let wanted = files && known != Some(mark);
        return wanted.then_some((mark, Content::Files(paths)));
    }
    // Office programs offer a picture of the text as well.
    if let Ok(text) = clipboard.get_text()
        && !text.is_empty()
    {
        let mark = mark(&text);
        return (known != Some(mark)).then_some((mark, Content::Text(text)));
    }
    let image = clipboard.get_image().ok()?;
    let mark = mark((image.width, &image.bytes));
    if known == Some(mark) {
        return None;
    }
    Some((mark, Content::Image(to_png(&image).ok()?)))
}

fn write(clipboard: &mut arboard::Clipboard, content: Content) -> Result<Mark> {
    Ok(match content {
        Content::Text(text) => {
            let mark = mark(&text);
            clipboard.set_text(text)?;
            mark
        }
        Content::Image(png) => {
            let image = from_png(&png)?;
            let mark = mark((image.width, &image.bytes));
            clipboard.set_image(image)?;
            mark
        }
        Content::Files(paths) => {
            clipboard.set().file_list(&paths)?;
            mark_files(&paths)
        }
    })
}

fn to_png(image: &ImageData) -> Result<Vec<u8>> {
    ensure!(
        image.width * image.height <= MAX_PIXELS,
        "picture too large"
    );
    let mut bytes = vec![];
    let (width, height) = (image.width.try_into()?, image.height.try_into()?);
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&image.bytes)?;
    writer.finish()?;
    Ok(bytes)
}

fn from_png(bytes: &[u8]) -> Result<ImageData<'static>> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info()?;
    let info = reader.info();
    let (width, height) = (info.width as usize, info.height as usize);
    ensure!(
        width.saturating_mul(height) <= MAX_PIXELS,
        "picture too large"
    );
    // This is what `to_png` writes. Nothing else is expected.
    ensure!(
        info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight,
        "unexpected kind of picture"
    );
    let size = reader.output_buffer_size().context("picture too large")?;
    let mut pixels = vec![0; size];
    reader.next_frame(&mut pixels)?;
    Ok(ImageData {
        width,
        height,
        bytes: Cow::Owned(pixels),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_survive_the_trip() {
        let bytes: Vec<u8> = (0..4 * 6).collect();
        let image = ImageData {
            width: 3,
            height: 2,
            bytes: bytes.into(),
        };
        let back = from_png(&to_png(&image).unwrap()).unwrap();
        assert_eq!((back.width, back.height), (3, 2));
        assert_eq!(back.bytes, image.bytes);
        assert!(from_png(b"no picture").is_err());
    }
}
