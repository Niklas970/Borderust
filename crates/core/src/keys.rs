//! Key codes. Between the computers they are Linux evdev codes, see
//! linux/input-event-codes.h. Windows uses the scan codes of the old PC
//! keyboard, which are the same for the main block.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::{
    config::{HoldKey, Swap},
    protocol::Key,
    tr,
};

const ESC: Key = Key(1);
const LEFT_CTRL: Key = Key(29);
const LEFT_SHIFT: Key = Key(42);
const RIGHT_SHIFT: Key = Key(54);
const LEFT_ALT: Key = Key(56);
#[cfg(test)]
const SPACE: Key = Key(57);
#[cfg(test)]
const SCROLL_LOCK: Key = Key(70);
const RIGHT_CTRL: Key = Key(97);
const CAPS_LOCK: Key = Key(58);
const LEFT_SUPER: Key = Key(125);
const RIGHT_SUPER: Key = Key(126);

const SHIFT: [Key; 2] = [LEFT_SHIFT, RIGHT_SHIFT];
const CTRL: [Key; 2] = [LEFT_CTRL, RIGHT_CTRL];
const SUPER: [Key; 2] = [LEFT_SUPER, RIGHT_SUPER];

impl Swap {
    /// The key that arrives at the peer. The right Alt stays, because many
    /// layouts need it for typing.
    pub fn apply(self, key: Key) -> Key {
        let pairs: &[(Key, Key)] = match self {
            Self::None => &[],
            Self::AltMeta => &[(LEFT_ALT, LEFT_SUPER)],
            Self::CtrlMeta => &[(LEFT_CTRL, LEFT_SUPER), (RIGHT_CTRL, RIGHT_SUPER)],
            Self::CtrlAlt => &[(LEFT_CTRL, LEFT_ALT)],
            Self::CapsCtrl => &[(CAPS_LOCK, LEFT_CTRL)],
        };
        let other = pairs.iter().find_map(|(a, b)| match key {
            key if key == *a => Some(*b),
            key if key == *b => Some(*a),
            _ => None,
        });
        other.unwrap_or(key)
    }
}

/// Windows scan codes that differ from the evdev code: evdev, scan code, and
/// whether it belongs to the extended block.
#[cfg(any(windows, test))]
const SCAN_CODES: [(u16, u16, bool); 49] = [
    (85, 0x76, false),
    (89, 0x73, false),
    (92, 0x79, false),
    (93, 0x70, false),
    (94, 0x7b, false),
    (96, 0x1c, true),
    (97, 0x1d, true),
    (98, 0x35, true),
    (99, 0x37, true),
    (100, 0x38, true),
    (102, 0x47, true),
    (103, 0x48, true),
    (104, 0x49, true),
    (105, 0x4b, true),
    (106, 0x4d, true),
    (107, 0x4f, true),
    (108, 0x50, true),
    (109, 0x51, true),
    (110, 0x52, true),
    (111, 0x53, true),
    (113, 0x20, true),
    (114, 0x2e, true),
    (115, 0x30, true),
    (117, 0x59, false),
    (124, 0x7d, false),
    (125, 0x5b, true),
    (126, 0x5c, true),
    (127, 0x5d, true),
    (140, 0x21, true),
    (155, 0x6c, true),
    (158, 0x6a, true),
    (159, 0x69, true),
    (163, 0x19, true),
    (164, 0x22, true),
    (165, 0x10, true),
    (166, 0x24, true),
    (172, 0x32, true),
    (173, 0x67, true),
    (183, 0x64, false),
    (184, 0x65, false),
    (185, 0x66, false),
    (186, 0x67, false),
    (187, 0x68, false),
    (188, 0x69, false),
    (189, 0x6a, false),
    (190, 0x6b, false),
    (191, 0x6c, false),
    (192, 0x6d, false),
    (193, 0x6e, false),
];

/// Up to here both codes are equal, apart from the codes that Linux skips.
#[cfg(any(windows, test))]
const LAST_EQUAL: u16 = 88;

/// Pause has no scan code of its own.
#[cfg(windows)]
pub const PAUSE: Key = Key(119);

#[cfg(any(windows, test))]
pub fn from_scan_code(scan: u16, extended: bool) -> Option<Key> {
    // Windows marks these as extended, although their code is not.
    let extended = extended && !matches!(scan, 0x36 | 0x45);
    // Print together with Alt.
    if scan == 0x54 {
        return Some(Key(99));
    }
    let special = SCAN_CODES
        .iter()
        .find(|(_, s, e)| (*s, *e) == (scan, extended));
    match special {
        Some((code, ..)) => Some(Key(*code)),
        None if !extended && (1..=LAST_EQUAL).contains(&scan) => Some(Key(scan)),
        None => None,
    }
}

