//! The page with all settings.

use std::fmt;

use borderust_core::{
    config::{Language, Settings, SwitchKey},
    lang,
    session::Command,
    tr,
    update::Update,
};
use iced::{
    Alignment, Element, Length,
    widget::{button, column, container, pick_list, row, scrollable, slider, space, text, toggler},
};

use crate::{
    style::{self, BOLD, Name},
    window::{Message, Page, Updates, Window, card, section, small_button},
};

const LONGEST_DELAY_MS: u16 = 1000;
const DELAY_STEP_MS: u16 = 50;
const LARGEST_CORNER: u16 = 200;
const CORNER_STEP: u16 = 10;
const SPEEDS: std::ops::RangeInclusive<f32> = 0.2..=3.0;
const SPEED_STEP: f32 = 0.1;

/// Something to choose from a list.
#[derive(Debug, Clone, PartialEq)]
struct Choice<T> {
    value: T,
    label: String,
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
    let list = column![
        updates(window),
        mouse(settings),
        switching(settings),
        sharing(settings),
        looks(settings),
        program(window),
    ]
    .spacing(14)
    // Room for the scroll bar.
    .padding(iced::Padding::ZERO.right(14));
    scrollable(list).height(Length::Fill).into()
}

fn change(settings: &Settings, change: impl FnOnce(&mut Settings)) -> Message {
    let mut settings = settings.clone();
    change(&mut settings);
    Message::Send(Command::Settings(settings))
}

fn draft(settings: &Settings, change: impl FnOnce(&mut Settings)) -> Message {
    let mut settings = settings.clone();
    change(&mut settings);
    Message::Draft(settings)
}

/// A switch with its explanation.
fn switch<'a>(
    label: String,
    hint: String,
    on: bool,
    message: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    row![
        described(label, hint),
        toggler(on).size(20).on_toggle(message).style(style::toggle),
    ]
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

/// A value with a slider below.
fn sliding<'a>(
    label: String,
    value: String,
    slider: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let value = text(value).size(12).color(style::colors().muted);
    let head = row![text(label).size(14), space::horizontal(), value];
    column![head.align_y(Alignment::Center), slider.into()]
        .spacing(6)
        .into()
}

fn list<'a, T: Clone + PartialEq + 'a>(
    label: String,
    hint: String,
    choices: Vec<Choice<T>>,
    now: &T,
    message: impl Fn(T) -> Message + 'a,
) -> Element<'a, Message> {
    let chosen = choices.iter().find(|c| c.value == *now).cloned();
    let list = pick_list(choices, chosen, move |choice: Choice<T>| {
        message(choice.value)
    });
    row![
        described(label, hint),
        list.text_size(13)
            .padding([6, 10])
            .width(210)
            .style(style::list)
            .menu_style(style::menu),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .into()
}

fn mouse(settings: &Settings) -> Element<'_, Message> {
    let speed = settings.speed;
    card(column![
        section(tr!(
            "MAUS AUF DEM ANDEREN RECHNER",
            "MOUSE ON THE OTHER COMPUTER"
        )),
        sliding(
            tr!("Geschwindigkeit", "Speed"),
            format!("{:.0} %", speed * 100.0),
            slider(SPEEDS, speed, |v| draft(settings, |s| s.speed = v))
                .step(SPEED_STEP)
                .on_release(Message::Save)
                .style(style::slide),
        ),
        switch(
            tr!("Scrollen umkehren", "Reverse scrolling"),
            String::new(),
            settings.invert_scroll,
            |on| change(settings, |s| s.invert_scroll = on),
        ),
    ])
}

