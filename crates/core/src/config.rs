//! What this computer remembers between starts.

use std::{
    fs,
    net::SocketAddrV4,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{
    identity::Fingerprint,
    keys::Combination,
    plan::{Plan, Who},
    protocol::Edge,
    screen::{Passage, Rect},
    tr,
};

const FILE: &str = "config.toml";

/// A computer this one is paired with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Peer {
    pub name: String,
    #[serde(with = "as_text")]
    pub fingerprint: Fingerprint,
    /// Roughly the side on which the peer stands. [`Config::plan`] knows it
    /// exactly, once the peer has told about its monitors.
    pub edge: Edge,
    /// Where the peer was last seen, in case the search finds nothing.
    pub address: SocketAddrV4,
    /// Hardware address of its network card, to wake it up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<[u8; 6]>,
    #[serde(default)]
    pub feel: Feel,
    /// The way there up to 0.2, until it is part of the plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passage: Option<Passage>,
    /// Brings the mouse to this peer, and back again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<Combination>,
    /// Copied things go there and come from there, if the settings allow it.
    #[serde(default = "yes")]
    pub clipboard: bool,
    /// Has no screen for the mouse, but can control this computer.
    #[serde(default, skip_serializing_if = "is_false")]
    pub phone: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(value: &bool) -> bool {
    !value
}

fn yes() -> bool {
    true
}

/// How the mouse and the keyboard of this computer behave on a peer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feel {
    /// Factor for the movements of the mouse.
    pub speed: f32,
    pub invert_scroll: bool,
    pub swap: Swap,
}

/// Two keys that trade places on a peer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Swap {
    #[default]
    None,
    AltMeta,
    CtrlMeta,
    CtrlAlt,
    CapsCtrl,
}

/// What a keyboard shortcut does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    /// Brings the mouse to the peer visited last, and back again.
    Last,
    /// Brings the mouse to this peer, and back again.
    Peer(Fingerprint),
    /// Keeps the mouse where it is, until it is pressed again.
    Stay,
    /// Sends the keyboard to another computer than the mouse, and back again.
    Typing,
}

impl Default for Feel {
    fn default() -> Self {
        Self {
            speed: 1.0,
            invert_scroll: false,
            swap: Swap::None,
        }
    }
}

/// Has to be held to push the mouse over the edge.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HoldKey {
    #[default]
    None,
    Ctrl,
    Alt,
    Shift,
    /// The Windows key, called Meta by KDE.
    Meta,
}

/// Where the keyboard of this computer types.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Typing {
    /// Where the mouse is.
    #[default]
    Mouse,
    /// Where the mouse clicked last.
    Click,
    /// Always here.
    Here,
    /// Always there, as long as it is connected.
    #[serde(with = "as_text")]
    On(Fingerprint),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    /// Like the system.
    #[default]
    System,
    German,
    English,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub typing: Typing,
    pub clipboard: bool,
    /// Copied files travel with the clipboard.
    pub files: bool,
    /// More than this is not sent, in megabytes.
    pub largest_copy: u32,
    /// How long the mouse has to push against the edge.
    pub edge_delay_ms: u16,
    /// No handover this close to a corner, in pixels.
    pub corner: u16,
    pub hold_key: HoldKey,
    /// No handover while a game or a film fills the screen. Windows only.
    pub fullscreen_lock: bool,
    /// Brings the mouse to the peer visited last, and back again.
    #[serde(
        deserialize_with = "switch_key",
        skip_serializing_if = "Option::is_none"
    )]
    pub switch_key: Option<Combination>,
    /// Keeps the mouse where it is, until it is pressed again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stay_key: Option<Combination>,
    /// Sends the keyboard to another computer than the mouse, and back again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub typing_key: Option<Combination>,
    pub lock_together: bool,
    /// Working on one computer keeps the others awake.
    pub keep_awake: bool,
    /// How dark the screens get while the mouse is elsewhere, in percent.
    pub dim: u8,
    /// Say on the screen where the mouse went.
    pub notice: bool,
    /// Show where the mouse arrives.
    pub ring: bool,
    pub language: Language,
    /// Name of the look and of the accent colour. Empty for the usual one.
    pub look: String,
    pub accent: String,
    /// Offer test versions as updates.
    pub test_versions: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            typing: Typing::Mouse,
            clipboard: true,
            files: true,
            largest_copy: 1024,
            edge_delay_ms: 0,
            corner: 0,
            hold_key: HoldKey::None,
            fullscreen_lock: true,
            switch_key: None,
            stay_key: None,
            typing_key: None,
            lock_together: false,
            keep_awake: true,
            dim: 0,
            notice: true,
            ring: true,
            language: Language::System,
            look: String::new(),
            accent: String::new(),
            test_versions: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    pub peers: Vec<Peer>,
    pub plan: Plan,
}

