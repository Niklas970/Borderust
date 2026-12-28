//! The page with all settings.

use std::fmt;

use borderust_core::{
    config::{HoldKey, Language, Settings, Shortcut, Typing},
    desktop::Desktop,
    device,
    keys::Combination,
    lang,
    session::Command,
    tr,
    update::{Update, is_packaged},
};
use iced::{
    Alignment, Element, Length,
    widget::{button, column, container, pick_list, row, scrollable, slider, space, text, toggler},
};

use crate::{
    focus,
    style::{self, BOLD, Name},
    window::{Message, Page, Updates, Window, card, small_button, styled_button},
};

const LONGEST_DELAY_MS: u16 = 1000;
const DELAY_STEP_MS: u16 = 50;
const LARGEST_CORNER: u16 = 200;
/// Something has to stay visible.
const DARKEST: u8 = 80;
const DIM_STEP: u8 = 10;
const CORNER_STEP: u16 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Switching,
    Sharing,
    Looks,
    Program,
}

impl Area {
    const ALL: [Self; 4] = [Self::Switching, Self::Sharing, Self::Looks, Self::Program];

    fn name(self) -> String {
        match self {
            Self::Switching => tr!("Wechsel", "Switching"),
            Self::Sharing => tr!("Teilen", "Sharing"),
            Self::Looks => tr!("Aussehen", "Look"),
            Self::Program => tr!("Programm", "Program"),
        }
    }
}

/// Something to choose from a list.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice<T> {
    pub value: T,
    pub label: String,
}

impl<T> fmt::Display for Choice<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

fn name((_, german, english): Name) -> String {
    if lang::is_german() { german } else { english }.to_owned()
}

pub fn view(window: &Window) -> Element<'_, Message> {
    let settings = &window.config.settings;
    let content = match window.area {
        Area::Switching => switching(window),
        Area::Sharing => sharing(window),
        Area::Looks => looks(settings),
        Area::Program => column![updates(window), program(window)].spacing(14).into(),
    };
    // Room for the scroll bar.
    let content = container(content).padding(iced::Padding::ZERO.right(14));
    let tabs = Area::ALL.map(|area| {
        let label = text(area.name()).size(13).font(BOLD).center();
        let tab = button(label.width(Length::Fill))
            .width(Length::Fill)
            .padding([8, 4])
            .style(style::tab(area == window.area));
        focus::press(tab, Message::Area(area))
    });
    column![
        row(tabs).spacing(8),
        scrollable(content).height(Length::Fill)
    ]
    .spacing(14)
    .into()
}

fn change(settings: &Settings, change: impl FnOnce(&mut Settings)) -> Message {
    let mut settings = settings.clone();
    change(&mut settings);
    Message::Send(Command::Settings(settings.into()))
}

fn draft(settings: &Settings, change: impl FnOnce(&mut Settings)) -> Message {
    let mut settings = settings.clone();
    change(&mut settings);
    Message::Draft(settings.into())
}

/// A switch with its explanation.
pub fn switch<'a>(
    label: String,
    hint: String,
    on: bool,
    message: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    let other = message(!on);
    let toggle = toggler(on).size(20).on_toggle(message).style(style::toggle);
    row![described(label, hint), focus::switch(toggle, on, other)]
        .spacing(12)
        .align_y(Alignment::Center)
        .into()
}

fn described<'a>(label: String, hint: String) -> Element<'a, Message> {
    let mut words = column![text(label).size(14)].spacing(2).width(Length::Fill);
    if !hint.is_empty() {
        words = words.push(text(hint).size(12).color(style::colors().muted));
    }
    words.into()
}

fn beside(now: u16, step: u16, largest: u16, up: bool) -> u16 {
    if up {
        (now + step).min(largest)
    } else {
        now.saturating_sub(step)
    }
}

