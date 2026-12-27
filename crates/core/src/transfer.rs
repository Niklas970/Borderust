//! Carries clipboard content over a link, each piece on a stream of its own.

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use anyhow::{Context, Result, bail, ensure};
use quinn::{RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use tokio::{
    fs,
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::Notify,
};

use crate::{clipboard::Content, link::Channel, protocol, tr};

const MAX_TEXT: u64 = 16 << 20;
const MAX_IMAGE: u64 = 128 << 20;
/// Files and folders together.
const MAX_ENTRIES: usize = 100_000;
/// How many received copies stay on the disk. A paste may still be reading.
const KEPT: u32 = 3;

/// Comes first and announces what follows.
#[derive(Serialize, Deserialize)]
enum Header {
    Text(u64),
    Image(u64),
    /// How many entries, and the size of all files together.
    Files(u32, u64),
    /// The same, but sent on purpose and not for the clipboard.
    Sent(u32, u64),
}

/// Comes before each file. Paths start at the copied file or folder and are
/// divided by slashes.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Entry {
    Folder(String),
    File(String, u64),
}

/// How far a transfer of files is. Both counts are 0 while there is none.
#[derive(Debug, Default)]
pub struct Progress {
    done: AtomicU64,
    total: AtomicU64,
    cancel: Notify,
}

impl Progress {
    /// Bytes done and in total.
    pub fn now(&self) -> Option<(u64, u64)> {
        let total = self.total.load(Ordering::Relaxed);
        (total > 0).then(|| (self.done.load(Ordering::Relaxed), total))
    }

    /// Ends what is being received.
    pub fn cancel(&self) {
        self.cancel.notify_waiters();
    }

    fn start(&self, total: u64) {
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }
}

/// Nothing larger than `limit` bytes leaves this computer as files.
pub async fn send(
    channel: &Channel,
    content: &Content,
    limit: u64,
    progress: &Progress,
) -> Result<()> {
    match content {
        Content::Text(text) => {
            let size = text.len() as u64;
            ensure!(size <= MAX_TEXT, "too much text");
            let mut stream = open(channel, &Header::Text(size)).await?;
            stream.write_all(text.as_bytes()).await?;
            stream.finish()?;
        }
        Content::Image(png) => {
            let size = png.len() as u64;
            ensure!(size <= MAX_IMAGE, "picture too large");
            let mut stream = open(channel, &Header::Image(size)).await?;
            stream.write_all(png).await?;
            stream.finish()?;
        }
        Content::Files(paths) => {
            let paths = paths.clone();
            let sent = send_files(channel, paths, Header::Files, limit, progress).await;
            progress.start(0);
            sent?;
        }
    }
    Ok(())
}

/// Sends files that go to the disk of the peer and leave its clipboard alone.
pub async fn send_directly(
    channel: &Channel,
    paths: Vec<PathBuf>,
    progress: &Progress,
) -> Result<()> {
    let sent = send_files(channel, paths, Header::Sent, u64::MAX, progress).await;
    progress.start(0);
    sent
}

async fn send_files(
    channel: &Channel,
    paths: Vec<PathBuf>,
    header: fn(u32, u64) -> Header,
    limit: u64,
    progress: &Progress,
) -> Result<()> {
    let (list, total) = tokio::task::spawn_blocking(move || list(&paths, limit)).await??;
    let header = header(list.len().try_into()?, total);
    let mut stream = open(channel, &header).await?;
    progress.start(total);
    for (path, entry) in list {
        write_part(&mut stream, &entry).await?;
        let Entry::File(_, size) = entry else {
            continue;
        };
        let file = fs::File::open(&path).await;
        let mut file = file.with_context(|| path.display().to_string())?;
        // The file may be growing right now.
        carry(&mut file, &mut stream, size, progress)
            .await
            .context(tr!("Kopieren abgebrochen", "Copying was cancelled"))?;
    }
    stream.finish()?;
    Ok(())
}

/// Everything that belongs to `paths`, and its size.
fn list(paths: &[PathBuf], limit: u64) -> Result<(Vec<(PathBuf, Entry)>, u64)> {
    let mut found = vec![];
    let mut total = 0u64;
    let mut open: Vec<(PathBuf, String)> = vec![];
    for path in paths {
        let name = path.file_name().and_then(|name| name.to_str());
        open.push((path.clone(), name.context("unreadable name")?.to_owned()));
    }
    // The last one is taken first.
    open.reverse();
    while let Some((path, name)) = open.pop() {
        ensure!(
            found.len() < MAX_ENTRIES,
            tr!("Zu viele Dateien kopiert", "Too many files copied")
        );
        // What was copied directly may be a link.
        let info = std::fs::metadata(&path);
        let info = info.with_context(|| path.display().to_string())?;
        if info.is_dir() {
            for inside in std::fs::read_dir(&path)? {
                let inside = inside?;
                // Links could lead in circles.
                if inside.file_type()?.is_symlink() {
                    continue;
                }
                let part = inside.file_name();
                let part = part.to_str().context("unreadable name")?;
                open.push((inside.path(), format!("{name}/{part}")));
            }
            found.push((path, Entry::Folder(name)));
        } else if info.is_file() {
            total = total.saturating_add(info.len());
            ensure!(
                total <= limit,
                tr!(
                    "Kopie zu groß für die Zwischenablage",
                    "Copy too large for the clipboard"
                )
            );
            found.push((path, Entry::File(name, info.len())));
        }
    }
    Ok((found, total))
}

