//! Decides which computer the mouse controls. Pure logic without input or
//! output, so every handover can be tested without real devices.

use crate::{
    config::{Feel, Typing},
    device::{self, CaptureEvent, DeviceCommand, Keyboard},
    identity::Fingerprint,
    plan::Way,
    protocol::{Button, Key, Message, Motion},
    screen::{MARGIN, Point, Screen, Side},
};

#[derive(Debug)]
pub enum Input {
    Capture(CaptureEvent),
    Message(Fingerprint, Message),
    Motion(Fingerprint, Motion),
    LinkUp(Fingerprint),
    LinkLost(Fingerprint),
}

#[derive(Debug, PartialEq)]
pub enum Output {
    Send(Fingerprint, Message),
    SendMotion(Fingerprint, Motion),
    Device(DeviceCommand),
}

/// Where the mouse and the keyboard are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Home,
    /// The own mouse controls this peer.
    Away(Fingerprint),
    /// The mouse of this peer controls this computer.
    Visited(Fingerprint),
}

#[derive(Debug)]
enum State {
    Local,
    Visiting {
        peer: Fingerprint,
        turn: u32,
    },
    Visited {
        peer: Fingerprint,
        turn: u32,
        pointer: Point,
        buttons: Vec<Button>,
        /// The edge is a wall.
        stay: bool,
    },
}

pub struct Engine {
    screen: Screen,
    /// All ways on the desk.
    ways: Vec<Way>,
    /// Where the mouse of a peer leaves this computer.
    exits: Vec<(Fingerprint, Vec<Side>)>,
    linked: Vec<Fingerprint>,
    last_turn: u32,
    state: State,
    /// The own mouse stays where it is.
    stay: bool,
    typing: Typing,
    /// The shortcut sends the keyboard here or to a peer, whatever `typing`
    /// says.
    diverted: Option<Option<Fingerprint>>,
    /// Where the mouse clicked last.
    clicked: Option<Fingerprint>,
    /// The peer that the keyboard or the mouse visited last.
    known: Option<Fingerprint>,
    /// Who was told that the keyboard is there.
    typed: Option<Fingerprint>,
    /// Who types here, and what they hold down.
    typists: Vec<(Fingerprint, Vec<Key>)>,
    /// The keyboard can go elsewhere than the mouse.
    pub splits: bool,
    /// Of the own mouse on the peers. The usual one for those not listed.
    pub feels: Vec<(Fingerprint, Feel)>,
}

impl Engine {
    pub fn new(screen: Screen) -> Self {
        Self {
            screen,
            ways: vec![],
            exits: vec![],
            linked: vec![],
            last_turn: 0,
            state: State::Local,
            stay: false,
            typing: Typing::Mouse,
            diverted: None,
            clicked: None,
            known: None,
            typed: None,
            typists: vec![],
            splits: device::SPLITS,
            feels: vec![],
        }
    }

    pub fn place(&self) -> Place {
        match self.state {
            State::Local => Place::Home,
            State::Visiting { peer, .. } => Place::Away(peer),
            State::Visited { peer, .. } => Place::Visited(peer),
        }
    }

    /// Nobody uses this computer from another one.
    pub fn is_alone(&self) -> bool {
        self.place() == Place::Home && self.typists.is_empty()
    }

    /// Whether the user keeps the own mouse where it is.
    pub fn stays(&self) -> bool {
        self.stay
    }

    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    pub fn set_ways(&mut self, ways: Vec<Way>) {
        self.ways = ways;
    }

    /// Where the own mouse leaves a peer: back home or to another one that is
    /// linked.
    pub fn exits(&self, peer: Fingerprint) -> Vec<Side> {
        let is_open = |way: &&Way| {
            let reachable = way.to.is_none_or(|to| self.linked.contains(&to));
            way.from == Some(peer) && reachable
        };
        let open = self.ways.iter().filter(is_open);
        open.map(|way| way.exit).collect()
    }

    pub fn is_linked(&self, peer: Fingerprint) -> bool {
        self.linked.contains(&peer)
    }

    /// What the user wants, as far as the desktop allows it.
    fn typing(&self) -> Typing {
        match self.typing {
            Typing::Click | Typing::On(_) if !self.splits => Typing::Mouse,
            typing => typing,
        }
    }

    /// Returns what the peers have to hear about it.
    pub fn set_typing(&mut self, typing: Typing) -> Vec<Output> {
        if self.typing != typing {
            self.typing = typing;
            self.diverted = None;
        }
        self.tell_typists()
    }

    /// The peer on which the own keyboard types.
    pub fn types_on(&self) -> Option<Fingerprint> {
        let target = match (self.diverted, self.typing()) {
            (Some(target), _) => target,
            (None, Typing::Mouse) => self.visited(),
            (None, Typing::Click) => self.clicked,
            (None, Typing::Here) => None,
            (None, Typing::On(who)) => Some(who),
        };
        target.filter(|who| self.is_linked(*who))
    }