/// A value with a slider below.
pub fn sliding<'a>(
    label: String,
    value: String,
    slider: impl Into<Element<'a, Message>>,
    // One step down or up.
    step: impl Fn(bool) -> Message,
) -> Element<'a, Message> {
    let value = text(value).size(12).color(style::colors().muted);
    let head = row![text(label).size(14), space::horizontal(), value];
    column![
        head.align_y(Alignment::Center),
        focus::step(slider, Some(step(false)), Some(step(true)))
    ]
    .spacing(6)
    .into()
}

pub fn list<'a, T: Clone + PartialEq + 'a>(
    label: String,
    hint: String,
    choices: Vec<Choice<T>>,
    now: &T,
    message: impl Fn(T) -> Message + 'a,
) -> Element<'a, Message> {
    let chosen = choices.iter().find(|c| c.value == *now).cloned();
    let at = choices.iter().position(|c| c.value == *now);
    let beside = |by: isize| {
        let choice = choices.get(at?.checked_add_signed(by)?)?;
        Some(message(choice.value.clone()))
    };
    let (less, more) = (beside(-1), beside(1));
    let list = pick_list(choices, chosen, move |choice: Choice<T>| {
        message(choice.value)
    })
    .text_size(13)
    .padding([6, 10])
    .width(210)
    .style(style::list)
    .menu_style(style::menu);
    row![described(label, hint), focus::step(list, less, more)]
        .spacing(12)
        .align_y(Alignment::Center)
        .into()
}

/// A shortcut that can be changed by pressing another one.
pub fn shortcut<'a>(
    window: &Window,
    which: Shortcut,
    label: String,
    hint: String,
    now: Option<&Combination>,
) -> Element<'a, Message> {
    let recording = window.recording == Some(which);
    let hint = if recording {
        tr!(
            "Drück die neuen Tasten, oder Esc zum Abbrechen.",
            "Press the new keys, or Esc to cancel."
        )
    } else {
        hint
    };
    let name = match now {
        _ if recording => tr!("Tasten drücken …", "Press keys …"),
        Some(keys) => keys.label(),
        None => tr!("Festlegen", "Set"),
    };
    let record = Message::Record((!recording).then_some(which));
    let mut line = row![
        described(label, hint),
        styled_button(name, record, style::tab(recording)),
    ];
    if now.is_some() && !recording {
        let clear = Message::Send(Command::Shortcut(which, None));
        line = line.push(small_button(tr!("Aus", "Off"), clear));
    }
    line.spacing(8).align_y(Alignment::Center).into()
}

