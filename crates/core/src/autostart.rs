//! Starts the program when the user signs in.

/// Passed by the entry: start in the tray, without a window.
pub const HIDDEN_ARG: &str = "--hidden";

#[cfg(target_os = "linux")]
pub use system::refresh;
pub use system::{enabled, set};

#[cfg(target_os = "linux")]
mod system {
    use std::{fs, path::PathBuf};

    use anyhow::{Context, Result};

    use super::HIDDEN_ARG;
    use crate::desktop_entry;

    fn path() -> Option<PathBuf> {
        let folder = desktop_entry::user_dir("XDG_CONFIG_HOME", ".config")?;
        Some(folder.join(format!("autostart/{}.desktop", desktop_entry::ID)))
    }

    pub fn enabled() -> bool {
        path().is_some_and(|path| path.exists())
    }

    /// Lets the entry start this program, not a copy that was used before.
    pub fn refresh() -> Result<()> {
        if enabled() { set(true) } else { Ok(()) }
    }

    pub fn set(on: bool) -> Result<()> {
        let path = path().context("no home folder")?;
        if !on {
            return Ok(fs::remove_file(path)?);
        }
        // Brings the picture along.
        desktop_entry::install()?;
        fs::create_dir_all(path.parent().context("no folder")?)?;
        let text = desktop_entry::text(&format!(" {HIDDEN_ARG}"))?;
        Ok(fs::write(path, text)?)
    }
}

#[cfg(windows)]
mod system {
    use std::{io, ptr::null_mut};

    use anyhow::{Context, Result};
    use windows_sys::{
        Win32::{
            Foundation::ERROR_SUCCESS,
            System::Registry::{
                HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
                RegSetKeyValueW,
            },
        },
        w,
    };

    use super::HIDDEN_ARG;

    const KEY: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    /// The uninstaller removes it by this name.
    const VALUE: *const u16 = w!("Borderust");

    pub fn enabled() -> bool {
        // SAFETY: both names end with a zero; without a buffer nothing is written.
        let found = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                KEY,
                VALUE,
                RRF_RT_REG_SZ,
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        found == ERROR_SUCCESS
    }

    pub fn set(on: bool) -> Result<()> {
        let result = if on {
            let program = std::env::current_exe()?;
            let program = program.to_str().context("unreadable path")?;
            let line = format!("\"{program}\" {HIDDEN_ARG}\0");
            let line: Vec<u16> = line.encode_utf16().collect();
            let size = u32::try_from(size_of_val(line.as_slice()))?;
            // SAFETY: `line` holds `size` bytes including the final zero.
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    KEY,
                    VALUE,
                    REG_SZ,
                    line.as_ptr().cast(),
                    size,
                )
            }
        } else {
            // SAFETY: both names end with a zero.
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, VALUE) }
        };
        if result == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(result.cast_signed()).into())
        }
    }
}
