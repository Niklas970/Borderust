//! One paired computer in the window: its state and its own settings.

use borderust_core::{
    VERSION,
    config::{Feel, Peer, Shortcut, Swap},
    identity::Fingerprint,
    protocol::Edge,
    screen::{Passage, Rect, Screen},
    session::Command,
    share::{Computer, LinkState, Transfer},
    tr,
    update::newer,
};
use iced::{
    Alignment, Element,
    widget::{column, container, progress_bar, row, slider, space, text},
};

use crate::{
    settings::{self, Choice},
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
    let is_older = |version: &String| newer(VERSION, version);
    if computer.version.as_ref().is_some_and(is_older) {
        let command = Message::Send(Command::UpdateOthers);
        line = line.push(small_button(tr!("Aktualisieren", "Update"), command));
    } else if computer.state == LinkState::Linked && computer.transfer.is_none() {
        let choose = Message::ChooseFiles(who);
        line = line.push(small_button(tr!("Dateien senden", "Send files"), choose));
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

/// How far the files are.
fn files<'a>(who: Fingerprint, transfer: Transfer) -> Element<'a, Message> {
    let (done, total) = (transfer.done as f32, transfer.total as f32);
    let (sent, all) = (size(done), size(total));
    let words = if transfer.sending {
        tr!(
            "Schickt Dateien, {sent} von {all}",
            "Sending files, {sent} of {all}"
        )
    } else {
        tr!(
            "Holt Dateien, {sent} von {all}",
            "Receiving files, {sent} of {all}"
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
    let mut body = column![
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
            Shortcut::Peer(who),
            tr!("Tastenkürzel", "Keyboard shortcut"),
            tr!(
                "Bringt die Maus direkt dorthin und zurück.",
                "Brings the mouse straight there and back."
            ),
            peer.shortcut.as_ref(),
        ),
        settings::list(
            tr!("Tasten tauschen", "Swap keys"),
            tr!(
                "Gilt für diese Tastatur auf dem anderen Rechner.",
                "For this keyboard on the other computer."
            ),
            swaps(),
            &feel.swap,
            move |swap| Message::Send(Command::Feel(who, Feel { swap, ..feel })),
        ),
    ]
    .spacing(12);
    if window.config.settings.clipboard {
        body = body.push(settings::switch(
            tr!("Zwischenablage teilen", "Share the clipboard"),
            tr!(
                "Ausgeschaltet geht nichts Kopiertes hin oder her.",
                "While off, nothing copied goes there or comes back."
            ),
            peer.clipboard,
            move |on| Message::Send(Command::ShareClipboard(who, on)),
        ));
    }
    body = body.push(way(window, peer));
    if let Some(passage) = peer.passage {
        body = body.push(part(who, peer.edge, passage));
    }
    body.push(end).into()
}

fn swaps() -> Vec<Choice<Swap>> {
    let choice = |value, label| Choice { value, label };
    let caps = tr!("Feststelltaste und Strg", "Caps Lock and Ctrl");
    vec![
        choice(Swap::None, tr!("Keine", "None")),
        choice(
            Swap::AltMeta,
            tr!("Alt und Windows/Meta", "Alt and Windows/Meta"),
        ),
        choice(
            Swap::CtrlMeta,
            tr!("Strg und Windows/Meta", "Ctrl and Windows/Meta"),
        ),
        choice(Swap::CtrlAlt, tr!("Strg und Alt", "Ctrl and Alt")),
        choice(Swap::CapsCtrl, caps),
    ]
}

/// Which monitor leads to the computer.
fn way<'a>(window: &Window, peer: &Peer) -> Element<'a, Message> {
    let who = peer.fingerprint;
    let screen = Screen::new(window.monitors().to_vec());
    let is_free = |m: &&Rect| screen.as_ref().is_ok_and(|s| s.is_free(peer.edge, m));
    let all = Choice {
        value: None,
        label: tr!("Der ganze Rand", "The whole edge"),
    };
    let monitors = window.monitors();
    let parts = monitors.iter().zip(1..).filter(|(m, _)| is_free(m));
    let parts = parts.map(|(monitor, number)| Choice {
        value: Some(*monitor),
        label: if monitors.len() == 1 {
            tr!("Ein Teil", "A part")
        } else {
            tr!("Bildschirm {number}", "Screen {number}")
        },
    });
    settings::list(
        tr!("Übergang", "Way over"),
        tr!(
            "Wo die Maus diesen Rechner verlässt.",
            "Where the mouse leaves this computer."
        ),
        [all].into_iter().chain(parts).collect(),
        &peer.passage.map(|p| p.monitor),
        move |monitor| {
            let passage = monitor.map(|monitor| Passage {
                start: 0.0,
                end: 1.0,
                monitor,
            });
            Message::Send(Command::Passage(who, passage))
        },
    )
}

/// Where on this monitor the way begins and ends.
fn part<'a>(who: Fingerprint, edge: Edge, passage: Passage) -> Element<'a, Message> {
    /// A shorter way would be hard to hit.
    const SHORTEST: f32 = 0.1;
    const STEP: f32 = 0.05;
    let (first, last) = match edge {
        Edge::Left | Edge::Right => (tr!("Von oben", "From the top"), tr!("Bis", "To")),
        Edge::Top | Edge::Bottom => (tr!("Von links", "From the left"), tr!("Bis", "To")),
    };
    let percent = |value: f32| format!("{:.0} %", value * 100.0);
    let round = |value: f32| (value / STEP).round() * STEP;
    let start = move |value: f32| Passage {
        start: round(value).clamp(0.0, passage.end - SHORTEST),
        ..passage
    };
    let end = move |value: f32| Passage {
        end: round(value).clamp(passage.start + SHORTEST, 1.0),
        ..passage
    };
    let save = move |passage| Message::Send(Command::Passage(who, Some(passage)));
    let by = |up| if up { STEP } else { -STEP };
    let slide = |now, change: Box<dyn Fn(f32) -> Passage>| {
        slider(0.0..=1.0, now, move |value| {
            Message::DraftPassage(who, change(value))
        })
        .step(STEP)
        .on_release(Message::SavePassage(who))
        .style(style::slide)
    };
    row![
        settings::sliding(
            first,
            percent(passage.start),
            slide(passage.start, Box::new(start)),
            |up| save(start(passage.start + by(up))),
        ),
        settings::sliding(
            last,
            percent(passage.end),
            slide(passage.end, Box::new(end)),
            |up| save(end(passage.end + by(up))),
        ),
    ]
    .spacing(24)
    .into()
}