impl Config {
    /// The defaults before the first start.
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(FILE);
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(&path).with_context(|| {
            let path = path.display();
            tr!("{path} nicht lesbar", "Cannot read {path}")
        })?;
        Self::read(&text).with_context(|| {
            let path = path.display();
            tr!("Fehler in {path}", "Error in {path}")
        })
    }

    fn read(text: &str) -> Result<Self> {
        /// Up to 0.1.3 one feel was meant for all peers.
        #[derive(Deserialize)]
        struct Old {
            #[serde(default)]
            settings: Feel,
        }
        /// Up to 0.2 the keyboard went along or stayed here.
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Older {
            settings: Keyboard,
        }
        #[derive(Deserialize)]
        #[serde(default)]
        struct Keyboard {
            keyboard: bool,
        }
        impl Default for Keyboard {
            fn default() -> Self {
                Self { keyboard: true }
            }
        }

        let mut config: Self = toml::from_str(text)?;
        let old = toml::from_str::<Old>(text)?.settings;
        // The new places are only filled by newer versions, which leave the
        // old one empty.
        if old != Feel::default() {
            for peer in &mut config.peers {
                peer.feel = old;
            }
        }
        if !toml::from_str::<Older>(text)?.settings.keyboard {
            config.settings.typing = Typing::Here;
        }
        Ok(config)
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        let path = dir.join(FILE);
        let failed = || {
            let path = path.display();
            tr!("{path} nicht schreibbar", "Cannot write {path}")
        };
        fs::create_dir_all(dir).with_context(failed)?;
        // A crash in between must not cost the pairing.
        let draft = path.with_extension("new");
        fs::write(&draft, toml::to_string(self)?).with_context(failed)?;
        fs::rename(&draft, &path).with_context(failed)
    }

    /// Adds a freshly paired computer. If its side is taken, it moves to a free
    /// one, as long as there is one.
    pub fn add(&mut self, mut peer: Peer) {
        if let Some(known) = self.peer(peer.fingerprint) {
            peer.feel = known.feel;
            peer.shortcut.clone_from(&known.shortcut);
            peer.clipboard = known.clipboard;
        }
        self.remove(peer.fingerprint);
        let taken = |edge: &Edge| self.peers.iter().any(|p| p.edge == *edge);
        let mut edges = [peer.edge].into_iter().chain(Edge::ALL);
        if let Some(free) = edges.find(|edge| !taken(edge)) {
            peer.edge = free;
        }
        self.peers.push(peer);
    }

    pub fn remove(&mut self, who: Fingerprint) {
        self.peers.retain(|p| p.fingerprint != who);
        self.plan.forget(Some(who));
        if self.settings.typing == Typing::On(who) {
            self.settings.typing = Typing::Mouse;
        }
    }

    /// Learns which monitors a computer has. A new one gets its place now.
    pub fn see(&mut self, who: Who, monitors: &[Rect]) {
        if let Some(peer) = who.and_then(|who| self.peer_mut(who)) {
            peer.phone = monitors.is_empty();
        }
        if self.plan.knows(who) {
            self.plan.update(who, monitors);
        } else if let Some(who) = who {
            // It has to stand next to something.
            if self.plan.knows(None) && !monitors.is_empty() {
                self.settle_in(who, monitors);
            }
        } else {
            self.plan.place(None, monitors, Edge::Right, None);
        }
        self.name_sides();
    }

    fn settle_in(&mut self, who: Fingerprint, monitors: &[Rect]) {
        let Some(peer) = self.peers.iter_mut().find(|p| p.fingerprint == who) else {
            return;
        };
        let (edge, passage) = (peer.edge, peer.passage.take());
        let monitor = passage.as_ref().map(|p| &p.monitor);
        self.plan.place(Some(who), monitors, edge, monitor);
        if let Some(passage) = passage {
            if passage.start > 0.0 || passage.end < 1.0 {
                self.plan.narrow(Some(who), edge, &passage);
            }
            // The other computer does not know about it.
            self.plan.changed += 1;
        }
    }

    /// The user has moved something on the desk.
    pub fn arrange(&mut self, plan: Plan) {
        // Meanwhile a monitor may have come or gone.
        if !plan.has_same_screens(&self.plan) {
            return;
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_secs());
        let changed = now.max(self.plan.changed + 1);
        self.plan = plan;
        self.plan.changed = changed;
        self.name_sides();
    }

    /// Moves all monitors of a peer to one side of this computer.
    pub fn move_to(&mut self, who: Fingerprint, edge: Edge) {
        let monitors = self.plan.monitors(Some(who));
        if monitors.is_empty() {
            if let Some(peer) = self.peer_mut(who) {
                peer.edge = edge;
            }
            return;
        }
        let mut plan = self.plan.clone();
        plan.forget(Some(who));
        plan.place(Some(who), &monitors, edge, None);
        self.arrange(plan);
    }

    /// Another computer has moved something, or knows better.
    pub fn follow(&mut self, plan: &Plan) {
        if plan.changed <= self.plan.changed {
            return;
        }
        let known: Vec<_> = self.peers.iter().map(|p| p.fingerprint).collect();
        self.plan.merge(plan, |who| known.contains(&who));
        self.name_sides();
    }

    fn name_sides(&mut self) {
        let ways = self.plan.ways();
        for peer in &mut self.peers {
            let who = Some(peer.fingerprint);
            let mut own = ways.iter().filter(|w| w.from.is_none() && w.to == who);
            // Stays the same as long as it is one of them.
            if let Some(first) = own.clone().next()
                && !own.any(|way| way.exit.edge == peer.edge)
            {
                peer.edge = first.exit.edge;
            }
        }
    }

    /// A combination does only one thing, so it is taken from wherever it was.
    pub fn set_shortcut(&mut self, which: Shortcut, new: Option<Combination>) {
        let peers = self.peers.iter_mut();
        let peers = peers.map(|p| (Shortcut::Peer(p.fingerprint), &mut p.shortcut));
        let others = [
            (Shortcut::Last, &mut self.settings.switch_key),
            (Shortcut::Stay, &mut self.settings.stay_key),
            (Shortcut::Typing, &mut self.settings.typing_key),
        ];
        for (place, shortcut) in peers.chain(others) {
            if place == which {
                shortcut.clone_from(&new);
            } else if new.is_some() && *shortcut == new {
                *shortcut = None;
            }
        }
    }

    /// Whether copied things go to this peer and come from it.
    pub fn shares_clipboard(&self, who: Fingerprint) -> bool {
        self.settings.clipboard && self.peer(who).is_some_and(|p| p.clipboard)
    }

    pub fn peer(&self, who: Fingerprint) -> Option<&Peer> {
        self.peers.iter().find(|p| p.fingerprint == who)
    }

    pub fn peer_mut(&mut self, who: Fingerprint) -> Option<&mut Peer> {
        self.peers.iter_mut().find(|p| p.fingerprint == who)
    }
}

