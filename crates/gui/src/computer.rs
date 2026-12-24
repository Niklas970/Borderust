//! One paired computer in the window: its state and its own settings.

use borderust_core::{
    config::{Feel, Peer},
    identity::Fingerprint,
    session::Command,
    share::{Computer, LinkState, Transfer},
    tr,
};
use iced::{
    Alignment, Element,
    widget::{column, container, progress_bar, row, slider, space, text},
};

use crate::{
    settings,
    style::{self, BOLD},
    window::{Message, Window, small_button, styled_button},
};

const SPEEDS: std::ops::RangeInclusive<f32> = 0.2..=3.0;
const SPEED_STEP: f32 = 0.1;

/// Its state and what can be done with it.
pub fn view<'a>(window: &Window, computer: &'a Computer) -> Element<'a, Message> {
    let c = style::colors();
    let who = computer.fingerprint;
    let (color, state) = match (computer.state, computer.latency) {
        (LinkState::Linked, Some(latency)) => {
            let ms = latency.as_secs_f32() * 1000.0;
            (
                c.signal,
                tr!("Verbunden, {ms:.1} ms", "Connected, {ms:.1} ms"),
            )
        }
        (LinkState::Linked, None) => (c.signal, tr!("Verbunden", "Connected")),
        (LinkState::Waiting, _) => (c.muted, tr!("Nicht verbunden", "Not connected")),
        (LinkState::Outdated, _) => (c.danger, tr!("Andere Version", "Another version")),
    };
    let state = match &computer.version {
        Some(version) if computer.state == LinkState::Linked => {
            tr!("{state}, Version {version}", "{state}, version {version}")
        }
        Some(version) => tr!("Version {version}", "Version {version}"),
        None => state,
    };
    let mut line = row![
        text("●").size(12).color(color),
        text(&computer.name).size(14).font(BOLD),
        text(state).size(12).color(c.muted),
        space::horizontal(),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if computer.can_wake && computer.state == LinkState::Waiting {
        let command = Message::Send(Command::Wake(who));
        line = line.push(small_button(tr!("Aufwecken", "Wake up"), command));
    }
    let open = window.open == Some(who);
    line = line.push(if open {
        small_button(tr!("Schließen", "Close"), Message::Open(None))
    } else {
        small_button(tr!("Anpassen", "Adjust"), Message::Open(Some(who)))
    });
    let mut body = column![line].spacing(12);
    if let Some(transfer) = computer.transfer {
        body = body.push(files(who, transfer));
    }
    if let (true, Some(peer)) = (open, window.config.peer(who)) {
        body = body.push(options(window, peer, window.removing == Some(who)));
    }
    container(body)
        .padding([8, 12])
        .style(style::framed(c.card, c.border))
        .into()
}

/// How far the copied files are.
fn files<'a>(who: Fingerprint, transfer: Transfer) -> Element<'a, Message> {
    let (done, total) = (transfer.done as f32, transfer.total as f32);
    let (sent, all) = (size(done), size(total));
    let words = if transfer.sending {
        tr!(
            "Schickt kopierte Dateien, {sent} von {all}",
            "Sending copied files, {sent} of {all}"
        )
    } else {
        tr!(
            "Holt kopierte Dateien, {sent} von {all}",
            "Receiving copied files, {sent} of {all}"
        )
    };
    let words = text(words).size(12).color(style::colors().muted);
    let cancel = Message::Send(Command::CancelTransfer(who));
    let line = row![
        words,
        space::horizontal(),
        small_button(tr!("Abbrechen", "Cancel"), cancel),
    ];
    let bar = progress_bar(0.0..=total, done)
        .girth(6)
        .style(style::progress);
    column![line.align_y(Alignment::Center), bar]
        .spacing(8)
        .into()
}

fn size(bytes: f32) -> String {
    let megabytes = bytes / 1_048_576.0;
    if megabytes < 1000.0 {
        format!("{megabytes:.0} MB")
    } else {
        format!("{:.1} GB", megabytes / 1024.0)
    }
}

fn options<'a>(window: &Window, peer: &Peer, removing: bool) -> Element<'a, Message> {
    let (who, feel) = (peer.fingerprint, peer.feel);
    let speed = slider(SPEEDS, feel.speed, move |speed| {
        Message::DraftFeel(who, Feel { speed, ..feel })
    })
    .step(SPEED_STEP)
    .on_release(Message::SaveFeel(who))
    .style(style::slide);
    let scroll = settings::switch(
        tr!("Scrollen umkehren", "Reverse scrolling"),
        String::new(),
        feel.invert_scroll,
        move |invert_scroll| {
            let feel = Feel {
                invert_scroll,
                ..feel
            };
            Message::Send(Command::Feel(who, feel))
        },
    );
    let mut end = row![space::horizontal()].spacing(8);
    end = if removing {
        let really = tr!("Wirklich entfernen", "Really remove");
        let remove = Message::Send(Command::Remove(who));
        end.push(small_button(
            tr!("Behalten", "Keep"),
            Message::Removing(None),
        ))
        .push(styled_button(really, remove, style::danger))
    } else {
        let remove = tr!("Entfernen", "Remove");
        end.push(small_button(remove, Message::Removing(Some(who))))
    };
    column![
        settings::sliding(
            tr!("Tempo der Maus dort", "Speed of the mouse there"),
            format!("{:.0} %", feel.speed * 100.0),
            speed,
            |up| {
                let speed = feel.speed + if up { SPEED_STEP } else { -SPEED_STEP };
                let speed = (speed * 10.0).round() / 10.0;
                let speed = speed.clamp(*SPEEDS.start(), *SPEEDS.end());
                Message::Send(Command::Feel(who, Feel { speed, ..feel }))
            },
        ),
        scroll,
        settings::shortcut(
            window,
            Some(who),
            tr!("Tastenkürzel", "Keyboard shortcut"),
            tr!(
                "Bringt die Maus direkt dorthin und zurück.",
                "Brings the mouse straight there and back."
            ),
            peer.shortcut.as_ref(),
        ),
        end,
    ]
    .spacing(12)
    .into()
}
