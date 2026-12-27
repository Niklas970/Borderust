//! Linux: desktop portals grant access, libei carries the events.
//!
//! InputCapture reads mouse and keyboard once the pointer hits a barrier,
//! RemoteDesktop imitates them. Both ask the user once. GlobalShortcuts offers
//! the switch key.

use std::{
    fs,
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::{Path, PathBuf},
    pin::pin,
    sync::Arc,
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use ashpd::desktop::{
    PersistMode, Session,
    global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut},
    input_capture::{
        ActivatedBarrier, Barrier, BarrierID, Capabilities, CreateSessionOptions, InputCapture,
        ReleaseOptions, StartOptions,
    },
    remote_desktop::{DeviceType, RemoteDesktop, SelectDevicesOptions},
};
use ashpd::zbus;
use futures_util::StreamExt;
use reis::{
    ei::{self, button::ButtonState, handshake::ContextType, keyboard::KeyState},
    event::{Connection, Device, DeviceCapability, EiEvent},
    tokio::EiConvertEventStream,
};
use tokio::{
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        oneshot,
    },
    time::{Instant, sleep_until},
};

use super::{Action, CaptureEvent, DeviceCommand, Mouse, Step, Watch};
use crate::{
    config::HoldKey,
    desktop_entry,
    journal::{self, Station},
    keys::{Combination, Held, in_mask},
    protocol::{Button, Edge, Key},
    screen::{Point, Rect, Screen, Segment},
    tr,
};

const NAME: &str = "borderust";
const CAPTURE_TOKEN: &str = "portal-capture-2.token";
const CONTROL_TOKEN: &str = "portal-control-2.token";
/// Pulling back this many pixels ends the pushing against the edge.
const PULL_BACK: f32 = 3.0;
/// How long the desktop may take to say which keys are held.
const MODIFIER_TIMEOUT: Duration = Duration::from_millis(200);
const DEVICE_TIMEOUT: Duration = Duration::from_secs(5);

/// Linux button codes, see linux/input-event-codes.h.
const BUTTONS: [(u32, Button); 5] = [
    (0x110, Button::Left),
    (0x111, Button::Right),
    (0x112, Button::Middle),
    (0x113, Button::Back),
    (0x114, Button::Forward),
];

/// libei reports smooth scrolling in pixels, 15 of which equal one notch.
const SCROLL_UNITS_PER_PIXEL: f32 = 120.0 / 15.0;

pub async fn open(watch: Watch, dir: &Path, steps: UnboundedSender<Step>) -> Result<Mouse> {
    let (mut ready_in, ready) = oneshot::channel();
    let dir = dir.to_owned();
    // The libei types must stay on one thread, so they get their own.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    thread::Builder::new()
        .name("maus-portal".into())
        .spawn(move || {
            runtime.block_on(async {
                let opened = async {
                    // The connection of ashpd itself would die with the first
                    // of these threads, and every later question with it.
                    let _ = steps.send(Step::Connect);
                    let bus = zbus::Connection::session().await?;
                    // Must come before every other call to a portal. Without it
                    // only the switch key is missing.
                    if desktop_entry::exists() {
                        let id = desktop_entry::ID.try_into()?;
                        let _ = ashpd::register_host_app_with_connection(bus.clone(), id).await;
                    }
                    let _ = steps.send(Step::Read);
                    let capture = Capture::open(&bus, watch, &dir).await?;
                    let _ = steps.send(Step::Control);
                    let control = Control::open(&bus, &dir).await?;
                    anyhow::Ok((bus, capture, control))
                };
                let opened = tokio::select! {
                    opened = opened => opened,
                    // Nobody waits any more. This also closes the questions.
                    () = ready_in.closed() => return,
                };
                let (bus, mut capture, mut control) = match opened {
                    Ok(opened) => opened,
                    Err(error) => {
                        let _ = ready_in.send(Err(error));
                        return;
                    }
                };
                let (events_in, events) = unbounded_channel();
                let (commands, commands_out) = unbounded_channel();
                let _ = ready_in.send(Ok(Mouse {
                    screen: capture.screen.clone(),
                    events,
                    commands,
                }));
                if let Err(error) =
                    run(bus, &mut capture, &mut control, events_in, commands_out).await
                {
                    journal::note(format!("{error:#}"));
                }
                // The desktop keeps the sessions until they are closed.
                let _ = capture.session.close().await;
                let _ = control.session.close().await;
            });
        })?;
    ready.await.context("Mausabfrage abgebrochen")?
}

