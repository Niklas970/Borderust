//! Linux: desktop portals grant access, libei carries the events.
//!
//! Two portals are involved. InputCapture reads the mouse once the pointer hits
//! a barrier, RemoteDesktop moves the pointer. Both ask the user once.

use std::{
    fs,
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::{Path, PathBuf},
    pin::pin,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use ashpd::desktop::{
    PersistMode, Session,
    input_capture::{
        Barrier, BarrierID, Capabilities, CreateSessionOptions, InputCapture, ReleaseOptions,
        StartOptions,
    },
    remote_desktop::{DeviceType, RemoteDesktop, SelectDevicesOptions},
};
use futures_util::StreamExt;
use reis::{
    ei::{self, button::ButtonState, handshake::ContextType},
    event::{Connection, Device, DeviceCapability, EiEvent},
    tokio::EiConvertEventStream,
};
use tokio::sync::{
    mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    oneshot,
};

use super::{CaptureEvent, DeviceCommand, Mouse};
use crate::{
    protocol::{Button, Edge},
    screen::{Point, Rect, Screen},
};

const NAME: &str = "borderust";
const CAPTURE_TOKEN: &str = "portal-capture.token";
const CONTROL_TOKEN: &str = "portal-control.token";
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

pub async fn open(edge: Edge, dir: &Path) -> Result<Mouse> {
    let (ready_in, ready) = oneshot::channel();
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
                    let capture = Capture::open(edge, &dir).await?;
                    let control = Control::open(&dir).await?;
                    anyhow::Ok((capture, control))
                };
                let (mut capture, mut control) = match opened.await {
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
                if let Err(error) = run(&mut capture, &mut control, events_in, commands_out).await {
                    eprintln!("{error:#}");
                }
                // The desktop keeps the sessions until they are closed.
                let _ = capture.session.close().await;
                let _ = control.session.close().await;
            });
        })?;
    ready.await.context("Mausabfrage abgebrochen")?
}

async fn run(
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

    loop {
        tokio::select! {
            Some(signal) = activated.next() => {
                capture.active = signal.activation_id();
                let position = signal.cursor_position().map_or(0.5, |(x, y)| {
                    let point = Point { x: x.into(), y: y.into() };
                    capture.screen.position(capture.edge, point)
                });
                events.send(CaptureEvent::Crossed { position })?;
            }
            Some(signal) = deactivated.next() => {
                // Our own release also ends up here, but cleared `active`.
                if capture.active.is_some() && capture.active == signal.activation_id() {
                    capture.active = None;
                    events.send(CaptureEvent::Stopped)?;
                }
            }
            Some(_) = disabled.next() => {
                if capture.active.take().is_some() {
                    events.send(CaptureEvent::Stopped)?;
                }
                // Happens after the emergency key. The next visit must work.
                if let Err(error) = capture.enable().await {
                    eprintln!("{error:#}");
                }
            }
            Some(_) = zones_changed.next() => {
                capture.watch_edge().await?;
                capture.enable().await?;
                events.send(CaptureEvent::ScreenChanged(capture.screen.clone()))?;
            }
            event = capture.events.next() => {
                let event = event.context("KDE hat die Mausabfrage beendet")?;
                if let Some(event) = capture.translate(event?)? {
                    events.send(event)?;
                }
            }
            event = control.events.next() => {
                let event = event.context("KDE hat die Maussteuerung beendet")?;
                control.update(event?)?;
            }
            command = commands.recv() => match command {
                Some(DeviceCommand::Release { at }) => capture.release(at).await?,
                Some(command) => control.execute(&command)?,
                None => return Ok(()),
            },
        }
    }
}

async fn libei(fd: OwnedFd, kind: ContextType) -> Result<(Connection, EiConvertEventStream)> {
    let context = ei::Context::new(UnixStream::from(fd))?;
    context
        .handshake_tokio(NAME, kind)
        .await
        .context("libei-Verbindung fehlgeschlagen")
}

