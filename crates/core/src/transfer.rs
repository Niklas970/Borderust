//! Carries clipboard content over a link, each piece on a stream of its own.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use quinn::{RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt, copy},
};

use crate::{clipboard::Content, link::Channel, protocol};

const MAX_TEXT: u64 = 16 << 20;
const MAX_IMAGE: u64 = 128 << 20;
/// All files together. More would block the network for too long.
pub const MAX_FILES: u64 = 256 << 20;
const MAX_FILE_COUNT: usize = 50;

/// Comes first and announces the bytes that follow.
#[derive(Serialize, Deserialize)]
enum Header {
    Text(u64),
    Image(u64),
    Files(Vec<(String, u64)>),
}

pub async fn send(channel: &Channel, content: &Content) -> Result<()> {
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
        Content::Files(paths) => send_files(channel, paths).await?,
    }
    Ok(())
}

async fn send_files(channel: &Channel, paths: &[PathBuf]) -> Result<()> {
    ensure!(paths.len() <= MAX_FILE_COUNT, "too many files");
    let (mut list, mut files) = (vec![], vec![]);
    for path in paths {
        let file = fs::File::open(path).await?;
        let info = file.metadata().await?;
        ensure!(info.is_file(), "folders are not supported");
        let name = path.file_name().and_then(|name| name.to_str());
        list.push((name.context("unreadable name")?.to_owned(), info.len()));
        files.push(file);
    }
    check(&list)?;
    let sizes: Vec<_> = list.iter().map(|(_, size)| *size).collect();
    let mut stream = open(channel, &Header::Files(list)).await?;
    for (file, size) in files.into_iter().zip(sizes) {
        // The file may be growing right now.
        let sent = copy(&mut file.take(size), &mut stream).await?;
        ensure!(sent == size, "the file changed");
    }
    stream.finish()?;
    Ok(())
}

async fn open(channel: &Channel, header: &Header) -> Result<SendStream> {
    let header = protocol::encode(header)?;
    let mut stream = channel.0.open_uni().await?;
    // The mouse goes first.
    stream.set_priority(-1)?;
    stream.write_u16(header.len().try_into()?).await?;
    stream.write_all(&header).await?;
    Ok(stream)
}

fn check(files: &[(String, u64)]) -> Result<()> {
    ensure!(files.len() <= MAX_FILE_COUNT, "too many files");
    let sum = files.iter().try_fold(0u64, |a, (_, b)| a.checked_add(*b));
    ensure!(sum.is_some_and(|sum| sum <= MAX_FILES), "files too large");
    Ok(())
}

/// Waits for the next piece. Files end up in a new folder inside `folder`.
/// The outer error means that the link is gone.
pub async fn receive(channel: &Channel, folder: &Path) -> Result<Result<Content>> {
    let stream = channel.0.accept_uni().await?;
    Ok(read(stream, folder).await)
}

async fn read(mut stream: RecvStream, folder: &Path) -> Result<Content> {
    let size = usize::from(stream.read_u16().await?);
    ensure!(size <= protocol::MAX_MESSAGE_SIZE, "header too large");
    let mut header = vec![0; size];
    stream.read_exact(&mut header).await?;
    match protocol::decode(&header)? {
        Header::Text(size) => {
            let bytes = read_bytes(&mut stream, size, MAX_TEXT).await?;
            Ok(Content::Text(String::from_utf8(bytes)?))
        }
        Header::Image(size) => {
            let bytes = read_bytes(&mut stream, size, MAX_IMAGE).await?;
            Ok(Content::Image(bytes))
        }
        Header::Files(list) => read_files(&mut stream, &list, folder).await,
    }
}

async fn read_bytes(stream: &mut RecvStream, size: u64, limit: u64) -> Result<Vec<u8>> {
    ensure!(size <= limit, "too much data");
    let mut bytes = vec![];
    stream.take(size).read_to_end(&mut bytes).await?;
    ensure!(bytes.len() as u64 == size, "the transfer broke off");
    Ok(bytes)
}

async fn read_files(
    stream: &mut RecvStream,
    list: &[(String, u64)],
    folder: &Path,
) -> Result<Content> {
    check(list)?;
    fs::create_dir_all(folder).await?;
    let folder = new_folder(folder).await?;
    let mut paths = vec![];
    for (name, size) in list {
        let path = folder.join(safe_name(name)?);
        // Refuses the same name twice.
        let mut file = fs::File::create_new(&path).await?;
        let received = copy(&mut (&mut *stream).take(*size), &mut file).await?;
        file.flush().await?;
        ensure!(received == *size, "the transfer broke off");
        paths.push(path);
    }
    Ok(Content::Files(paths))
}

async fn new_folder(parent: &Path) -> Result<PathBuf> {
    for number in 1..10_000 {
        let folder = parent.join(number.to_string());
        match fs::create_dir(&folder).await {
            Ok(()) => return Ok(folder),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    bail!("too many folders")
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
    fn huge_announcements_are_refused() {
        assert!(check(&[("a".into(), MAX_FILES)]).is_ok());
        assert!(check(&[("a".into(), MAX_FILES), ("b".into(), 1)]).is_err());
        assert!(check(&[("a".into(), u64::MAX), ("b".into(), 2)]).is_err());
    }
}
