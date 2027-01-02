//! Turns text into the keys that write it on a computer. Only keys travel, and
//! the keyboard layout there decides what they mean, so it has to be known.

use borderust_core::protocol::Key;
use serde::Deserialize;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    #[default]
    German,
    English,
}

const SHIFT: Key = Key(42);
const ALT_GR: Key = Key(100);
const SPACE: Key = Key(57);

/// One key, together with what is held meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stroke {
    key: Key,
    with: Option<Key>,
}

/// The first key of each row, what the row writes, and what is held for it.
/// A space stands for a key that is not needed.
type Row = (u16, &'static str, Option<Key>);

const GERMAN: [Row; 15] = [
    (2, "1234567890ß", None),
    (2, "!\"§$%&/()=?", Some(SHIFT)),
    (3, "²³   {[]}\\", Some(ALT_GR)),
    (16, "qwertzuiopü+", None),
    (16, "QWERTZUIOPÜ*", Some(SHIFT)),
    (16, "@ €        ~", Some(ALT_GR)),
    (30, "asdfghjklöä", None),
    (30, "ASDFGHJKLÖÄ°", Some(SHIFT)),
    (43, "#yxcvbnm,.-", None),
    (43, "'YXCVBNM;:_", Some(SHIFT)),
    (50, "µ", Some(ALT_GR)),
    (86, "<", None),
    (86, ">", Some(SHIFT)),
    (86, "|", Some(ALT_GR)),
    (57, " ", None),
];

const ENGLISH: [Row; 9] = [
    (2, "1234567890-=", None),
    (2, "!@#$%^&*()_+", Some(SHIFT)),
    (16, "qwertyuiop[]", None),
    (16, "QWERTYUIOP{}", Some(SHIFT)),
    (30, "asdfghjkl;'`", None),
    (30, "ASDFGHJKL:\"~", Some(SHIFT)),
    (43, "\\zxcvbnm,./", None),
    (43, "|ZXCVBNM<>?", Some(SHIFT)),
    (57, " ", None),
];

/// Accents have keys of their own in German, which wait for the next letter.
const ACUTE: Stroke = stroke(13, None);
const GRAVE: Stroke = stroke(13, Some(SHIFT));
const CIRCUMFLEX: Stroke = stroke(41, None);

const ACCENTS: [(Stroke, &str, &str); 3] = [
    (ACUTE, "´áéíóúýÁÉÍÓÚÝ", " aeiouyAEIOUY"),
    (GRAVE, "`àèìòùÀÈÌÒÙ", " aeiouAEIOU"),
    (CIRCUMFLEX, "^âêîôûÂÊÎÔÛ", " aeiouAEIOU"),
];

const fn stroke(key: u16, with: Option<Key>) -> Stroke {
    Stroke {
        key: Key(key),
        with,
    }
}

impl Layout {
    fn plain(self, wanted: char) -> Option<Stroke> {
        match wanted {
            ' ' | '\u{a0}' => return Some(stroke(SPACE.0, None)),
            '\n' => return Some(stroke(28, None)),
            '\t' => return Some(stroke(15, None)),
            _ => {}
        }
        let rows: &[Row] = match self {
            Self::German => &GERMAN,
            Self::English => &ENGLISH,
        };
        rows.iter().find_map(|(first, row, with)| {
            let at = row.chars().position(|c| c == wanted)?;
            Some(stroke(first + at as u16, *with))
        })
    }

    fn strokes(self, wanted: char) -> Option<Vec<Stroke>> {
        // The keyboard of a phone likes these better than the plain ones.
        let wanted = match wanted {
            '‘' | '’' | '‚' => '\'',
            '“' | '”' | '„' => '"',
            '–' | '—' => '-',
            other => other,
        };
        if let Some(stroke) = self.plain(wanted) {
            return Some(vec![stroke]);
        }
        if self != Self::German {
            return None;
        }
        ACCENTS.iter().find_map(|(accent, letters, bases)| {
            let at = letters.chars().position(|c| c == wanted)?;
            let base = self.plain(bases.chars().nth(at)?)?;
            Some(vec![*accent, base])
        })
    }

    /// The keys for `text`, pressed and released, while `held` are down. The
    /// second part is what no key writes.
    pub fn write(self, text: &str, held: &[Key]) -> (Vec<(Key, bool)>, String) {
        let (mut keys, mut missing) = (vec![], String::new());
        for letter in text.chars() {
            // Shortcuts are named after the small letter.
            let small = letter.to_lowercase().next().filter(|_| !held.is_empty());
            match self.strokes(small.unwrap_or(letter)) {
                Some(strokes) => {
                    for Stroke { key, with } in strokes {
                        let with = with.into_iter().filter(|key| !held.contains(key));
                        let down: Vec<_> = held.iter().copied().chain(with).collect();
                        keys.extend(press(key, &down));
                    }
                }
                None => missing.push(letter),
            }
        }
        (keys, missing)
    }
}

/// Presses and releases `key` while `held` are down.
pub fn press(key: Key, held: &[Key]) -> impl Iterator<Item = (Key, bool)> {
    let down = held.iter().map(|key| (*key, true));
    let up = held.iter().rev().map(|key| (*key, false));
    let down: Vec<_> = down.chain([(key, true), (key, false)]).chain(up).collect();
    down.into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(layout: Layout, text: &str) -> Vec<(u16, bool)> {
        let (keys, missing) = layout.write(text, &[]);
        assert_eq!(missing, "");
        keys.into_iter().map(|(key, down)| (key.0, down)).collect()
    }

    fn tap(layout: Layout, text: &str) -> Vec<u16> {
        let downs = codes(layout, text).into_iter().filter(|(_, down)| *down);
        downs.map(|(key, _)| key).collect()
    }

    #[test]
    fn letters_lie_where_the_layout_has_them() {
        use Layout::{English, German};
        assert_eq!(tap(German, "zy"), [21, 44]);
        assert_eq!(tap(English, "zy"), [44, 21]);
        assert_eq!(tap(German, "ö{\\"), [39, 100, 8, 100, 12]);
        assert_eq!(
            tap(German, "ß@€~|"),
            [12, 100, 16, 100, 18, 100, 27, 100, 86]
        );
        assert_eq!(
            tap(German, "²³[]}"),
            [100, 3, 100, 4, 100, 9, 100, 10, 100, 11]
        );
        assert_eq!(tap(German, "'#-_°"), [42, 43, 43, 53, 42, 53, 42, 41]);
        assert_eq!(
            tap(English, "`~\\|/?"),
            [41, 42, 41, 43, 42, 43, 53, 42, 53]
        );
        assert_eq!(tap(German, "a\n\t "), [30, 28, 15, 57]);
    }

    #[test]
    fn held_keys_are_let_go() {
        assert_eq!(
            codes(Layout::German, "A"),
            [(42, true), (30, true), (30, false), (42, false)]
        );
        let (keys, _) = Layout::German.write("C", &[Key(29)]);
        let keys: Vec<_> = keys.into_iter().map(|(key, down)| (key.0, down)).collect();
        assert_eq!(keys, [(29, true), (46, true), (46, false), (29, false)]);
    }

    #[test]
    fn accents_take_two_keys() {
        assert_eq!(tap(Layout::German, "é"), [13, 18]);
        assert_eq!(tap(Layout::German, "È"), [42, 13, 42, 18]);
        assert_eq!(tap(Layout::German, "^"), [41, 57]);
    }

    #[test]
    fn what_no_key_writes_is_named() {
        let (keys, missing) = Layout::English.write("aß😀", &[]);
        assert_eq!((keys.len(), &*missing), (2, "ß😀"));
    }

    #[test]
    fn everything_on_an_ordinary_keyboard_can_be_typed() {
        for layout in [Layout::German, Layout::English] {
            let all: String = (' '..='~').collect();
            assert_eq!(layout.write(&all, &[]).1, "");
        }
    }
}
