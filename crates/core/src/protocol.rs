//! Messages exchanged between two computers.
//!
//! [`Message`] travels on a reliable, ordered stream. [`Motion`] travels in
//! datagrams, which may be lost: a missing one only shortens a movement a
//! little, while waiting for it would make the pointer stutter.

use std::fmt;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    identity::Fingerprint,
    plan::{Placed, Plan},
    screen::{Point, Rect, Side},
};

/// Raised on every incompatible change to the types in this module. Computers
/// with different versions still have to understand [`Message::Hello`] and
/// [`Message::Update`], so both keep their form and their place.
pub const PROTOCOL_VERSION: u16 = 11;

/// Upper bound for one encoded message, so a peer cannot make us allocate
/// arbitrary amounts of memory.
pub const MAX_MESSAGE_SIZE: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    pub const ALL: [Self; 4] = [Self::Right, Self::Left, Self::Top, Self::Bottom];

    pub fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

/// A Linux evdev key code. It names the physical key, so the receiver's own
/// keyboard layout decides which character appears.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Key(pub u16);

/// Written by hand so that no log can ever reveal what is typed.
impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(_)")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Message {
    /// Always the first message, in both directions.
    Hello {
        version: u16,
        name: String,
    },
    /// Pairing, step 1: binds the caller to its random number unseen.
    PairCommit {
        hash: [u8; 32],
    },
    /// Pairing, steps 2 and 3: the random number itself.
    PairNonce {
        nonce: [u8; 32],
    },
    /// Pairing, last step: the user has confirmed the code. The caller also
    /// says on which of its sides the receiver's screen lies.
    PairConfirm {
        edge: Option<Edge>,
    },
    /// The sender's monitors, so the receiver can draw them.
    Screens(Vec<Rect>),
    /// How all screens stand on the desk, as the receiver sees it.
    Arrange(Desk),
    /// The pointer appears on the receiver's screen. `turn` ties the following
    /// [`Motion`] datagrams to this visit.
    Enter {
        turn: u32,
        at: Point,
    },
    /// The visiting side ends the visit, or the visited side refuses it. Every
    /// held button is released.
    Leave {
        turn: u32,
    },
    /// The pointer left the visited screen through one of its
    /// [`Message::Exits`]. `position` is the place along it, from 0.0 (top or
    /// left) to 1.0.
    Return {
        turn: u32,
        exit: Side,
        position: f32,
    },
    Button {
        button: Button,
        pressed: bool,
    },
    /// Wheel movement in 1/120 of a notch, positive to the right and down.
    Scroll {
        x: i32,
        y: i32,
    },
    Key {
        key: Key,
        pressed: bool,
    },
    /// The sender's screen was locked.
    Lock,
    /// The version of the program, which changes more often than
    /// [`PROTOCOL_VERSION`].
    Program {
        version: String,
    },
    /// Somebody uses the sender. Comes again as long as this is true.
    Active,
    /// The user is updating the sender and wants the receiver to follow.
    Update,
    /// Whether the sender takes what is copied on the receiver.
    Clipboard {
        wanted: bool,
    },
    /// While this is true, the visiting mouse stays on the receiver.
    Stay {
        on: bool,
    },
    /// Where the mouse of the sender leaves the receiver, back home or to
    /// another computer.
    Exits(Vec<Side>),
    /// Whether the keyboard of the sender types on the receiver. When it
    /// stops, every held key is released.
    Typing {
        on: bool,
    },
    /// Somebody clicked on the sender with its own mouse or touched it.
    Clicked,
}

/// A [`Plan`] on its way. Computers always have a name here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Desk {
    changed: u64,
    touching: bool,
    screens: Vec<Spot>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Spot {
    /// Missing for the receiver.
    who: Option<[u8; 32]>,
    x: i32,
    y: i32,
    monitor: Rect,
}

impl Desk {
    /// For `peer`, which knows this computer as `own`.
    pub fn new(plan: &Plan, peer: Fingerprint, own: Fingerprint) -> Self {
        let screens = plan.screens().map(|screen| {
            let who = screen.who.unwrap_or(own);
            Spot {
                who: (who != peer).then(|| *who.as_bytes()),
                x: screen.x,
                y: screen.y,
                monitor: screen.monitor,
            }
        });
        Self {
            changed: plan.changed,
            touching: plan.touching,
            screens: screens.collect(),
        }
    }

    pub fn into_plan(self) -> Plan {
        let screens = self.screens.into_iter().map(|spot| Placed {
            who: spot.who.map(Fingerprint::from_bytes),
            x: spot.x,
            y: spot.y,
            present: true,
            monitor: spot.monitor,
        });
        let sane = screens.filter(|s| s.area().is_sane() && s.monitor.is_sane());
        Plan::new(self.changed, self.touching, sane.collect())
    }
}

/// Relative pointer movement in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    /// The visit this belongs to, so late datagrams can be ignored.
    pub turn: u32,
    pub dx: f32,
    pub dy: f32,
}

pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let bytes = postcard::to_stdvec(value).context("cannot encode the message")?;
    ensure!(bytes.len() <= MAX_MESSAGE_SIZE, "message is too large");
    Ok(bytes)
}

pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let (value, rest) = postcard::take_from_bytes(bytes).context("cannot read the message")?;
    ensure!(rest.is_empty(), "message has extra data");
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_a_round_trip() {
        let messages = [
            Message::Hello {
                version: PROTOCOL_VERSION,
                name: "büro".into(),
            },
            Message::Enter {
                turn: 7,
                at: Point { x: 0.25, y: -3.0 },
            },
            Message::Leave { turn: 7 },
            Message::Button {
                button: Button::Back,
                pressed: true,
            },
            Message::Scroll { x: 0, y: -120 },
            Message::Key {
                key: Key(30),
                pressed: false,
            },
            Message::Screens(vec![Rect {
                x: -1920,
                y: 0,
                width: 1920,
                height: 1080,
            }]),
            Message::PairNonce { nonce: [7; 32] },
        ];
        for message in messages {
            let decoded: Message = decode(&encode(&message).unwrap()).unwrap();
            assert!(decoded == message, "{message:?} changed");
        }
    }

    /// Otherwise older versions could not be asked to update.
    #[test]
    fn the_first_words_never_change() {
        let hello = Message::Hello {
            version: 300,
            name: "ab".into(),
        };
        assert_eq!(encode(&hello).unwrap(), [0, 0xac, 2, 2, b'a', b'b']);
        assert_eq!(encode(&Message::Update).unwrap(), [15]);
    }

    #[test]
    fn broken_input_is_an_error() {
        assert!(decode::<Message>(&[]).is_err());
        assert!(decode::<Message>(&[200, 1, 2]).is_err());
        let mut bytes = encode(&Message::Leave { turn: 1 }).unwrap();
        bytes.push(0);
        assert!(decode::<Message>(&bytes).is_err());
    }

    #[test]
    fn oversized_messages_are_refused() {
        let hello = Message::Hello {
            version: PROTOCOL_VERSION,
            name: "x".repeat(MAX_MESSAGE_SIZE),
        };
        assert!(encode(&hello).is_err());
    }

    #[test]
    fn debug_output_hides_keys() {
        let key = Message::Key {
            key: Key(30),
            pressed: true,
        };
        assert!(!format!("{key:?}").contains("30"));
    }
}
