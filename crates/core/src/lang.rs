//! German or English. The language is the same for the whole program.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::config::Language;

static GERMAN: AtomicBool = AtomicBool::new(false);

pub fn is_german() -> bool {
    GERMAN.load(Ordering::Relaxed)
}

pub fn set(language: Language) {
    let german = match language {
        Language::German => true,
        Language::English => false,
        Language::System => system_is_german(),
    };
    GERMAN.store(german, Ordering::Relaxed);
}

#[cfg(windows)]
fn system_is_german() -> bool {
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
    const PRIMARY: u16 = 0x3ff;
    const LANG_GERMAN: u16 = 0x07;
    // SAFETY: plain function call without pointers.
    unsafe { GetUserDefaultUILanguage() & PRIMARY == LANG_GERMAN }
}

#[cfg(not(windows))]
fn system_is_german() -> bool {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .is_some_and(|value| value.starts_with("de"))
}

/// Picks one of two texts and fills it like `format!`.
#[macro_export]
macro_rules! tr {
    ($german:literal, $english:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::is_german() {
            format!($german $(, $arg)*)
        } else {
            format!($english $(, $arg)*)
        }
    };
}