async fn run(
    bus: zbus::Connection,
    capture: &mut Capture,
    control: &mut Control,
    events: UnboundedSender<CaptureEvent>,
    mut commands: UnboundedReceiver<DeviceCommand>,
) -> Result<()> {
    // The streams borrow the portal, so they need their own handle.
    let portal = capture.portal.clone();
    let mut activated = pin!(portal.receive_activated().await?);
    let mut deactivated = pin!(portal.receive_deactivated().await?);
    let mut disabled = pin!(portal.receive_disabled().await?);
    let mut zones_changed = pin!(portal.receive_zones_changed().await?);
    capture.enable().await?;
    let (switch_in, mut switch) = unbounded_channel();
    let mut shortcuts = Shortcuts::start(&bus, &capture.watch, &switch_in);

    loop {
        let pushed_until = capture.pushing.as_ref().map(|push| push.until);
        tokio::select! {
            Some(signal) = activated.next() => {
                capture.active = signal.activation_id();
                let barrier = signal.barrier_id();
                let Some((edge, position)) = capture.locate(barrier, signal.cursor_position())
                else {
                    capture.release(None).await?;
                    continue;
                };
                let corner = capture.watch.corner.into();
                let passable = signal.cursor_position().is_none_or(|(x, y)| {
                    let (x, y) = (x.into(), y.into());
                    capture.screen.leads_out(edge, Point { x, y })
                });
                if std::mem::take(&mut capture.called) {
                    capture.cross(edge, position, &events)?;
                } else if capture.watch.stay
                    || !passable
                    || capture.screen.in_corner(edge, position, corner) {
                    capture.release(None).await?;
                } else {
                    let ask = capture.watch.hold_key != HoldKey::None;
                    let until = Instant::now() + capture.watch.delay;
                    let push = Push { edge, position, until, pulled: 0.0, ask };
                    capture.push(push, &events).await?;
                }
            }
            () = sleep_until(pushed_until.unwrap_or_else(Instant::now)), if pushed_until.is_some() => {
                match capture.pushing.take() {
                    // The desktop did not say what is held.
                    Some(Push { ask: true, .. }) => capture.release(None).await?,
                    Some(Push { edge, position, .. }) => capture.cross(edge, position, &events)?,
                    None => {}
                }
            }
            // While the mouse is away, its keys arrive below instead.
            Some(action) = switch.recv() => match action {
                _ if capture.active.is_some() => {}
                Action::Switch(edge) => call(capture, control, edge)?,
                Action::Stay => events.send(CaptureEvent::Stay)?,
            },
            Some(signal) = deactivated.next() => {
                // Our own release also ends up here, but cleared `active`.
                if capture.active.is_some() && capture.active == signal.activation_id() {
                    capture.active = None;
                    capture.pushing = None;
                    capture.modifiers = None;
                    events.send(CaptureEvent::Stopped)?;
                }
            }
            Some(_) = disabled.next() => {
                capture.pushing = None;
                capture.modifiers = None;
                if capture.active.take().is_some() {
                    events.send(CaptureEvent::Stopped)?;
                }
                // Happens after the emergency key. The next visit must work.
                if let Err(error) = capture.enable().await {
                    journal::note(format!("{error:#}"));
                }
            }
            Some(_) = zones_changed.next() => {
                capture.watch_edges().await?;
                capture.enable().await?;
                events.send(CaptureEvent::ScreenChanged(capture.screen.clone()))?;
            }
            event = capture.events.next() => {
                let event = event.with_context(|| tr!("KDE hat die Mausabfrage beendet", "KDE stopped reading the mouse"))?;
                let event = event?;
                if let EiEvent::KeyboardModifiers(event) = &event {
                    capture.modifiers = Some(event.depressed);
                    if let Some(push) = capture.pushing.take() {
                        capture.push(push, &events).await?;
                    }
                }
                match capture.translate(event)? {
                    Some(CaptureEvent::Stopped) => {
                        capture.release(None).await?;
                        events.send(CaptureEvent::Stopped)?;
                        if let Some(edge) = capture.next.take() {
                            call(capture, control, Some(edge))?;
                        }
                    }
                    Some(CaptureEvent::Stay) => events.send(CaptureEvent::Stay)?,
                    Some(event) if capture.pushing.is_some() => capture.pushed(&event).await?,
                    Some(event) => events.send(event)?,
                    None => {}
                }
            }
            event = control.events.next() => {
                let event = event.with_context(|| tr!("KDE hat die Maussteuerung beendet", "KDE stopped controlling the mouse"))?;
                control.update(event?)?;
            }
            command = commands.recv() => match command {
                Some(DeviceCommand::Release { at }) => capture.release(at).await?,
                Some(DeviceCommand::Watch(watch)) => {
                    if watch.shortcuts != capture.watch.shortcuts {
                        shortcuts.abort();
                        shortcuts = Shortcuts::start(&bus, &watch, &switch_in);
                    }
                    let moved = watch.edges != capture.watch.edges
                        || watch.passages != capture.watch.passages;
                    capture.watch = watch;
                    if moved {
                        capture.watch_edges().await?;
                        capture.enable().await?;
                    }
                }
                Some(command) => control.execute(&command)?,
                None => return Ok(()),
            },
        }
    }
}

