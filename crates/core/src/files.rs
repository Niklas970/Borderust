//! Files the user sends to another computer, and where those of others go.

#[cfg(any(target_os = "linux", test))]
use std::path::PathBuf;

pub use system::{choose, downloads};

#[cfg(target_os = "linux")]
mod system {
    use std::path::{Path, PathBuf};

    use anyhow::Result;
    use ashpd::{desktop::file_chooser::SelectedFiles, zbus};

    use crate::{desktop_entry, tr};

    /// The folder for downloads, as the desktop knows it.
    pub fn downloads() -> PathBuf {
        let home = std::env::home_dir().unwrap_or_default();
        let list = desktop_entry::user_dir("XDG_CONFIG_HOME", ".config")
            .and_then(|config| std::fs::read_to_string(config.join("user-dirs.dirs")).ok());
        list.and_then(|list| super::find_downloads(&list, &home))
            .unwrap_or_else(|| home.join("Downloads"))
    }

    /// Lets the user choose. Nothing if they change their mind. Blocks until
    /// then.
    pub fn choose() -> Result<Vec<PathBuf>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            // Every runtime needs a connection of its own.
            let bus = zbus::Connection::session().await?;
            let request = SelectedFiles::open_file()
                .connection(Some(bus))
                .title(&*tr!("Dateien senden", "Send files"))
                .accept_label(&*tr!("Senden", "Send"))
                .multiple(true)
                .send()
                .await?;
            match request.response() {
                Ok(files) => files.uris().iter().map(|uri| path(uri.as_str())).collect(),
                Err(ashpd::Error::Response(_)) => Ok(vec![]),
                Err(error) => Err(error.into()),
            }
        })
    }

    fn path(uri: &str) -> Result<PathBuf> {
        super::from_uri(uri)
            .map(|path| Path::new(&path).to_owned())
            .ok_or_else(|| anyhow::anyhow!("not a file on this computer"))
    }
}

/// The entry in the list of folders that the desktop keeps.
#[cfg(any(target_os = "linux", test))]
fn find_downloads(list: &str, home: &std::path::Path) -> Option<PathBuf> {
    let line = list
        .lines()
        .find_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?;
    let value = line.trim().trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => value.into(),
    };
    path.is_absolute().then_some(path)
}

/// The path in `file:///…`, where some characters are written as `%20`.
#[cfg(any(target_os = "linux", test))]
fn from_uri(uri: &str) -> Option<std::ffi::OsString> {
    let text = uri.strip_prefix("file://")?.as_bytes();
    if text.first() != Some(&b'/') {
        return None;
    }
    let mut bytes = vec![];
    let mut at = 0;
    while let Some(byte) = text.get(at) {
        let (byte, length) = match byte {
            b'%' => {
                let digits = std::str::from_utf8(text.get(at + 1..at + 3)?).ok()?;
                (u8::from_str_radix(digits, 16).ok()?, 3)
            }
            other => (*other, 1),
        };
        bytes.push(byte);
        at += length;
    }
    #[cfg(unix)]
    return Some(std::os::unix::ffi::OsStringExt::from_vec(bytes));
    #[cfg(not(unix))]
    String::from_utf8(bytes).ok().map(Into::into)
}

#[cfg(windows)]
mod system {
    use std::{
        ffi::OsString,
        os::windows::ffi::OsStringExt,
        path::PathBuf,
        ptr::{null, null_mut},
    };