    /// What the device does with the keys.
    pub fn keyboard(&self) -> Keyboard {
        if self.diverted.is_none() && self.typing() == Typing::Mouse {
            Keyboard::WithMouse
        } else if self.types_on().is_some() {
            Keyboard::Away
        } else {
            Keyboard::Here
        }
    }

    /// The peer with the own mouse.
    fn visited(&self) -> Option<Fingerprint> {
        match self.state {
            State::Visiting { peer, .. } => Some(peer),
            _ => None,
        }
    }

    /// Sends the keyboard to the other computer, or lets it go back.
    fn divert(&mut self) {
        if !self.splits {
            return;
        }
        self.diverted = match (self.diverted, self.types_on()) {
            (Some(_), _) => None,
            (None, Some(_)) => Some(None),
            (None, None) => {
                let known = self.visited().or(self.known);
                let known = known.filter(|who| self.is_linked(*who));
                known.or(self.linked.first().copied()).map(Some)
            }
        };
    }

    fn tell_typists(&mut self) -> Vec<Output> {
        let now = self.types_on();
        let before = std::mem::replace(&mut self.typed, now);
        if before == now {
            return vec![];
        }
        let left = before.filter(|who| self.is_linked(*who));
        let left = left.map(|who| Output::Send(who, Message::Typing { on: false }));
        let there = now.map(|who| Output::Send(who, Message::Typing { on: true }));
        self.known = self.visited().or(now).or(self.known);
        left.into_iter().chain(there).collect()
    }

    pub fn handle(&mut self, input: Input) -> Vec<Output> {
        let mut outputs = self.follow(input);
        self.known = self.visited().or(self.known);
        outputs.extend(self.tell_typists());
        outputs
    }

    fn follow(&mut self, input: Input) -> Vec<Output> {
        match input {
            Input::Capture(event) => self.captured(event),
            Input::Message(from, message) => self.received(from, message),
            Input::Motion(from, motion) => self.moved(from, motion),
            Input::LinkUp(peer) => {
                self.linked.push(peer);
                vec![]
            }
            Input::LinkLost(peer) => {
                self.linked.retain(|e| *e != peer);
                self.exits.retain(|(e, _)| *e != peer);
                self.diverted.take_if(|to| *to == Some(peer));
                self.clicked.take_if(|who| *who == peer);
                self.typed.take_if(|who| *who == peer);
                let mut outputs = match self.place() {
                    Place::Away(e) | Place::Visited(e) if e == peer => self.go_local(),
                    _ => vec![],
                };
                outputs.extend(self.let_go(peer));
                outputs
            }
        }
    }

    fn captured(&mut self, event: CaptureEvent) -> Vec<Output> {
        if let CaptureEvent::ScreenChanged(screen) = event {
            if let State::Visited { pointer, .. } = &mut self.state {
                *pointer = screen.nearest(*pointer);
            }
            self.screen = screen;
            return vec![];
        }
        if let CaptureEvent::Crossed { to: peer, at } = event {
            if !self.linked.contains(&peer) || !matches!(self.state, State::Local) {
                return vec![release(None)];
            }
            return self.visit(peer, at);
        }
        if let CaptureEvent::Stay = event {
            self.stay = !self.stay;
            return match self.state {
                State::Visiting { peer, .. } => {
                    vec![Output::Send(peer, Message::Stay { on: self.stay })]
                }
                _ => vec![],
            };
        }
        match event {
            CaptureEvent::Type => {
                self.divert();
                return vec![];
            }
            CaptureEvent::Clicked => {
                self.clicked(None);
                // Whoever types here may want to follow.
                let tell = |who: &Fingerprint| Output::Send(*who, Message::Clicked);
                return self.linked.iter().map(tell).collect();
            }
            CaptureEvent::TypeHere => {
                self.clicked = None;
                self.diverted = match self.typing() {
                    Typing::On(_) => Some(None),
                    _ => None,
                };
                return vec![];
            }
            CaptureEvent::Key { key, pressed } => {
                // Without a target, it is a leftover.
                let send = |who| {
                    let key = self.feel(who).swap.apply(key);
                    Output::Send(who, Message::Key { key, pressed })
                };
                return self.types_on().map(send).into_iter().collect();
            }
            _ => {}
        }
        let State::Visiting { peer, turn } = self.state else {
            // Leftovers from a visit that just ended.
            return vec![];
        };
        if let CaptureEvent::Button { pressed: true, .. } = event {
            self.clicked(Some(peer));
        }
        let feel = self.feel(peer);
        let message = match event {
            CaptureEvent::Motion { dx, dy } => {
                let (dx, dy) = (dx * feel.speed, dy * feel.speed);
                return vec![Output::SendMotion(peer, Motion { turn, dx, dy })];
            }
            CaptureEvent::Button { button, pressed } => Message::Button { button, pressed },
            CaptureEvent::Scroll { x, y } if feel.invert_scroll => Message::Scroll {
                x: x.saturating_neg(),
                y: y.saturating_neg(),
            },
            CaptureEvent::Scroll { x, y } => Message::Scroll { x, y },
            CaptureEvent::Stopped => {
                self.state = State::Local;
                Message::Leave { turn }
            }
            // Done above.
            _ => return vec![],
        };
        vec![Output::Send(peer, message)]
    }

