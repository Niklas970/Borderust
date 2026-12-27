//! A ring that closes around the pointer when the mouse arrives, so that the
//! eye finds it.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use crate::{journal, screen::Point};

/// Width and height of the picture, at usual scale.
const SIZE: u32 = 120;
const FRAMES: u32 = 28;
const FRAME: Duration = Duration::from_millis(16);
/// Blue, green, red.
const COLOR: [f32; 3] = [31.0, 138.0, 255.0];

/// Does not wait for it.
pub fn show(at: Point) {
    /// One is enough, even if the desktop is slow.
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::Relaxed) {
        return;
    }
    let started = thread::Builder::new()
        .name("borderust-ring".into())
        .spawn(move || {
            if let Err(error) = system::play(at) {
                journal::note(format!("cannot show where the mouse is: {error:#}"));
            }
            BUSY.store(false, Ordering::Relaxed);
        });
    if started.is_err() {
        BUSY.store(false, Ordering::Relaxed);
    }
}

/// One picture of `size` pixels in both directions, four bytes per pixel: blue,
/// green, red and opacity, the colours already dimmed by it.
fn draw(frame: u32, size: u32) -> Vec<u8> {
    let time = frame as f32 / (FRAMES - 1) as f32;
    let scale = size as f32 / SIZE as f32;
    // Fast at first, then slower.
    let rest = (1.0 - time).powi(2);
    let radius = (14.0 + 40.0 * rest) * scale;
    let half_width = 2.0 * scale;
    let strength = (3.0 * (1.0 - time)).min(1.0);
    let middle = (size as f32 - 1.0) / 2.0;
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let distance = (x as f32 - middle).hypot(y as f32 - middle);
            let inside = half_width + 0.5 - (distance - radius).abs();
            let opacity = inside.clamp(0.0, 1.0) * strength;
            pixels.extend(COLOR.map(|part| (part * opacity) as u8));
            pixels.push((255.0 * opacity) as u8);
        }
    }
    pixels
}

#[cfg(target_os = "linux")]
mod system {
    use std::{
        fs::{File, OpenOptions},
        io::Write,
        os::fd::AsFd,
        path::PathBuf,
        thread,
    };

