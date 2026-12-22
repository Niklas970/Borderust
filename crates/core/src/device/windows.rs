//! Windows: a low-level hook reads the mouse, `SendInput` moves the pointer.

use std::{
    cell::{Cell, RefCell},
    mem::size_of,
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

use anyhow::{Context, Result, bail};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, POINT, RECT, TRUE, WPARAM},
    Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, INPUT, INPUT_0, INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE,
            MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
            MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
            MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP,
            MOUSEINPUT, SendInput, VK_ESCAPE, VK_LWIN, VK_RWIN, VK_SHIFT,
        },
        WindowsAndMessaging::{
            CallNextHookEx, GetCursorPos, GetMessageW, GetSystemMetrics, HC_ACTION, HHOOK,
            KBDLLHOOKSTRUCT, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, PostThreadMessageW,
            SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
            SetCursorPos, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
            WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
            WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
            WM_SYSKEYDOWN, WM_TIMER, WM_XBUTTONDOWN, WM_XBUTTONUP, XBUTTON1, XBUTTON2,
        },
    },
};

use super::{CaptureEvent, DeviceCommand, Mouse};
use crate::{
    protocol::{Button, Edge},
    screen::{Point, Rect, Screen},
};

const SCREEN_CHECK_MS: u32 = 2000;

/// Shared between the hook thread and the task that executes commands.
#[derive(Default)]
struct Shared {
    /// While set, the hook hides every mouse event from Windows.
    captured: AtomicBool,
    left_at: Mutex<POINT>,
}

impl Shared {
    /// Returns false if the mouse was not captured.
    fn release(&self, at: Option<Point>) -> bool {
        if !self.captured.swap(false, Ordering::SeqCst) {
            return false;
        }
        let point = match at {
            Some(point) => pixel(point),
            None => *self.left_at.lock().unwrap_or_else(PoisonError::into_inner),
        };
        // SAFETY: plain function call without pointers.
        unsafe { SetCursorPos(point.x, point.y) };
        true
    }
}

/// State of the hook thread. Windows calls the hooks on that thread only.
struct Hook {
    shared: Arc<Shared>,
    events: UnboundedSender<CaptureEvent>,
    edge: Edge,
    screen: RefCell<Screen>,
    /// Buttons pressed on this computer. No handover while dragging.
    pressed: Cell<u8>,
}

thread_local! {
    static HOOK: RefCell<Option<&'static Hook>> = const { RefCell::new(None) };
}

fn hook() -> Option<&'static Hook> {
    HOOK.with(|hook| *hook.borrow())
}

pub fn open(edge: Edge) -> Result<Mouse> {
    // Without this, Windows reports scaled coordinates that differ from what
    // the hook sees. Fails harmlessly if already set.
    // SAFETY: plain function call with a constant.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

    let screen = read_screen()?;
    let shared = Arc::new(Shared::default());
    let (events_in, events) = unbounded_channel();
    let (commands, commands_out) = unbounded_channel();
    let (ready_in, ready) = mpsc::channel();
    thread::Builder::new().name("maus-hook".into()).spawn({
        let (shared, screen) = (shared.clone(), screen.clone());
        move || {
            let hook = Hook {
                shared,
                events: events_in,
                edge,
                screen: RefCell::new(screen),
                pressed: Cell::new(0),
            };
            run_hooks(hook, &ready_in);
        }
    })?;
    let thread = ready.recv().context("Mausabfrage nicht gestartet")??;
    tokio::spawn(async move {
        execute_commands(&shared, commands_out).await;
        shared.release(None);
        // SAFETY: plain function call. The thread fetches messages.
        unsafe { PostThreadMessageW(thread, WM_QUIT, 0, 0) };
    });
    Ok(Mouse {
        screen,
        events,
        commands,
    })
}

fn run_hooks(hook: Hook, ready: &mpsc::Sender<Result<u32>>) {
    // A few bytes for each time sharing starts, in return for simple callbacks.
    HOOK.with(|slot| *slot.borrow_mut() = Some(Box::leak(Box::new(hook))));
    // SAFETY: both callbacks have the signature Windows expects and live in
    // this module, whose handle is passed along.
    let hooks = unsafe {
        let module = GetModuleHandleW(null());
        [
            SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), module, 0),
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), module, 0),
        ]
    };
    // SAFETY: plain function call, the timer belongs to this thread.
    let installed = hooks.iter().all(|hook| !hook.is_null())
        && unsafe { SetTimer(null_mut(), 0, SCREEN_CHECK_MS, None) } != 0;
    if !installed {
        let error = std::io::Error::last_os_error();
        remove(hooks);
        let _ = ready.send(Err(error).context("Windows erlaubt keine Mausabfrage"));
        return;
    }
    // SAFETY: plain function call.
    let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));

    let mut message = MSG::default();
    // Low-level hooks are only called while their thread fetches messages.
    // SAFETY: `message` is valid for writing during the call.
    while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
        if message.message == WM_TIMER {
            check_screen();
        }
    }
    remove(hooks);
}