    fn feel(&self, who: Fingerprint) -> Feel {
        let feel = self.feels.iter().find(|(peer, _)| *peer == who);
        feel.map(|(_, feel)| *feel).unwrap_or_default()
    }

    fn clicked(&mut self, on: Option<Fingerprint>) {
        self.clicked = on;
        if self.typing() == Typing::Click {
            self.diverted = None;
        }
    }

    fn received(&mut self, from: Fingerprint, message: Message) -> Vec<Output> {
        match message {
            Message::Enter { turn, at } => self.entered(from, turn, at),
            Message::Leave { turn } if self.turn(from) == Some(turn) => self.go_local(),
            Message::Return {
                turn,
                exit,
                position,
            } => match self.state {
                State::Visiting { peer, turn: own } if peer == from && own == turn => {
                    self.left(peer, exit, position)
                }
                _ => vec![],
            },
            Message::Exits(sides) => {
                self.exits.retain(|(peer, _)| *peer != from);
                self.exits.push((from, sides));
                vec![]
            }
            Message::Button { button, pressed } => match &mut self.state {
                State::Visited { peer, buttons, .. } if *peer == from => {
                    if !hold(buttons, button, pressed) {
                        return vec![];
                    }
                    vec![Output::Device(DeviceCommand::Button { button, pressed })]
                }
                _ => vec![],
            },
            Message::Key { key, pressed } => {
                let typist = self.typists.iter_mut().find(|(who, _)| *who == from);
                let changes = typist.is_some_and(|(_, keys)| hold(keys, key, pressed));
                let key = DeviceCommand::Key { key, pressed };
                changes.then_some(Output::Device(key)).into_iter().collect()
            }
            Message::Clicked => {
                self.clicked(Some(from));
                vec![]
            }
            Message::Typing { on } => {
                let released = self.let_go(from);
                if on {
                    self.typists.push((from, vec![]));
                }
                released
            }
            Message::Stay { on } => {
                if let State::Visited { peer, stay, .. } = &mut self.state
                    && *peer == from
                {
                    *stay = on;
                }
                vec![]
            }
            Message::Scroll { x, y } if self.place() == Place::Visited(from) => {
                vec![Output::Device(DeviceCommand::Scroll { x, y })]
            }
            _ => vec![],
        }
    }

    /// The own mouse left a peer. It comes home or goes on to the next one.
    fn left(&mut self, peer: Fingerprint, exit: Side, position: f32) -> Vec<Output> {
        let mut ways = self.ways.iter();
        let way = ways.find(|way| way.from == Some(peer) && way.exit == exit);
        let next = way.map(|way| (way.to, way.entrance.entry(position)));
        self.state = State::Local;
        match next {
            Some((None, at)) => vec![release(Some(at))],
            Some((Some(next), at)) if self.linked.contains(&next) => self.visit(next, at),
            // The desk has just changed.
            _ => vec![release(None)],
        }
    }

    fn visit(&mut self, peer: Fingerprint, at: Point) -> Vec<Output> {
        self.last_turn = self.last_turn.wrapping_add(1);
        let turn = self.last_turn;
        self.state = State::Visiting { peer, turn };
        let mut outputs = vec![Output::Send(peer, Message::Enter { turn, at })];
        // Only a shortcut brings the mouse here now.
        if self.stay {
            outputs.push(Output::Send(peer, Message::Stay { on: true }));
        }
        outputs
    }

    /// Where the pointer of `from` must not touch the edge.
    fn barriers(&self, from: Fingerprint) -> Vec<Side> {
        let own = self.ways.iter().filter(|way| way.from.is_none());
        let own = own.map(|way| way.exit);
        self.exits_for(from).iter().copied().chain(own).collect()
    }

    fn exits_for(&self, from: Fingerprint) -> &[Side] {
        let known = self.exits.iter().find(|(peer, _)| *peer == from);
        known.map_or(&[], |(_, sides)| sides)
    }

