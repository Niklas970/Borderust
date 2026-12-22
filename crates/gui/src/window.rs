//! The window: shows what the session reports and passes answers back.

use std::net::{Ipv4Addr, SocketAddrV4};

use borderust_core::{
    protocol::Edge,
    session::{Command, DEFAULT_PORT, Status},
    share::Sharing,
};
use iced::{
    Alignment, Element, Font, Length,
    widget::{Column, button, column, container, row, space, text, text_input},
};
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    desk::{Desk, Pointer},
    style::{self, BOLD},
};

const EMERGENCY_KEY: &str = if cfg!(windows) {
    "Win+Umschalt+Esc"
} else {
    "Meta+Umschalt+Esc"
};

pub struct Window {
    status: Status,
    /// An address typed by hand, in case the search finds nothing.
    address: String,
    bad_address: bool,
    commands: UnboundedSender<Command>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Status(Status),
    Send(Command),
    Address(String),
    Connect,
}

impl Window {
    pub fn new(commands: UnboundedSender<Command>) -> Self {
        Self {
            status: Status::Searching,
            address: String::new(),
            bad_address: false,
            commands,
        }
    }

    pub fn update(&mut self, message: Message) {
        match message {
            Message::Status(status) => self.status = status,
            Message::Send(command) => self.send(command),
            Message::Address(address) => {
                self.address = address;
                self.bad_address = false;
            }
            Message::Connect => match parse_address(&self.address) {
                Some(address) => self.send(Command::Pair {
                    address: Some(address),
                }),
                None => self.bad_address = true,
            },
        }
    }

    fn send(&self, command: Command) {
        // Fails only while the program is closing.
        let _ = self.commands.send(command);
    }

    pub fn view(&self) -> Element<'_, Message> {
        let header = row![
            text("BORDERUST").size(14).font(BOLD),
            space::horizontal(),
            text(format!("v{}", crate::VERSION))
                .size(12)
                .color(style::MUTED),
        ]
        .align_y(Alignment::Center);
        column![header, self.content()]
            .spacing(18)
            .padding(20)
            .into()
    }

    fn content(&self) -> Element<'_, Message> {
        match &self.status {
            Status::Searching => self.searching(),
            Status::CompareCode { peer, code } => compare_code(peer, code),
            Status::ChooseEdge { peer } => choose_edge(peer),
            Status::AwaitPeer { peer } => page(
                "Fast fertig",
                format!("Bestätige den Code jetzt auch auf {peer}."),
                vec![],
            ),
            Status::Preparing { peer, edge } => {
                let hint = if cfg!(windows) {
                    "Einen Moment …"
                } else {
                    "Bestätige die Abfragen von KDE, falls welche erscheinen."
                };
                sharing(peer, *edge, None, "Maus wird vorbereitet", hint.into())
            }
            Status::Sharing { peer, edge, state } => {
                let (title, hint) = match state {
                    Sharing::Waiting => (
                        format!("Warte auf {peer}"),
                        "Starte Borderust auf dem anderen Rechner.".into(),
                    ),
                    Sharing::Home => (
                        format!("Verbunden mit {peer}"),
                        format!("Schieb die Maus {}, um zu wechseln.", way(*edge)),
                    ),
                    Sharing::Away => (
                        format!("Du steuerst {peer}"),
                        format!("{EMERGENCY_KEY} holt die Maus sofort zurück."),
                    ),
                };
                sharing(peer, *edge, Some(*state), title, hint)
            }
            Status::Paused => page(
                "Pausiert",
                "Die Maus bleibt auf diesem Rechner.",
                vec![
                    main_button("Fortsetzen", Command::Start),
                    side_button("Neu koppeln", PAIR),
                ],
            ),
            Status::Failed(error) => page(
                "Das hat nicht geklappt",
                error.as_str(),
                vec![
                    main_button("Erneut versuchen", Command::Start),
                    side_button("Neu koppeln", PAIR),
                ],
            ),
        }
    }

    fn searching(&self) -> Element<'_, Message> {
        let input = text_input("z. B. 192.168.1.20", &self.address)
            .on_input(Message::Address)
            .on_submit(Message::Connect)
            .style(style::input)
            .padding(9)
            .size(14);
        let connect = button(text("Verbinden").size(14).font(BOLD))
            .style(style::secondary)
            .padding([9, 14])
            .on_press_maybe((!self.address.trim().is_empty()).then_some(Message::Connect));
        let hint = if self.bad_address {
            text("Das ist keine gültige Adresse.").color(style::DANGER)
        } else {
            text("Nur nötig, wenn der andere Rechner nicht gefunden wird.").color(style::MUTED)
        };
        column![
            page(
                "Suche läuft …",
                "Starte Borderust jetzt auch auf dem anderen Rechner. War er schon gekoppelt, \
                 wähle dort „Neu koppeln“.",
                vec![],
            ),
            space::vertical(),
            card(column![
                text("ADRESSE DES ANDEREN RECHNERS")
                    .size(12)
                    .font(BOLD)
                    .color(style::MUTED),
                row![input, connect].spacing(8),
                hint.size(12),
            ]),
        ]
        .into()
    }
}