/// Up to 0.1.3 there was a choice of three combinations.
fn switch_key<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Combination>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Old(String),
        New(Combination),
    }

    let space = Combination {
        key: 57,
        sign: "space".into(),
        ..Combination::default()
    };
    Ok(match Saved::deserialize(from)? {
        Saved::New(combination) => Some(combination),
        Saved::Old(name) => match &*name {
            "SuperShiftSpace" => Some(Combination {
                meta: true,
                shift: true,
                ..space
            }),
            "CtrlAltSpace" => Some(Combination {
                ctrl: true,
                alt: true,
                ..space
            }),
            "ScrollLock" => Some(Combination {
                key: 70,
                sign: "Scroll_Lock".into(),
                ..Combination::default()
            }),
            _ => None,
        },
    })
}

mod as_text {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    use super::Fingerprint;

    pub fn serialize<S: Serializer>(value: &Fingerprint, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(value)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Fingerprint, D::Error> {
        String::deserialize(from)?.parse().map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{identity::Identity, protocol::Desk};

    fn peer(name: &str, edge: Edge) -> Peer {
        Peer {
            name: name.into(),
            fingerprint: Identity::generate().unwrap().fingerprint(),
            edge,
            address: "192.168.1.20:24850".parse().unwrap(),
            mac: Some([1, 2, 3, 4, 5, 6]),
            feel: Feel::default(),
            phone: false,
            passage: None,
            shortcut: None,
            clipboard: true,
        }
    }

    fn sides(config: &Config) -> Vec<(&str, Edge)> {
        let sides = config.peers.iter().map(|p| (p.name.as_str(), p.edge));
        sides.collect()
    }

    #[test]
    fn everything_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Config::load(dir.path()).unwrap(), Config::default());
        let mut config = Config::default();
        config.add(peer("Büro \"PC\"", Edge::Left));
        config.add(peer("laptop", Edge::Top));
        config.peers[1].feel.speed = 1.5;
        let keys = |key| Combination {
            ctrl: true,
            key,
            ..Combination::default()
        };
        config.set_shortcut(Shortcut::Last, Some(keys(30)));
        let who = config.peers[0].fingerprint;
        config.set_shortcut(Shortcut::Peer(who), Some(keys(48)));
        config.save(dir.path()).unwrap();
        assert_eq!(Config::load(dir.path()).unwrap(), config);
    }