    fn entered(&mut self, from: Fingerprint, turn: u32, at: Point) -> Vec<Output> {
        let refusal = Output::Send(from, Message::Leave { turn });
        if self.screen.monitors().is_empty() {
            return vec![refusal];
        }
        match self.place() {
            // Both mice crossed at the same moment. Both stay at home.
            Place::Away(peer) if peer == from => {
                let mut outputs = self.go_local();
                outputs.push(refusal);
                return outputs;
            }
            Place::Away(_) => return vec![refusal],
            Place::Visited(peer) if peer != from => return vec![refusal],
            Place::Visited(_) | Place::Home => {}
        }
        let mut outputs = self.go_local();
        let sane = at.x.is_finite() && at.y.is_finite();
        let at = if sane { at } else { self.screen.center() };
        let pointer = self.screen.nearest_inside(at, &self.barriers(from));
        self.state = State::Visited {
            peer: from,
            turn,
            pointer,
            buttons: vec![],
            stay: false,
        };
        outputs.push(Output::Device(DeviceCommand::MoveTo(pointer)));
        outputs
    }

    fn moved(&mut self, from: Fingerprint, motion: Motion) -> Vec<Output> {
        let State::Visited {
            peer,
            turn,
            pointer,
            buttons,
            stay,
            ..
        } = &self.state
        else {
            return vec![];
        };
        let sane = motion.dx.is_finite() && motion.dy.is_finite();
        if *peer != from || motion.turn != *turn || !sane {
            return vec![];
        }
        let target = Point {
            x: pointer.x + f64::from(motion.dx),
            y: pointer.y + f64::from(motion.dy),
        };
        // While dragging, the edge is a wall. A button must never be pressed on
        // one computer and released on the other.
        if !*stay && buttons.is_empty() {
            let (at, turn) = (*pointer, *turn);
            let exits = self.exits_for(from).iter();
            let left = exits.filter(|exit| self.screen.monitors().contains(&exit.monitor));
            let left = left
                .filter_map(|exit| Some((*exit, exit.crossing(at, target, MARGIN)?)))
                .next();
            if let Some((exit, position)) = left {
                let mut outputs = self.go_local();
                let left = Message::Return {
                    turn,
                    exit,
                    position,
                };
                outputs.push(Output::Send(from, left));
                return outputs;
            }
        }
        let at = self.screen.nearest_inside(target, &self.barriers(from));
        if let State::Visited { pointer, .. } = &mut self.state {
            *pointer = at;
        }
        vec![Output::Device(DeviceCommand::MoveTo(at))]
    }

    /// Number of the running visit from or to `of`.
    fn turn(&self, of: Fingerprint) -> Option<u32> {
        match self.state {
            State::Visiting { peer, turn } | State::Visited { peer, turn, .. } if peer == of => {
                Some(turn)
            }
            _ => None,
        }
    }

    /// Gives the mouse back to its own computer without telling the peer, and
    /// lets go of the buttons the peer held down here.
    fn go_local(&mut self) -> Vec<Output> {
        let State::Visited { buttons, .. } = (match self.state {
            State::Local => return vec![],
            State::Visiting { .. } => {
                self.state = State::Local;
                return vec![release(None)];
            }
            State::Visited { .. } => std::mem::replace(&mut self.state, State::Local),
        }) else {
            return vec![];
        };
        let pressed = false;
        let buttons = buttons
            .into_iter()
            .map(|button| DeviceCommand::Button { button, pressed });
        buttons.map(Output::Device).collect()
    }

    /// The keyboard of this peer is no longer here, nor what it held down.
    fn let_go(&mut self, who: Fingerprint) -> Vec<Output> {
        let at = self.typists.iter().position(|(typist, _)| *typist == who);
        let keys = at.map_or(vec![], |at| self.typists.swap_remove(at).1);
        let pressed = false;
        // Last pressed, first released, as fingers do with Ctrl+C.
        let keys = keys.into_iter().rev();
        let keys = keys.map(|key| DeviceCommand::Key { key, pressed });
        keys.map(Output::Device).collect()
    }
}

/// Keeps track of what is held down. Returns false if nothing changes, for
/// example when a key was already down before the visit.
fn hold<T: PartialEq>(held: &mut Vec<T>, item: T, pressed: bool) -> bool {
    let known = held.iter().position(|h| *h == item);
    match (known, pressed) {
        (None, true) => held.push(item),
        (Some(at), false) => {
            held.remove(at);
        }
        _ => return false,
    }
    true
}