/// Sends the mouse to the peer at `edge` or to the one visited last.
fn call(capture: &mut Capture, control: &mut Control, edge: Option<Edge>) -> Result<()> {
    if let Some(point) = capture.way_out(edge) {
        capture.called = true;
        control.execute(&DeviceCommand::MoveTo(point))?;
    }
    Ok(())
}

async fn libei(fd: OwnedFd, kind: ContextType) -> Result<(Connection, EiConvertEventStream)> {
    let context = ei::Context::new(UnixStream::from(fd))?;
    context
        .handshake_tokio(NAME, kind)
        .await
        .context("libei-Verbindung fehlgeschlagen")
}

/// The mouse waits at the edge until it has pushed long enough.
struct Push {
    edge: Edge,
    position: f32,
    until: Instant,
    pulled: f32,
    /// It is not yet known whether the right key is held.
    ask: bool,
}

/// Asks the desktop for the shortcuts.
struct Shortcuts;

impl Shortcuts {
    /// Reports every use until the task is aborted.
    fn start(
        bus: &zbus::Connection,
        watch: &Watch,
        used: &UnboundedSender<Action>,
    ) -> tokio::task::JoinHandle<()> {
        let (bus, used) = (bus.clone(), used.clone());
        let wanted = watch.shortcuts.clone();
        tokio::spawn(async move {
            // Without the portal, or if the user declines, the edge still works.
            if let Err(error) = Self::listen(bus, &wanted, used).await {
                journal::note(format!("{error:#}"));
            }
        })
    }

    async fn listen(
        bus: zbus::Connection,
        wanted: &[(Combination, Action)],
        used: UnboundedSender<Action>,
    ) -> Result<()> {
        if wanted.is_empty() {
            return Ok(());
        }
        // The desktop remembers the keys of every name, so other keys need
        // another name.
        let name = |keys: &Combination, action: Action| match action {
            Action::Switch(None) => format!("switch {}", keys.trigger()),
            Action::Switch(Some(edge)) => format!("{edge:?} {}", keys.trigger()),
            Action::Stay => format!("stay {}", keys.trigger()),
        };
        let shortcuts: Vec<_> = wanted
            .iter()
            .map(|(keys, action)| {
                let description = match action {
                    Action::Switch(None) => {
                        tr!("Maus zum anderen Rechner", "Mouse to the other computer")
                    }
                    Action::Switch(Some(Edge::Left)) => {
                        tr!("Maus nach links", "Mouse to the left")
                    }
                    Action::Switch(Some(Edge::Right)) => {
                        tr!("Maus nach rechts", "Mouse to the right")
                    }
                    Action::Switch(Some(Edge::Top)) => {
                        tr!("Maus nach oben", "Mouse to the top")
                    }
                    Action::Switch(Some(Edge::Bottom)) => {
                        tr!("Maus nach unten", "Mouse to the bottom")
                    }
                    Action::Stay => tr!("Maus festhalten", "Keep the mouse here"),
                };
                let trigger = keys.trigger();
                NewShortcut::new(name(keys, *action), description).preferred_trigger(&*trigger)
            })
            .collect();
        let portal = GlobalShortcuts::with_connection(bus).await?;
        let mut activated = pin!(portal.receive_activated().await?);
        let session = portal.create_session(Default::default()).await?;
        portal
            .bind_shortcuts(&session, &shortcuts, None, BindShortcutsOptions::default())
            .await?
            .response()?;
        while let Some(signal) = activated.next().await {
            let id = signal.shortcut_id();
            let known = wanted
                .iter()
                .find(|(keys, action)| name(keys, *action) == id);
            if let Some((_, action)) = known {
                used.send(*action)?;
            }
        }
        Ok(())
    }
}

