//! Messages exchanged between two computers.
//!
//! [`Message`] travels on a reliable, ordered stream. [`Motion`] travels in
//! datagrams, which may be lost: a missing one only shortens a movement a
//! little, while waiting for it would make the pointer stutter.

use std::fmt;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Raised on every incompatible change to the types in this module.
pub const PROTOCOL_VERSION: u16 = 3;

/// Upper bound for one encoded message, so a peer cannot make us allocate
/// arbitrary amounts of memory.
pub const MAX_MESSAGE_SIZE: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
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

#[derive(Clone, PartialEq, Serialize, Deserialize)]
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
    /// The pointer crosses into the receiver's screen at `edge`. `position` is the place
    /// along the edge, from 0.0 (top or left) to 1.0. `turn` ties the
    /// following [`Motion`] datagrams to this visit.
    Enter {
        turn: u32,
        edge: Edge,
        position: f32,
    },
    /// The visiting side ends the visit, or the visited side refuses it. Every
    /// held key and button is released.
    Leave {
        turn: u32,
    },
    /// The pointer left the visited screen again, at `position` along the edge
    /// it came from.
    Return {
        turn: u32,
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
    /// `code` is a Linux evdev key code. It names the physical key, so the
    /// receiver's own keyboard layout decides which character appears.
    Key {
        code: u16,
        pressed: bool,
    },
}

/// Written by hand so that logging a message can never reveal what is typed.
impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Hello { .. } => "Hello",
            Self::PairCommit { .. } => "PairCommit",
            Self::PairNonce { .. } => "PairNonce",
            Self::PairConfirm { .. } => "PairConfirm",
            Self::Enter { .. } => "Enter",
            Self::Leave { .. } => "Leave",
            Self::Return { .. } => "Return",
            Self::Button { .. } => "Button",
            Self::Scroll { .. } => "Scroll",
            Self::Key { .. } => "Key",
        })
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
    let bytes = postcard::to_stdvec(value).context("Nachricht nicht kodierbar")?;
    ensure!(bytes.len() <= MAX_MESSAGE_SIZE, "Nachricht ist zu groß");
    Ok(bytes)
}

pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let (value, rest) = postcard::take_from_bytes(bytes).context("Nachricht nicht lesbar")?;
    ensure!(rest.is_empty(), "Nachricht enthält überzählige Daten");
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
                edge: Edge::Left,
                position: 0.25,
            },
            Message::Leave { turn: 7 },
            Message::Button {
                button: Button::Back,
                pressed: true,
            },
            Message::Scroll { x: 0, y: -120 },
            Message::Key {
                code: 30,
                pressed: false,
            },
            Message::PairNonce { nonce: [7; 32] },
        ];
        for message in messages {
            let decoded: Message = decode(&encode(&message).unwrap()).unwrap();
            assert!(decoded == message, "{message:?} changed");
        }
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
            code: 30,
            pressed: true,
        };
        assert_eq!(format!("{key:?}"), "Key");
    }
}
