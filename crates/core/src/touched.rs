//! Notices that somebody uses the own mouse, touchpad or touchscreen of this
//! computer, so that the keyboard of another one can follow.

use std::{sync::OnceLock, thread};

use tokio::sync::watch;

use crate::journal;

/// Changes whenever somebody uses this computer after a short pause. What
/// other computers do here counts as well. Windows reports clicks as
/// [`CaptureEvent::Clicked`](crate::device::CaptureEvent::Clicked) instead.
pub fn touched() -> watch::Receiver<()> {
    // One watcher is enough, no matter how often sharing starts.
    static TOUCHED: OnceLock<watch::Receiver<()>> = OnceLock::new();
    let start = || {
        let (touched_in, touched) = watch::channel(());
        thread::spawn(move || {
            if let Err(error) = system::watch(touched_in) {
                journal::note(format!("cannot tell whether this one is used: {error:#}"));
            }
        });
        touched
    };
    TOUCHED.get_or_init(start).clone()
}

#[cfg(windows)]
mod system {
    use tokio::sync::watch;

    #[allow(clippy::unnecessary_wraps)]
    pub fn watch(_: watch::Sender<()>) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Wayland tells nobody about clicks, but it tells when a pause is over.
#[cfg(target_os = "linux")]
mod system {
    use anyhow::Result;
    use tokio::sync::watch;
    use wayland_client::{
        Connection, Dispatch, Proxy, QueueHandle, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{wl_registry::WlRegistry, wl_seat::WlSeat},
    };
    use wayland_protocols::ext::idle_notify::v1::client::{
        ext_idle_notification_v1::{self, ExtIdleNotificationV1},
        ext_idle_notifier_v1::ExtIdleNotifierV1,
    };

    const PAUSE_MS: u32 = 500;

    struct Watcher(watch::Sender<()>);

    pub fn watch(touched: watch::Sender<()>) -> Result<()> {
        let connection = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<Watcher>(&connection)?;
        let handle = queue.handle();
        let seat: WlSeat = globals.bind(&handle, 1..=1, ())?;
        // Only version 2 looks at the input alone.
        let notifier: ExtIdleNotifierV1 = globals.bind(&handle, 2..=2, ())?;
        notifier.get_input_idle_notification(PAUSE_MS, &seat, &handle, ());
        let mut watcher = Watcher(touched);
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
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if matches!(event, ext_idle_notification_v1::Event::Resumed) {
                watcher.0.send_replace(());
            }
        }
    }

    impl Dispatch<WlRegistry, GlobalListContents> for Watcher {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: <WlRegistry as Proxy>::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    delegate_noop!(Watcher: ignore WlSeat);
    delegate_noop!(Watcher: ExtIdleNotifierV1);
}