struct Capture {
    portal: Arc<InputCapture>,
    session: Session<InputCapture>,
    connection: Connection,
    events: EiConvertEventStream,
    watch: Watch,
    /// The side each barrier belongs to.
    barriers: Vec<(BarrierID, Edge)>,
    screen: Screen,
    /// Identifies the running visit.
    active: Option<u32>,
    pushing: Option<Push>,
    /// What is held since the pointer hit the edge. The desktop sends it at the
    /// same time, but on another way.
    modifiers: Option<u32>,
    /// Where the mouse goes once it is back, because a shortcut said so.
    next: Option<Edge>,
    /// A shortcut sent the mouse to the edge.
    called: bool,
    last_edge: Option<Edge>,
    held: Held,
}

impl Capture {
    async fn open(bus: &zbus::Connection, watch: Watch, dir: &Path) -> Result<Self> {
        let portal = InputCapture::with_connection(bus.clone())
            .await
            .context(tr!(
                "Der Desktop bietet das InputCapture-Portal nicht an",
                "The desktop does not offer the InputCapture portal"
            ))?;
        let session = Self::start(&portal, Token::new(dir, CAPTURE_TOKEN))
            .await
            .context(tr!(
                "Lesen von Maus und Tastatur nicht erlaubt",
                "Reading mouse and keyboard was not allowed"
            ))?;
        let (screen, barriers) = Self::set_barriers(&portal, &session, &watch).await?;
        let fd = portal.connect_to_eis(&session, Default::default()).await?;
        let (connection, events) = libei(fd, ContextType::Receiver).await?;
        Ok(Self {
            portal: Arc::new(portal),
            session,
            connection,
            events,
            watch,
            barriers,
            screen,
            active: None,
            pushing: None,
            modifiers: None,
            next: None,
            called: false,
            last_edge: None,
            held: Held::default(),
        })
    }

    async fn start(portal: &InputCapture, token: Token) -> Result<Session<InputCapture>> {
        let wanted = Capabilities::POINTER | Capabilities::KEYBOARD;
        let session = match portal.create_session2(Default::default()).await {
            Ok(session) => session,
            // Version 1 of the portal cannot remember the permission.
            Err(ashpd::Error::RequiresVersion(..)) => {
                let options = CreateSessionOptions::default().set_capabilities(wanted);
                return Ok(portal.create_session(None, options).await?.0);
            }
            Err(error) => return Err(error.into()),
        };
        let options = StartOptions::default()
            .set_capabilities(wanted)
            .set_persist_mode(PersistMode::ExplicitlyRevoked)
            .set_restore_token(token.load());
        let response = portal.start(&session, None, options).await?.response()?;
        token.store(response.restore_token())?;
        Ok(session)
    }

    async fn set_barriers(
        portal: &InputCapture,
        session: &Session<InputCapture>,
        watch: &Watch,
    ) -> Result<(Screen, Vec<(BarrierID, Edge)>)> {
        let zones = portal.zones(session, Default::default()).await?;
        let zones = zones.response()?;
        let monitors = zones
            .regions()
            .iter()
            .map(|zone| {
                Ok(Rect {
                    x: zone.x_offset(),
                    y: zone.y_offset(),
                    width: zone.width().try_into()?,
                    height: zone.height().try_into()?,
                })
            })
            .collect::<Result<_>>()?;
        let screen = Screen::new(monitors)?.with_passages(&watch.passages);
        let lines = watch.edges.iter().flat_map(|edge| {
            let segments = screen.segments(*edge);
            let line = |segment| (*edge, barrier_line(&segment, *edge));
            segments.into_iter().map(line).collect::<Vec<_>>()
        });
        let lines: Vec<_> = (1..).filter_map(BarrierID::new).zip(lines).collect();
        let barriers: Vec<_> = lines
            .iter()
            .map(|(id, (_, line))| Barrier::new(*id, *line))
            .collect();
        let response = portal
            .set_pointer_barriers(session, &barriers, zones.zone_set(), Default::default())
            .await?
            .response()?;
        ensure!(
            barriers.is_empty() || response.failed_barriers().len() < barriers.len(),
            tr!(
                "Dieser Bildschirmrand lässt sich nicht überwachen",
                "This edge of the screen cannot be watched"
            )
        );
        let sides = lines.into_iter().map(|(id, (edge, _))| (id, edge));
        let sides = sides.collect();
        Ok((screen, sides))
    }