async fn carry(
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
    size: u64,
    progress: &Progress,
) -> Result<()> {
    let mut buffer = vec![0; 64 << 10];
    let mut left = size;
    while left > 0 {
        let most = buffer
            .len()
            .min(usize::try_from(left).unwrap_or(usize::MAX));
        let count = from.read(&mut buffer[..most]).await?;
        ensure!(count > 0, "the transfer broke off");
        to.write_all(&buffer[..count]).await?;
        left -= count as u64;
        progress.done.fetch_add(count as u64, Ordering::Relaxed);
    }
    Ok(())
}

async fn open(channel: &Channel, header: &Header) -> Result<SendStream> {
    let mut stream = channel.0.open_uni().await?;
    // The mouse goes first.
    stream.set_priority(-1)?;
    write_part(&mut stream, header).await?;
    Ok(stream)
}

async fn write_part(stream: &mut SendStream, part: &impl Serialize) -> Result<()> {
    let bytes = protocol::encode(part)?;
    stream.write_u16(bytes.len().try_into()?).await?;
    Ok(stream.write_all(&bytes).await?)
}

async fn read_part<T: for<'a> Deserialize<'a>>(stream: &mut RecvStream) -> Result<T> {
    let size = usize::from(stream.read_u16().await?);
    ensure!(size <= protocol::MAX_MESSAGE_SIZE, "header too large");
    let mut bytes = vec![0; size];
    stream.read_exact(&mut bytes).await?;
    protocol::decode(&bytes)
}

/// A piece whose content is still to come. The sender stops when it is dropped.
pub struct Incoming {
    stream: RecvStream,
    header: Header,
}

/// Waits for the next piece. The outer error means that the link is gone.
pub async fn next(channel: &Channel) -> Result<Result<Incoming>> {
    let mut stream = channel.0.accept_uni().await?;
    let header = read_part(&mut stream).await;
    Ok(header.map(|header| Incoming { stream, header }))
}

impl Incoming {
    /// Not meant for the clipboard.
    pub fn is_direct(&self) -> bool {
        matches!(self.header, Header::Sent(..))
    }

    /// What was copied on the peer. Files end up in a new folder inside
    /// `folder`. What was sent directly ends up in `folder` itself, next to
    /// what is there already.
    pub async fn read(self, folder: &Path, progress: &Progress) -> Result<Content> {
        let content = tokio::select! {
            content = read(self, folder, progress) => content,
            () = progress.cancel.notified() => Err(anyhow::anyhow!("receiving was cancelled")),
        };
        progress.start(0);
        content
    }
}

async fn read(incoming: Incoming, folder: &Path, progress: &Progress) -> Result<Content> {
    let Incoming { mut stream, header } = incoming;
    match header {
        Header::Text(size) => {
            let bytes = read_bytes(&mut stream, size, MAX_TEXT).await?;
            Ok(Content::Text(String::from_utf8(bytes)?))
        }
        Header::Image(size) => {
            let bytes = read_bytes(&mut stream, size, MAX_IMAGE).await?;
            Ok(Content::Image(bytes))
        }
        Header::Files(count, total) => {
            fs::create_dir_all(folder).await?;
            let folder = new_folder(folder).await?;
            // Also takes effect when somebody cancels.
            let mut place = Place(Some(folder.clone()));
            progress.start(total);
            let paths = read_files(&mut stream, count, total, &folder, progress).await?;
            place.0 = None;
            Ok(Content::Files(paths))
        }
        Header::Sent(count, total) => {
            fs::create_dir_all(folder).await?;
            let unfinished = unfinished_folder(folder).await?;
            // What is left of it is never needed.
            let _place = Place(Some(unfinished.clone()));
            progress.start(total);
            let paths = read_files(&mut stream, count, total, &unfinished, progress).await?;
            let mut placed = vec![];
            for path in paths {
                placed.push(move_into(&path, folder).await?);
            }
            Ok(Content::Files(placed))
        }
    }
}

/// Files that are still arriving, so that nobody opens half of one.
const UNFINISHED: &str = ".borderust-";