/// Scan code and whether it is extended.
#[cfg(any(windows, test))]
pub fn to_scan_code(key: Key) -> Option<(u16, bool)> {
    let special = SCAN_CODES.iter().find(|(code, ..)| *code == key.0);
    match special {
        Some((_, scan, extended)) => Some((*scan, *extended)),
        None if (1..=LAST_EQUAL).contains(&key.0) && key.0 != 84 => Some((key.0, false)),
        None => None,
    }
}

/// Modifiers do not repeat while they are held.
#[cfg(any(windows, test))]
pub fn repeats(key: Key) -> bool {
    let modifiers = [SHIFT, CTRL, SUPER].concat();
    !modifiers.contains(&key) && ![56, 58, 69, 70, 100].contains(&key.0)
}

/// Keys pressed together: any number of modifiers and one more.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Combination {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Windows key, called Meta by KDE.
    pub meta: bool,
    pub key: u16,
    /// What the keyboard layout has on this key, as X11 calls it.
    pub sign: String,
}

/// Keys that type nothing and that programs rarely use.
const ALONE: [std::ops::RangeInclusive<u16>; 4] = [59..=68, 70..=70, 87..=88, 183..=194];
const ALONE_PAUSE: u16 = 119;

impl Combination {
    /// Without a modifier, most keys are needed for typing. The emergency key
    /// has to stay what it is.
    pub fn is_usable(&self) -> bool {
        let alone = self.key == ALONE_PAUSE || ALONE.iter().any(|keys| keys.contains(&self.key));
        let emergency = self.key == ESC.0 && self.meta && self.shift;
        (alone || self.ctrl || self.alt || self.meta) && !emergency
    }

    fn names<'a>(&self, all: [&'a str; 4]) -> Vec<&'a str> {
        let chosen = [self.meta, self.ctrl, self.alt, self.shift];
        let names = all.into_iter().zip(chosen);
        names.filter_map(|(name, on)| on.then_some(name)).collect()
    }

    /// The way portals write it.
    pub fn trigger(&self) -> String {
        let mut parts = self.names(["LOGO", "CTRL", "ALT", "SHIFT"]);
        parts.push(&self.sign);
        parts.join("+")
    }

    /// The way it is written on the keyboard.
    pub fn label(&self) -> String {
        let (ctrl, shift) = (tr!("Strg", "Ctrl"), tr!("Umschalt", "Shift"));
        let system = if cfg!(windows) { "Win" } else { "Meta" };
        let mut parts = self.names([system, &ctrl, "Alt", &shift]);
        let code = self.sign.strip_prefix('U');
        let letter = code
            .and_then(|code| u32::from_str_radix(code, 16).ok())
            .and_then(char::from_u32);
        let sign = match (&*self.sign, letter) {
            (_, Some(letter)) => letter.to_uppercase().collect(),
            ("space", _) => tr!("Leertaste", "Space"),
            ("Scroll_Lock", _) => tr!("Rollen", "Scroll Lock"),
            ("Return", _) => tr!("Eingabe", "Enter"),
            ("BackSpace", _) => tr!("Rücktaste", "Backspace"),
            ("Prior", _) => tr!("Bild auf", "Page Up"),
            ("Next", _) => tr!("Bild ab", "Page Down"),
            ("Home", _) => tr!("Pos1", "Home"),
            ("End", _) => tr!("Ende", "End"),
            ("Insert", _) => tr!("Einfg", "Insert"),
            ("Delete", _) => tr!("Entf", "Delete"),
            ("Up", _) => "↑".into(),
            ("Down", _) => "↓".into(),
            ("Left", _) => "←".into(),
            ("Right", _) => "→".into(),
            (sign, _) if sign.len() == 1 => sign.to_uppercase(),
            (sign, _) => sign.to_owned(),
        };
        parts.push(&sign);
        parts.join("+")
    }
}

/// Whether `key` is among the modifiers as the X11 mask counts them.
#[cfg(any(target_os = "linux", test))]
pub fn in_mask(key: HoldKey, mask: u32) -> bool {
    let bit = match key {
        HoldKey::None => return true,
        HoldKey::Shift => 1 << 0,
        HoldKey::Ctrl => 1 << 2,
        HoldKey::Alt => 1 << 3,
        HoldKey::Meta => 1 << 6,
    };
    mask & bit != 0
}