    async fn watch_edges(&mut self) -> Result<()> {
        (self.screen, self.barriers) =
            Self::set_barriers(&self.portal, &self.session, &self.watch).await?;
        Ok(())
    }

    /// Which side the pointer hit, and where.
    fn locate(
        &self,
        barrier: Option<ActivatedBarrier>,
        cursor: Option<(f32, f32)>,
    ) -> Option<(Edge, f32)> {
        let cursor = cursor.map(|(x, y)| Point {
            x: x.into(),
            y: y.into(),
        });
        let known = match barrier {
            Some(ActivatedBarrier::Barrier(id)) => {
                let side = self.barriers.iter().find(|(known, _)| *known == id);
                side.map(|(_, edge)| *edge)
            }
            _ => None,
        };
        let edge = known.or_else(|| self.screen.closest_edge(cursor?, &self.watch.edges))?;
        let position = cursor.map_or(0.5, |cursor| self.screen.position(edge, cursor));
        Some((edge, position))
    }

    /// A place beyond the edge, so the pointer hits its barrier.
    fn way_out(&self, wish: Option<Edge>) -> Option<Point> {
        let last = wish
            .or(self.last_edge)
            .filter(|e| self.watch.edges.contains(e));
        let edge = last.or(self.watch.edges.first().copied())?;
        let inside = self.screen.entry(edge, 0.5);
        let (dx, dy) = match edge {
            Edge::Left => (-1.0, 0.0),
            Edge::Right => (1.0, 0.0),
            Edge::Top => (0.0, -1.0),
            Edge::Bottom => (0.0, 1.0),
        };
        Some(Point {
            x: inside.x + 3.0 * dx,
            y: inside.y + 3.0 * dy,
        })
    }

    /// Something happens while the mouse still pushes. Everything but pushing
    /// on means that the user wants to stay.
    async fn pushed(&mut self, event: &CaptureEvent) -> Result<()> {
        let Some(push) = &mut self.pushing else {
            return Ok(());
        };
        if let CaptureEvent::Motion { dx, dy } = event {
            let outward = match push.edge {
                Edge::Left => -dx,
                Edge::Right => *dx,
                Edge::Top => -dy,
                Edge::Bottom => *dy,
            };
            push.pulled = (push.pulled - outward).max(0.0);
            if push.pulled < PULL_BACK {
                return Ok(());
            }
        }
        self.release(None).await
    }

    /// The pointer hit the edge and may go on, now or later.
    async fn push(&mut self, mut push: Push, events: &UnboundedSender<CaptureEvent>) -> Result<()> {
        if push.ask {
            match self.modifiers {
                Some(mask) if in_mask(self.watch.hold_key, mask) => push.ask = false,
                Some(_) => return self.release(None).await,
                None => push.until = push.until.max(Instant::now() + MODIFIER_TIMEOUT),
            }
        }
        if push.ask || push.until > Instant::now() {
            self.pushing = Some(push);
            return Ok(());
        }
        self.cross(push.edge, push.position, events)
    }

    fn cross(
        &mut self,
        edge: Edge,
        position: f32,
        events: &UnboundedSender<CaptureEvent>,
    ) -> Result<()> {
        self.last_edge = Some(edge);
        Ok(events.send(CaptureEvent::Crossed { edge, position })?)
    }

    async fn enable(&self) -> Result<()> {
        self.portal
            .enable(&self.session, Default::default())
            .await
            .context("edge of the screen is not watched")
    }