fn switching(window: &Window) -> Element<'_, Message> {
    let settings = &window.config.settings;
    let (delay, corner) = (settings.edge_delay_ms, settings.corner);
    let key = |value, label: String| Choice { value, label };
    let system = if cfg!(windows) { "Win" } else { "Meta" };
    let keys = vec![
        key(HoldKey::None, tr!("Keine", "None")),
        key(HoldKey::Ctrl, tr!("Strg", "Ctrl")),
        key(HoldKey::Alt, "Alt".into()),
        key(HoldKey::Shift, tr!("Umschalt", "Shift")),
        key(HoldKey::Meta, system.into()),
    ];
    let desktop = Desktop::current();
    let mut body = column![
        sliding(
            tr!("Am Rand warten", "Wait at the edge"),
            if delay == 0 {
                tr!("sofort", "at once")
            } else {
                format!("{delay} ms")
            },
            slider(0..=LONGEST_DELAY_MS, delay, |v| {
                draft(settings, |s| s.edge_delay_ms = v)
            })
            .step(DELAY_STEP_MS)
            .on_release(Message::Save)
            .style(style::slide),
            |up| {
                let to = beside(delay, DELAY_STEP_MS, LONGEST_DELAY_MS, up);
                change(settings, |s| s.edge_delay_ms = to)
            },
        ),
        sliding(
            tr!("Ecken sperren", "Lock the corners"),
            if corner == 0 {
                tr!("aus", "off")
            } else {
                tr!("{corner} Pixel", "{corner} pixels")
            },
            slider(0..=LARGEST_CORNER, corner, |v| {
                draft(settings, |s| s.corner = v)
            })
            .step(CORNER_STEP)
            .on_release(Message::Save)
            .style(style::slide),
            |up| {
                let to = beside(corner, CORNER_STEP, LARGEST_CORNER, up);
                change(settings, |s| s.corner = to)
            },
        ),
        switch(
            tr!("Nur an Berührungsstellen", "Only where screens touch"),
            tr!(
                "Sonst führt die ganze Seite eines Bildschirms hinüber.",
                "Otherwise the whole side of a screen leads over."
            ),
            window.config.plan.touching,
            |touching| {
                let mut plan = window.config.plan.clone();
                plan.touching = touching;
                Message::Arrange(plan)
            },
        ),
    ];
    if desktop.tells_held_keys() {
        body = body.push(list(
            tr!("Taste für den Rand", "Key for the edge"),
            if cfg!(windows) {
                tr!(
                    "Nur wenn sie gedrückt ist, geht die Maus hinüber.",
                    "The mouse only goes over while it is held."
                )
            } else {
                tr!(
                    "Zum Hinübergehen gedrückt halten. Braucht KDE 6.7.",
                    "Hold it to go over. Needs KDE 6.7."
                )
            },
            keys,
            &settings.hold_key,
            |key| change(settings, |s| s.hold_key = key),
        ));
    }
    body = body
        .push(shortcut(
            window,
            Shortcut::Last,
            tr!("Tastenkürzel", "Keyboard shortcut"),
            tr!(
                "Wechselt ohne den Rand hin und zurück.",
                "Switches back and forth without the edge."
            ),
            settings.switch_key.as_ref(),
        ))
        .push(shortcut(
            window,
            Shortcut::Stay,
            tr!("Maus festhalten", "Keep the mouse"),
            tr!(
                "Sie bleibt auf ihrem Rechner, bis du es noch einmal drückst.",
                "It stays on its computer until you press this again."
            ),
            settings.stay_key.as_ref(),
        ));
    if cfg!(windows) {
        body = body.push(switch(
            tr!("Im Vollbild sperren", "Lock in fullscreen"),
            tr!(
                "Kein Wechsel, solange ein Spiel oder Film läuft.",
                "No switching while a game or a film is running."
            ),
            settings.fullscreen_lock,
            |on| change(settings, |s| s.fullscreen_lock = on),
        ));
    }
    if !desktop.has_overlays() {
        return card(body);
    }
    body = body.push(switch(
        tr!("Hinweis beim Wechsel", "Note when switching"),
        tr!(
            "Zeigt kurz, auf welchem Rechner die Maus ist.",
            "Briefly shows on which computer the mouse is."
        ),
        settings.notice,
        |on| change(settings, |s| s.notice = on),
    ));
    body = body.push(switch(
        tr!(
            "Zeiger beim Ankommen zeigen",
            "Show the pointer when it arrives"
        ),
        tr!(
            "Ein Ring schließt sich kurz um die Maus.",
            "A ring briefly closes around the mouse."
        ),
        settings.ring,
        |on| change(settings, |s| s.ring = on),
    ));
    let dim = settings.dim;
    body = body.push(sliding(
        tr!(
            "Bildschirme ohne Maus abdunkeln",
            "Darken screens without the mouse"
        ),
        if dim == 0 {
            tr!("aus", "off")
        } else {
            format!("{dim} %")
        },
        slider(0..=DARKEST, dim, |v| draft(settings, |s| s.dim = v))
            .step(DIM_STEP)
            .on_release(Message::Save)
            .style(style::slide),
        |up| {
            let to = if up {
                (dim + DIM_STEP).min(DARKEST)
            } else {
                dim.saturating_sub(DIM_STEP)
            };
            change(settings, |s| s.dim = to)
        },
    ));
    card(body)
}

