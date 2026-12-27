//! Darkens the screens of this computer, so that one look tells where the
//! mouse is.

pub use system::start;

#[cfg(target_os = "linux")]
mod system {
    use std::{
        io::ErrorKind,
        os::fd::{AsFd, OwnedFd},
    };

    use anyhow::{Context, Result};
    use tokio::{
        io::unix::AsyncFd,
        sync::{
            mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
            watch,
        },
    };
    use wayland_client::{
        Connection, Dispatch, EventQueue, Proxy, QueueHandle,
        backend::WaylandError,
        delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_output::WlOutput,
            wl_region::WlRegion, wl_registry::WlRegistry, wl_seat::WlSeat, wl_surface::WlSurface,
        },
    };
    use wayland_protocols::{
        ext::idle_notify::v1::client::{
            ext_idle_notification_v1::{self, ExtIdleNotificationV1},
            ext_idle_notifier_v1::ExtIdleNotifierV1,
        },
        wp::{
            single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1,
            viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
        },
    };
    use wayland_protocols_wlr::layer_shell::v1::client::{
        zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1},
        zwlr_layer_surface_v1::{self, Anchor, ZwlrLayerSurfaceV1},
    };

    use crate::journal;

    /// Whoever pauses for so long and then goes on is a new visitor.
    const PAUSE_MS: u32 = 500;

    /// Takes how dark it should be, in percent. Tells when somebody uses this
    /// computer while it is dark.
    pub fn start() -> (watch::Sender<u8>, UnboundedReceiver<()>) {
        let (wish, wishes) = watch::channel(0);
        let (used_in, used) = unbounded_channel();
        tokio::spawn(run(wishes, used_in));
        (wish, used)
    }

    async fn run(mut wishes: watch::Receiver<u8>, used: UnboundedSender<()>) {
        loop {
            let percent = *wishes.borrow_and_update();
            let changed = if percent == 0 {
                wishes.changed().await
            } else {
                tokio::select! {
                    changed = wishes.changed() => changed,
                    // The desktop removes the veil when the connection ends.
                    Err(error) = cover(percent, &used) => {
                        journal::note(format!("cannot darken the screen: {error:#}"));
                        wishes.changed().await
                    }
                }
            };
            if changed.is_err() {
                return;
            }
        }
    }

    struct Veil {
        percent: u8,
        pixels: WpSinglePixelBufferManagerV1,
        used: UnboundedSender<()>,
    }

    /// One surface over each screen. Only ends with an error.
    async fn cover(percent: u8, used: &UnboundedSender<()>) -> Result<()> {
        let connection = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<Veil>(&connection)?;
        let handle = queue.handle();
        let compositor: WlCompositor = globals.bind(&handle, 1..=4, ())?;
        let shell: ZwlrLayerShellV1 = globals.bind(&handle, 1..=4, ())?;
        let viewporter: WpViewporter = globals.bind(&handle, 1..=1, ())?;
        let pixels = globals.bind(&handle, 1..=1, ())?;
        for global in globals.contents().clone_list() {
            if global.interface != WlOutput::interface().name {
                continue;
            }
            let output: WlOutput = globals.registry().bind(global.name, 1, &handle, ());
            let surface = compositor.create_surface(&handle, ());
            // Everything goes through to what lies below.
            let nothing = compositor.create_region(&handle, ());
            surface.set_input_region(Some(&nothing));
            let viewport = viewporter.get_viewport(&surface, &handle, ());
            let name = "borderust".to_owned();
            let layer = shell.get_layer_surface(
                &surface,
                Some(&output),
                Layer::Overlay,
                name,
                &handle,
                (surface.clone(), viewport),
            );
            layer.set_anchor(Anchor::all());
            layer.set_exclusive_zone(-1);
            surface.commit();
        }
        // Only version 2 looks at the input alone. Without it, the screen stays
        // dark until the mouse comes back.
        let seat = globals.bind::<WlSeat, _, _>(&handle, 1..=1, ());
        let notifier = globals.bind::<ExtIdleNotifierV1, _, _>(&handle, 2..=2, ());
        if let (Ok(seat), Ok(notifier)) = (seat, notifier) {
            notifier.get_input_idle_notification(PAUSE_MS, &seat, &handle, ());
        }
        let mut veil = Veil {
            percent,
            pixels,
            used: used.clone(),
        };
        follow(&connection, &mut queue, &mut veil).await
    }
    async fn follow(
        connection: &Connection,
        queue: &mut EventQueue<Veil>,
        veil: &mut Veil,
    ) -> Result<()> {
        let socket = connection.as_fd().try_clone_to_owned()?;
        // SAFETY: owns its descriptor, which therefore stays open and the same.
        let socket = unsafe { AsyncFd::register(socket) }.context("cannot follow the desktop")?;
        loop {
            queue.dispatch_pending(veil)?;
            queue.flush()?;
            read(&socket, queue).await?;
        }
    }

    /// Waits for news from the desktop.
    async fn read<T>(socket: &AsyncFd<OwnedFd>, queue: &EventQueue<T>) -> Result<()> {
        loop {
            let mut ready = socket.readable().await?;
            let Some(guard) = queue.prepare_read() else {
                return Ok(());
            };
            match guard.read() {
                // The library of the system reports an empty socket like this.
                Ok(0) => ready.clear_ready(),
                Ok(_) => return Ok(()),
                Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {
                    ready.clear_ready();
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    impl Dispatch<ZwlrLayerSurfaceV1, (WlSurface, WpViewport)> for Veil {
        fn event(
            veil: &mut Self,
            layer: &ZwlrLayerSurfaceV1,
            event: <ZwlrLayerSurfaceV1 as Proxy>::Event,
            (surface, viewport): &(WlSurface, WpViewport),
            _: &Connection,
            handle: &QueueHandle<Self>,
        ) {
            match event {
                zwlr_layer_surface_v1::Event::Configure {
                    serial,
                    width,
                    height,
                } => {
                    layer.ack_configure(serial);
                    let alpha = u32::MAX / 100 * u32::from(veil.percent.min(100));
                    let black = veil
                        .pixels
                        .create_u32_rgba_buffer(0, 0, 0, alpha, handle, ());
                    surface.attach(Some(&black), 0, 0);
                    let size = |size: u32| size.max(1).cast_signed();
                    viewport.set_destination(size(width), size(height));
                    surface.damage(0, 0, i32::MAX, i32::MAX);
                    surface.commit();
                }
                // The screen is gone.
                zwlr_layer_surface_v1::Event::Closed => {
                    layer.destroy();
                    surface.destroy();
                }
                _ => {}
            }
        }
    }

    impl Dispatch<ExtIdleNotificationV1, ()> for Veil {
        fn event(
            veil: &mut Self,
            _: &ExtIdleNotificationV1,
            event: <ExtIdleNotificationV1 as Proxy>::Event,
            (): &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if matches!(event, ext_idle_notification_v1::Event::Resumed) {
                let _ = veil.used.send(());
            }
        }
    }

    impl Dispatch<WlRegistry, GlobalListContents> for Veil {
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

    delegate_noop!(Veil: ignore WlBuffer);
    delegate_noop!(Veil: ignore WlOutput);
    delegate_noop!(Veil: ignore WlSeat);
    delegate_noop!(Veil: ignore WlSurface);
    delegate_noop!(Veil: ExtIdleNotifierV1);
    delegate_noop!(Veil: WlCompositor);
    delegate_noop!(Veil: WlRegion);
    delegate_noop!(Veil: WpSinglePixelBufferManagerV1);
    delegate_noop!(Veil: WpViewport);
    delegate_noop!(Veil: WpViewporter);
    delegate_noop!(Veil: ZwlrLayerShellV1);

    #[cfg(test)]
    mod tests {
        use std::{io::Write, os::unix::net::UnixStream, time::Duration};

        use tokio::time::timeout;
        use wayland_client::protocol::wl_callback::WlCallback;

        use super::*;

        struct Nothing;
        delegate_noop!(Nothing: ignore WlCallback);

        #[tokio::test]
        async fn waits_while_the_desktop_is_silent() {
            let (mut desktop, ours) = UnixStream::pair().unwrap();
            let connection = Connection::from_socket(ours).unwrap();
            let queue = connection.new_event_queue::<Nothing>();
            let callback = connection.display().sync(&queue.handle(), ());
            let socket = connection.as_fd().try_clone_to_owned().unwrap();
            // SAFETY: owns its descriptor.
            let socket = unsafe { AsyncFd::register(socket) }.unwrap();
            // `done` of the callback: object, size and event, serial.
            let done = [callback.id().protocol_id(), 12 << 16, 0];
            desktop
                .write_all(&done.map(u32::to_ne_bytes).concat())
                .unwrap();
            let wait = Duration::from_secs(5);
            timeout(wait, read(&socket, &queue)).await.unwrap().unwrap();
            let silence = Duration::from_millis(100);
            assert!(timeout(silence, read(&socket, &queue)).await.is_err());
        }
    }
}

#[cfg(windows)]
mod system {
    use std::{
        ptr::{null, null_mut},
        thread,
        time::Duration,
    };

    use tokio::sync::{
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        watch,
    };
    use windows_sys::{
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, WPARAM},
            Graphics::Gdi::{BLACK_BRUSH, GetStockObject},
            System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetTickCount},
            UI::{
                Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
                WindowsAndMessaging::{
                    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
                    GetSystemMetrics, LWA_ALPHA, MSG, PM_REMOVE, PeekMessageW, RegisterClassW,
                    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
                    SW_SHOWNOACTIVATE, SetLayeredWindowAttributes, ShowWindow, WNDCLASSW,
                    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
                    WS_EX_TRANSPARENT, WS_POPUP,
                },
            },
        },
        w,
    };

    const CHECK: Duration = Duration::from_millis(50);
    /// The last movements of the peer do not count as use.
    const SETTLE_MS: u32 = 500;

    /// Takes how dark it should be, in percent. Tells when somebody uses this
    /// computer while it is dark.
    pub fn start() -> (watch::Sender<u8>, UnboundedReceiver<()>) {
        let (wish, mut wishes) = watch::channel(0);
        let (used_in, used) = unbounded_channel();
        tokio::spawn(async move {
            loop {
                let percent = *wishes.borrow_and_update();
                if percent > 0 {
                    let (wishes, used) = (wishes.clone(), used_in.clone());
                    // Windows belong to one thread.
                    let _ = thread::Builder::new()
                        .name("borderust-dim".into())
                        .spawn(move || cover(percent, &wishes, &used));
                }
                if wishes.changed().await.is_err() {
                    return;
                }
            }
        });
        (wish, used)
    }

    fn last_input() -> u32 {
        let mut last = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: `last` is valid and knows its size.
        unsafe { GetLastInputInfo(&mut last) };
        last.dwTime
    }

    /// Stays until the wish changes. Takes no focus and lets clicks through.
    fn cover(percent: u8, wishes: &watch::Receiver<u8>, used: &UnboundedSender<()>) {
        let Some(window) = open(percent) else {
            return;
        };
        // SAFETY: plain function call.
        let settled = unsafe { GetTickCount() }.wrapping_add(SETTLE_MS);
        let mut seen = None;
        // An error means that nobody shares the mouse any more.
        while matches!(wishes.has_changed(), Ok(false)) {
            let mut message = MSG::default();
            // SAFETY: `message` is valid for writing, the window belongs to
            // this thread.
            unsafe {
                while PeekMessageW(&raw mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&raw const message);
                }
            }
            let last = last_input();
            // SAFETY: plain function call. The sum may wrap around.
            let is_settled = unsafe { GetTickCount() }.wrapping_sub(settled) < u32::MAX / 2;
            if is_settled && seen.is_some_and(|seen| seen != last) {
                let _ = used.send(());
            }
            seen = Some(last);
            thread::sleep(CHECK);
        }
        // SAFETY: created by this thread and destroyed once.
        unsafe { DestroyWindow(window) };
    }

    fn open(percent: u8) -> Option<HWND> {
        let class = w!("BorderustDim");
        // SAFETY: a window of this thread, which also handles its messages.
        // The class and its name live as long as the program.
        unsafe {
            let program = GetModuleHandleW(null());
            let looks = WNDCLASSW {
                lpfnWndProc: Some(handle),
                hInstance: program,
                lpszClassName: class,
                hbrBackground: GetStockObject(BLACK_BRUSH),
                ..Default::default()
            };
            // Fails from the second time on, because it is there already.
            RegisterClassW(&raw const looks);
            let window = CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                class,
                null(),
                WS_POPUP,
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
                null_mut(),
                null_mut(),
                program,
                null(),
            );
            if window.is_null() {
                return None;
            }
            let alpha = u16::from(percent.min(100)) * 255 / 100;
            SetLayeredWindowAttributes(window, 0, alpha as u8, LWA_ALPHA);
            ShowWindow(window, SW_SHOWNOACTIVATE);
            Some(window)
        }
    }

    unsafe extern "system" fn handle(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: passes the unchanged arguments on.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }
}
