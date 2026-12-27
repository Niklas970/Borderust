//! Turns pressed keys into a shortcut.

use borderust_core::keys::Combination;
use iced::keyboard::{
    Event, Key,
    key::{Code, Named, Physical},
};

/// The codes of Linux in the order of the keyboard, see
/// linux/input-event-codes.h.
const ROWS: [(u16, &[Code]); 11] = [
    (
        1,
        &[
            Code::Escape,
            Code::Digit1,
            Code::Digit2,
            Code::Digit3,
            Code::Digit4,
            Code::Digit5,
            Code::Digit6,
            Code::Digit7,
            Code::Digit8,
            Code::Digit9,
            Code::Digit0,
            Code::Minus,
            Code::Equal,
            Code::Backspace,
        ],
    ),
    (
        15,
        &[
            Code::Tab,
            Code::KeyQ,
            Code::KeyW,
            Code::KeyE,
            Code::KeyR,
            Code::KeyT,
            Code::KeyY,
            Code::KeyU,
            Code::KeyI,
            Code::KeyO,
            Code::KeyP,
            Code::BracketLeft,
            Code::BracketRight,
            Code::Enter,
        ],
    ),
    (
        30,
        &[
            Code::KeyA,
            Code::KeyS,
            Code::KeyD,
            Code::KeyF,
            Code::KeyG,
            Code::KeyH,
            Code::KeyJ,
            Code::KeyK,
            Code::KeyL,
            Code::Semicolon,
            Code::Quote,
            Code::Backquote,
        ],
    ),
    (
        43,
        &[
            Code::Backslash,
            Code::KeyZ,
            Code::KeyX,
            Code::KeyC,
            Code::KeyV,
            Code::KeyB,
            Code::KeyN,
            Code::KeyM,
            Code::Comma,
            Code::Period,
            Code::Slash,
        ],
    ),
    (57, &[Code::Space]),
    (
        59,
        &[
            Code::F1,
            Code::F2,
            Code::F3,
            Code::F4,
            Code::F5,
            Code::F6,
            Code::F7,
            Code::F8,
            Code::F9,
            Code::F10,
        ],
    ),
    (70, &[Code::ScrollLock]),
    (86, &[Code::IntlBackslash, Code::F11, Code::F12]),
    (
        102,
        &[
            Code::Home,
            Code::ArrowUp,
            Code::PageUp,
            Code::ArrowLeft,
            Code::ArrowRight,
            Code::End,
            Code::ArrowDown,
            Code::PageDown,
            Code::Insert,
            Code::Delete,
        ],
    ),
    (119, &[Code::Pause]),
    (
        183,
        &[
            Code::F13,
            Code::F14,
            Code::F15,
            Code::F16,
            Code::F17,
            Code::F18,
            Code::F19,
            Code::F20,
            Code::F21,
            Code::F22,
            Code::F23,
            Code::F24,
        ],
    ),
];

fn code(key: Code) -> Option<u16> {
    ROWS.iter().find_map(|(first, keys)| {
        let at = keys.iter().position(|k| *k == key)?;
        Some(first + at as u16)
    })
}

/// The name X11 has for it.
fn sign(key: &Key) -> Option<String> {
    let name = match key {
        Key::Character(text) => {
            let letter = text.chars().next()?;
            return Some(if letter.is_ascii_alphanumeric() {
                letter.to_ascii_lowercase().to_string()
            } else {
                format!("U{:04X}", u32::from(letter))
            });
        }
        Key::Named(Named::Escape) => "Escape",
        Key::Named(Named::Backspace) => "BackSpace",
        Key::Named(Named::Enter) => "Return",
        Key::Named(Named::Space) => "space",
        Key::Named(Named::ScrollLock) => "Scroll_Lock",
        Key::Named(Named::PageUp) => "Prior",
        Key::Named(Named::PageDown) => "Next",
        Key::Named(Named::ArrowUp) => "Up",
        Key::Named(Named::ArrowDown) => "Down",
        Key::Named(Named::ArrowLeft) => "Left",
        Key::Named(Named::ArrowRight) => "Right",
        // The others have the same name.
        Key::Named(other) => return Some(format!("{other:?}")),
        Key::Unidentified => return None,
    };
    Some(name.to_owned())
}

#[derive(Debug, PartialEq)]
pub enum Recorded {
    /// Not finished, or not possible.
    Nothing,
    Cancelled,
    Keys(Combination),
}

pub fn record(event: &Event) -> Recorded {
    let Event::KeyPressed {
        key,
        physical_key: Physical::Code(physical),
        modifiers,
        ..
    } = event
    else {
        return Recorded::Nothing;
    };
    if *physical == Code::Escape && modifiers.is_empty() {
        return Recorded::Cancelled;
    }
    let (Some(code), Some(sign)) = (code(*physical), sign(key)) else {
        return Recorded::Nothing;
    };
    let keys = Combination {
        ctrl: modifiers.control(),
        alt: modifiers.alt(),
        shift: modifiers.shift(),
        meta: modifiers.logo(),
        key: code,
        sign,
    };
    if keys.is_usable() {
        Recorded::Keys(keys)
    } else {
        Recorded::Nothing
    }
}

#[cfg(test)]
mod tests {
    use iced::keyboard::{Location, Modifiers};

    use super::*;

    fn press(key: Key, physical: Code, modifiers: Modifiers) -> Recorded {
        record(&Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: Physical::Code(physical),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    #[test]
    fn the_layout_decides_about_the_name() {
        // A German keyboard has Z where the American one has Y.
        let z = Key::Character("z".into());
        let Recorded::Keys(keys) = press(z.clone(), Code::KeyY, Modifiers::CTRL) else {
            panic!("not recorded");
        };
        assert_eq!((keys.key, &*keys.trigger()), (21, "CTRL+z"));
        assert!(keys.label().ends_with("+Z"));
        assert_eq!(press(z, Code::KeyY, Modifiers::SHIFT), Recorded::Nothing);

        let umlaut = Key::Character("ü".into());
        let Recorded::Keys(keys) = press(umlaut, Code::BracketLeft, Modifiers::ALT) else {
            panic!("not recorded");
        };
        assert_eq!((keys.key, &*keys.trigger()), (26, "ALT+U00FC"));
        assert_eq!(keys.label(), "Alt+Ü");
    }

    #[test]
    fn the_codes_are_those_of_linux() {
        for (key, expected) in [
            (Code::Backspace, 14),
            (Code::Enter, 28),
            (Code::Backquote, 41),
            (Code::Slash, 53),
            (Code::F10, 68),
            (Code::F12, 88),
            (Code::Delete, 111),
            (Code::F24, 194),
        ] {
            assert_eq!(code(key), Some(expected), "{key:?}");
        }
    }

    #[test]
    fn escape_cancels() {
        let escape = Key::Named(Named::Escape);
        let recorded = press(escape, Code::Escape, Modifiers::empty());
        assert_eq!(recorded, Recorded::Cancelled);
    }
}