    use anyhow::{Context, Result, ensure};
    use wayland_client::{
        Connection, Dispatch, Proxy, QueueHandle, delegate_noop,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_output::WlOutput,
            wl_region::WlRegion, wl_registry::WlRegistry, wl_shm::Format, wl_shm::WlShm,
            wl_shm_pool::WlShmPool, wl_surface::WlSurface,
        },
    };
    use wayland_protocols::xdg::xdg_output::zv1::client::{
        zxdg_output_manager_v1::ZxdgOutputManagerV1,
        zxdg_output_v1::{self, ZxdgOutputV1},
    };
    use wayland_protocols_wlr::layer_shell::v1::client::{
        zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1},
        zwlr_layer_surface_v1::{self, Anchor, ZwlrLayerSurfaceV1},
    };

    use super::{FRAME, FRAMES, SIZE, draw};
    use crate::screen::Point;

    /// Sharp on screens up to this scale.
    const DETAIL: u32 = 2;

    #[derive(Default)]
    struct Stage {
        /// Position and size of each screen.
        screens: Vec<[i32; 4]>,
        ready: bool,
        closed: bool,
    }

    /// Where the desktop takes no such window, nothing happens but an error.
    pub fn play(at: Point) -> Result<()> {
        let connection = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<Stage>(&connection)?;
        let handle = queue.handle();
        let compositor: WlCompositor = globals.bind(&handle, 3..=4, ())?;
        let shell: ZwlrLayerShellV1 = globals.bind(&handle, 1..=4, ())?;
        let shm: WlShm = globals.bind(&handle, 1..=1, ())?;
        let places: ZxdgOutputManagerV1 = globals.bind(&handle, 1..=3, ())?;
        let mut stage = Stage::default();
        let mut outputs = vec![];
        for global in globals.contents().clone_list() {
            if global.interface == WlOutput::interface().name {
                let output: WlOutput = globals.registry().bind(global.name, 1, &handle, ());
                places.get_xdg_output(&output, &handle, outputs.len());
                outputs.push(output);
                stage.screens.push([0; 4]);
            }
        }
        queue.roundtrip(&mut stage)?;
        let (x, y) = (at.x as i32, at.y as i32);
        let holds = |[left, top, width, height]: &[i32; 4]| {
            (*left..left + width).contains(&x) && (*top..top + height).contains(&y)
        };
        let which = stage.screens.iter().position(holds);
        let which = which.context("the mouse is on no screen")?;
        let [left, top, ..] = stage.screens[which];

        let surface = compositor.create_surface(&handle, ());
        // Everything goes through to what lies below.
        let nothing = compositor.create_region(&handle, ());
        surface.set_input_region(Some(&nothing));
        surface.set_buffer_scale(DETAIL.cast_signed());
        let layer = shell.get_layer_surface(
            &surface,
            Some(&outputs[which]),
            Layer::Overlay,
            "borderust-ring".to_owned(),
            &handle,
            (),
        );
        layer.set_anchor(Anchor::Top | Anchor::Left);
        layer.set_exclusive_zone(-1);
        layer.set_size(SIZE, SIZE);
        let half = SIZE.cast_signed() / 2;
        layer.set_margin(y - top - half, 0, 0, x - left - half);
        surface.commit();

        let size = SIZE * DETAIL;
        let frames: Vec<u8> = (0..FRAMES).flat_map(|frame| draw(frame, size)).collect();
        let bytes = i32::try_from(frames.len())?;
        let file = share(&frames)?;
        let pool = shm.create_pool(file.as_fd(), bytes, &handle, ());
        while !stage.ready {
            queue.blocking_dispatch(&mut stage)?;
            ensure!(!stage.closed, "the desktop refused the window");
        }
        let size = size.cast_signed();
        let step = size * size * 4;
        for frame in 0..FRAMES.cast_signed() {
            let picture = pool.create_buffer(
                frame * step,
                size,
                size,
                size * 4,
                Format::Argb8888,
                &handle,
                (),
            );
            surface.attach(Some(&picture), 0, 0);
            surface.damage_buffer(0, 0, size, size);
            surface.commit();
            connection.flush()?;
            thread::sleep(FRAME);
        }
        layer.destroy();
        surface.destroy();
        queue.roundtrip(&mut stage)?;
        Ok(())
    }

    /// A file without a name that the desktop can read.
    fn share(content: &[u8]) -> Result<File> {
        let folder = std::env::var_os("XDG_RUNTIME_DIR").context("no runtime folder")?;
        let path = PathBuf::from(folder).join(format!("borderust-ring-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        std::fs::remove_file(&path)?;
        file.write_all(content)?;
        Ok(file)
    }

    impl Dispatch<ZxdgOutputV1, usize> for Stage {
        fn event(
            stage: &mut Self,
            _: &ZxdgOutputV1,
            event: <ZxdgOutputV1 as Proxy>::Event,
            which: &usize,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            let Some(screen) = stage.screens.get_mut(*which) else {
                return;
            };
            match event {
                zxdg_output_v1::Event::LogicalPosition { x, y } => {
                    (screen[0], screen[1]) = (x, y);
                }
                zxdg_output_v1::Event::LogicalSize { width, height } => {
                    (screen[2], screen[3]) = (width, height);
                }
                _ => {}
            }
        }
    }

    impl Dispatch<ZwlrLayerSurfaceV1, ()> for Stage {
        fn event(
            stage: &mut Self,
            layer: &ZwlrLayerSurfaceV1,
            event: <ZwlrLayerSurfaceV1 as Proxy>::Event,
            (): &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                    layer.ack_configure(serial);
                    stage.ready = true;
                }
                zwlr_layer_surface_v1::Event::Closed => stage.closed = true,
                _ => {}
            }
        }
    }

    impl Dispatch<WlRegistry, GlobalListContents> for Stage {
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

    delegate_noop!(Stage: ignore WlBuffer);
    delegate_noop!(Stage: ignore WlOutput);
    delegate_noop!(Stage: ignore WlShm);
    delegate_noop!(Stage: ignore WlSurface);
    delegate_noop!(Stage: WlCompositor);
    delegate_noop!(Stage: WlRegion);
    delegate_noop!(Stage: WlShmPool);
    delegate_noop!(Stage: ZwlrLayerShellV1);
    delegate_noop!(Stage: ZxdgOutputManagerV1);
}

