//! Shows a short text on the screen, like the desktop does for the volume.

pub use system::show;

#[cfg(target_os = "linux")]
mod system {
    use anyhow::Result;
    use ashpd::zbus::{Connection, Proxy};

    /// KDE only. Other desktops do not offer this.
    pub fn show(text: String) {
        tokio::spawn(async move { ask_kde(&text).await });
    }

    async fn ask_kde(text: &str) -> Result<()> {
        let connection = Connection::session().await?;
        let service = Proxy::new(
            &connection,
            "org.kde.plasmashell",
            "/org/kde/osdService",
            "org.kde.osdService",
        )
        .await?;
        service
            .call_method("showText", &("input-mouse", text))
            .await?;
        Ok(())
    }
}

#[cfg(windows)]
mod system {
    use std::{
        ptr::{null, null_mut},
        sync::{
            Mutex, PoisonError,
            atomic::{AtomicU64, Ordering},
        },
        thread,
    };

    use windows_sys::{
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
            Graphics::Gdi::{
                BeginPaint, CLEARTYPE_QUALITY, CreateFontW, CreateSolidBrush, DT_CENTER,
                DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW,
                EndPaint, FW_SEMIBOLD, FillRect, PAINTSTRUCT, SelectObject, SetBkMode,
                SetTextColor, TRANSPARENT,
            },
            System::LibraryLoader::GetModuleHandleW,
            UI::{
                HiDpi::GetDpiForSystem,
                WindowsAndMessaging::{
                    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
                    GetClientRect, GetMessageW, GetSystemMetrics, LWA_ALPHA, MSG, PostQuitMessage,
                    RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNOACTIVATE,
                    SetLayeredWindowAttributes, SetTimer, ShowWindow, WM_DESTROY, WM_PAINT,
                    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
                },
            },
        },
        w,
    };

    /// Sizes at 96 dpi.
    const SIZE: (i32, i32) = (360, 64);
    const ABOVE_BOTTOM: i32 = 120;
    const BORDER: i32 = 1;
    const SHOW_MS: u32 = 1500;
    const TIMER: usize = 1;
    /// 0xBBGGRR
    const EDGE_COLOR: u32 = 0x001f_8aff;
    const FILL_COLOR: u32 = 0x0012_1110;
    const TEXT_COLOR: u32 = 0x00ec_eae8;

    static TEXT: Mutex<Vec<u16>> = Mutex::new(vec![]);
    /// Counts the texts, so that an older window makes room for a newer one.
    static LATEST: AtomicU64 = AtomicU64::new(0);

    /// Does not take the focus and lets clicks through.
    pub fn show(text: String) {
        *TEXT.lock().unwrap_or_else(PoisonError::into_inner) = text.encode_utf16().collect();
        let number = LATEST.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = thread::Builder::new()
            .name("borderust-notice".into())
            .spawn(move || window(number));
    }

    fn scaled(size: i32) -> i32 {
        // SAFETY: plain function call without pointers.
        size * unsafe { GetDpiForSystem() }.cast_signed() / 96
    }

    fn window(number: u64) {
        let class = w!("BorderustNotice");
        // SAFETY: a window of this thread, which also handles its messages.
        // The class and its name live as long as the program.
        unsafe {
            let program = GetModuleHandleW(null());
            let looks = WNDCLASSW {
                lpfnWndProc: Some(handle),
                hInstance: program,
                lpszClassName: class,
                ..Default::default()
            };
            // Fails from the second time on, because it is there already.
            RegisterClassW(&raw const looks);
            let (width, height) = (scaled(SIZE.0), scaled(SIZE.1));
            let window = CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                class,
                null(),
                WS_POPUP,
                (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
                GetSystemMetrics(SM_CYSCREEN) - height - scaled(ABOVE_BOTTOM),
                width,
                height,
                null_mut(),
                null_mut(),
                program,
                null(),
            );
            if window.is_null() {
                return;
            }
            SetLayeredWindowAttributes(window, 0, 240, LWA_ALPHA);
            ShowWindow(window, SW_SHOWNOACTIVATE);
            SetTimer(window, TIMER, SHOW_MS, None);
            let mut message = MSG::default();
            while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
                DispatchMessageW(&raw const message);
                if LATEST.load(Ordering::Relaxed) != number {
                    DestroyWindow(window);
                }
            }
        }
    }

    unsafe extern "system" fn handle(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: called by Windows with a window of this thread.
        unsafe {
            match message {
                WM_PAINT => paint(window),
                WM_TIMER => {
                    DestroyWindow(window);
                }
                WM_DESTROY => PostQuitMessage(0),
                _ => return DefWindowProcW(window, message, wparam, lparam),
            }
        }
        0
    }

    fn paint(window: HWND) {
        let mut text = TEXT.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let length = i32::try_from(text.len()).unwrap_or(0);
        // SAFETY: only called while Windows wants `window` painted. All
        // objects are released again after their last use.
        unsafe {
            let mut state = PAINTSTRUCT::default();
            let canvas = BeginPaint(window, &raw mut state);
            let mut area = RECT::default();
            GetClientRect(window, &raw mut area);
            for color in [EDGE_COLOR, FILL_COLOR] {
                let brush = CreateSolidBrush(color);
                FillRect(canvas, &raw const area, brush);
                DeleteObject(brush);
                let border = scaled(BORDER);
                area.left += border;
                area.top += border;
                area.right -= border;
                area.bottom -= border;
            }
            let font = CreateFontW(
                scaled(20),
                0,
                0,
                0,
                FW_SEMIBOLD.cast_signed(),
                0,
                0,
                0,
                0,
                0,
                0,
                CLEARTYPE_QUALITY.into(),
                0,
                w!("Segoe UI"),
            );
            let before = SelectObject(canvas, font);
            SetBkMode(canvas, TRANSPARENT.cast_signed());
            SetTextColor(canvas, TEXT_COLOR);
            DrawTextW(
                canvas,
                text.as_mut_ptr(),
                length,
                &raw mut area,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
            SelectObject(canvas, before);
            DeleteObject(font);
            EndPaint(window, &raw const state);
        }
    }
}
