//! Which Linux desktop this is. KDE Plasma and GNOME let programs read and
//! imitate mouse and keyboard, but differ in what else they offer.

use std::{env, sync::LazyLock};

use crate::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desktop {
    Kde,
    Gnome,
    Other,
}

impl Desktop {
    pub fn current() -> Self {
        static CURRENT: LazyLock<Desktop> = LazyLock::new(|| {
            let names = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
            Desktop::from_names(&names)
        });
        *CURRENT
    }

    /// Ubuntu calls its desktop `ubuntu:GNOME`.
    fn from_names(names: &str) -> Self {
        names
            .split(':')
            .find_map(|name| match name.to_ascii_uppercase().as_str() {
                "KDE" => Some(Self::Kde),
                "GNOME" => Some(Self::Gnome),
                _ => None,
            })
            .unwrap_or(Self::Other)
    }

    /// To start a sentence with.
    pub fn name(self) -> String {
        match self {
            Self::Kde => "KDE".into(),
            Self::Gnome => "GNOME".into(),
            Self::Other => tr!("Der Desktop", "The desktop"),
        }
    }

    /// GNOME lets no program draw above the others.
    pub fn has_overlays(self) -> bool {
        self != Self::Gnome
    }

    /// GNOME does not say which keys are held when the mouse hits the edge.
    pub fn tells_held_keys(self) -> bool {
        self != Self::Gnome
    }
}

/// The name of this desktop, to start a sentence with.
pub fn name() -> String {
    Desktop::current().name()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_is_one_of_several_names() {
        let known = [
            ("KDE", Desktop::Kde),
            ("GNOME", Desktop::Gnome),
            ("ubuntu:GNOME", Desktop::Gnome),
            ("GNOME-Classic:GNOME", Desktop::Gnome),
            ("Hyprland", Desktop::Other),
            ("", Desktop::Other),
        ];
        for (names, desktop) in known {
            assert_eq!(Desktop::from_names(names), desktop);
        }
    }
}
