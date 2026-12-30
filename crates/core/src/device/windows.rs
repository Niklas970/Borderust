//! Windows: low-level hooks read mouse and keyboard, `SendInput` imitates them.

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    mem::size_of,
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex, PoisonError, RwLock,
        atomic::{AtomicBool, AtomicPtr, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    time::{Instant, sleep_until},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, TRUE, WPARAM},
        Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR},
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Input::KeyboardAndMouse::*,
            Shell::{
                QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
                SHQueryUserNotificationState,
            },
            WindowsAndMessaging::*,
        },
    },
    w,
};

use super::{Action, CaptureEvent, DeviceCommand, Keyboard, Mouse, Watch};
use crate::{
    identity::Fingerprint,
    journal::{self, Station},
    keys::{self, Held},
    protocol::{Button, Key},
    screen::{Point, Rect, Screen, Side},
    tr,
};

/// Large enough for the pointer to stay on it.
const COVER_SIZE: i32 = 16;
/// Tells the cover that the mouse may be back.
const UNCOVER: u32 = WM_APP;
const SCREEN_CHECK_MS: u32 = 2000;
/// A pause longer than this means the mouse no longer pushes against the edge.
const PUSH_PAUSE: Duration = Duration::from_millis(150);
/// Windows inserts this left Ctrl before AltGr and does so again over there.
const ALT_GR_CTRL: u32 = 0x21d;
const TEST_MARK: usize = 0x7e57;

/// Shared between the hook thread and the task that executes commands.
struct Shared {
    watch: RwLock<Watch>,
    /// While set, the hooks hide every event from Windows.
    captured: AtomicBool,
    left_at: Mutex<POINT>,
    /// See [`open_cover`].
    cover: AtomicPtr<c_void>,
}

impl Shared {
    fn watch(&self) -> Watch {
        let watch = self.watch.read();
        watch.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Whether the keys belong to a peer.
    fn hides_keys(&self, keyboard: Keyboard) -> bool {
        match keyboard {
            Keyboard::WithMouse => self.captured.load(Ordering::SeqCst),
            Keyboard::Here => false,
            Keyboard::Away => true,
        }
    }

    /// Does not wait for anyone. Returns false if the keyboard was here.
    fn type_here(&self) -> bool {
        let watch = self.watch.write();
        let mut watch = watch.unwrap_or_else(PoisonError::into_inner);
        let was_away = watch.keyboard == Keyboard::Away;
        if was_away {
            watch.keyboard = Keyboard::Here;
        }
        was_away
    }

    /// Returns false if the mouse was not captured.
    fn release(&self, at: Option<Point>) -> bool {
        if !self.captured.load(Ordering::SeqCst) {
            return false;
        }
        let point = match at {
            Some(point) => pixel(point),
            None => *self.left_at.lock().unwrap_or_else(PoisonError::into_inner),
        };
        // SAFETY: plain function call without pointers.
        unsafe { SetCursorPos(point.x, point.y) };
        // Only now, or a movement in between starts where the pointer waited.
        let released = self.captured.swap(false, Ordering::SeqCst);
        uncover(self.cover.load(Ordering::SeqCst));
        released
    }
}

/// State of the hook thread. Windows calls the hooks on that thread only.
struct Hook {
    shared: Arc<Shared>,
    events: UnboundedSender<CaptureEvent>,
    screen: RefCell<Screen>,
    /// Buttons pressed on this computer. No handover while dragging.
    pressed: Cell<u8>,
    /// Every key that is physically down.
    held: RefCell<Held>,
    /// Keys whose press Windows has seen. It must also see their release.
    known: RefCell<Vec<Key>>,
    /// First and last time the mouse pushed against an edge.
    push: Cell<Option<(Side, Instant, Instant)>>,
    last: Cell<Option<Fingerprint>>,
}

thread_local! {
    static HOOK: RefCell<Option<&'static Hook>> = const { RefCell::new(None) };
}

fn hook() -> Option<&'static Hook> {
    HOOK.with(|hook| *hook.borrow())
}