const PAIR: Command = Command::Pair { address: None };

fn parse_address(text: &str) -> Option<SocketAddrV4> {
    let text = text.trim();
    let ip = text.parse::<Ipv4Addr>();
    ip.map(|ip| SocketAddrV4::new(ip, DEFAULT_PORT))
        .or_else(|_| text.parse())
        .ok()
}

fn way(edge: Edge) -> &'static str {
    match edge {
        Edge::Left => "über den linken Rand",
        Edge::Right => "über den rechten Rand",
        Edge::Top => "über den oberen Rand",
        Edge::Bottom => "über den unteren Rand",
    }
}

fn compare_code<'a>(peer: &str, code: &'a str) -> Element<'a, Message> {
    let digits = container(
        text(code)
            .size(52)
            .font(Font {
                weight: BOLD.weight,
                ..Font::MONOSPACE
            })
            .color(style::ACCENT),
    )
    .center_x(Length::Fill)
    .padding(22)
    .style(style::framed(style::WELL, style::BORDER));
    column![
        page(
            format!("{peer} gefunden"),
            "Zeigen beide Rechner denselben Code?",
            vec![],
        ),
        digits,
        buttons(vec![
            main_button("Ja, gleich", Command::SameCode(true)),
            side_button("Nein", Command::SameCode(false)),
        ]),
    ]
    .spacing(18)
    .into()
}

fn choose_edge<'a>(peer: &str) -> Element<'a, Message> {
    let side = |label, edge| {
        button(text(label).size(15).font(BOLD).center().width(Length::Fill))
            .width(110)
            .padding([20, 8])
            .style(style::secondary)
            .on_press(Message::Send(Command::Edge(edge)))
    };
    let own = container(text("Dieser Rechner").size(14).font(BOLD))
        .center(Length::Fixed(140.0))
        .height(90)
        .style(style::framed(style::WELL, style::SIGNAL));
    let choice = column![
        side("Oben", Edge::Top),
        row![side("Links", Edge::Left), own, side("Rechts", Edge::Right)]
            .spacing(12)
            .align_y(Alignment::Center),
        side("Unten", Edge::Bottom),
    ]
    .spacing(12)
    .width(Length::Fill)
    .align_x(Alignment::Center);
    column![
        page(
            format!("Wo steht {peer}?"),
            "Von diesem Bildschirm aus gesehen.",
            vec![],
        ),
        choice,
    ]
    .spacing(24)
    .into()
}

fn sharing<'a>(
    peer: &str,
    edge: Edge,
    state: Option<Sharing>,
    title: impl text::IntoFragment<'a>,
    hint: String,
) -> Element<'a, Message> {
    let desk = Desk {
        peer: peer.to_owned(),
        edge,
        connected: matches!(state, Some(Sharing::Home | Sharing::Away)),
        pointer: if state == Some(Sharing::Away) {
            Pointer::There
        } else {
            Pointer::Here
        },
    };
    column![
        page(title, hint, vec![]),
        container(desk.view()).center_y(Length::Fill),
        buttons(vec![
            side_button("Pausieren", Command::Pause),
            side_button("Neu koppeln", PAIR),
        ]),
    ]
    .spacing(18)
    .into()
}

/// Title, explanation and buttons.
fn page<'a>(
    title: impl text::IntoFragment<'a>,
    explanation: impl text::IntoFragment<'a>,
    choices: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let head = column![
        text(title).size(24).font(BOLD),
        text(explanation).size(14).color(style::MUTED),
    ]
    .spacing(8);
    if choices.is_empty() {
        head.into()
    } else {
        column![head, buttons(choices)].spacing(22).into()
    }
}

fn buttons(choices: Vec<Element<'_, Message>>) -> Element<'_, Message> {
    row(choices).spacing(10).into()
}

fn main_button<'a>(label: &'a str, command: Command) -> Element<'a, Message> {
    choice(label, command).style(style::primary).into()
}