    #[test]
    fn the_old_feel_reaches_every_peer() {
        let mut config = Config::default();
        config.add(peer("a", Edge::Left));
        config.add(peer("b", Edge::Top));
        let text = toml::to_string(&config).unwrap();
        let old = text.replace(
            "[settings]",
            "[settings]\nspeed = 2.0\ninvert_scroll = true",
        );
        let config = Config::read(&old).unwrap();
        let (speed, invert_scroll) = (2.0, true);
        let expected = Feel {
            speed,
            invert_scroll,
            ..Feel::default()
        };
        assert!(config.peers.iter().all(|p| p.feel == expected));
    }

    #[test]
    fn a_shortcut_does_one_thing() {
        let mut config = Config::default();
        config.add(peer("a", Edge::Left));
        let who = config.peers[0].fingerprint;
        let keys = Some(Combination::default());
        config.set_shortcut(Shortcut::Last, keys.clone());
        config.set_shortcut(Shortcut::Peer(who), keys.clone());
        assert_eq!(config.settings.switch_key, None);
        assert_eq!(config.peers[0].shortcut, keys);
        config.set_shortcut(Shortcut::Last, None);
        assert_eq!(config.peers[0].shortcut, keys);
        config.set_shortcut(Shortcut::Stay, keys.clone());
        assert_eq!(config.settings.stay_key, keys);
        assert_eq!(config.peers[0].shortcut, None);
    }