async fn unfinished_folder(parent: &Path) -> Result<PathBuf> {
    for number in 1..100 {
        let folder = parent.join(format!("{UNFINISHED}{number}"));
        match fs::create_dir(&folder).await {
            Ok(()) => return Ok(folder),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    bail!("too many folders")
}

/// Removes what an earlier run did not finish.
pub fn clean_unfinished(folder: &Path) {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    for entry in entries {
        let name = entry.file_name();
        let number = name.to_str().and_then(|name| name.strip_prefix(UNFINISHED));
        if number.is_some_and(|number| number.parse::<u8>().is_ok()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Never replaces what is there: `a.txt` becomes `a (2).txt`.
async fn move_into(path: &Path, folder: &Path) -> Result<PathBuf> {
    let name = path.file_name().context("no name")?;
    let mut target = folder.join(name);
    let (stem, extension) = if path.is_dir() {
        (path.file_name(), None)
    } else {
        (path.file_stem(), path.extension())
    };
    let stem = stem.context("no name")?.to_string_lossy();
    let extension = extension.map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
    let mut number = 2;
    while fs::symlink_metadata(&target).await.is_ok() {
        target = folder.join(format!("{stem} ({number}){extension}"));
        number += 1;
    }
    fs::rename(path, &target).await?;
    Ok(target)
}

/// Removes an unfinished copy.
struct Place(Option<PathBuf>);

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(folder) = self.0.take() {
            std::thread::spawn(move || std::fs::remove_dir_all(folder));
        }
    }
}

async fn read_bytes(stream: &mut RecvStream, size: u64, limit: u64) -> Result<Vec<u8>> {
    ensure!(size <= limit, "too much data");
    let mut bytes = vec![];
    stream.take(size).read_to_end(&mut bytes).await?;
    ensure!(bytes.len() as u64 == size, "the transfer broke off");
    Ok(bytes)
}

/// Returns what was copied directly, without what is inside folders.
async fn read_files(
    stream: &mut RecvStream,
    count: u32,
    total: u64,
    folder: &Path,
    progress: &Progress,
) -> Result<Vec<PathBuf>> {
    ensure!(count as usize <= MAX_ENTRIES, "too many files");
    let mut left = total;
    let mut paths = vec![];
    for _ in 0..count {
        let entry = read_part(stream).await?;
        let (Entry::Folder(name) | Entry::File(name, _)) = &entry;
        let path = folder.join(safe_path(name)?);
        // Both refuse the same name twice. A folder comes before what is in it.
        match &entry {
            Entry::Folder(_) => fs::create_dir(&path).await?,
            Entry::File(_, size) => {
                left = left.checked_sub(*size).context("more than announced")?;
                let mut file = fs::File::create_new(&path).await?;
                carry(stream, &mut file, *size, progress).await?;
                file.flush().await?;
            }
        }
        if path.parent() == Some(folder) {
            paths.push(path);
        }
    }
    Ok(paths)
}

async fn new_folder(parent: &Path) -> Result<PathBuf> {
    let mut last = 0u32;
    let mut entries = fs::read_dir(parent).await?;
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name();
        last = last.max(name.to_str().and_then(|n| n.parse().ok()).unwrap_or(0));
    }
    for number in last + 1..last + 100 {
        let folder = parent.join(number.to_string());
        match fs::create_dir(&folder).await {
            Ok(()) => {
                if let Some(old) = number.checked_sub(KEPT) {
                    let _ = fs::remove_dir_all(parent.join(old.to_string())).await;
                }
                return Ok(folder);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    bail!("too many folders")
}

fn safe_path(path: &str) -> Result<PathBuf> {
    path.split('/').map(safe_name).collect()
}

/// Names come from the other computer and must not lead anywhere else. Some
/// that are fine on Linux mean something special on Windows.
fn safe_name(name: &str) -> Result<String> {
    let name: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let name = name.trim_end_matches(['.', ' ']);
    ensure!(!name.is_empty() && name.len() <= 255, "unusable name");
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_ascii_uppercase();
    let is_device = matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|port| {
            let number = stem.strip_prefix(port);
            number.is_some_and(|n| n.chars().count() == 1)
        });
    Ok(if is_device {
        format!("_{name}")
    } else {
        name.to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_in_their_folder() {
        for (name, expected) in [
            ("Bericht.pdf", "Bericht.pdf"),
            ("../../.bashrc", ".._.._.bashrc"),
            ("C:\\Windows\\x", "C__Windows_x"),
            ("nul.txt", "_nul.txt"),
            ("com1", "_com1"),
            ("command", "command"),
            ("a. ", "a"),
        ] {
            assert_eq!(safe_name(name).unwrap(), expected);
        }
        for name in ["", ".", "..", " "] {
            assert!(safe_name(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn paths_stay_in_their_folder() {
        let path = safe_path("Fotos/2026/a.jpg").unwrap();
        assert_eq!(path, Path::new("Fotos").join("2026").join("a.jpg"));
        for path in ["/etc/passwd", "a/../../b", "a//b", "a/.", ""] {
            assert!(safe_path(path).is_err(), "{path:?}");
        }
    }

    #[test]
    fn folders_come_before_their_content() {
        let folder = tempfile::tempdir().unwrap();
        let top = folder.path().join("top");
        std::fs::create_dir_all(top.join("in")).unwrap();
        std::fs::write(top.join("in/a"), "abc").unwrap();
        let (found, total) = list(std::slice::from_ref(&top), 3).unwrap();
        let found: Vec<_> = found.into_iter().map(|(_, entry)| entry).collect();
        let expected = [
            Entry::Folder("top".into()),
            Entry::Folder("top/in".into()),
            Entry::File("top/in/a".into(), 3),
        ];
        assert_eq!((&found[..], total), (&expected[..], 3));
        assert!(list(&[top], 2).is_err());
    }
}