    use anyhow::{Result, bail};
    use windows_sys::{
        Win32::{
            System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree},
            UI::{
                Controls::Dialogs::{
                    CommDlgExtendedError, GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER,
                    OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW,
                },
                Shell::{FOLDERID_Downloads, FOLDERID_System, SHGetKnownFolderPath},
            },
        },
        core::GUID,
    };

    use crate::tr;

    /// Enough for a few hundred files.
    const ROOM: usize = 1 << 16;

    pub fn downloads() -> PathBuf {
        known_folder(&FOLDERID_Downloads)
            .unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join("Downloads"))
    }

    /// Where the programs of Windows are.
    pub fn system() -> Option<PathBuf> {
        known_folder(&FOLDERID_System)
    }

    fn known_folder(which: &GUID) -> Option<PathBuf> {
        let mut path = null_mut();
        // SAFETY: Windows writes the address of a text with an end mark, which
        // is read once and then given back, also after a failure.
        unsafe {
            let found = SHGetKnownFolderPath(which, 0, null_mut(), &mut path) >= 0;
            let text = (found && !path.is_null()).then(|| {
                let length = (0..).take_while(|at| *path.add(*at) != 0).count();
                OsString::from_wide(std::slice::from_raw_parts(path, length))
            });
            CoTaskMemFree(path.cast());
            text.map(PathBuf::from)
        }
    }

    /// Lets the user choose. Nothing if they change their mind. Blocks until
    /// then.
    pub fn choose() -> Result<Vec<PathBuf>> {
        // A thread of its own, because the dialog decides how it works.
        let asked = std::thread::spawn(ask).join();
        asked.unwrap_or_else(|_| bail!("the dialog crashed"))
    }

    fn ask() -> Result<Vec<PathBuf>> {
        let title: Vec<u16> = tr!("Dateien senden", "Send files")
            .encode_utf16()
            .chain([0])
            .collect();
        let mut chosen = vec![0u16; ROOM];
        let mut options = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            lpstrFile: chosen.as_mut_ptr(),
            nMaxFile: ROOM as u32,
            lpstrTitle: title.as_ptr(),
            Flags: OFN_ALLOWMULTISELECT | OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        // SAFETY: `options` and the texts it names outlive the call, and the
        // room for the answer is as large as promised.
        unsafe {
            CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
            if GetOpenFileNameW(&mut options) == 0 {
                return match CommDlgExtendedError() {
                    0 => Ok(vec![]),
                    _ => bail!(tr!("Zu viele Dateien gewählt", "Too many files chosen")),
                };
            }
        }
        Ok(super::split(&chosen)
            .into_iter()
            .map(|path| {
                let parts = path.iter().map(|part| OsString::from_wide(part));
                parts.collect()
            })
            .collect())
    }
}

#[cfg(windows)]
pub use system::system;

/// Several files come as their folder and then their names, one file as its
/// whole path. Each ends with a zero, the last one with two.
#[cfg(any(windows, test))]
fn split(chosen: &[u16]) -> Vec<Vec<Vec<u16>>> {
    let parts = chosen
        .split(|c| *c == 0)
        .take_while(|part| !part.is_empty());
    let parts: Vec<_> = parts.map(<[u16]>::to_vec).collect();
    match &parts[..] {
        [] => vec![],
        [file] => vec![vec![file.clone()]],
        [folder, names @ ..] => {
            let whole = |name: &Vec<u16>| vec![folder.clone(), name.clone()];
            names.iter().map(whole).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn the_desktop_knows_the_downloads() {
        let home = Path::new(if cfg!(windows) { "C:\\home" } else { "/home/a" });
        let list = "# x\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"$HOME/Laden\"\n";
        assert_eq!(find_downloads(list, home), Some(home.join("Laden")));
        assert_eq!(find_downloads("XDG_DOWNLOAD_DIR=\"\"", home), None);
        assert_eq!(find_downloads("", home), None);
    }

    #[test]
    fn addresses_of_files_become_paths() {
        let path = from_uri("file:///tmp/a%20b/%C3%BC.txt").unwrap();
        assert_eq!(path, "/tmp/a b/ü.txt");
        for uri in ["https://example.org/a", "file://server/a", "file:///a%2"] {
            assert_eq!(from_uri(uri), None, "{uri}");
        }
    }

    #[test]
    fn the_answer_of_the_dialog_is_taken_apart() {
        let text = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
        assert!(split(&text("\0\0")).is_empty());
        assert_eq!(split(&text("C:\\a.txt\0\0")), [[text("C:\\a.txt")]]);
        let several = split(&text("C:\\x\0a\0b\0\0"));
        let folder = text("C:\\x");
        assert_eq!(several, [[folder.clone(), text("a")], [folder, text("b")]]);
    }
}