pub fn open(watch: Watch) -> Result<Mouse> {
    // Without this, Windows reports scaled coordinates that differ from what
    // the hook sees. Fails harmlessly if already set.
    // SAFETY: plain function call with a constant.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

    let screen = read_screen()?;
    let shared = Arc::new(Shared {
        watch: RwLock::new(watch),
        captured: AtomicBool::new(false),
        left_at: Mutex::default(),
        cover: AtomicPtr::default(),
    });
    let (events_in, events) = unbounded_channel();
    let (commands, commands_out) = unbounded_channel();
    let (ready_in, ready) = mpsc::channel();
    thread::Builder::new().name("maus-hook".into()).spawn({
        let (shared, screen) = (shared.clone(), screen.clone());
        move || {
            let hook = Hook {
                shared,
                events: events_in,
                screen: RefCell::new(screen),
                pressed: Cell::new(0),
                held: RefCell::default(),
                known: RefCell::default(),
                push: Cell::new(None),
                last: Cell::new(None),
            };
            run_hooks(hook, &ready_in);
        }
    })?;
    let thread = ready.recv().context("reading the mouse did not start")??;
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
    let cover = open_cover();
    hook.shared.cover.store(cover, Ordering::SeqCst);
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
        let _ = ready.send(Err(error).with_context(|| {
            tr!(
                "Windows erlaubt keine Mausabfrage",
                "Windows does not allow reading the mouse"
            )
        }));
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
            forget_lost_keys();
        } else {
            // SAFETY: a message from Windows, unchanged.
            unsafe { DispatchMessageW(&message) };
        }
    }
    remove(hooks);
    // Otherwise it stays until the program ends.
    // SAFETY: created by this thread and destroyed once.
    unsafe { DestroyWindow(cover) };
}

fn remove(hooks: [HHOOK; 2]) {
    for hook in hooks.into_iter().filter(|hook| !hook.is_null()) {
        // SAFETY: the hook was installed by this thread and is removed once.
        unsafe { UnhookWindowsHookEx(hook) };
    }
}

/// An invisible window that hides the pointer above it. If the program
/// crashes, the window disappears and the pointer is back.
fn open_cover() -> HWND {
    let class = w!("BorderustCover");
    // SAFETY: a window of this thread, which also handles its messages. The
    // class and its name live as long as the program.
    unsafe {
        let program = GetModuleHandleW(null());
        let looks = WNDCLASSW {
            lpfnWndProc: Some(on_cover),
            hInstance: program,
            lpszClassName: class,
            ..Default::default()
        };
        // Fails from the second time on, because it is there already.
        RegisterClassW(&looks);
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            class,
            null(),
            WS_POPUP,
            0,
            0,
            COVER_SIZE,
            COVER_SIZE,
            null_mut(),
            null_mut(),
            program,
            null(),
        );
        // Windows ignores windows that cannot be seen at all.
        SetLayeredWindowAttributes(window, 0, 1, LWA_ALPHA);
        window
    }
}

