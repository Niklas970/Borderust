//! Remembers what went wrong, for a report the user can copy. Never holds
//! what was typed or copied.

use std::{
    collections::VecDeque,
    panic,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(not(target_os = "android"))]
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

#[cfg(not(target_os = "android"))]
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
    print(&line);
    let mut notes = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    if notes.len() == LONGEST {
        notes.pop_front();
    }
    notes.push_back(line);
}

#[cfg(not(target_os = "android"))]
fn print(line: &str) {
    eprintln!("{line}");
}

/// Android throws away what goes to the standard error, but keeps its own log.
#[cfg(target_os = "android")]
fn print(line: &str) {
    use std::ffi::{CString, c_char, c_int};

    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }
    const INFO: c_int = 4;

    if let Ok(line) = CString::new(line) {
        // SAFETY: both texts end with a zero and live until the call is over.
        unsafe { __android_log_write(INFO, c"borderust".as_ptr(), line.as_ptr()) };
    }
}

/// How the program ended last time, if it crashed.
static CRASH: OnceLock<String> = OnceLock::new();
/// Later, nobody remembers what happened.
const CRASH_DAYS: u64 = 30;

/// Keeps a crash in `file` for the report after the next start.
pub fn watch_crashes(file: PathBuf) {
    if let Some(crash) = last_crash(&file) {
        let _ = CRASH.set(crash);
    }
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        usual(info);
        let payload = info.payload();
        let reason = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str));
        let reason = reason.unwrap_or("?").lines().next().unwrap_or_default();
        let place = info.location().map(ToString::to_string).unwrap_or_default();
        let thread = thread::current().name().unwrap_or("?").to_owned();
        let text = format!("{} in {thread} at {place}: {reason}", crate::VERSION);
        if let Some(folder) = file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let _ = std::fs::write(&file, text);
    }));
}

fn last_crash(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let when = std::fs::metadata(file).ok()?.modified().ok()?;
    let hours = when.elapsed().unwrap_or_default().as_secs() / 3600;
    (hours < 24 * CRASH_DAYS).then(|| format!("Last crash, {hours} hours ago: {text}"))
}

/// Everything that helps to find a mistake, ready for an issue on GitHub.
#[cfg(not(target_os = "android"))]
pub fn report(version: &str, settings: &Settings, checks: &[Check]) -> String {
    let mut lines = vec![
        format!("Borderust {version}"),
        system(),
        format!("{settings:?}"),
        keys(),
    ];
    lines.extend(CRASH.get().cloned());
    lines.push(String::new());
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
#[cfg(not(target_os = "android"))]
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
            help: None,
        };
        let report = report("1.2.3", &Settings::default(), &[check]);
        assert!(report.starts_with("Borderust 1.2.3\n"));
        assert!(report.contains("- Network: No cable"));
        assert!(report.contains("Keys pressed/released: Read "));
        assert!(report.contains("config.toml is missing"));
        assert!(!report.contains(home.to_str().unwrap()));
    }

    #[test]
    fn a_crash_is_remembered() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("new").join("crash.txt");
        assert_eq!(last_crash(&file), None);
        watch_crashes(file.clone());
        let crash = thread::Builder::new().name("engine".into());
        let crash = crash.spawn(|| panic!("no {}\nsecret", "luck")).unwrap();
        assert!(crash.join().is_err());
        let crash = last_crash(&file).unwrap();
        assert!(crash.starts_with("Last crash, 0 hours ago: "));
        assert!(crash.contains(" in engine at "));
        assert!(crash.ends_with(": no luck"));
    }

    #[test]
    fn times_are_readable() {
        let noon = UNIX_EPOCH + Duration::from_secs(86400 + 12 * 3600 + 61);
        assert_eq!(time(noon), "12:01:01 UTC");
    }
}
