//! The entry in the start menu of a Linux desktop. It also gives the program a
//! name and a picture in the questions the desktop asks.

use std::{env, fs, path::PathBuf};

use anyhow::{Context, Result};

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
    entry_path().is_some_and(|path| path.exists())
}

/// The text of an entry that starts this program.
pub fn text(arguments: &str) -> Result<String> {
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
         Exec=\"{quoted}\"{arguments}\nIcon={ID}\nCategories=Utility;\n\
         StartupWMClass={ID}\n"
    ))
}

/// Adds the entry, or updates it after the program was moved.
pub fn install() -> Result<()> {
    let data = data_dir().context("no home folder")?;
    let icon = data.join(format!("icons/hicolor/scalable/apps/{ID}.svg"));
    let entry = data.join(format!("applications/{ID}.desktop"));
    for (path, content) in [(icon, ICON.to_owned()), (entry, text("")?)] {
        let folder = path.parent().context("no folder")?;
        fs::create_dir_all(folder)?;
        fs::write(path, content)?;
    }
    Ok(())
}
