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
    use ashpd::zbus::{Connection as Bus, Proxy as BusProxy};
    use futures_util::StreamExt;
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

    use crate::desktop::Desktop;

    const PAUSE_MS: u32 = 500;

    struct Watcher(watch::Sender<()>);

    /// GNOME tells about the end of a pause only once for every question.
    async fn ask_gnome(touched: watch::Sender<()>) -> Result<()> {
        let name = "org.gnome.Mutter.IdleMonitor";
        let bus = Bus::session().await?;
        let path = "/org/gnome/Mutter/IdleMonitor/Core";
        let monitor = BusProxy::new(&bus, name, path, name).await?;
        let mut fired = monitor.receive_signal("WatchFired").await?;
        let pause: u32 = monitor.call("AddIdleWatch", &u64::from(PAUSE_MS)).await?;
        let mut end: Option<u32> = None;
        while let Some(signal) = fired.next().await {
            let id: u32 = signal.body().deserialize()?;
            if id == pause {
                end = Some(monitor.call("AddUserActiveWatch", &()).await?);
            } else if end.take_if(|end| *end == id).is_some() {
                touched.send_replace(());
            }
        }
        Ok(())
    }

    pub fn watch(touched: watch::Sender<()>) -> Result<()> {
        if Desktop::current() == Desktop::Gnome {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            return runtime.block_on(ask_gnome(touched));
        }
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