fn sharing(window: &Window) -> Element<'_, Message> {
    let settings = &window.config.settings;
    let place = |value, label: String| Choice { value, label };
    let mut places = vec![place(
        Typing::Mouse,
        tr!("Wo die Maus ist", "Where the mouse is"),
    )];
    if device::SPLITS {
        let last = tr!("Wo ich zuletzt klicke", "Where I clicked last");
        places.push(place(Typing::Click, last));
    }
    places.push(place(Typing::Here, tr!("Immer hier", "Always here")));
    if device::SPLITS {
        places.extend(window.config.peers.iter().map(|peer| {
            let name = &peer.name;
            let label = tr!("Immer auf {name}", "Always on {name}");
            place(Typing::On(peer.fingerprint), label)
        }));
    }
    let mut body = column![list(
        tr!("Tastatur schreibt", "Keyboard types"),
        if settings.typing == Typing::Click {
            tr!(
                "Auch ein Tippen direkt auf dem anderen Rechner zählt.",
                "Touching the other computer itself counts, too."
            )
        } else if device::SPLITS {
            String::new()
        } else {
            tr!(
                "Linux gibt die Tastatur nur zusammen mit der Maus her.",
                "Linux only hands out the keyboard together with the mouse."
            )
        },
        places,
        &settings.typing,
        |typing| change(settings, |s| s.typing = typing),
    )];
    if device::SPLITS {
        body = body.push(shortcut(
            window,
            Shortcut::Typing,
            tr!("Tastatur wechseln", "Switch the keyboard"),
            tr!(
                "Schickt sie auf den anderen Rechner und zurück, die Maus bleibt.",
                "Sends it to the other computer and back, the mouse stays."
            ),
            settings.typing_key.as_ref(),
        ));
    }
    body = body.push(switch(
        tr!("Zwischenablage", "Clipboard"),
        tr!(
            "Kopierte Texte und Bilder gehen mit der Maus mit, Passwörter aus \
                 Passwort-Managern nicht.",
            "Copied texts and pictures go along with the mouse, passwords from \
                 password managers do not."
        ),
        settings.clipboard,
        |on| change(settings, |s| s.clipboard = on),
    ));
    if settings.clipboard {
        body = body.push(switch(
            tr!("Kopierte Dateien", "Copied files"),
            tr!(
                "Auch Ordner gehen mit der Maus mit.",
                "Folders go along with the mouse, too."
            ),
            settings.files,
            |on| change(settings, |s| s.files = on),
        ));
    }
    if settings.clipboard && settings.files {
        let size = |value, label: &str| {
            let label = label.to_owned();
            Choice { value, label }
        };
        let sizes = vec![
            size(256, "256 MB"),
            size(1024, "1 GB"),
            size(4 * 1024, "4 GB"),
            size(16 * 1024, "16 GB"),
        ];
        body = body.push(list(
            tr!("Dateien zusammen bis", "Files together up to"),
            tr!(
                "Größere Kopien bleiben auf diesem Rechner.",
                "Larger copies stay on this computer."
            ),
            sizes,
            &settings.largest_copy,
            |largest| change(settings, |s| s.largest_copy = largest),
        ));
    }
    body = body.push(switch(
        tr!("Zusammen sperren", "Lock together"),
        tr!(
            "Sperrst du diesen Rechner, sperren sich auch die anderen.",
            "When you lock this computer, the others lock, too."
        ),
        settings.lock_together,
        |on| change(settings, |s| s.lock_together = on),
    ));
    body = body.push(switch(
        tr!("Zusammen wach bleiben", "Stay awake together"),
        tr!(
            "Solange du an einem Rechner arbeitest, schlafen die anderen nicht ein.",
            "While you work on one computer, the others do not go to sleep."
        ),
        settings.keep_awake,
        |on| change(settings, |s| s.keep_awake = on),
    ));
    card(body)
}