    #[test]
    fn the_keyboard_keeps_its_place() {
        let read = |text: &str| Config::read(text).unwrap().settings.typing;
        assert_eq!(read(""), Typing::Mouse);
        assert_eq!(read("[settings]\nkeyboard = true"), Typing::Mouse);
        assert_eq!(read("[settings]\nkeyboard = false"), Typing::Here);

        let mut config = Config::default();
        config.add(peer("b", Edge::Left));
        let who = config.peers[0].fingerprint;
        config.settings.typing = Typing::On(who);
        assert_eq!(read(&toml::to_string(&config).unwrap()), Typing::On(who));
        config.remove(who);
        assert_eq!(config.settings.typing, Typing::Mouse);
    }

    #[test]
    fn old_shortcuts_still_work() {
        let read = |key| {
            let config = Config::read(&format!("[settings]\nswitch_key = \"{key}\"")).unwrap();
            config.settings.switch_key.map(|keys| keys.trigger())
        };
        assert_eq!(read("Off"), None);
        assert_eq!(read("CtrlAltSpace").as_deref(), Some("CTRL+ALT+space"));
        assert_eq!(read("ScrollLock").as_deref(), Some("Scroll_Lock"));
    }

    #[test]
    fn a_damaged_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE), "peers = 1").unwrap();
        assert!(Config::load(dir.path()).is_err());
    }

    const MONITOR: Rect = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };

    /// Everybody has told about the monitors.
    fn seen(peers: Vec<Peer>) -> Config {
        let mut config = Config::default();
        for peer in peers {
            config.add(peer);
        }
        config.see(None, &[MONITOR]);
        for peer in config.peers.clone() {
            config.see(Some(peer.fingerprint), &[MONITOR]);
        }
        config
    }

    #[test]
    fn a_free_side_comes_first() {
        let mut config = seen(vec![peer("a", Edge::Left), peer("b", Edge::Left)]);
        assert_eq!(sides(&config), [("a", Edge::Left), ("b", Edge::Right)]);
        for name in ["c", "d", "e"] {
            config.add(peer(name, Edge::Left));
        }
        assert_eq!(config.peers.len(), 5);
        let again = Peer {
            edge: Edge::Top,
            ..config.peers[0].clone()
        };
        config.add(again);
        assert_eq!(config.peers.len(), 5);
        // It gets a new place once it is there.
        let who = Some(config.peers[4].fingerprint);
        assert!(!config.plan.knows(who));
    }

    #[test]
    fn the_newest_plan_counts_everywhere() {
        let (a, b) = (peer("a", Edge::Left), peer("b", Edge::Right));
        let (who_a, who_b) = (a.fingerprint, b.fingerprint);
        // `a` knows `b`, and the other way round.
        let (mut at_a, mut at_b) = (seen(vec![b]), seen(vec![a]));
        at_a.move_to(who_b, Edge::Top);
        assert_eq!(at_a.peers[0].edge, Edge::Top);
        let sent = |plan, peer, own| Desk::new(plan, peer, own).into_plan();
        at_b.follow(&sent(&at_a.plan, who_b, who_a));
        assert_eq!(at_b.peers[0].edge, Edge::Bottom);
        assert_eq!(at_b.plan.changed, at_a.plan.changed);

        // Even in the same second, and an old one changes nothing.
        let old = sent(&at_a.plan, who_b, who_a);
        at_b.move_to(who_a, Edge::Right);
        at_b.follow(&old);
        assert_eq!(at_b.peers[0].edge, Edge::Right);
        at_a.follow(&sent(&at_b.plan, who_a, who_b));
        assert_eq!(at_a.peers[0].edge, Edge::Left);
    }

    #[test]
    fn the_old_passage_moves_into_the_plan() {
        let passage = Passage {
            start: 0.0,
            end: 0.5,
            monitor: MONITOR,
        };
        let mut old = peer("a", Edge::Left);
        old.passage = Some(passage);
        let config = seen(vec![old]);
        assert_eq!(config.peers[0].passage, None);
        assert!(config.plan.touching);
        let ways = config.plan.ways();
        let own = ways.iter().find(|w| w.from.is_none()).unwrap();
        assert_eq!((own.exit.first, own.exit.last), (0, 539));
    }
}