    async fn release(&mut self, at: Option<Point>) -> Result<()> {
        self.pushing = None;
        self.modifiers = None;
        self.held.clear();
        // Without an active visit there is nothing to release.
        let Some(id) = self.active.take() else {
            return Ok(());
        };
        let options = ReleaseOptions::default()
            .set_activation_id(id)
            .set_cursor_position(at.map(|p| (p.x, p.y)));
        self.portal
            .release(&self.session, options)
            .await
            .context("mouse not released")
    }

    fn translate(&mut self, event: EiEvent) -> Result<Option<CaptureEvent>> {
        Ok(match event {
            EiEvent::SeatAdded(event) => {
                event.seat.bind_capabilities(
                    DeviceCapability::Pointer
                        | DeviceCapability::Button
                        | DeviceCapability::Scroll
                        | DeviceCapability::Keyboard,
                );
                self.connection.flush()?;
                None
            }
            EiEvent::Disconnected(_) => bail!(
                "{}",
                tr!(
                    "KDE hat die Mausabfrage beendet",
                    "KDE stopped reading the mouse"
                )
            ),
            EiEvent::PointerMotion(event) => Some(CaptureEvent::Motion {
                dx: event.dx,
                dy: event.dy,
            }),
            EiEvent::Button(event) => {
                BUTTONS
                    .iter()
                    .find(|(code, _)| *code == event.button)
                    .map(|(_, button)| CaptureEvent::Button {
                        button: *button,
                        pressed: event.state == ButtonState::Press,
                    })
            }
            EiEvent::KeyboardKey(event) => {
                let key = Key(event.key.try_into()?);
                let pressed = event.state == KeyState::Press;
                let is_new = self.held.update(key, pressed);
                let shortcut = self.watch.shortcut(&self.held, key);
                match shortcut.filter(|_| pressed && is_new) {
                    Some(Action::Switch(edge)) => {
                        self.next = edge.filter(|_| edge != self.last_edge);
                        Some(CaptureEvent::Stopped)
                    }
                    Some(Action::Stay) => Some(CaptureEvent::Stay),
                    None => {
                        let keyboard = self.watch.keyboard;
                        keyboard.then_some(CaptureEvent::Key { key, pressed })
                    }
                }
            }
            EiEvent::ScrollDiscrete(event) => Some(CaptureEvent::Scroll {
                x: event.discrete_dx,
                y: event.discrete_dy,
            }),
            EiEvent::ScrollDelta(event) => Some(CaptureEvent::Scroll {
                x: (event.dx * SCROLL_UNITS_PER_PIXEL).round() as i32,
                y: (event.dy * SCROLL_UNITS_PER_PIXEL).round() as i32,
            }),
            _ => None,
        })
    }
}

/// The line the pointer must hit, covering the whole side of the monitor. KDE
/// refuses anything shorter, even if only a part leads to the peer. The portal counts lines between pixels, so right and bottom lie one past the
/// last pixel.
fn barrier_line(segment: &Segment, edge: Edge) -> (i32, i32, i32, i32) {
    let (line, first, last) = (
        segment.line as i32,
        segment.ends.0 as i32,
        segment.ends.1 as i32,
    );
    match edge {
        Edge::Left => (line, first, line, last),
        Edge::Right => (line + 1, first, line + 1, last),
        Edge::Top => (first, line, last, line),
        Edge::Bottom => (first, line + 1, last, line + 1),
    }
}

struct Control {
    session: Session<RemoteDesktop>,
    connection: Connection,
    events: EiConvertEventStream,
    pointer: Option<Device>,
    keyboard: Option<Device>,
    keys: Kept<Key>,
    buttons: Kept<Button>,
    sequence: u32,
    started: Instant,
}