fn looks(settings: &Settings) -> Element<'_, Message> {
    let looks = style::LOOKS.map(|look| Choice {
        value: look.0.to_owned(),
        label: name(look),
    });
    let language = |value, label: String| Choice { value, label };
    let languages = vec![
        language(Language::System, tr!("Wie das System", "Like the system")),
        language(Language::German, "Deutsch".into()),
        language(Language::English, "English".into()),
    ];
    let sample = |key: &'static str, color| {
        let chosen = settings.accent == key;
        let sample = button(space())
            .width(28)
            .height(28)
            .style(style::swatch(color, chosen));
        focus::press(sample, change(settings, |s| key.clone_into(&mut s.accent)))
    };
    let own = sample("", style::own_accent(&settings.look));
    let others = style::ACCENTS.map(|((key, _, _), color)| sample(key, color));
    let samples = row([own].into_iter().chain(others)).spacing(8);
    card(column![
        list(
            tr!("Design", "Look"),
            String::new(),
            looks.into(),
            &settings.look,
            |look| change(settings, |s| s.look = look),
        ),
        row![
            described(tr!("Akzentfarbe", "Accent colour"), String::new()),
            samples
        ]
        .align_y(Alignment::Center),
        list(
            tr!("Sprache", "Language"),
            String::new(),
            languages,
            &settings.language,
            |language| change(settings, |s| s.language = language),
        ),
    ])
}

fn program(window: &Window) -> Element<'_, Message> {
    let settings = &window.config.settings;
    card(column![
        switch(
            tr!("Beim Anmelden starten", "Start when signing in"),
            tr!(
                "Ohne Fenster, nur im Tray.",
                "Without a window, only in the tray."
            ),
            window.autostart,
            Message::Autostart,
        ),
        (!is_packaged()).then(|| switch(
            tr!("Testversionen anbieten", "Offer test versions"),
            tr!(
                "Neuer, aber weniger erprobt. Beide Rechner brauchen dieselbe Version.",
                "Newer, but less tried. Both computers need the same version."
            ),
            settings.test_versions,
            |on| change(settings, |s| s.test_versions = on),
        )),
        row![
            described(
                tr!("Selbsttest", "Self-test"),
                tr!(
                    "Sucht nach Problemen mit Netzwerk und Rechten.",
                    "Looks for problems with network and permissions."
                ),
            ),
            small_button(tr!("Prüfen", "Check"), Message::Page(Page::Check)),
        ]
        .align_y(Alignment::Center),
    ])
}

fn updates(window: &Window) -> Element<'_, Message> {
    let look = || small_button(tr!("Suchen", "Check"), Message::LookForUpdate);
    let version = borderust_core::VERSION;
    let (hint, action) = match &window.updates {
        Updates::Found(update) => return offer(update),
        Updates::Unknown => (String::new(), Some(look())),
        Updates::Checking => (tr!("Suche läuft …", "Checking …"), None),
        Updates::None => (
            tr!("Das ist die neueste.", "This is the newest."),
            Some(look()),
        ),
        Updates::Loading(update) => {
            let new = &update.version;
            let hint = tr!(
                "Lädt {new}, dann startet Borderust neu …",
                "Loading {new}, then Borderust restarts …"
            );
            (hint, None)
        }
        Updates::Failed(error) => (
            tr!("Update nicht möglich: {error}", "Cannot update: {error}"),
            Some(look()),
        ),
    };
    let words = described(tr!("Version {version}", "Version {version}"), hint);
    card(column![
        row![words]
            .push(action)
            .spacing(12)
            .align_y(Alignment::Center)
    ])
}

/// A newer version is there.
pub fn offer(update: &Update) -> Element<'_, Message> {
    let c = style::colors();
    let version = &update.version;
    let install = || {
        let install = button(text(tr!("Installieren", "Install")).size(12).font(BOLD))
            .style(style::primary)
            .padding([5, 10]);
        focus::press(install, Message::Install(update.clone()))
    };
    let (hint, install) = if is_packaged() {
        let hint = tr!(
            "Du bekommst sie mit den Updates deines Systems.",
            "You get it with the updates of your system."
        );
        (hint, None)
    } else {
        (String::new(), Some(install()))
    };
    let line = row![described(
        tr!("Version {version} ist da", "Version {version} is here"),
        hint
    )]
    .push(install);
    container(line.align_y(Alignment::Center))
        .padding([8, 12])
        .style(style::framed(c.card, c.accent))
        .into()
}
