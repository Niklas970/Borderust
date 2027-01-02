//! Notices when this computer is locked, and locks it.

use anyhow::Result;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::journal;

/// Reports every time the screen gets locked. Ends at once where the desktop
/// does not tell.
pub fn watch() -> UnboundedReceiver<()> {
    let (locked_in, locked) = unbounded_channel();
    tokio::spawn(async move {
        if let Err(error) = system::watch(locked_in).await {
            journal::note(format!("{error:#}"));
        }
    });
    locked
}

pub async fn lock() -> Result<()> {
    system::lock().await
}

#[cfg(target_os = "linux")]
mod system {
    use anyhow::Result;
    use ashpd::zbus::{Connection, Proxy};
    use futures_util::StreamExt;
    use tokio::sync::mpsc::UnboundedSender;

    async fn screen_saver() -> Result<Proxy<'static>> {
        let name = "org.freedesktop.ScreenSaver";
        let connection = Connection::session().await?;
        Ok(Proxy::new(&connection, name, "/org/freedesktop/ScreenSaver", name).await?)
    }

    pub async fn watch(locked: UnboundedSender<()>) -> Result<()> {
        let mut changes = screen_saver()
            .await?
            .receive_signal("ActiveChanged")
            .await?;
        while let Some(change) = changes.next().await {
            if change.body().deserialize::<bool>()? {
                locked.send(())?;
            }
        }
        Ok(())
    }

    pub async fn lock() -> Result<()> {
        Ok(screen_saver()
            .await?
            .call_method("Lock", &())
            .await
            .map(|_| ())?)
    }
}

#[cfg(windows)]
mod system {
    use std::{ptr::null_mut, time::Duration};

    use anyhow::{Result, ensure};
    use tokio::sync::mpsc::UnboundedSender;
    use windows_sys::Win32::System::{
        RemoteDesktop::{
            WTS_CURRENT_SESSION, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW,
            WTSSessionInfoEx,
        },
        Shutdown::LockWorkStation,
    };

    const CHECK: Duration = Duration::from_secs(1);
    const LOCKED: i32 = 0;

    fn is_locked() -> Option<bool> {
        let (mut data, mut size) = (null_mut(), 0);
        // SAFETY: both pointers are valid for writing during the call.
        let asked = unsafe {
            WTSQuerySessionInformationW(
                null_mut(),
                WTS_CURRENT_SESSION,
                WTSSessionInfoEx,
                &mut data,
                &mut size,
            )
        };
        if asked == 0 || data.is_null() {
            return None;
        }
        // SAFETY: Windows returned this structure if the size fits. Level 1
        // says which part of the union is filled. Freed exactly once.
        unsafe {
            let info = data.cast::<WTSINFOEXW>();
            let flags = (size as usize >= size_of::<WTSINFOEXW>() && (*info).Level == 1)
                .then(|| (*info).Data.WTSInfoExLevel1.SessionFlags);
            WTSFreeMemory(data.cast());
            flags.map(|flags| flags == LOCKED)
        }
    }

    pub async fn watch(locked: UnboundedSender<()>) -> Result<()> {
        let mut before = true;
        while !locked.is_closed() {
            let now = is_locked().unwrap_or(before);
            if now && !before {
                locked.send(())?;
            }
            before = now;
            tokio::time::sleep(CHECK).await;
        }
        Ok(())
    }

    pub async fn lock() -> Result<()> {
        // SAFETY: plain function call.
        ensure!(unsafe { LockWorkStation() } != 0, "Windows does not lock");
        Ok(())
    }
}

/// An app may neither lock a phone nor does it need to know.
#[cfg(target_os = "android")]
mod system {
    use anyhow::{Result, bail};
    use tokio::sync::mpsc::UnboundedSender;

    #[allow(clippy::unused_async)]
    pub async fn watch(_: UnboundedSender<()>) -> Result<()> {
        Ok(())
    }

    #[allow(clippy::unused_async)]
    pub async fn lock() -> Result<()> {
        bail!("not on a phone")
    }
}
