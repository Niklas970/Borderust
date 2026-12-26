//! Remembers what went wrong, for a report the user can copy. Never holds
//! what was typed or copied.

use std::{
    collections::VecDeque,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    config::Settings,
    selftest::{Check, Outcome},
};

const LONGEST: usize = 100;

static NOTES: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// Where a key passes by on its way to the other computer. Only counted, so
/// the report shows where keys get lost, but not which.
#[derive(Debug, Clone, Copy)]
pub enum Station {
    /// Read from the own keyboard.
    Read,
    /// Arrived from the peer.
    Received,
    /// Handed to the desktop.
    Imitated,
    /// The desktop did not take it.
    Refused,
}

/// Pressed and released, for every [`Station`].
static KEYS: [[AtomicU32; 2]; 4] = [const { [const { AtomicU32::new(0) }; 2] }; 4];

pub fn count_key(station: Station, pressed: bool) {
    KEYS[station as usize][usize::from(!pressed)].fetch_add(1, Ordering::Relaxed);
}

fn keys() -> String {
    use Station::{Imitated, Read, Received, Refused};
    let counts = [Read, Received, Imitated, Refused].map(|station| {
        let [pressed, released] = &KEYS[station as usize];
        let (pressed, released) = (
            pressed.load(Ordering::Relaxed),
            released.load(Ordering::Relaxed),
        );
        format!("{station:?} {pressed}/{released}")
    });
    format!("Keys pressed/released: {}", counts.join(", "))
}

pub fn note(text: impl AsRef<str>) {
    let line = format!("{} {}", time(SystemTime::now()), text.as_ref());
    eprintln!("{line}");
    let mut notes = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    if notes.len() == LONGEST {
        notes.pop_front();
    }
    notes.push_back(line);
}

/// Everything that helps to find a mistake, ready for an issue on GitHub.
pub fn report(version: &str, settings: &Settings, checks: &[Check]) -> String {
    let mut lines = vec![
        format!("Borderust {version}"),
        system(),
        format!("{settings:?}"),
        keys(),
        String::new(),
    ];
    lines.extend(checks.iter().map(|check| {
        let mark = match check.outcome {
            Outcome::Good => "+",
            Outcome::Limited => "~",
            Outcome::Bad => "-",
        };
        format!("{mark} {}: {}", check.title, check.detail)
    }));
    lines.push(String::new());
    let notes = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    lines.extend(notes.iter().cloned());
    without_home(lines.join("\n"))
}

/// The home folder contains the name of the user.
fn without_home(text: String) -> String {
    let home = std::env::home_dir().and_then(|home| home.into_os_string().into_string().ok());
    match home {
        Some(home) if home.len() > 1 => text.replace(&home, "~"),
        _ => text,
    }
}

fn time(now: SystemTime) -> String {
    let seconds = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let (hours, minutes) = (seconds / 3600 % 24, seconds / 60 % 60);
    format!("{hours:02}:{minutes:02}:{:02} UTC", seconds % 60)
}

#[cfg(target_os = "linux")]
fn system() -> String {
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .unwrap_or("Linux")
        .trim_matches('"');
    let variable = |name| std::env::var(name).unwrap_or_default();
    format!(
        "{name}, {} {}, {}",
        variable("XDG_CURRENT_DESKTOP"),
        variable("KDE_SESSION_VERSION"),
        variable("XDG_SESSION_TYPE")
    )
}

#[cfg(windows)]
fn system() -> String {
    use std::ptr::null_mut;

    use windows_sys::{
        Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
        w,
    };

    let mut build = [0_u16; 32];
    let mut size = size_of_val(&build) as u32;
    // SAFETY: both names end with a zero, `size` is the size of the buffer.
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            w!("CurrentBuild"),
            RRF_RT_REG_SZ,
            null_mut(),
            build.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    let end = build.iter().position(|c| *c == 0).unwrap_or(build.len());
    format!("Windows, build {}", String::from_utf16_lossy(&build[..end]))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_report_names_the_problem_but_not_the_user() {
        // Old notes make room. Not a test of its own, because all tests share
        // the notes.
        for _ in 0..2 * LONGEST {
            note("again");
        }
        assert_eq!(NOTES.lock().unwrap().len(), LONGEST);

        let home = std::env::home_dir().unwrap();
        note(format!("{} is missing", home.join("config.toml").display()));
        let check = Check {
            outcome: Outcome::Bad,
            title: "Network".into(),
            detail: "No cable".into(),
        };
        let report = report("1.2.3", &Settings::default(), &[check]);
        assert!(report.starts_with("Borderust 1.2.3\n"));
        assert!(report.contains("- Network: No cable"));
        assert!(report.contains("Keys pressed/released: Read "));
        assert!(report.contains("config.toml is missing"));
        assert!(!report.contains(home.to_str().unwrap()));
    }

    #[test]
    fn times_are_readable() {
        let noon = UNIX_EPOCH + Duration::from_secs(86400 + 12 * 3600 + 61);
        assert_eq!(time(noon), "12:01:01 UTC");
    }
}