fn switching(settings: &Settings) -> Element<'_, Message> {
    let (delay, corner) = (settings.edge_delay_ms, settings.corner);
    let key = |value, label: String| Choice { value, label };
    let system = if cfg!(windows) { "Win" } else { "Meta" };
    let keys = vec![
        key(SwitchKey::Off, tr!("Aus", "Off")),
        key(
            SwitchKey::SuperShiftSpace,
            tr!("{system}+Umschalt+Leertaste", "{system}+Shift+Space"),
        ),
        key(
            SwitchKey::CtrlAltSpace,
            tr!("Strg+Alt+Leertaste", "Ctrl+Alt+Space"),
        ),
        key(SwitchKey::ScrollLock, tr!("Rollen", "Scroll Lock")),
    ];
    let mut body = column![
        section(tr!("WECHSEL", "SWITCHING")),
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
        ),
        list(
            tr!("Tastenkürzel", "Keyboard shortcut"),
            tr!(
                "Wechselt ohne den Rand hin und zurück.",
                "Switches back and forth without the edge."
            ),
            keys,
            &settings.switch_key,
            |key| change(settings, |s| s.switch_key = key),
        ),
    ];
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
    body = body.push(switch(
        tr!("Hinweis beim Wechsel", "Note when switching"),
        tr!(
            "Zeigt kurz, auf welchem Rechner die Maus ist.",
            "Briefly shows on which computer the mouse is."
        ),
        settings.notice,
        |on| change(settings, |s| s.notice = on),
    ));
    card(body)
}

fn sharing(settings: &Settings) -> Element<'_, Message> {
    let mut body = column![
        section(tr!("GEMEINSAM NUTZEN", "SHARING")),
        switch(
            tr!("Tastatur", "Keyboard"),
            tr!(
                "Schreibt dort, wo die Maus ist.",
                "Types where the mouse is."
            ),
            settings.keyboard,
            |on| change(settings, |s| s.keyboard = on),
        ),
        switch(
            tr!("Zwischenablage", "Clipboard"),
            tr!(
                "Kopierte Texte und Bilder gehen mit der Maus mit.",
                "Copied texts and pictures go along with the mouse."
            ),
            settings.clipboard,
            |on| change(settings, |s| s.clipboard = on),
        ),
    ];
    if settings.clipboard {
        body = body.push(switch(
            tr!("Kopierte Dateien", "Copied files"),
            tr!("Bis 256 MB, keine Ordner.", "Up to 256 MB, no folders."),
            settings.files,
            |on| change(settings, |s| s.files = on),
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
        button(space())
            .width(28)
            .height(28)
            .style(style::swatch(color, chosen))
            .on_press(change(settings, |s| key.clone_into(&mut s.accent)))
            .into()
    };
    let own = sample("", style::own_accent(&settings.look));
    let others = style::ACCENTS.map(|((key, _, _), color)| sample(key, color));
    let samples = row([own].into_iter().chain(others)).spacing(8);
    card(column![
        section(tr!("AUSSEHEN UND SPRACHE", "LOOK AND LANGUAGE")),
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
        section(tr!("PROGRAMM", "PROGRAM")),
        switch(
            tr!("Beim Anmelden starten", "Start when signing in"),
            tr!(
                "Ohne Fenster, nur im Tray.",
                "Without a window, only in the tray."
            ),
            window.autostart,
            Message::Autostart,
        ),
        switch(
            tr!("Testversionen anbieten", "Offer test versions"),
            tr!(
                "Neuer, aber weniger erprobt. Beide Rechner brauchen dieselbe Version.",
                "Newer, but less tried. Both computers need the same version."
            ),
            settings.test_versions,
            |on| change(settings, |s| s.test_versions = on),
        ),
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
    let install = button(text(tr!("Installieren", "Install")).size(12).font(BOLD))
        .style(style::primary)
        .padding([5, 10])
        .on_press(Message::Install(update.clone()));
    let line = row![
        described(
            tr!("Version {version} ist da", "Version {version} is here"),
            String::new()
        ),
        install
    ];
    container(line.align_y(Alignment::Center))
        .padding([8, 12])
        .style(style::framed(c.card, c.accent))
        .into()
}