/// The keys that are down right now, to recognize combinations.
#[derive(Default)]
pub struct Held(HashSet<Key>);

impl Held {
    /// Returns false if this only repeats what is known.
    pub fn update(&mut self, key: Key, pressed: bool) -> bool {
        if pressed {
            self.0.insert(key)
        } else {
            self.0.remove(&key)
        }
    }

    #[cfg(windows)]
    pub fn retain(&mut self, keep: impl FnMut(&Key) -> bool) {
        self.0.retain(keep);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    fn any(&self, keys: &[Key]) -> bool {
        keys.iter().any(|key| self.0.contains(key))
    }

    /// Win+Shift+Esc, the same combination KDE uses.
    pub fn is_emergency(&self, pressed: Key) -> bool {
        pressed == ESC && self.any(&SUPER) && self.any(&SHIFT)
    }

    pub fn has(&self, key: HoldKey) -> bool {
        match key {
            HoldKey::None => true,
            HoldKey::Ctrl => self.any(&CTRL),
            HoldKey::Alt => self.any(&[LEFT_ALT]),
            HoldKey::Shift => self.any(&SHIFT),
            HoldKey::Meta => self.any(&SUPER),
        }
    }

    /// Exactly these keys are down, and `pressed` came last.
    pub fn is(&self, combination: &Combination, pressed: Key) -> bool {
        pressed.0 == combination.key
            && self.any(&CTRL) == combination.ctrl
            && self.any(&[LEFT_ALT]) == combination.alt
            && self.any(&SHIFT) == combination.shift
            && self.any(&SUPER) == combination.meta
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_codes_survive_a_round_trip() {
        for code in 1..=255 {
            if let Some((scan, extended)) = to_scan_code(Key(code)) {
                assert_eq!(from_scan_code(scan, extended), Some(Key(code)), "{code}");
            }
        }
    }

    #[test]
    fn known_keys_match() {
        for (code, scan, extended) in [
            (30, 0x1e, false),
            (86, 0x56, false),
            (88, 0x58, false),
            (103, 0x48, true),
            (72, 0x48, false),
            (100, 0x38, true),
        ] {
            assert_eq!(from_scan_code(scan, extended), Some(Key(code)));
            assert_eq!(to_scan_code(Key(code)), Some((scan, extended)));
        }
        // Right shift and num lock carry a wrong mark.
        assert_eq!(from_scan_code(0x36, true), Some(RIGHT_SHIFT));
        assert_eq!(from_scan_code(0x45, true), Some(Key(69)));
        assert!(repeats(Key(30)) && !repeats(LEFT_CTRL) && !repeats(LEFT_ALT));
    }

    #[test]
    fn combinations_need_every_key() {
        let mut held = Held::default();
        assert!(!held.is_emergency(ESC));
        assert!(held.update(RIGHT_SUPER, true) && held.update(LEFT_SHIFT, true));
        assert!(!held.update(LEFT_SHIFT, true));
        assert!(held.is_emergency(ESC) && !held.is_emergency(SPACE));
        let super_shift_space = Combination {
            meta: true,
            shift: true,
            key: SPACE.0,
            sign: "space".into(),
            ..Combination::default()
        };
        assert!(held.is(&super_shift_space, SPACE) && !held.is(&super_shift_space, ESC));
        assert_eq!(super_shift_space.trigger(), "LOGO+SHIFT+space");
        assert!(held.has(HoldKey::Meta) && !held.has(HoldKey::Alt) && held.has(HoldKey::None));
        assert!(in_mask(HoldKey::Ctrl, 0b101) && !in_mask(HoldKey::Alt, 0b101));
        // One key too many, then one too few.
        held.update(LEFT_CTRL, true);
        assert!(!held.is(&super_shift_space, SPACE));
        held.update(LEFT_CTRL, false);
        held.update(LEFT_SHIFT, false);
        assert!(!held.is_emergency(ESC) && !held.is(&super_shift_space, SPACE));
    }

    #[test]
    fn typing_is_no_shortcut() {
        let key = |key: Key| Combination {
            key: key.0,
            ..Combination::default()
        };
        assert!(!key(SPACE).is_usable() && key(SCROLL_LOCK).is_usable());
        let shift = Combination {
            shift: true,
            ..key(SPACE)
        };
        assert!(!shift.is_usable());
        let ctrl = Combination {
            ctrl: true,
            ..key(SPACE)
        };
        assert!(ctrl.is_usable());
        let emergency = Combination {
            meta: true,
            shift: true,
            ..key(ESC)
        };
        assert!(!emergency.is_usable());
    }
}