struct Capture {
    portal: Arc<InputCapture>,
    session: Session<InputCapture>,
    connection: Connection,
    events: EiConvertEventStream,
    edge: Edge,
    screen: Screen,
    /// Identifies the running visit.
    active: Option<u32>,
}

impl Capture {
    async fn open(edge: Edge, dir: &Path) -> Result<Self> {
        let portal = InputCapture::new()
            .await
            .context("Der Desktop bietet das InputCapture-Portal nicht an")?;
        let session = Self::start(&portal, Token::new(dir, CAPTURE_TOKEN))
            .await
            .context("Mausabfrage nicht erlaubt")?;
        let screen = Self::set_barriers(&portal, &session, edge).await?;
        let fd = portal.connect_to_eis(&session, Default::default()).await?;
        let (connection, events) = libei(fd, ContextType::Receiver).await?;
        Ok(Self {
            portal: Arc::new(portal),
            session,
            connection,
            events,
            edge,
            screen,
            active: None,
        })
    }

    async fn start(portal: &InputCapture, token: Token) -> Result<Session<InputCapture>> {
        let session = match portal.create_session2(Default::default()).await {
            Ok(session) => session,
            // Version 1 of the portal cannot remember the permission.
            Err(ashpd::Error::RequiresVersion(..)) => {
                let options =
                    CreateSessionOptions::default().set_capabilities(Capabilities::POINTER);
                return Ok(portal.create_session(None, options).await?.0);
            }
            Err(error) => return Err(error.into()),
        };
        let options = StartOptions::default()
            .set_capabilities(Capabilities::POINTER)
            .set_persist_mode(PersistMode::ExplicitlyRevoked)
            .set_restore_token(token.load());
        let response = portal.start(&session, None, options).await?.response()?;
        token.store(response.restore_token())?;
        Ok(session)
    }

    async fn set_barriers(
        portal: &InputCapture,
        session: &Session<InputCapture>,
        edge: Edge,
    ) -> Result<Screen> {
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
        let screen = Screen::new(monitors)?;
        let barriers: Vec<_> = (1..)
            .filter_map(BarrierID::new)
            .zip(screen.outermost(edge))
            .map(|(id, monitor)| Barrier::new(id, barrier_line(monitor, edge)))
            .collect();
        let response = portal
            .set_pointer_barriers(session, &barriers, zones.zone_set(), Default::default())
            .await?
            .response()?;
        ensure!(
            response.failed_barriers().len() < barriers.len(),
            "Dieser Bildschirmrand lässt sich nicht überwachen"
        );
        Ok(screen)
    }

    async fn watch_edge(&mut self) -> Result<()> {
        self.screen = Self::set_barriers(&self.portal, &self.session, self.edge).await?;
        Ok(())
    }

    async fn enable(&self) -> Result<()> {
        self.portal
            .enable(&self.session, Default::default())
            .await
            .context("Bildschirmrand wird nicht überwacht")
    }

    async fn release(&mut self, at: Option<Point>) -> Result<()> {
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
            .context("Maus nicht freigegeben")
    }

