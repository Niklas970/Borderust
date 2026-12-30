//! Knows whether somebody uses this computer, and keeps it awake while
//! somebody uses another one.

use std::{
    sync::OnceLock,
    thread,
    time::{Duration, SystemTime},
};

use tokio::{
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        watch,
    },
    time::timeout,
};

use crate::journal;

/// Without any input for this long, nobody uses the computer.
const IDLE: Duration = Duration::from_mins(1);
/// How often the others hear that somebody uses this computer.
pub const REPEAT: Duration = Duration::from_secs(30);
/// Survives one lost report.
const HOLD: Duration = Duration::from_secs(75);

/// Whether somebody uses this computer. Stays `false` where the desktop does
/// not tell.
pub fn active() -> watch::Receiver<bool> {
    // One watcher is enough, no matter how often sharing starts.
    static ACTIVE: OnceLock<watch::Receiver<bool>> = OnceLock::new();
    let start = || {
        let (active_in, active) = watch::channel(false);
        thread::spawn(move || {
            if let Err(error) = system::watch(&active_in) {
                journal::note(format!("cannot tell whether somebody is here: {error:#}"));
            }
            active_in.send_replace(false);
        });
        active
    };
    ACTIVE.get_or_init(start).clone()
}

/// Longer than any clock drifts or any computer hesitates.
const SLEPT: Duration = Duration::from_secs(5);

/// Resolves once this computer has slept. Then the clock on the wall has moved
/// further than the program has waited.
pub async fn after_sleep() {
    loop {
        let before = SystemTime::now();
        tokio::time::sleep(Duration::from_secs(1)).await;
        if before.elapsed().is_ok_and(|passed| passed > SLEPT) {
            return;
        }
    }
}

/// Every message keeps this computer awake for a while.
pub fn keeper() -> UnboundedSender<()> {
    let (keep, wishes) = unbounded_channel();
    tokio::spawn(async move {
        if let Err(error) = hold(wishes).await {
            journal::note(format!("cannot keep this computer awake: {error:#}"));
        }
    });
    keep
}

