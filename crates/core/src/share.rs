//! Connects the mouse, the handover logic and the network.

use anyhow::{Result, bail};
use tokio::sync::mpsc::{Receiver, UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::{
    device::Mouse,
    engine::{Engine, Input, Output},
    link::{Link, MotionChannel, Receiver as LinkReceiver, Sender},
    protocol::Edge,
};

/// What the user may want to see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sharing {
    /// No connection to the peer.
    Waiting,
    /// Connected, the own mouse is on its own screen.
    Home,
    /// The own mouse controls the peer.
    Away,
}

struct ActiveLink {
    sender: Sender,
    motion: MotionChannel,
    inbox: UnboundedReceiver<Input>,
}

impl ActiveLink {
    fn new(link: Link) -> Self {
        let (outbox, inbox) = unbounded_channel();
        tokio::spawn(read_messages(link.receiver, outbox.clone()));
        tokio::spawn(read_motions(link.motion.clone(), outbox));
        Self {
            sender: link.sender,
            motion: link.motion,
            inbox,
        }
    }
}

impl Drop for ActiveLink {
    fn drop(&mut self) {
        self.motion.close();
    }
}

async fn read_messages(mut receiver: LinkReceiver, outbox: UnboundedSender<Input>) {
    while let Ok(message) = receiver.receive().await {
        if outbox.send(Input::Message(message)).is_err() {
            return;
        }
    }
    let _ = outbox.send(Input::LinkLost);
}

async fn read_motions(motion: MotionChannel, outbox: UnboundedSender<Input>) {
    while let Ok(motion) = motion.receive().await {
        if outbox.send(Input::Motion(motion)).is_err() {
            return;
        }
    }
}

async fn next_input(link: &mut Option<ActiveLink>) -> Input {
    match link {
        Some(link) => link.inbox.recv().await.unwrap_or(Input::LinkLost),
        None => std::future::pending().await,
    }
}

/// Shares the mouse until `links` closes or the access to the mouse is lost,
/// which is an error. Reports every change to `watcher`. A new link replaces the
/// previous one, because the peer only reconnects when the old one is dead.
pub async fn run(
    mut mouse: Mouse,
    edge: Edge,
    mut links: Receiver<Link>,
    mut watcher: impl FnMut(Sharing),
) -> Result<()> {
    let mut engine = Engine::new(edge, mouse.screen);
    let mut link: Option<ActiveLink> = None;
    let mut last = Sharing::Waiting;
    watcher(last);
    loop {
        let input = tokio::select! {
            event = mouse.events.recv() => match event {
                Some(event) => Input::Capture(event),
                None => bail!("Zugriff auf die Maus verloren"),
            },
            input = next_input(&mut link) => input,
            new = links.recv() => {
                let Some(new) = new else {
                    // Leaves neither a hidden mouse nor a held button behind.
                    apply(engine.handle(Input::LinkLost), &mouse.commands, &mut link).await;
                    return Ok(());
                };
                apply(engine.handle(Input::LinkLost), &mouse.commands, &mut None).await;
                link = Some(ActiveLink::new(new));
                Input::LinkUp
            }
        };
        if matches!(input, Input::LinkLost) {
            link = None;
        }
        apply(engine.handle(input), &mouse.commands, &mut link).await;
        let now = match &link {
            None => Sharing::Waiting,
            Some(_) if engine.is_visiting() => Sharing::Away,
            Some(_) => Sharing::Home,
        };
        if now != last {
            last = now;
            watcher(now);
        }
    }
}

async fn apply(
    outputs: Vec<Output>,
    commands: &UnboundedSender<crate::device::DeviceCommand>,
    link: &mut Option<ActiveLink>,
) {
    for output in outputs {
        // Failures need no handling here: a dead link reports itself through
        // its inbox, a dead mouse through its event channel.
        match (output, link.as_mut()) {
            (Output::Device(command), _) => {
                let _ = commands.send(command);
            }
            (Output::Send(message), Some(link)) => {
                let _ = link.sender.send(&message).await;
            }
            (Output::SendMotion(motion), Some(link)) => {
                let _ = link.motion.send(motion);
            }
            (_, None) => {}
        }
    }
}
