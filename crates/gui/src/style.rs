//! Colours and widgets in the looks of Faderust.

use std::sync::{PoisonError, RwLock};

use iced::{
    Background, Border, Color, Font, Theme, color,
    font::Weight,
    overlay::menu,
    theme,
    widget::{button, container, pick_list, progress_bar, slider, text_input, toggler},
};

pub const BOLD: Font = Font {
    weight: Weight::Bold,
    ..Font::DEFAULT
};

/// Key in the settings, German and English name.
pub type Name = (&'static str, &'static str, &'static str);

pub const LOOKS: [Name; 9] = [
    ("", "Dunkel", "Dark"),
    ("light", "Hell", "Light"),
    ("carbon", "Carbon", "Carbon"),
    ("midnight", "Mitternacht", "Midnight"),
    ("github", "GitHub", "GitHub"),
    ("sunset", "Sonnenuntergang", "Sunset"),
    ("terminal", "Terminal", "Terminal"),
    ("neon", "Neon", "Neon"),
    ("paper", "Papier", "Paper"),
];

pub const ACCENTS: [(Name, Color); 8] = [
    (("copper", "Kupfer", "Copper"), color!(0xd9834f)),
    (("amber", "Bernstein", "Amber"), color!(0xe0a43a)),
    (("red", "Rot", "Red"), color!(0xe0605a)),
    (("magenta", "Magenta", "Magenta"), color!(0xd9609e)),
    (("violet", "Violett", "Violet"), color!(0x9b7ce8)),
    (("blue", "Blau", "Blue"), color!(0x4f9bd9)),
    (("green", "Grün", "Green"), color!(0x5fb56a)),
    (("silver", "Silber", "Silver"), color!(0xa7b0ba)),
];

#[derive(Debug, Clone, Copy)]
pub struct Colors {
    pub background: Color,
    pub card: Color,
    pub well: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub signal: Color,
    pub danger: Color,
}

const DARK: Colors = Colors {
    background: Color::BLACK,
    card: color!(0x101112),
    well: color!(0x18191b),
    border: color!(0x3a3d42),
    text: color!(0xe8eaec),
    muted: color!(0x9aa0a8),
    accent: color!(0xff8a1f),
    signal: color!(0x5ccf6a),
    danger: color!(0xff6b5e),
};

/// The whole program has one look.
static COLORS: RwLock<Colors> = RwLock::new(DARK);

pub fn colors() -> Colors {
    *COLORS.read().unwrap_or_else(PoisonError::into_inner)
}

/// Unknown names stand for the usual look.
pub fn set(look: &str, accent: &str) {
    let mut colors = look_of(look);
    if let Some(chosen) = accent_of(accent) {
        colors.accent = if is_light(colors.background) {
            mix(chosen, Color::BLACK, 0.25)
        } else {
            chosen
        };
    }
    *COLORS.write().unwrap_or_else(PoisonError::into_inner) = colors;
}

pub fn accent_of(name: &str) -> Option<Color> {
    let found = ACCENTS.iter().find(|((key, _, _), _)| *key == name);
    found.map(|(_, color)| *color)
}

/// The accent the look has on its own.
pub fn own_accent(look: &str) -> Color {
    look_of(look).accent
}

fn look_of(name: &str) -> Colors {
    match name {
        "light" => Colors {
            background: color!(0xe9ebee),
            card: color!(0xf7f8fa),
            well: color!(0xffffff),
            border: color!(0xa9b0ba),
            text: color!(0x101215),
            muted: color!(0x4e5660),
            accent: color!(0xc25e00),
            signal: color!(0x2f8a3c),
            danger: color!(0xb83232),
        },
        "carbon" => Colors {
            background: color!(0x060607),
            card: color!(0x0d0e10),
            well: color!(0x17181b),
            border: color!(0x34373c),
            text: color!(0xececec),
            muted: color!(0x9a9ea6),
            ..DARK
        },
        "midnight" => Colors {
            background: color!(0x02040a),
            card: color!(0x070d18),
            well: color!(0x0d1626),
            border: color!(0x223452),
            text: color!(0xbfd2f0),
            muted: color!(0x7f93b5),
            ..DARK
        },
        "github" => Colors {
            background: color!(0x0d1117),
            card: color!(0x161b22),
            well: color!(0x21262d),
            border: color!(0x3d444d),
            text: color!(0xe6edf3),
            muted: color!(0x9198a1),
            danger: color!(0xf85149),
            ..DARK
        },
        "sunset" => Colors {
            background: color!(0x160a0d),
            card: color!(0x241216),
            well: color!(0x3a1d22),
            border: color!(0x844244),
            text: color!(0xffe9d6),
            muted: color!(0xc49884),
            accent: color!(0xff7a45),
            ..DARK
        },
        "terminal" => Colors {
            background: color!(0x020a05),
            card: color!(0x04110a),
            well: color!(0x081e10),
            border: color!(0x24783e),
            text: color!(0xb9f5c8),
            muted: color!(0x60a874),
            accent: color!(0x39ff7a),
            ..DARK
        },
        "neon" => Colors {
            background: color!(0x0b0714),
            card: color!(0x120b22),
            well: color!(0x1e123a),
            border: color!(0x583ea0),
            text: color!(0xe9e2ff),
            muted: color!(0x9c8ec6),
            accent: color!(0x22d3ee),
            ..DARK
        },
        "paper" => Colors {
            background: color!(0xe6d9be),
            card: color!(0xf2e9d3),
            well: color!(0xfaf4e4),
            border: color!(0x9a8464),
            text: color!(0x2c1e13),
            muted: color!(0x68543c),
            accent: color!(0xa8381a),
            signal: color!(0x4a7a2c),
            danger: color!(0xb3261e),
        },
        _ => DARK,
    }
}

fn mix(from: Color, to: Color, share: f32) -> Color {
    let part = |a: f32, b: f32| a + (b - a) * share;
    Color::from_rgb(part(from.r, to.r), part(from.g, to.g), part(from.b, to.b))
}

fn is_light(color: Color) -> bool {
    color.relative_luminance() > 0.3
}

/// Readable on the accent colour.
fn on_accent() -> Color {
    if colors().accent.relative_luminance() > 0.2 {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

pub fn theme() -> Theme {
    let c = colors();
    Theme::custom(
        "Borderust",
        theme::Palette {
            background: c.background,
            text: c.text,
            primary: c.accent,
            success: c.signal,
            warning: c.accent,
            danger: c.danger,
        },
    )
}

pub fn outline(color: Color) -> Border {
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
    let c = colors();
    let fill = match status {
        button::Status::Hovered => mix(c.accent, Color::WHITE, 0.2),
        button::Status::Pressed => mix(c.accent, Color::BLACK, 0.15),
        button::Status::Active => c.accent,
        button::Status::Disabled => mix(c.accent, c.background, 0.6),
    };
    button::Style {
        background: Some(Background::Color(fill)),
        text_color: on_accent(),
        border: outline(fill),
        ..button::Style::default()
    }
}

pub fn secondary(_: &Theme, status: button::Status) -> button::Style {
    let c = colors();
    let (border, text) = match status {
        button::Status::Hovered | button::Status::Pressed => (c.accent, c.text),
        button::Status::Active => (c.border, c.text),
        button::Status::Disabled => (c.border, c.muted),
    };
    button::Style {
        background: Some(Background::Color(c.well)),
        text_color: text,
        border: outline(border),
        ..button::Style::default()
    }
}

/// One of several areas to choose from.
pub fn tab(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let c = colors();
        if chosen {
            button::Style {
                text_color: c.accent,
                border: outline(c.accent),
                ..secondary(theme, status)
            }
        } else {
            secondary(theme, status)
        }
    }
}

/// A button that deletes something.
pub fn danger(theme: &Theme, status: button::Status) -> button::Style {
    let c = colors();
    button::Style {
        text_color: c.danger,
        border: outline(c.danger),
        ..secondary(theme, status)
    }
}

/// A round sample of a colour.
pub fn swatch(color: Color, chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hot = chosen || status != button::Status::Active;
        let ring = if hot { colors().text } else { color };
        button::Style {
            background: Some(Background::Color(color)),
            border: Border {
                color: ring,
                width: 2.0,
                radius: 14.0.into(),
            },
            ..button::Style::default()
        }
    }
}

pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let c = colors();
    let hot = matches!(
        status,
        text_input::Status::Hovered | text_input::Status::Focused { .. }
    );
    text_input::Style {
        background: Background::Color(c.well),
        border: outline(if hot { c.accent } else { c.border }),
        icon: c.muted,
        placeholder: c.muted,
        value: c.text,
        selection: mix(c.accent, c.background, 0.5),
    }
}