#[cfg(windows)]
mod system {
    use std::{
        ptr::{copy_nonoverlapping, null, null_mut},
        thread,
    };

    use anyhow::{Result, ensure};
    use windows_sys::{
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE as Size, WPARAM},
            Graphics::Gdi::{
                AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
                CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
                SelectObject,
            },
            System::LibraryLoader::GetModuleHandleW,
            UI::{
                HiDpi::GetDpiForSystem,
                WindowsAndMessaging::{
                    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG,
                    PM_REMOVE, PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow,
                    ULW_ALPHA, UpdateLayeredWindow, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
                    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
                },
            },
        },
        w,
    };

    use super::{FRAME, FRAMES, SIZE, draw};
    use crate::screen::Point;

    /// Takes no focus and lets clicks through.
    pub fn play(at: Point) -> Result<()> {
        // SAFETY: plain function call without pointers.
        let size = SIZE * unsafe { GetDpiForSystem() } / 96;
        let signed = size.cast_signed();
        let corner = POINT {
            x: at.x as i32 - signed / 2,
            y: at.y as i32 - signed / 2,
        };
        let area = Size {
            cx: signed,
            cy: signed,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let format = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: signed,
                // Negative, so that the first line is the top one.
                biHeight: -signed,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: the window, the canvas and the picture belong to this thread
        // and are released once, after their last use. Each frame is exactly
        // as large as the picture.
        unsafe {
            let window = open();
            ensure!(!window.is_null(), "no window");
            let canvas = CreateCompatibleDC(null_mut());
            let mut pixels = null_mut();
            let picture =
                CreateDIBSection(canvas, &format, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            if !picture.is_null() && !pixels.is_null() {
                let before = SelectObject(canvas, picture);
                for frame in 0..FRAMES {
                    let content = draw(frame, size);
                    copy_nonoverlapping(content.as_ptr(), pixels.cast(), content.len());
                    UpdateLayeredWindow(
                        window,
                        null_mut(),
                        &corner,
                        &area,
                        canvas,
                        &POINT::default(),
                        0,
                        &blend,
                        ULW_ALPHA,
                    );
                    if frame == 0 {
                        ShowWindow(window, SW_SHOWNOACTIVATE);
                    }
                    let mut message = MSG::default();
                    while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                        DispatchMessageW(&message);
                    }
                    thread::sleep(FRAME);
                }
                SelectObject(canvas, before);
                DeleteObject(picture);
            }
            DeleteDC(canvas);
            DestroyWindow(window);
        }
        Ok(())
    }

    /// # Safety
    /// The window belongs to the calling thread, which has to destroy it.
    unsafe fn open() -> HWND {
        let class = w!("BorderustRing");
        // SAFETY: the class and its name live as long as the program.
        unsafe {
            let program = GetModuleHandleW(null());
            let looks = WNDCLASSW {
                lpfnWndProc: Some(handle),
                hInstance: program,
                lpszClassName: class,
                ..Default::default()
            };
            // Fails from the second time on, because it is there already.
            RegisterClassW(&looks);
            CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                class,
                null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                program,
                null(),
            )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_closes_and_fades() {
        // How far out the ring is, in the middle line, and how strong it is.
        let look = |frame| {
            let picture = draw(frame, SIZE);
            let line = &picture[(SIZE * SIZE / 2 * 4) as usize..][..(SIZE * 4) as usize];
            let strongest = line.chunks(4).map(|p| p[3]).max().unwrap();
            let first = line.chunks(4).position(|p| p[3] > 0);
            (first, strongest)
        };
        let ((first, strong), (middle, _)) = (look(0), look(FRAMES / 2));
        assert_eq!(strong, 255);
        assert!(first.unwrap() > 0 && first < middle);
        assert_eq!(look(FRAMES - 1), (None, 0));
    }
}