fn side_button<'a>(label: &'a str, command: Command) -> Element<'a, Message> {
    choice(label, command).style(style::secondary).into()
}

fn choice<'a>(label: &'a str, command: Command) -> button::Button<'a, Message> {
    button(text(label).size(14).font(BOLD).center().width(Length::Fill))
        .width(Length::Fill)
        .padding(11)
        .on_press(Message::Send(command))
}

fn card(body: Column<'_, Message>) -> Element<'_, Message> {
    container(body.spacing(10).width(Length::Fill))
        .padding(14)
        .style(style::framed(style::CARD, style::BORDER))
        .into()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use iced_test::{Simulator, simulator};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use super::*;

    const PEER: &str = "wohnzimmer";

    fn window(status: Status) -> (Window, UnboundedReceiver<Command>) {
        let (commands, commands_out) = unbounded_channel();
        let mut window = Window::new(commands);
        window.update(Message::Status(status));
        (window, commands_out)
    }

    fn click(status: Status, label: &str) -> Option<Command> {
        let (mut window, mut commands) = window(status);
        let mut ui = simulator(window.view());
        ui.click(label).unwrap();
        for message in ui.into_messages().collect::<Vec<_>>() {
            window.update(message);
        }
        commands.try_recv().ok()
    }

    fn at(edge: Edge, state: Sharing) -> Status {
        Status::Sharing {
            peer: PEER.into(),
            edge,
            state,
        }
    }

    #[test]
    fn every_button_does_what_it_says() {
        let peer = || PEER.to_owned();
        let code = || Status::CompareCode {
            peer: peer(),
            code: "002 754".into(),
        };
        let edge = || Status::ChooseEdge { peer: peer() };
        let home = || at(Edge::Right, Sharing::Home);
        let failed = || Status::Failed("Kaputt".into());
        for (status, label, command) in [
            (code(), "Ja, gleich", Command::SameCode(true)),
            (code(), "Nein", Command::SameCode(false)),
            (edge(), "Oben", Command::Edge(Edge::Top)),
            (edge(), "Links", Command::Edge(Edge::Left)),
            (edge(), "Rechts", Command::Edge(Edge::Right)),
            (edge(), "Unten", Command::Edge(Edge::Bottom)),
            (home(), "Pausieren", Command::Pause),
            (home(), "Neu koppeln", PAIR),
            (Status::Paused, "Fortsetzen", Command::Start),
            (failed(), "Erneut versuchen", Command::Start),
        ] {
            assert_eq!(click(status, label), Some(command), "{label}");
        }
    }

    #[test]
    fn a_typed_address_is_used() {
        let (mut window, mut commands) = window(Status::Searching);
        window.update(Message::Address("192.168.1".into()));
        window.update(Message::Connect);
        assert!(window.bad_address && commands.try_recv().is_err());

        for (typed, expected) in [
            (" 192.168.1.20 ", "192.168.1.20:24850"),
            ("192.168.1.20:5000", "192.168.1.20:5000"),
        ] {
            window.update(Message::Address(typed.into()));
            window.update(Message::Connect);
            let address = Some(expected.parse().unwrap());
            assert_eq!(commands.try_recv().unwrap(), Command::Pair { address });
        }
    }

    /// Draws the pictures for the README into the folder `BORDERUST_PICTURES`.
    #[test]
    #[ignore = "writes files"]
    fn pictures() {
        let folder = std::env::var("BORDERUST_PICTURES").unwrap();
        let peer = || PEER.to_owned();
        for (name, status) in [
            ("search", Status::Searching),
            (
                "code",
                Status::CompareCode {
                    peer: peer(),
                    code: "002 754".into(),
                },
            ),
            ("side", Status::ChooseEdge { peer: peer() }),
            ("home", at(Edge::Right, Sharing::Home)),
            ("away", at(Edge::Right, Sharing::Away)),
            ("above", at(Edge::Top, Sharing::Waiting)),
            (
                "failed",
                Status::Failed("Port 24850 ist belegt. Läuft Borderust schon?".into()),
            ),
        ] {
            let (window, _commands) = window(status);
            let mut ui =
                Simulator::with_size(iced::Settings::default(), crate::WINDOW_SIZE, window.view());
            let picture = ui.snapshot(&style::theme()).unwrap();
            assert!(
                picture
                    .matches_image(Path::new(&folder).join(name))
                    .unwrap()
            );
        }
    }
}