pub fn slide(_: &Theme, status: slider::Status) -> slider::Style {
    let c = colors();
    let handle = match status {
        slider::Status::Active => c.accent,
        _ => mix(c.accent, c.text, 0.3),
    };
    slider::Style {
        rail: slider::Rail {
            backgrounds: (c.accent.into(), c.border.into()),
            width: 4.0,
            border: Border {
                radius: 2.0.into(),
                ..Border::default()
            },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 7.0 },
            background: handle.into(),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

pub fn toggle(_: &Theme, status: toggler::Status) -> toggler::Style {
    let c = colors();
    let (on, hot) = match status {
        toggler::Status::Active { is_toggled } => (is_toggled, false),
        toggler::Status::Hovered { is_toggled } => (is_toggled, true),
        toggler::Status::Disabled { is_toggled } => (is_toggled, false),
    };
    let edge = if on || hot { c.accent } else { c.muted };
    toggler::Style {
        background: if on { c.accent } else { c.well }.into(),
        background_border_width: 1.0,
        background_border_color: edge,
        foreground: if on { on_accent() } else { c.muted }.into(),
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
        text_color: None,
        border_radius: None,
        padding_ratio: 0.15,
    }
}

pub fn list(_: &Theme, status: pick_list::Status) -> pick_list::Style {
    let c = colors();
    let hot = status != pick_list::Status::Active;
    pick_list::Style {
        text_color: c.text,
        placeholder_color: c.muted,
        handle_color: c.muted,
        background: c.well.into(),
        border: outline(if hot { c.accent } else { c.border }),
    }
}

pub fn progress(_: &Theme) -> progress_bar::Style {
    let c = colors();
    progress_bar::Style {
        background: c.border.into(),
        bar: c.accent.into(),
        border: iced::border::rounded(3),
    }
}

/// The opened list.
pub fn menu(_: &Theme) -> menu::Style {
    let c = colors();
    menu::Style {
        background: c.well.into(),
        border: outline(c.border),
        text_color: c.text,
        selected_text_color: on_accent(),
        selected_background: c.accent.into(),
        shadow: iced::Shadow::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contrast WCAG asks for in normal text.
    #[test]
    fn every_look_is_readable() {
        const ENOUGH: f32 = 4.5;
        for (key, name, _) in LOOKS {
            let c = look_of(key);
            for text in [c.text, c.muted, c.danger] {
                for ground in [c.background, c.card] {
                    let contrast = text.relative_contrast(ground);
                    assert!(contrast >= ENOUGH, "{name}: {contrast}");
                }
            }
        }
    }
}