async fn hold(mut wishes: UnboundedReceiver<()>) -> anyhow::Result<()> {
    while wishes.recv().await.is_some() {
        let mut hold = system::Hold::new().await?;
        while let Ok(Some(())) = timeout(HOLD, wishes.recv()).await {
            hold.again();
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
mod system {
    use std::time::Duration;

    use anyhow::Result;
    use ashpd::zbus::{self, Connection};
    use tokio::sync::watch;
    use wayland_client::{
        Connection as Display, Dispatch, Proxy, QueueHandle, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{wl_registry::WlRegistry, wl_seat::WlSeat},
    };
    use wayland_protocols::ext::idle_notify::v1::client::{
        ext_idle_notification_v1::{self, ExtIdleNotificationV1},
        ext_idle_notifier_v1::ExtIdleNotifierV1,
    };

    use super::IDLE;
    use crate::desktop::Desktop;

    /// How often GNOME is asked.
    const PAUSE: Duration = Duration::from_secs(5);

    struct Watcher(watch::Sender<bool>);

    /// GNOME only answers this question. It counts the input alone.
    async fn ask_gnome(active: &watch::Sender<bool>) -> Result<()> {
        let name = "org.gnome.Mutter.IdleMonitor";
        let connection = Connection::session().await?;
        let path = "/org/gnome/Mutter/IdleMonitor/Core";
        let monitor = zbus::Proxy::new(&connection, name, path, name).await?;
        while !active.is_closed() {
            let idle: u64 = monitor.call("GetIdletime", &()).await?;
            let is_active = Duration::from_millis(idle) < IDLE;
            active.send_if_modified(|known| std::mem::replace(known, is_active) != is_active);
            tokio::time::sleep(PAUSE).await;
        }
        Ok(())
    }

    pub fn watch(active: &watch::Sender<bool>) -> Result<()> {
        if Desktop::current() == Desktop::Gnome {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            return runtime.block_on(ask_gnome(active));
        }
        let display = Display::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<Watcher>(&display)?;
        let handle = queue.handle();
        let seat: WlSeat = globals.bind(&handle, 1..=1, ())?;
        // Version 2 looks at the input alone. Before that, a computer that is
        // kept awake would seem to be in use, and two of them would keep each
        // other awake forever.
        let notifier: ExtIdleNotifierV1 = globals.bind(&handle, 2..=2, ())?;
        let idle = IDLE.as_millis() as u32;
        notifier.get_input_idle_notification(idle, &seat, &handle, ());
        // The desktop only tells about changes.
        active.send_replace(true);
        let mut watcher = Watcher(active.clone());
        loop {
            queue.blocking_dispatch(&mut watcher)?;
        }
    }

    impl Dispatch<ExtIdleNotificationV1, ()> for Watcher {
        fn event(
            watcher: &mut Self,
            _: &ExtIdleNotificationV1,
            event: <ExtIdleNotificationV1 as Proxy>::Event,
            (): &(),
            _: &Display,
            _: &QueueHandle<Self>,
        ) {
            match event {
                ext_idle_notification_v1::Event::Idled => watcher.0.send_replace(false),
                ext_idle_notification_v1::Event::Resumed => watcher.0.send_replace(true),
                _ => return,
            };
        }
    }

    impl Dispatch<WlRegistry, GlobalListContents> for Watcher {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: <WlRegistry as Proxy>::Event,
            _: &GlobalListContents,
            _: &Display,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    delegate_noop!(Watcher: ignore WlSeat);
    delegate_noop!(Watcher: ExtIdleNotifierV1);

    /// The desktop forgets it when the connection closes, so a crash leaves
    /// nothing behind.
    pub struct Hold(#[allow(dead_code)] Connection);

    impl Hold {
        pub async fn new() -> Result<Self> {
            let name = "org.freedesktop.ScreenSaver";
            let connection = ashpd::zbus::connection::Builder::session().build().await?;
            let reason = "Another computer is in use";
            connection
                .call_method(
                    Some(name),
                    "/org/freedesktop/ScreenSaver",
                    Some(name),
                    "Inhibit",
                    &("Borderust", reason),
                )
                .await?;
            Ok(Self(connection))
        }

        pub fn again(&mut self) {}
    }
}

#[cfg(windows)]
mod system {
    use std::{thread, time::Duration};

    use anyhow::{Result, ensure};
    use tokio::sync::watch;
    use windows_sys::Win32::{
        System::{
            Power::{ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState},
            SystemInformation::GetTickCount,
        },
        UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
    };

    use super::IDLE;

    const CHECK: Duration = Duration::from_secs(5);

    pub fn watch(active: &watch::Sender<bool>) -> Result<()> {
        while !active.is_closed() {
            let mut last = LASTINPUTINFO {
                cbSize: size_of::<LASTINPUTINFO>() as u32,
                dwTime: 0,
            };
            // SAFETY: `last` is valid and knows its size.
            ensure!(unsafe { GetLastInputInfo(&mut last) } != 0, "no answer");
            // SAFETY: plain function call. It starts again at 0 after 49 days.
            let idle = unsafe { GetTickCount() }.wrapping_sub(last.dwTime);
            active.send_replace(Duration::from_millis(idle.into()) < IDLE);
            thread::sleep(CHECK);
        }
        Ok(())
    }

    /// Restarts the clock after which Windows turns off the screen. This does
    /// not count as input, so [`watch`] does not see it.
    pub struct Hold;

    impl Hold {
        #[allow(clippy::unused_async)]
        pub async fn new() -> Result<Self> {
            let mut hold = Self;
            hold.again();
            Ok(hold)
        }

        pub fn again(&mut self) {
            // SAFETY: plain function call.
            unsafe { SetThreadExecutionState(ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) };
        }
    }
}
