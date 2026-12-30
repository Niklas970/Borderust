//! The entry in the start menu of a Linux desktop. It also gives the program a
//! name and a picture in the questions the desktop asks.

use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Stdio},
};

use anyhow::{Context, Result};

use crate::update::is_packaged;

pub const ID: &str = "io.github.niklas970.Borderust";
const ICON: &str = include_str!("../../../assets/logo.svg");

fn data_dir() -> Option<PathBuf> {
    user_dir("XDG_DATA_HOME", ".local/share")
}

/// A folder for settings or data, as the desktop defines them.
pub fn user_dir(variable: &str, usual: &str) -> Option<PathBuf> {
    let absolute = |name| {
        let path = PathBuf::from(env::var_os(name)?);
        path.is_absolute().then_some(path)
    };
    absolute(variable).or_else(|| Some(absolute("HOME")?.join(usual)))
}

fn entry_path() -> Option<PathBuf> {
    Some(data_dir()?.join(format!("applications/{ID}.desktop")))
}

pub fn exists() -> bool {
    is_packaged() || entry_path().is_some_and(|path| path.exists())
}

fn icon_path() -> Option<PathBuf> {
    Some(data_dir()?.join(format!("icons/hicolor/scalable/apps/{ID}.svg")))
}

/// The text of an entry that starts this program.
pub fn text(arguments: &str) -> Result<String> {
    // By name, the desktop only finds pictures in folders that existed when it
    // started. The folder may be new.
    let icon = if is_packaged() {
        ID.into()
    } else {
        icon_path().context("no home folder")?
    };
    let icon = icon.to_str().context("unreadable path")?;
    let program = env::current_exe()?;
    let program = program.to_str().context("unreadable path")?;
    // Rules of the desktop entry specification for quoted arguments.
    let mut quoted = String::new();
    for c in program.chars() {
        match c {
            '\\' => quoted.push_str("\\\\\\\\"),
            '"' | '`' | '$' => quoted.extend(["\\\\", &c.to_string()]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=Borderust\n\
         Comment=One mouse for Windows and Linux\n\
         Comment[de]=Eine Maus für Windows und Linux\n\
         Exec=\"{quoted}\"{arguments}\nIcon={icon}\nCategories=Utility;\n\
         StartupWMClass={ID}\n"
    ))
}

/// Adds the entry, or updates it after the program was moved.
pub fn install() -> Result<()> {
    let icon = icon_path().context("no home folder")?;
    let entry = entry_path().context("no home folder")?;
    let mut changed = false;
    if is_packaged() {
        // The package brings both along. Those of an earlier setup would hide
        // them and start the old program.
        for path in [icon, entry] {
            changed |= fs::remove_file(path).is_ok();
        }
        if changed {
            refresh_menu();
        }
        return Ok(());
    }
    for (path, content) in [(icon, ICON.to_owned()), (entry, text("")?)] {
        if fs::read_to_string(&path).is_ok_and(|old| old == content) {
            continue;
        }
        let folder = path.parent().context("no folder")?;
        fs::create_dir_all(folder)?;
        fs::write(path, content)?;
        changed = true;
    }
    if changed {
        refresh_menu();
    }
    Ok(())
}

/// KDE notices the change by itself, but only after the window is open. Other
/// desktops do not have this program.
fn refresh_menu() {
    let _ = Command::new("kbuildsycoca6")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