fn remove(hooks: [HHOOK; 2]) {
    for hook in hooks.into_iter().filter(|hook| !hook.is_null()) {
        // SAFETY: the hook was installed by this thread and is removed once.
        unsafe { UnhookWindowsHookEx(hook) };
    }
}

fn check_screen() {
    let (Some(hook), Ok(screen)) = (hook(), read_screen()) else {
        return;
    };
    if *hook.screen.borrow() != screen {
        hook.screen.replace(screen.clone());
        let _ = hook.events.send(CaptureEvent::ScreenChanged(screen));
    }
}

unsafe extern "system" fn on_mouse(code: i32, kind: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && let Some(hook) = hook()
    {
        // SAFETY: for HC_ACTION, `data` points to this structure.
        let info = unsafe { &*(data as *const MSLLHOOKSTRUCT) };
        // Injected events come from a program, for example from ourselves.
        if info.flags & LLMHF_INJECTED == 0 && hook.mouse(kind as u32, info) {
            return 1;
        }
    }
    // SAFETY: passes the unchanged arguments on, as required.
    unsafe { CallNextHookEx(null_mut(), code, kind, data) }
}

unsafe extern "system" fn on_key(code: i32, kind: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && matches!(kind as u32, WM_KEYDOWN | WM_SYSKEYDOWN)
        && let Some(hook) = hook()
    {
        // SAFETY: for HC_ACTION, `data` points to this structure.
        let info = unsafe { &*(data as *const KBDLLHOOKSTRUCT) };
        // Win+Shift+Esc, the same combination KDE uses.
        if info.vkCode == u32::from(VK_ESCAPE)
            && is_down(VK_SHIFT)
            && (is_down(VK_LWIN) || is_down(VK_RWIN))
            && hook.shared.release(None)
        {
            let _ = hook.events.send(CaptureEvent::Stopped);
            return 1;
        }
    }
    // SAFETY: passes the unchanged arguments on, as required.
    unsafe { CallNextHookEx(null_mut(), code, kind, data) }
}

fn is_down(key: u16) -> bool {
    // SAFETY: plain function call without pointers.
    unsafe { GetAsyncKeyState(key.into()) < 0 }
}

impl Hook {
    /// Returns true if Windows must not see the event.
    fn mouse(&self, kind: u32, info: &MSLLHOOKSTRUCT) -> bool {
        // Upper half of `mouseData`: which X button, or how far the wheel went.
        let detail = (info.mouseData >> 16) as u16;
        let captured = self.shared.captured.load(Ordering::SeqCst);
        if let Some((button, pressed)) = button_event(kind, detail) {
            if captured {
                let _ = self.events.send(CaptureEvent::Button { button, pressed });
            }
            let bit = 1 << button as u8;
            let others = self.pressed.get() & !bit;
            let down = pressed && !captured;
            self.pressed.set(if down { others | bit } else { others });
            return captured;
        }
        match kind {
            WM_MOUSEMOVE if captured => {
                // Windows does not move the pointer for hidden events. The
                // difference is therefore the movement of this event alone.
                if let Some(cursor) = cursor() {
                    let _ = self.events.send(CaptureEvent::Motion {
                        dx: (info.pt.x - cursor.x) as f32,
                        dy: (info.pt.y - cursor.y) as f32,
                    });
                }
            }
            WM_MOUSEMOVE => return self.pressed.get() == 0 && self.try_cross(info.pt),
            WM_MOUSEWHEEL if captured => {
                // Windows counts upwards, the protocol downwards.
                let y = -i32::from(detail as i16);
                let _ = self.events.send(CaptureEvent::Scroll { x: 0, y });
            }
            WM_MOUSEHWHEEL if captured => {
                let x = i32::from(detail as i16);
                let _ = self.events.send(CaptureEvent::Scroll { x, y: 0 });
            }
            _ => {}
        }
        captured
    }

    fn try_cross(&self, to: POINT) -> bool {
        let Some(from) = cursor() else {
            return false;
        };
        let (position, center) = {
            let screen = self.screen.borrow();
            let Some(position) = screen.crossing(point(from), point(to), self.edge, 0.0) else {
                return false;
            };
            (position, pixel(screen.center()))
        };
        *self
            .shared
            .left_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = from;
        self.shared.captured.store(true, Ordering::SeqCst);
        // At the edge, Windows could cut off movements towards the outside.
        // SAFETY: plain function call without pointers.
        unsafe { SetCursorPos(center.x, center.y) };
        let _ = self.events.send(CaptureEvent::Crossed { position });
        true
    }
}