/// Only for the thread of the window.
fn cover(window: HWND, at: POINT) {
    // SAFETY: plain function call. Without a window, it does nothing.
    unsafe {
        SetWindowPos(
            window,
            HWND_TOPMOST,
            at.x - COVER_SIZE / 2,
            at.y - COVER_SIZE / 2,
            COVER_SIZE,
            COVER_SIZE,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

fn uncover(window: HWND) {
    if !window.is_null() {
        // SAFETY: plain function call. Fails harmlessly without the window.
        unsafe { PostMessageW(window, UNCOVER, 0, 0) };
    }
}

unsafe extern "system" fn on_cover(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: called by Windows with a window of this thread.
    unsafe {
        match message {
            WM_SETCURSOR => {
                SetCursor(null_mut());
                1
            }
            // The mouse may have left again in the meantime.
            UNCOVER => {
                if !hook().is_some_and(|hook| hook.shared.captured.load(Ordering::SeqCst)) {
                    ShowWindow(window, SW_HIDE);
                }
                0
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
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

/// The lock screen swallows releases, for example after Win+L.
fn forget_lost_keys() {
    let Some(hook) = hook() else {
        return;
    };
    // While they go elsewhere, Windows does not know what is down.
    if hook.shared.hides_keys(hook.shared.watch().keyboard) {
        return;
    }
    let is_down = |key: &Key| {
        let Some((scan, extended)) = keys::to_scan_code(*key) else {
            return false;
        };
        let prefix = if extended { 0xe000 } else { 0 };
        // SAFETY: plain function calls without pointers.
        unsafe {
            let code = MapVirtualKeyW(u32::from(scan) | prefix, MAPVK_VSC_TO_VK_EX);
            GetAsyncKeyState(code as i32) < 0
        }
    };
    hook.held.borrow_mut().retain(is_down);
    hook.known.borrow_mut().retain(is_down);
}

unsafe extern "system" fn on_mouse(code: i32, kind: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && let Some(hook) = hook()
    {
        // SAFETY: for HC_ACTION, `data` points to this structure.
        let info = unsafe { &*(data as *const MSLLHOOKSTRUCT) };
        if !is_imitated(info.flags & LLMHF_INJECTED != 0, info.dwExtraInfo) {
            if hook.mouse(kind as u32, info) {
                return 1;
            }
        } else if is_touch(info.dwExtraInfo) && kind as u32 == WM_LBUTTONDOWN {
            let _ = hook.events.send(CaptureEvent::Clicked);
        }
    }
    // SAFETY: passes the unchanged arguments on, as required.
    unsafe { CallNextHookEx(null_mut(), code, kind, data) }
}

unsafe extern "system" fn on_key(code: i32, kind: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && let Some(hook) = hook()
    {
        // SAFETY: for HC_ACTION, `data` points to this structure.
        let info = unsafe { &*(data as *const KBDLLHOOKSTRUCT) };
        if !is_imitated(info.flags & LLKHF_INJECTED != 0, info.dwExtraInfo) && hook.key(info) {
            return 1;
        }
    }
    // SAFETY: passes the unchanged arguments on, as required.
    unsafe { CallNextHookEx(null_mut(), code, kind, data) }
}

/// Injected events come from a program, for example from ourselves. The tests
/// mark theirs, because nobody touches a real mouse there.
fn is_imitated(injected: bool, mark: usize) -> bool {
    injected && !(cfg!(test) && mark == TEST_MARK)
}

/// Windows itself imitates a mouse for touchscreens and pens, and marks that.
fn is_touch(mark: usize) -> bool {
    mark & 0xffff_ff00 == 0xff51_5700
}

fn is_fullscreen() -> bool {
    let mut state = 0;
    // SAFETY: `state` is valid for writing during the call.
    let asked = unsafe { SHQueryUserNotificationState(&mut state) } >= 0;
    asked
        && matches!(
            state,
            QUNS_BUSY | QUNS_PRESENTATION_MODE | QUNS_RUNNING_D3D_FULL_SCREEN
        )
}

impl Hook {
    /// Returns true if Windows must not see the event.
    fn key(&self, info: &KBDLLHOOKSTRUCT) -> bool {
        let watch = self.shared.watch();
        let hidden = self.shared.hides_keys(watch.keyboard);
        if info.scanCode == ALT_GR_CTRL {
            return hidden;
        }
        let key = if info.vkCode == u32::from(VK_PAUSE) {
            Some(keys::PAUSE)
        } else {
            let extended = info.flags & LLKHF_EXTENDED != 0;
            keys::from_scan_code(info.scanCode as u16, extended)
        };
        let Some(key) = key else {
            return hidden;
        };
        let pressed = info.flags & LLKHF_UP == 0;
        let is_new = self.held.borrow_mut().update(key, pressed);
        if pressed && is_new {
            if self.held.borrow().is_emergency(key) {
                let (typed, moved) = (self.shared.type_here(), self.shared.release(None));
                if moved {
                    let _ = self.events.send(CaptureEvent::Stopped);
                }
                if typed || moved {
                    let _ = self.events.send(CaptureEvent::TypeHere);
                    return true;
                }
            }
            let shortcut = watch.shortcut(&self.held.borrow(), key);
            match shortcut {
                Some(Action::Switch(who)) => self.switch(&watch, who),
                Some(Action::Stay) => {
                    let _ = self.events.send(CaptureEvent::Stay);
                }
                Some(Action::Type) => {
                    let _ = self.events.send(CaptureEvent::Type);
                }
                None => {}
            }
            if shortcut.is_some() {
                return true;
            }
        }
        let mut known = self.known.borrow_mut();
        let was_known = known.iter().position(|k| *k == key);
        if let (Some(at), false) = (was_known, pressed) {
            known.remove(at);
            return false;
        }
        if !hidden {
            if pressed && was_known.is_none() {
                known.push(key);
            }
            return false;
        }
        // The other computer repeats held keys by itself.
        if is_new {
            let _ = self.events.send(CaptureEvent::Key { key, pressed });
        }
        true
    }

    /// Brings the mouse to this peer or to the one visited last. If it is
    /// already there, brings it back.
    fn switch(&self, watch: &Watch, who: Option<Fingerprint>) {
        if self.shared.release(None) {
            let _ = self.events.send(CaptureEvent::Stopped);
            if who.is_none() || who == self.last.get() {
                return;
            }
        }
        if let (Some((to, arrival)), Some(at)) = (watch.target(who, self.last.get()), cursor()) {
            self.capture(to, arrival, at);
        }
    }

    fn mouse(&self, kind: u32, info: &MSLLHOOKSTRUCT) -> bool {
        // Upper half of `mouseData`: which X button, or how far the wheel went.
        let detail = (info.mouseData >> 16) as u16;
        let captured = self.shared.captured.load(Ordering::SeqCst);
        if let Some((button, pressed)) = button_event(kind, detail) {
            if captured {
                let _ = self.events.send(CaptureEvent::Button { button, pressed });
            } else if pressed {
                let _ = self.events.send(CaptureEvent::Clicked);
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
        let watch = self.shared.watch();
        let crossing = {
            let screen = self.screen.borrow();
            let monitors = screen.monitors();
            let known = watch
                .ways
                .iter()
                .filter(|way| monitors.contains(&way.exit.monitor));
            known
                .filter_map(|way| Some((*way, way.exit.crossing(point(from), point(to), 0.0)?)))
                .find(|(way, at)| !way.exit.in_corner(*at, watch.corner.into()))
        };
        let Some((way, position)) = crossing else {
            return false;
        };
        let Some(peer) = way.to else {
            return false;
        };
        if watch.stay || !self.held.borrow().has(watch.hold_key) {
            return false;
        }
        if watch.fullscreen_lock && is_fullscreen() {
            return false;
        }
        if !self.pushed_long_enough(way.exit, watch.delay) {
            // Between two monitors Windows would let the pointer through
            // before the time is over.
            return self
                .screen
                .borrow()
                .is_inner(way.exit.edge, &way.exit.monitor);
        }
        self.capture(peer, way.entrance.entry(position), from);
        true
    }

    fn pushed_long_enough(&self, side: Side, delay: Duration) -> bool {
        let now = Instant::now();
        let first = match self.push.get() {
            Some((same, first, last)) if same == side && now - last < PUSH_PAUSE => first,
            _ => now,
        };
        self.push.set(Some((side, first, now)));
        now - first >= delay
    }

    fn capture(&self, to: Fingerprint, at: Point, from: POINT) {
        self.push.set(None);
        self.last.set(Some(to));
        let center = pixel(self.screen.borrow().center());
        *self
            .shared
            .left_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = from;
        self.shared.captured.store(true, Ordering::SeqCst);
        cover(self.shared.cover.load(Ordering::SeqCst), center);
        // At the edge, Windows could cut off movements towards the outside.
        // SAFETY: plain function call without pointers.
        unsafe { SetCursorPos(center.x, center.y) };
        let _ = self.events.send(CaptureEvent::Crossed { to, at });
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
        bail!(
            "{}",
            tr!("Bildschirme nicht lesbar", "Cannot read the screens")
        );
    }
    Screen::new(monitors)
}

async fn execute_commands(shared: &Shared, mut commands: UnboundedReceiver<DeviceCommand>) {
    let mut failed = false;
    let mut repeat = Repeat::default();
    loop {
        let command = tokio::select! {
            command = commands.recv() => command,
            key = repeat.next() => Some(DeviceCommand::Key { key, pressed: true }),
        };
        let Some(command) = command else {
            return;
        };
        let sent = match command {
            DeviceCommand::Release { at } => {
                shared.release(at);
                continue;
            }
            DeviceCommand::Watch(watch) => {
                *shared.watch.write().unwrap_or_else(PoisonError::into_inner) = watch;
                continue;
            }
            DeviceCommand::MoveTo(point) => move_to(point),
            DeviceCommand::Button { button, pressed } => press(button, pressed),
            DeviceCommand::Scroll { x, y } => scroll(x, y),
            DeviceCommand::Key { key, pressed } => {
                repeat.update(key, pressed);
                let sent = send_key(key, pressed);
                let station = if sent {
                    Station::Imitated
                } else {
                    Station::Refused
                };
                journal::count_key(station, pressed);
                sent
            }
        };
        // Happens on the lock screen, among others. Once is enough.
        if !sent && !failed {
            journal::note("Windows is blocking the control right now");
        }
        failed = !sent;
    }
}

/// Repeats a held key. Windows leaves this to real keyboards.
#[derive(Default)]
struct Repeat(Option<(Key, Instant)>);

impl Repeat {
    fn update(&mut self, key: Key, pressed: bool) {
        match self.0 {
            // Our own repetition.
            Some((held, _)) if pressed && held == key => {
                self.0 = Some((key, Instant::now() + repeat_interval()));
            }
            _ if pressed && keys::repeats(key) => {
                self.0 = Some((key, Instant::now() + repeat_delay()));
            }
            Some((held, _)) if held == key => self.0 = None,
            _ => {}
        }
    }

    async fn next(&self) -> Key {
        match self.0 {
            Some((key, at)) => {
                sleep_until(at).await;
                key
            }
            None => std::future::pending().await,
        }
    }
}

fn keyboard_setting(which: SYSTEM_PARAMETERS_INFO_ACTION) -> u32 {
    let mut value = 0u32;
    // SAFETY: both settings write a number of this size.
    let read = unsafe { SystemParametersInfoW(which, 0, (&raw mut value).cast(), 0) };
    if read == 0 { 1 } else { value }
}

/// Windows counts from 0 (a quarter of a second) to 3 (a whole one).
fn repeat_delay() -> Duration {
    Duration::from_millis(250 * u64::from(keyboard_setting(SPI_GETKEYBOARDDELAY).min(3) + 1))
}

/// Windows counts from 0 (2.5 times per second) to 31 (30 times).
fn repeat_interval() -> Duration {
    let speed = keyboard_setting(SPI_GETKEYBOARDSPEED).min(31) as f32;
    Duration::from_secs_f32(1.0 / (2.5 + speed * 27.5 / 31.0))
}

fn send_key(key: Key, pressed: bool) -> bool {
    let (virtual_key, scan, extended) = if key == keys::PAUSE {
        (VK_PAUSE, 0, false)
    } else if let Some((scan, extended)) = keys::to_scan_code(key) {
        (0, scan, extended)
    } else {
        // Windows does not know this key. Nothing is blocked.
        return true;
    };
    let mut flags = 0;
    for (set, flag) in [
        (virtual_key == 0, KEYEVENTF_SCANCODE),
        (extended, KEYEVENTF_EXTENDEDKEY),
        (!pressed, KEYEVENTF_KEYUP),
    ] {
        if set {
            flags |= flag;
        }
    }
    let ki = KEYBDINPUT {
        wVk: virtual_key,
        wScan: scan,
        dwFlags: flags,
        time: 0,
        dwExtraInfo: 0,
    };
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki },
    };
    // SAFETY: passes exactly one valid structure and its size.
    unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) == 1 }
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
    // SAFETY: plain function call without pointers.
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    // Windows swaps them once more, as for a real mouse.
    let button = match button {
        Button::Left if swapped => Button::Right,
        Button::Right if swapped => Button::Left,
        button => button,
    };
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
    use crate::{config::Config, plan::Way, protocol::Edge};

    const PEER: Fingerprint = Fingerprint::from_bytes([1; 32]);

    /// The right edge of the first monitor.
    fn right(screen: &Screen) -> Side {
        Side::whole(screen.monitors()[0], Edge::Right)
    }

    /// It leads to a peer.
    fn watch() -> Watch {
        let exit = right(&read_screen().unwrap());
        let way = Way {
            from: None,
            exit,
            to: Some(PEER),
            entrance: exit,
        };
        Watch {
            ways: vec![way],
            fullscreen_lock: false,
            ..Watch::new(&Config::default())
        }
    }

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
    #[ignore = "moves the real mouse"]
    async fn the_real_pointer_follows_and_hides() {
        let mouse = open(Watch::new(&Config::default())).unwrap();
        for position in [0.2, 0.8] {
            let target = right(&mouse.screen).entry(position);
            mouse.commands.send(DeviceCommand::MoveTo(target)).unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            let (seen, wanted) = (cursor().unwrap(), pixel(target));
            assert_eq!((seen.x, seen.y), (wanted.x, wanted.y));
        }

        let is_visible = || {
            let mut message = MSG::default();
            for _ in 0..20 {
                // SAFETY: both structures are valid for writing.
                unsafe {
                    while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                        DispatchMessageW(&message);
                    }
                }
                thread::sleep(Duration::from_millis(10));
            }
            let mut info = CURSORINFO {
                cbSize: size_of::<CURSORINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: `info` is valid and knows its size.
            assert!(unsafe { GetCursorInfo(&mut info) } != 0);
            !info.hCursor.is_null()
        };
        let window = open_cover();
        assert!(!window.is_null());
        assert!(is_visible());
        cover(window, cursor().unwrap());
        assert!(!is_visible(), "the pointer is still there");
        uncover(window);
        assert!(is_visible(), "the pointer stays hidden");
    }

    /// What a real mouse or keyboard would do.
    fn touch(input: INPUT_0, kind: INPUT_TYPE) {
        let input = INPUT {
            r#type: kind,
            Anonymous: input,
        };
        // SAFETY: passes exactly one valid structure and its size.
        let sent = unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
        assert_eq!(sent, 1);
    }

    fn push(dx: i32) {
        let mi = MOUSEINPUT {
            dx,
            dwFlags: MOUSEEVENTF_MOVE,
            dwExtraInfo: TEST_MARK,
            ..Default::default()
        };
        touch(INPUT_0 { mi }, INPUT_MOUSE);
    }

    fn strike(key: Key, pressed: bool) {
        let (scan, _) = keys::to_scan_code(key).unwrap();
        let up = if pressed { 0 } else { KEYEVENTF_KEYUP };
        let ki = KEYBDINPUT {
            wScan: scan,
            dwFlags: KEYEVENTF_SCANCODE | up,
            dwExtraInfo: TEST_MARK,
            ..Default::default()
        };
        touch(INPUT_0 { ki }, INPUT_KEYBOARD);
    }

    #[tokio::test]
    #[ignore = "uses the real mouse"]
    async fn the_real_buttons_stay_what_they_are_when_swapped() {
        let is_down = |button: u16| {
            // SAFETY: plain function call without pointers.
            unsafe { GetAsyncKeyState(button.into()) < 0 }
        };
        struct Swapped;
        impl Drop for Swapped {
            fn drop(&mut self) {
                // SAFETY: plain function call without pointers.
                unsafe { SwapMouseButton(0) };
            }
        }
        let mut mouse = open(watch()).unwrap();
        // SAFETY: plain function call without pointers.
        unsafe { SwapMouseButton(1) };
        let _swapped = Swapped;

        // The peer clicks here. Windows reports the real button, not its
        // meaning.
        for (button, real) in [(Button::Left, VK_RBUTTON), (Button::Right, VK_LBUTTON)] {
            for pressed in [true, false] {
                let command = DeviceCommand::Button { button, pressed };
                mouse.commands.send(command).unwrap();
                pause(100).await;
                assert_eq!(is_down(real), pressed, "{button:?}");
            }
        }

        // The other direction: the right button is the one that selects.
        let start = pixel(right(&mouse.screen).entry(0.5));
        // SAFETY: plain function call without pointers.
        unsafe { SetCursorPos(start.x, start.y) };
        for _ in 0..5 {
            push(20);
            pause(20).await;
        }
        for dw_flags in [MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP] {
            let mi = MOUSEINPUT {
                dwFlags: dw_flags,
                dwExtraInfo: TEST_MARK,
                ..Default::default()
            };
            touch(INPUT_0 { mi }, INPUT_MOUSE);
            pause(50).await;
        }
        let mut heard = vec![];
        while let Ok(event) = mouse.events.try_recv() {
            if let CaptureEvent::Button { button, .. } = event {
                heard.push(button);
            }
        }
        let release = DeviceCommand::Release { at: None };
        mouse.commands.send(release).unwrap();
        pause(100).await;
        assert_eq!(heard, [Button::Left, Button::Left]);
    }

    async fn pause(milliseconds: u64) {
        tokio::time::sleep(Duration::from_millis(milliseconds)).await;
    }

    #[tokio::test]
    #[ignore = "uses the real mouse and keyboard"]
    async fn the_real_keyboard_goes_along() {
        let mut mouse = open(watch()).unwrap();
        let start = pixel(right(&mouse.screen).entry(0.5));
        // SAFETY: plain function call without pointers.
        unsafe { SetCursorPos(start.x, start.y) };
        for _ in 0..5 {
            push(20);
            pause(20).await;
        }
        let (a, b, c) = (Key(30), Key(48), Key(46));
        let typed = [
            (a, true),
            (a, false),
            (b, true),
            (c, true),
            (b, false),
            (c, false),
            (a, true),
            (a, false),
        ];
        for (key, pressed) in typed {
            strike(key, pressed);
            // The keyboard repeats what is held.
            if pressed {
                pause(50).await;
                strike(key, true);
            }
            push(1);
            pause(50).await;
        }
        let mut heard = vec![];
        while let Ok(event) = mouse.events.try_recv() {
            if let CaptureEvent::Key { key, pressed } = event {
                heard.push((key, pressed));
            }
        }
        assert!(
            mouse
                .commands
                .send(DeviceCommand::Release { at: None })
                .is_ok()
        );
        assert_eq!(heard.len(), typed.len(), "keys got lost or came twice");
        assert_eq!(heard, typed);

        // The other direction: the peer types here.
        let is_down = |key| {
            let (scan, _) = keys::to_scan_code(key).unwrap();
            // SAFETY: plain function calls without pointers.
            unsafe { GetAsyncKeyState(MapVirtualKeyW(scan.into(), MAPVK_VSC_TO_VK_EX) as i32) < 0 }
        };
        for key in [a, b, a] {
            for pressed in [true, false] {
                mouse
                    .commands
                    .send(DeviceCommand::Key { key, pressed })
                    .unwrap();
                pause(100).await;
                assert_eq!(is_down(key), pressed);
            }
            // Long enough for a repetition.
            pause(1100).await;
            assert!(!is_down(key), "the key is held on");
        }
    }
}
