//! Colours and buttons in the look of Faderust.

use iced::{
    Background, Border, Color, Font, Theme, color,
    font::Weight,
    theme::Palette,
    widget::{button, container, text_input},
};

pub const BACKGROUND: Color = Color::BLACK;
pub const CARD: Color = color!(0x101112);
pub const WELL: Color = color!(0x18191b);
pub const BORDER: Color = color!(0x3a3d42);
pub const TEXT: Color = color!(0xe8eaec);
pub const MUTED: Color = color!(0x9aa0a8);
pub const ACCENT: Color = color!(0xff8a1f);
pub const SIGNAL: Color = color!(0x5ccf6a);
pub const DANGER: Color = color!(0xff6b5e);

pub const BOLD: Font = Font {
    weight: Weight::Bold,
    ..Font::DEFAULT
};

pub fn theme() -> Theme {
    Theme::custom(
        "Borderust",
        Palette {
            background: BACKGROUND,
            text: TEXT,
            primary: ACCENT,
            success: SIGNAL,
            warning: ACCENT,
            danger: DANGER,
        },
    )
}

fn outline(color: Color) -> Border {
    Border {
        color,
        width: 1.0,
        radius: 6.0.into(),
    }
}

pub fn framed(fill: Color, border: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(fill)),
        border: outline(border),
        ..container::Style::default()
    }
}

/// The one button that leads on.
pub fn primary(_: &Theme, status: button::Status) -> button::Style {
    let fill = match status {
        button::Status::Hovered => color!(0xffa24d),
        button::Status::Pressed => color!(0xd9741a),
        button::Status::Active => ACCENT,
        button::Status::Disabled => color!(0x5c3a1c),
    };
    button::Style {
        background: Some(Background::Color(fill)),
        text_color: Color::BLACK,
        border: outline(fill),
        ..button::Style::default()
    }
}

pub fn secondary(_: &Theme, status: button::Status) -> button::Style {
    let (border, text) = match status {
        button::Status::Hovered | button::Status::Pressed => (ACCENT, TEXT),
        button::Status::Active => (BORDER, TEXT),
        button::Status::Disabled => (BORDER, MUTED),
    };
    button::Style {
        background: Some(Background::Color(WELL)),
        text_color: text,
        border: outline(border),
        ..button::Style::default()
    }
}

pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let hot = matches!(
        status,
        text_input::Status::Hovered | text_input::Status::Focused { .. }
    );
    text_input::Style {
        background: Background::Color(WELL),
        border: outline(if hot { ACCENT } else { BORDER }),
        icon: MUTED,
        placeholder: MUTED,
        value: TEXT,
        selection: color!(0x7a4a1c),
    }
}