impl Control {
    async fn open(bus: &zbus::Connection, dir: &Path) -> Result<Self> {
        let portal = RemoteDesktop::with_connection(bus.clone())
            .await
            .context(tr!(
                "Der Desktop bietet das RemoteDesktop-Portal nicht an",
                "The desktop does not offer the RemoteDesktop portal"
            ))?;
        let token = Token::new(dir, CONTROL_TOKEN);
        let session = portal.create_session(Default::default()).await?;
        let options = SelectDevicesOptions::default()
            .set_devices(DeviceType::POINTER | DeviceType::KEYBOARD)
            .set_persist_mode(PersistMode::ExplicitlyRevoked)
            .set_restore_token(token.load().as_deref());
        portal.select_devices(&session, options).await?;
        let response = portal
            .start(&session, None, Default::default())
            .await?
            .response()
            .context(tr!(
                "Steuern von Maus und Tastatur nicht erlaubt",
                "Controlling mouse and keyboard was not allowed"
            ))?;
        token.store(response.restore_token())?;
        let fd = portal.connect_to_eis(&session, Default::default()).await?;
        let (connection, events) = libei(fd, ContextType::Sender).await?;
        let mut control = Self {
            session,
            connection,
            events,
            pointer: None,
            keyboard: None,
            keys: Kept::default(),
            buttons: Kept::default(),
            sequence: 0,
            started: Instant::now(),
        };
        tokio::time::timeout(DEVICE_TIMEOUT, control.wait_for_pointer())
            .await
            .context(tr!(
                "KDE stellt keinen steuerbaren Mauszeiger bereit",
                "KDE offers no pointer to control"
            ))??;
        Ok(control)
    }

    async fn wait_for_pointer(&mut self) -> Result<()> {
        while self.pointer.is_none() {
            let event = self.events.next().await;
            self.update(event.with_context(|| {
                tr!(
                    "KDE hat die Maussteuerung beendet",
                    "KDE stopped controlling the mouse"
                )
            })??)?;
        }
        Ok(())
    }

    fn update(&mut self, event: EiEvent) -> Result<()> {
        match event {
            EiEvent::SeatAdded(event) => event.seat.bind_capabilities(
                DeviceCapability::PointerAbsolute
                    | DeviceCapability::Button
                    | DeviceCapability::Scroll
                    | DeviceCapability::Keyboard,
            ),
            EiEvent::DeviceResumed(event) => {
                let has = |capability| event.device.has_capability(capability);
                let (pointer, keyboard) = (
                    has(DeviceCapability::PointerAbsolute),
                    has(DeviceCapability::Keyboard),
                );
                if !pointer && !keyboard {
                    return Ok(());
                }
                self.sequence += 1;
                event
                    .device
                    .device()
                    .start_emulating(event.serial, self.sequence);
                if keyboard {
                    self.keyboard = Some(event.device.clone());
                    for (key, pressed) in self.keys.catch_up() {
                        self.execute(&DeviceCommand::Key { key, pressed })?;
                    }
                }
                if pointer {
                    self.pointer = Some(event.device);
                    for (button, pressed) in self.buttons.catch_up() {
                        self.execute(&DeviceCommand::Button { button, pressed })?;
                    }
                }
            }
            EiEvent::DevicePaused(event) => self.forget(&event.device),
            EiEvent::DeviceRemoved(event) => self.forget(&event.device),
            EiEvent::Disconnected(_) => bail!(
                "{}",
                tr!(
                    "KDE hat die Maussteuerung beendet",
                    "KDE stopped controlling the mouse"
                )
            ),
            _ => {}
        }
        self.connection.flush()?;
        Ok(())
    }

    fn forget(&mut self, device: &Device) {
        for slot in [&mut self.pointer, &mut self.keyboard] {
            if slot.as_ref() == Some(device) {
                journal::note("the desktop took a device away");
                *slot = None;
            }
        }
    }

    fn execute(&mut self, command: &DeviceCommand) -> Result<()> {
        match command {
            DeviceCommand::Key { key, pressed } => {
                self.keys.update(*key, *pressed, self.keyboard.is_some());
            }
            DeviceCommand::Button { button, pressed } => {
                self.buttons
                    .update(*button, *pressed, self.pointer.is_some());
            }
            _ => {}
        }
        // Briefly missing while monitors or the keyboard layout change.
        let device = match command {
            DeviceCommand::Key { .. } => &self.keyboard,
            _ => &self.pointer,
        };
        let Some(device) = device else {
            if let DeviceCommand::Key { pressed, .. } = command {
                journal::count_key(Station::Refused, *pressed);
            }
            return Ok(());
        };
        match command {
            DeviceCommand::MoveTo(point) => {
                if let Some(pointer) = device.interface::<ei::PointerAbsolute>() {
                    pointer.motion_absolute(point.x as f32, point.y as f32);
                }
            }
            DeviceCommand::Button { button, pressed } => {
                let code = BUTTONS.iter().find(|(_, b)| b == button);
                if let (Some((code, _)), Some(buttons)) = (code, device.interface::<ei::Button>()) {
                    let state = if *pressed {
                        ButtonState::Press
                    } else {
                        ButtonState::Released
                    };
                    buttons.button(*code, state);
                }
            }
            DeviceCommand::Scroll { x, y } => {
                if let Some(scroll) = device.interface::<ei::Scroll>() {
                    scroll.scroll_discrete(*x, *y);
                }
            }
            DeviceCommand::Key { key, pressed } => {
                if let Some(keyboard) = device.interface::<ei::Keyboard>() {
                    let state = if *pressed {
                        KeyState::Press
                    } else {
                        KeyState::Released
                    };
                    keyboard.key(key.0.into(), state);
                    journal::count_key(Station::Imitated, *pressed);
                }
            }
            DeviceCommand::Release { .. } | DeviceCommand::Watch(_) => return Ok(()),
        }
        let time = self.started.elapsed().as_micros() as u64;
        device.device().frame(self.connection.serial(), time);
        self.connection.flush()?;
        Ok(())
    }
}