fn release(at: Option<Point>) -> Output {
    Output::Device(DeviceCommand::Release { at })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Swap, plan::Plan, protocol::Edge, screen::Rect};

    /// Named by the side on which they stand.
    const LEFT: Fingerprint = Fingerprint::from_bytes([1; 32]);
    const RIGHT: Fingerprint = Fingerprint::from_bytes([2; 32]);
    const TOP: Fingerprint = Fingerprint::from_bytes([3; 32]);

    const MONITOR: Rect = Rect {
        x: 0,
        y: 0,
        width: 1000,
        height: 500,
    };

    fn engine(peers: &[Fingerprint]) -> Engine {
        let mut engine = Engine::new(Screen::new(vec![MONITOR]).unwrap());
        let mut plan = Plan::default();
        plan.place(None, &[MONITOR], Edge::Right, None);
        for (peer, edge) in [(LEFT, Edge::Left), (RIGHT, Edge::Right), (TOP, Edge::Top)] {
            if peers.contains(&peer) {
                plan.place(Some(peer), &[MONITOR], edge, None);
                engine.handle(Input::LinkUp(peer));
                let exits = Message::Exits(vec![Side::whole(MONITOR, edge)]);
                engine.handle(Input::Message(peer, exits));
            }
        }
        engine.set_ways(plan.ways());
        engine
    }

    /// `a` has `b` on its right.
    fn pair() -> (Engine, Engine) {
        (engine(&[RIGHT]), engine(&[LEFT]))
    }

    const MIDDLE: Point = Point { x: 2.0, y: 249.5 };

    fn cross(to: Fingerprint) -> Input {
        let at = MIDDLE;
        Input::Capture(CaptureEvent::Crossed { to, at })
    }

    fn motion(turn: u32, dx: f32) -> Input {
        Input::Motion(LEFT, Motion { turn, dx, dy: 0.0 })
    }

    fn button(pressed: bool) -> Input {
        let button = Button::Left;
        Input::Message(LEFT, Message::Button { button, pressed })
    }

    fn key(code: u16, pressed: bool) -> Input {
        let key = Key(code);
        Input::Message(LEFT, Message::Key { key, pressed })
    }

    fn enter(engine: &mut Engine, from: Fingerprint, turn: u32) -> Vec<Output> {
        let at = MIDDLE;
        engine.handle(Input::Message(from, Message::Enter { turn, at }))
    }

    fn types(on: bool) -> Input {
        Input::Message(LEFT, Message::Typing { on })
    }

    fn key_up(code: u16) -> Output {
        Output::Device(DeviceCommand::Key {
            key: Key(code),
            pressed: false,
        })
    }

    fn typing(to: Fingerprint, on: bool) -> Output {
        Output::Send(to, Message::Typing { on })
    }

    /// Delivers what one engine sends to the other, which knows the sender as
    /// `from`, and returns the rest.
    fn deliver(outputs: Vec<Output>, to: &mut Engine, from: Fingerprint) -> Vec<Output> {
        outputs
            .into_iter()
            .flat_map(|output| match output {
                Output::Send(_, message) => to.handle(Input::Message(from, message)),
                Output::SendMotion(_, motion) => to.handle(Input::Motion(from, motion)),
                Output::Device(command) => panic!("unexpected {command:?}"),
            })
            .collect()
    }

    #[test]
    fn a_visit_there_and_back() {
        let (mut a, mut b) = pair();
        let arrived = deliver(a.handle(cross(RIGHT)), &mut b, LEFT);
        let entry = Point { x: 2.0, y: 249.5 };
        assert_eq!(arrived, [Output::Device(DeviceCommand::MoveTo(entry))]);
        assert_eq!(a.place(), Place::Away(RIGHT));
        assert_eq!(b.place(), Place::Visited(LEFT));

        let push = |dx| Input::Capture(CaptureEvent::Motion { dx, dy: 0.0 });
        let moved = deliver(a.handle(push(100.0)), &mut b, LEFT);
        let point = Point { x: 102.0, y: 249.5 };
        assert_eq!(moved, [Output::Device(DeviceCommand::MoveTo(point))]);

        let back = deliver(a.handle(push(-200.0)), &mut b, LEFT);
        let home = deliver(back, &mut a, RIGHT);
        let point = Point { x: 997.0, y: 249.5 };
        assert_eq!(home, [release(Some(point)), typing(RIGHT, false)]);
        assert_eq!((a.place(), b.place()), (Place::Home, Place::Home));
    }

    #[test]
    fn the_mouse_goes_on_to_the_next_computer() {
        // This computer, then the one on the right, then another one behind it.
        let behind = TOP;
        let mut plan = Plan::default();
        plan.place(None, &[MONITOR], Edge::Right, None);
        plan.place(Some(RIGHT), &[MONITOR], Edge::Right, None);
        let far = Point {
            x: 2500.0,
            y: 250.0,
        };
        let mut third = Plan::default();
        third.place(Some(behind), &[MONITOR], Edge::Right, None);
        let plan = plan.put(third.screens().cloned().collect(), far, |_, _| true);
        let mut a = engine(&[RIGHT]);
        a.set_ways(plan.ways());
        // It only opens once somebody is there.
        let (left, right) = (
            Side::whole(MONITOR, Edge::Left),
            Side::whole(MONITOR, Edge::Right),
        );
        assert_eq!(a.exits(RIGHT), [left]);
        a.handle(Input::LinkUp(behind));
        assert_eq!(a.exits(RIGHT), [right, left]);

        a.handle(cross(RIGHT));
        let leave = |peer, turn, exit| {
            let position = 0.5;
            Input::Message(
                peer,
                Message::Return {
                    turn,
                    exit,
                    position,
                },
            )
        };
        let at = MIDDLE;
        assert_eq!(
            a.handle(leave(RIGHT, 1, right)),
            [
                Output::Send(behind, Message::Enter { turn: 2, at }),
                typing(RIGHT, false),
                typing(behind, true),
            ]
        );
        assert_eq!(a.place(), Place::Away(behind));
        // And all the way back.
        let at = Point { x: 997.0, y: 249.5 };
        assert_eq!(
            a.handle(leave(behind, 2, left)),
            [
                Output::Send(RIGHT, Message::Enter { turn: 3, at }),
                typing(behind, false),
                typing(RIGHT, true),
            ]
        );
        assert_eq!(
            a.handle(leave(RIGHT, 3, left)),
            [release(Some(at)), typing(RIGHT, false)]
        );
        assert_eq!(a.place(), Place::Home);
    }

    #[test]
    fn speed_and_scroll_direction_apply_over_there() {
        let mut a = engine(&[RIGHT]);
        let (speed, invert_scroll) = (2.0, true);
        let feel = Feel {
            speed,
            invert_scroll,
            swap: Swap::AltMeta,
        };
        a.feels = vec![(LEFT, Feel::default()), (RIGHT, feel)];
        a.handle(cross(RIGHT));
        let moved = a.handle(Input::Capture(CaptureEvent::Motion { dx: 3.0, dy: -1.0 }));
        let expected = Motion {
            turn: 1,
            dx: 6.0,
            dy: -2.0,
        };
        assert_eq!(moved, [Output::SendMotion(RIGHT, expected)]);
        let scrolled = a.handle(Input::Capture(CaptureEvent::Scroll { x: 0, y: 120 }));
        let expected = Message::Scroll { x: 0, y: -120 };
        assert_eq!(scrolled, [Output::Send(RIGHT, expected)]);
        // Alt arrives as Meta and the other way round, the rest as it is.
        for (code, expected) in [(56, 125), (125, 56), (100, 100), (30, 30)] {
            let pressed = true;
            let key = Key(code);
            let typed = a.handle(Input::Capture(CaptureEvent::Key { key, pressed }));
            let key = Key(expected);
            let expected = Message::Key { key, pressed };
            assert_eq!(typed, [Output::Send(RIGHT, expected)]);
        }
    }

    #[test]
    fn a_kept_mouse_does_not_come_back_through_the_edge() {
        let (mut a, mut b) = pair();
        let stay = || Input::Capture(CaptureEvent::Stay);
        let push = |dx| Input::Capture(CaptureEvent::Motion { dx, dy: 0.0 });
        deliver(a.handle(cross(RIGHT)), &mut b, LEFT);
        deliver(a.handle(stay()), &mut b, LEFT);
        assert!(a.stays());
        deliver(a.handle(push(-200.0)), &mut b, LEFT);
        assert_eq!(b.place(), Place::Visited(LEFT));
        // Also after a shortcut has brought it home and there again.
        deliver(
            a.handle(Input::Capture(CaptureEvent::Stopped)),
            &mut b,
            LEFT,
        );
        deliver(a.handle(cross(RIGHT)), &mut b, LEFT);
        deliver(a.handle(push(-200.0)), &mut b, LEFT);
        assert_eq!(b.place(), Place::Visited(LEFT));

        deliver(a.handle(stay()), &mut b, LEFT);
        assert!(!a.stays());
        let back = a.handle(push(-200.0));
        let back = back.into_iter().flat_map(|output| match output {
            Output::SendMotion(_, motion) => b.handle(Input::Motion(LEFT, motion)),
            _ => vec![],
        });
        deliver(back.collect(), &mut a, RIGHT);
        assert_eq!((a.place(), b.place()), (Place::Home, Place::Home));
    }

    #[test]
    fn a_lost_link_frees_the_mouse() {
        let mut a = engine(&[RIGHT, TOP]);
        a.handle(cross(RIGHT));
        assert!(a.handle(Input::LinkLost(TOP)).is_empty());
        assert_eq!(a.handle(Input::LinkLost(RIGHT)), [release(None)]);
        assert_eq!(a.handle(cross(RIGHT)), [release(None)]);
    }

    #[test]
    fn a_lost_link_releases_everything_held() {
        let mut b = engine(&[LEFT]);
        enter(&mut b, LEFT, 1);
        b.handle(types(true));
        for input in [button(true), key(29, true), key(46, true)] {
            assert_eq!(b.handle(input).len(), 1);
        }
        let up = DeviceCommand::Button {
            button: Button::Left,
            pressed: false,
        };
        let released = b.handle(Input::LinkLost(LEFT));
        assert_eq!(released, [Output::Device(up), key_up(46), key_up(29)]);
    }

    #[test]
    fn a_held_key_does_not_stay_behind() {
        let mut b = engine(&[LEFT]);
        b.handle(types(true));
        // Released here, although it was pressed before the visit.
        assert!(b.handle(key(42, false)).is_empty());
        b.handle(key(42, true));
        assert!(b.handle(key(42, true)).is_empty());
        assert_eq!(b.handle(types(false)), [key_up(42)]);
        assert!(b.handle(key(42, true)).is_empty());
    }

    #[test]
    fn dragging_does_not_leave_the_screen() {
        let mut b = engine(&[LEFT]);
        enter(&mut b, LEFT, 1);
        b.handle(button(true));
        let wall = Point { x: 1.0, y: 249.5 };
        let moved = b.handle(motion(1, -50.0));
        assert_eq!(moved, [Output::Device(DeviceCommand::MoveTo(wall))]);
        b.handle(button(false));
        let left = b.handle(motion(1, -50.0));
        assert!(matches!(
            left[..],
            [Output::Send(LEFT, Message::Return { turn: 1, .. })]
        ));
    }

    #[test]
    fn late_datagrams_are_ignored() {
        let mut b = engine(&[LEFT]);
        assert!(b.handle(motion(1, 5.0)).is_empty());
        enter(&mut b, LEFT, 2);
        assert!(b.handle(motion(1, 5.0)).is_empty());
        assert!(b.handle(motion(2, f32::NAN)).is_empty());
        assert_eq!(b.handle(motion(2, 5.0)).len(), 1);
    }

    #[test]
    fn crossing_at_the_same_time_sends_both_home() {
        let (mut a, mut b) = pair();
        let (from_a, from_b) = (a.handle(cross(RIGHT)), b.handle(cross(LEFT)));
        for (outputs, engine, from) in [(from_a, &mut b, LEFT), (from_b, &mut a, RIGHT)] {
            let answer = deliver(outputs, engine, from);
            assert_eq!(answer[0], release(None));
            assert_eq!(engine.place(), Place::Home);
        }
    }

    #[test]
    fn the_emergency_key_ends_the_visit() {
        let mut a = engine(&[RIGHT]);
        a.handle(cross(RIGHT));
        let stopped = a.handle(Input::Capture(CaptureEvent::Stopped));
        let leave = Message::Leave { turn: 1 };
        assert_eq!(stopped, [Output::Send(RIGHT, leave), typing(RIGHT, false)]);
        assert_eq!(a.place(), Place::Home);
    }

    #[test]
    fn the_visited_mouse_cannot_start_a_visit() {
        let mut b = engine(&[LEFT]);
        enter(&mut b, LEFT, 1);
        assert_eq!(b.handle(cross(LEFT)), [release(None)]);
        assert_eq!(b.handle(motion(1, 5.0)).len(), 1);
    }

    #[test]
    fn a_third_computer_has_to_wait() {
        let refused = Output::Send(TOP, Message::Leave { turn: 9 });
        let mut visited = engine(&[LEFT, TOP]);
        enter(&mut visited, LEFT, 1);
        let mut away = engine(&[LEFT, TOP]);
        away.handle(cross(LEFT));
        for mut engine in [visited, away] {
            let place = engine.place();
            assert_eq!(enter(&mut engine, TOP, 9), std::slice::from_ref(&refused));
            assert_eq!(engine.place(), place);
        }
    }

    fn strike(engine: &mut Engine) -> Option<Fingerprint> {
        let (key, pressed) = (Key(30), true);
        let sent = engine.handle(Input::Capture(CaptureEvent::Key { key, pressed }));
        match sent[..] {
            [Output::Send(to, Message::Key { .. })] => Some(to),
            _ => None,
        }
    }

    fn click(engine: &mut Engine, over_there: bool) {
        let (button, pressed) = (Button::Left, true);
        engine.handle(Input::Capture(if over_there {
            CaptureEvent::Button { button, pressed }
        } else {
            CaptureEvent::Clicked
        }));
    }

    #[test]
    fn the_keyboard_stays_where_the_mouse_clicked() {
        let mut a = engine(&[RIGHT, TOP]);
        a.splits = true;
        a.set_typing(Typing::Click);
        a.handle(cross(RIGHT));
        assert_eq!((strike(&mut a), a.keyboard()), (None, Keyboard::Here));
        click(&mut a, true);
        assert_eq!(strike(&mut a), Some(RIGHT));
        a.handle(Input::Capture(CaptureEvent::Stopped));
        assert_eq!(a.place(), Place::Home);
        assert_eq!(
            (strike(&mut a), a.keyboard()),
            (Some(RIGHT), Keyboard::Away)
        );
        // Also while the mouse passes by somewhere else.
        a.handle(cross(TOP));
        assert_eq!(strike(&mut a), Some(RIGHT));
        a.handle(Input::Capture(CaptureEvent::Stopped));
        click(&mut a, false);
        assert_eq!((strike(&mut a), a.keyboard()), (None, Keyboard::Here));
    }

    #[test]
    fn the_keyboard_follows_a_click_on_the_other_computer() {
        let mut a = engine(&[RIGHT, TOP]);
        a.splits = true;
        let touch = || Input::Message(RIGHT, Message::Clicked);
        assert!(a.handle(touch()).is_empty());
        assert_eq!(a.keyboard(), Keyboard::WithMouse);
        a.set_typing(Typing::Here);
        assert!(a.handle(touch()).is_empty());
        a.set_typing(Typing::Click);
        click(&mut a, false);
        assert_eq!(a.handle(touch()), [typing(RIGHT, true)]);
        assert_eq!((strike(&mut a), a.place()), (Some(RIGHT), Place::Home));
        // The others learn about a click here in the same way.
        let told = a.handle(Input::Capture(CaptureEvent::Clicked));
        let clicked = |who| Output::Send(who, Message::Clicked);
        assert_eq!(told, [clicked(RIGHT), clicked(TOP), typing(RIGHT, false)]);
    }

    #[test]
    fn the_shortcut_sends_the_keyboard_there_and_back() {
        let mut a = engine(&[RIGHT, TOP]);
        a.splits = true;
        let press = |a: &mut Engine| a.handle(Input::Capture(CaptureEvent::Type));
        assert_eq!(press(&mut a), [typing(RIGHT, true)]);
        assert_eq!((strike(&mut a), a.place()), (Some(RIGHT), Place::Home));
        assert_eq!(press(&mut a), [typing(RIGHT, false)]);
        assert_eq!(a.keyboard(), Keyboard::WithMouse);
        // With the mouse over there it comes home alone.
        a.handle(cross(TOP));
        assert_eq!(press(&mut a), [typing(TOP, false)]);
        assert_eq!((strike(&mut a), a.keyboard()), (None, Keyboard::Here));
        press(&mut a);
        a.handle(Input::Capture(CaptureEvent::Stopped));
        // To the one visited last.
        assert_eq!(press(&mut a), [typing(TOP, true)]);
    }

    #[test]
    fn a_fixed_keyboard_waits_for_its_computer() {
        let mut a = engine(&[TOP]);
        a.splits = true;
        assert!(a.set_typing(Typing::On(RIGHT)).is_empty());
        assert_eq!(a.keyboard(), Keyboard::Here);
        assert_eq!(a.handle(Input::LinkUp(RIGHT)), [typing(RIGHT, true)]);
        a.handle(cross(TOP));
        assert_eq!(
            (strike(&mut a), a.keyboard()),
            (Some(RIGHT), Keyboard::Away)
        );
        a.handle(Input::LinkLost(RIGHT));
        assert_eq!((strike(&mut a), a.keyboard()), (None, Keyboard::Here));
        // The emergency key keeps it here until the shortcut.
        a.handle(Input::LinkUp(RIGHT));
        let here = a.handle(Input::Capture(CaptureEvent::TypeHere));
        assert_eq!(here, [typing(RIGHT, false)]);
        assert_eq!(a.keyboard(), Keyboard::Here);
        a.handle(Input::Capture(CaptureEvent::Type));
        assert_eq!(strike(&mut a), Some(RIGHT));
    }

    #[test]
    fn a_desktop_that_cannot_split_keeps_both_together() {
        let mut a = engine(&[RIGHT]);
        a.splits = false;
        a.set_typing(Typing::On(RIGHT));
        a.handle(Input::Capture(CaptureEvent::Type));
        assert_eq!((a.types_on(), a.keyboard()), (None, Keyboard::WithMouse));
        a.handle(cross(RIGHT));
        assert_eq!(strike(&mut a), Some(RIGHT));
    }

    #[test]
    fn only_the_visitor_may_type() {
        let mut b = engine(&[LEFT, TOP]);
        enter(&mut b, TOP, 1);
        assert!(b.handle(key(30, true)).is_empty());
        assert!(b.handle(button(true)).is_empty());
        assert!(b.handle(motion(1, 5.0)).is_empty());
    }
}