    fn translate(&self, event: EiEvent) -> Result<Option<CaptureEvent>> {
        Ok(match event {
            EiEvent::SeatAdded(event) => {
                event.seat.bind_capabilities(
                    DeviceCapability::Pointer | DeviceCapability::Button | DeviceCapability::Scroll,
                );
                self.connection.flush()?;
                None
            }
            EiEvent::Disconnected(_) => bail!("KDE hat die Mausabfrage beendet"),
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

/// The line the pointer must hit, covering the whole side of the monitor. The
/// portal counts lines between pixels, so right and bottom lie one past the
/// last pixel.
fn barrier_line(monitor: &Rect, edge: Edge) -> (i32, i32, i32, i32) {
    let (left, top) = (monitor.x, monitor.y);
    let (right, bottom) = (left + monitor.width - 1, top + monitor.height - 1);
    match edge {
        Edge::Left => (left, top, left, bottom),
        Edge::Right => (right + 1, top, right + 1, bottom),
        Edge::Top => (left, top, right, top),
        Edge::Bottom => (left, bottom + 1, right, bottom + 1),
    }
}

struct Control {
    session: Session<RemoteDesktop>,
    connection: Connection,
    events: EiConvertEventStream,
    pointer: Option<Device>,
    sequence: u32,
    started: Instant,
}

impl Control {
    async fn open(dir: &Path) -> Result<Self> {
        let portal = RemoteDesktop::new()
            .await
            .context("Der Desktop bietet das RemoteDesktop-Portal nicht an")?;
        let token = Token::new(dir, CONTROL_TOKEN);
        let session = portal.create_session(Default::default()).await?;
        let options = SelectDevicesOptions::default()
            .set_devices(DeviceType::POINTER)
            .set_persist_mode(PersistMode::ExplicitlyRevoked)
            .set_restore_token(token.load().as_deref());
        portal.select_devices(&session, options).await?;
        let response = portal
            .start(&session, None, Default::default())
            .await?
            .response()
            .context("Maussteuerung nicht erlaubt")?;
        token.store(response.restore_token())?;
        let fd = portal.connect_to_eis(&session, Default::default()).await?;
        let (connection, events) = libei(fd, ContextType::Sender).await?;
        let mut control = Self {
            session,
            connection,
            events,
            pointer: None,
            sequence: 0,
            started: Instant::now(),
        };
        tokio::time::timeout(DEVICE_TIMEOUT, control.wait_for_pointer())
            .await
            .context("KDE stellt keinen steuerbaren Mauszeiger bereit")??;
        Ok(control)
    }

    async fn wait_for_pointer(&mut self) -> Result<()> {
        while self.pointer.is_none() {
            let event = self.events.next().await;
            self.update(event.context("KDE hat die Maussteuerung beendet")??)?;
        }
        Ok(())
    }

    fn update(&mut self, event: EiEvent) -> Result<()> {
        match event {
            EiEvent::SeatAdded(event) => event.seat.bind_capabilities(
                DeviceCapability::PointerAbsolute
                    | DeviceCapability::Button
                    | DeviceCapability::Scroll,
            ),
            EiEvent::DeviceResumed(event)
                if event
                    .device
                    .has_capability(DeviceCapability::PointerAbsolute) =>
            {
                self.sequence += 1;
                event
                    .device
                    .device()
                    .start_emulating(event.serial, self.sequence);
                self.pointer = Some(event.device);
            }
            EiEvent::DevicePaused(event) => self.forget(&event.device),
            EiEvent::DeviceRemoved(event) => self.forget(&event.device),
            EiEvent::Disconnected(_) => bail!("KDE hat die Maussteuerung beendet"),
            _ => {}
        }
        self.connection.flush()?;
        Ok(())
    }

    fn forget(&mut self, device: &Device) {
        if self.pointer.as_ref() == Some(device) {
            self.pointer = None;
        }
    }

    fn execute(&self, command: &DeviceCommand) -> Result<()> {
        // Briefly missing while monitors are being rearranged.
        let Some(device) = &self.pointer else {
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
            DeviceCommand::Release { .. } => return Ok(()),
        }
        let time = self.started.elapsed().as_micros() as u64;
        device.device().frame(self.connection.serial(), time);
        self.connection.flush()?;
        Ok(())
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
                .with_context(|| format!("{} nicht schreibbar", self.0.display())),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn barriers_enclose_the_monitor() {
        let monitor = Rect {
            x: 100,
            y: 50,
            width: 1920,
            height: 1080,
        };
        assert_eq!(barrier_line(&monitor, Edge::Left), (100, 50, 100, 1129));
        assert_eq!(barrier_line(&monitor, Edge::Right), (2020, 50, 2020, 1129));
        assert_eq!(barrier_line(&monitor, Edge::Top), (100, 50, 2019, 50));
        assert_eq!(
            barrier_line(&monitor, Edge::Bottom),
            (100, 1130, 2019, 1130)
        );
    }
}