fn button_event(kind: u32, detail: u16) -> Option<(Button, bool)> {
    let extra = match detail {
        XBUTTON1 => Some(Button::Back),
        XBUTTON2 => Some(Button::Forward),
        _ => None,
    };
    Some(match kind {
        WM_LBUTTONDOWN => (Button::Left, true),
        WM_LBUTTONUP => (Button::Left, false),
        WM_RBUTTONDOWN => (Button::Right, true),
        WM_RBUTTONUP => (Button::Right, false),
        WM_MBUTTONDOWN => (Button::Middle, true),
        WM_MBUTTONUP => (Button::Middle, false),
        WM_XBUTTONDOWN => (extra?, true),
        WM_XBUTTONUP => (extra?, false),
        _ => return None,
    })
}

fn cursor() -> Option<POINT> {
    let mut point = POINT::default();
    // SAFETY: `point` is valid for writing during the call.
    (unsafe { GetCursorPos(&mut point) } != 0).then_some(point)
}

fn point(pixel: POINT) -> Point {
    Point {
        x: pixel.x.into(),
        y: pixel.y.into(),
    }
}

fn pixel(point: Point) -> POINT {
    POINT {
        x: point.x.round() as i32,
        y: point.y.round() as i32,
    }
}

fn read_screen() -> Result<Screen> {
    unsafe extern "system" fn add(_: HMONITOR, _: HDC, rect: *mut RECT, list: LPARAM) -> i32 {
        // SAFETY: Windows passes a valid rectangle and, unchanged, the pointer
        // to `monitors` from below, which nothing else uses meanwhile.
        let (rect, list) = unsafe { (&*rect, &mut *(list as *mut Vec<Rect>)) };
        list.push(Rect {
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        });
        TRUE
    }
    let mut monitors: Vec<Rect> = vec![];
    let list = &raw mut monitors as LPARAM;
    // SAFETY: `add` has the expected signature and `list` outlives the call.
    if unsafe { EnumDisplayMonitors(null_mut(), null(), Some(add), list) } == 0 {
        bail!("Bildschirme nicht lesbar");
    }
    Screen::new(monitors)
}

async fn execute_commands(shared: &Shared, mut commands: UnboundedReceiver<DeviceCommand>) {
    let mut failed = false;
    while let Some(command) = commands.recv().await {
        let sent = match command {
            DeviceCommand::Release { at } => {
                shared.release(at);
                continue;
            }
            DeviceCommand::MoveTo(point) => move_to(point),
            DeviceCommand::Button { button, pressed } => press(button, pressed),
            DeviceCommand::Scroll { x, y } => scroll(x, y),
        };
        // Happens on the lock screen, among others. Once is enough.
        if !sent && !failed {
            eprintln!("Windows blockiert gerade die Maussteuerung");
        }
        failed = !sent;
    }
}

fn send(flags: MOUSE_EVENT_FLAGS, x: i32, y: i32, data: i32) -> bool {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    // SAFETY: passes exactly one valid structure and its size.
    unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) == 1 }
}

fn move_to(point: Point) -> bool {
    // SAFETY: plain function calls without pointers.
    let (left, top, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    let target = pixel(point);
    send(
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
        normalize(target.x - left, width),
        normalize(target.y - top, height),
        0,
    )
}

/// Windows divides the whole desktop into 65536 steps. Aims at the middle of
/// the pixel, so rounding cannot hit its neighbour.
fn normalize(pixel: i32, size: i32) -> i32 {
    ((f64::from(pixel) + 0.5) * 65536.0 / f64::from(size.max(1))) as i32
}

fn press(button: Button, pressed: bool) -> bool {
    let (down, up, data) = match button {
        Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
        Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
        Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
        Button::Back => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON1),
        Button::Forward => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON2),
    };
    send(if pressed { down } else { up }, 0, 0, data.into())
}

fn scroll(x: i32, y: i32) -> bool {
    (x == 0 || send(MOUSEEVENTF_HWHEEL, 0, 0, x))
        && (y == 0 || send(MOUSEEVENTF_WHEEL, 0, 0, y.saturating_neg()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pixel_is_reachable() {
        for size in [1080, 1920, 2560, 7680] {
            for pixel in 0..size {
                let hit = i64::from(normalize(pixel, size)) * i64::from(size) / 65536;
                assert_eq!(hit, i64::from(pixel), "{pixel} of {size}");
            }
        }
    }

    /// Moves the real pointer, so it only runs on request.
    #[tokio::test]
    #[ignore = "bewegt die echte Maus"]
    async fn the_real_pointer_follows() {
        let mouse = open(Edge::Right).unwrap();
        for position in [0.2, 0.8] {
            let target = mouse.screen.entry(Edge::Right, position);
            mouse.commands.send(DeviceCommand::MoveTo(target)).unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            let (seen, wanted) = (cursor().unwrap(), pixel(target));
            assert_eq!((seen.x, seen.y), (wanted.x, wanted.y));
        }
    }
}