/// What is held down, across a change of the device. When the keyboard layout
/// or the monitors change, KDE replaces the device, but still counts everything
/// as held. The new one ignores the release of what it never saw pressed, so
/// the key would repeat forever.
struct Kept<T> {
    /// By the peer.
    held: Vec<T>,
    /// As far as the desktop knows.
    known: Vec<T>,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self {
            held: vec![],
            known: vec![],
        }
    }
}

impl<T: Copy + PartialEq> Kept<T> {
    fn update(&mut self, item: T, pressed: bool, delivered: bool) {
        let lists = [Some(&mut self.held), delivered.then_some(&mut self.known)];
        for list in lists.into_iter().flatten() {
            list.retain(|other| *other != item);
            if pressed {
                list.push(item);
            }
        }
    }

    /// What a new device has to hear: everything held is pressed again, and
    /// what was released in the meantime is released.
    fn catch_up(&self) -> Vec<(T, bool)> {
        let is_new = |item: &&T| !self.known.contains(item);
        let pressed = self.known.iter().chain(self.held.iter().filter(is_new));
        let released = self.known.iter().filter(|item| !self.held.contains(item));
        let pressed = pressed.map(|item| (*item, true));
        pressed.chain(released.map(|item| (*item, false))).collect()
    }
}

/// Lets the desktop recognize an earlier permission.
struct Token(PathBuf);

impl Token {
    fn new(dir: &Path, name: &str) -> Self {
        Self(dir.join(name))
    }

    fn load(&self) -> Option<String> {
        fs::read_to_string(&self.0).ok()
    }

    fn store(&self, token: Option<&str>) -> Result<()> {
        match token {
            Some(token) => fs::write(&self.0, token)
                .with_context(|| format!("cannot write {}", self.0.display())),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::Passage;

    #[test]
    fn barriers_enclose_the_monitor() {
        let monitor = Rect {
            x: 100,
            y: 50,
            width: 1920,
            height: 1080,
        };
        let passage = Passage {
            start: 0.2,
            end: 0.4,
            monitor,
        };
        let edges = [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom];
        let screen = Screen::new(vec![monitor]).unwrap();
        let screen = screen.with_passages(&edges.map(|edge| (edge, passage)));
        let barrier_line = |edge| super::barrier_line(&screen.segments(edge)[0], edge);
        assert_eq!(barrier_line(Edge::Left), (100, 50, 100, 1129));
        assert_eq!(barrier_line(Edge::Right), (2020, 50, 2020, 1129));
        assert_eq!(barrier_line(Edge::Top), (100, 50, 2019, 50));
        assert_eq!(barrier_line(Edge::Bottom), (100, 1130, 2019, 1130));
    }

    #[test]
    fn a_new_device_learns_what_is_held() {
        let mut keys = Kept::default();
        let [shift, a, b, c] = [42, 30, 48, 46].map(Key);
        keys.update(shift, true, true);
        keys.update(a, true, true);
        keys.update(b, true, true);
        keys.update(b, false, true);
        // The old device is gone.
        keys.update(a, false, false);
        keys.update(c, true, false);
        let expected = [(shift, true), (a, true), (c, true), (a, false)];
        assert_eq!(keys.catch_up(), expected);
        for (key, pressed) in expected {
            keys.update(key, pressed, true);
        }
        assert_eq!(keys.catch_up(), [(shift, true), (c, true)]);
    }
}
