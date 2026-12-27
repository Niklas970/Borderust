//! Decides which computer the mouse controls. Pure logic without input or
//! output, so every handover can be tested without real devices.
//!
//! Every peer is named by the side on which it stands.

use crate::{
    config::Feel,
    device::{CaptureEvent, DeviceCommand},
    protocol::{Button, Edge, Key, Message, Motion},
    screen::{MARGIN, Passage, Point, Screen},
};

#[derive(Debug)]
pub enum Input {
    Capture(CaptureEvent),
    Message(Edge, Message),
    Motion(Edge, Motion),
    LinkUp(Edge),
    LinkLost(Edge),
}

#[derive(Debug, PartialEq)]
pub enum Output {
    Send(Edge, Message),
    SendMotion(Edge, Motion),
    Device(DeviceCommand),
}

/// Where the mouse and the keyboard are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Home,
    /// The own mouse controls the peer at this side.
    Away(Edge),
    /// The mouse of the peer at this side controls this computer.
    Visited(Edge),
}

#[derive(Debug)]
enum State {
    Local,
    Visiting {
        edge: Edge,
        turn: u32,
    },
    Visited {
        edge: Edge,
        turn: u32,
        pointer: Point,
        buttons: Vec<Button>,
        keys: Vec<Key>,
        /// The edge is a wall.
        stay: bool,
    },
}

pub struct Engine {
    screen: Screen,
    passages: Vec<(Edge, Passage)>,
    linked: Vec<Edge>,
    last_turn: u32,
    state: State,
    /// The own mouse stays where it is.
    stay: bool,
    /// Of the own mouse on the peers. The usual one for those not listed.
    pub feels: Vec<(Edge, Feel)>,
}

impl Engine {
    pub fn new(screen: Screen) -> Self {
        Self {
            screen,
            passages: vec![],
            linked: vec![],
            last_turn: 0,
            state: State::Local,
            stay: false,
            feels: vec![],
        }
    }

    pub fn place(&self) -> Place {
        match self.state {
            State::Local => Place::Home,
            State::Visiting { edge, .. } => Place::Away(edge),
            State::Visited { edge, .. } => Place::Visited(edge),
        }
    }

    /// Whether the user keeps the own mouse where it is.
    pub fn stays(&self) -> bool {
        self.stay
    }

    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// Where the ways to the peers are, for those that do not get a whole edge.
    pub fn set_passages(&mut self, passages: Vec<(Edge, Passage)>) {
        self.screen = self.screen.with_passages(&passages);
        self.passages = passages;
    }

    pub fn handle(&mut self, input: Input) -> Vec<Output> {
        match input {
            Input::Capture(event) => self.captured(event),
            Input::Message(from, message) => self.received(from, message),
            Input::Motion(from, motion) => self.moved(from, motion),
            Input::LinkUp(edge) => {
                self.linked.push(edge);
                vec![]
            }
            Input::LinkLost(edge) => {
                self.linked.retain(|e| *e != edge);
                match self.place() {
                    Place::Away(e) | Place::Visited(e) if e == edge => self.go_local(),
                    _ => vec![],
                }
            }
        }
    }

    fn captured(&mut self, event: CaptureEvent) -> Vec<Output> {
        if let CaptureEvent::ScreenChanged(screen) = event {
            let screen = screen.with_passages(&self.passages);
            if let State::Visited { edge, pointer, .. } = &mut self.state {
                *pointer = screen.nearest_inside(*pointer, *edge);
            }
            self.screen = screen;
            return vec![];
        }
        if let CaptureEvent::Crossed { edge, position } = event {
            if !self.linked.contains(&edge) || !matches!(self.state, State::Local) {
                return vec![release(None)];
            }
            self.last_turn = self.last_turn.wrapping_add(1);
            let turn = self.last_turn;
            self.state = State::Visiting { edge, turn };
            let mut outputs = vec![Output::Send(edge, Message::Enter { turn, position })];
            // Only a shortcut brings the mouse here now.
            if self.stay {
                outputs.push(Output::Send(edge, Message::Stay { on: true }));
            }
            return outputs;
        }
        if let CaptureEvent::Stay = event {
            self.stay = !self.stay;
            return match self.state {
                State::Visiting { edge, .. } => {
                    vec![Output::Send(edge, Message::Stay { on: self.stay })]
                }
                _ => vec![],
            };
        }
        let State::Visiting { edge, turn } = self.state else {
            // Leftovers from a visit that just ended.
            return vec![];
        };
        let feel = self.feels.iter().find(|(at, _)| *at == edge);
        let feel = feel.map(|(_, feel)| *feel).unwrap_or_default();
        let message = match event {
            CaptureEvent::Motion { dx, dy } => {
                let (dx, dy) = (dx * feel.speed, dy * feel.speed);
                return vec![Output::SendMotion(edge, Motion { turn, dx, dy })];
            }
            CaptureEvent::Button { button, pressed } => Message::Button { button, pressed },
            CaptureEvent::Key { key, pressed } => Message::Key {
                key: feel.swap.apply(key),
                pressed,
            },
            CaptureEvent::Scroll { x, y } if feel.invert_scroll => Message::Scroll {
                x: x.saturating_neg(),
                y: y.saturating_neg(),
            },
            CaptureEvent::Scroll { x, y } => Message::Scroll { x, y },
            CaptureEvent::Stopped => {
                self.state = State::Local;
                Message::Leave { turn }
            }
            CaptureEvent::Crossed { .. } | CaptureEvent::ScreenChanged(_) | CaptureEvent::Stay => {
                return vec![];
            }
        };
        vec![Output::Send(edge, message)]
    }

    fn received(&mut self, from: Edge, message: Message) -> Vec<Output> {
        match message {
            Message::Enter { turn, position } => self.entered(from, turn, position),
            Message::Leave { turn } if self.turn(from) == Some(turn) => self.go_local(),
            Message::Return { turn, position } => match self.state {
                State::Visiting { edge, turn: own } if edge == from && own == turn => {
                    self.state = State::Local;
                    vec![release(Some(self.screen.entry(edge, position)))]
                }
                _ => vec![],
            },
            Message::Button { button, pressed } => match &mut self.state {
                State::Visited { edge, buttons, .. } if *edge == from => {
                    if !hold(buttons, button, pressed) {
                        return vec![];
                    }
                    vec![Output::Device(DeviceCommand::Button { button, pressed })]
                }
                _ => vec![],
            },
            Message::Key { key, pressed } => match &mut self.state {
                State::Visited { edge, keys, .. } if *edge == from => {
                    if !hold(keys, key, pressed) {
                        return vec![];
                    }
                    vec![Output::Device(DeviceCommand::Key { key, pressed })]
                }
                _ => vec![],
            },
            Message::Stay { on } => {
                if let State::Visited { edge, stay, .. } = &mut self.state
                    && *edge == from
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

    fn entered(&mut self, from: Edge, turn: u32, position: f32) -> Vec<Output> {
        let refusal = Output::Send(from, Message::Leave { turn });
        match self.place() {
            // Both mice crossed at the same moment. Both stay at home.
            Place::Away(edge) if edge == from => {
                let mut outputs = self.go_local();
                outputs.push(refusal);
                return outputs;
            }
            Place::Away(_) => return vec![refusal],
            Place::Visited(edge) if edge != from => return vec![refusal],
            Place::Visited(_) | Place::Home => {}
        }
        let mut outputs = self.go_local();
        let pointer = self.screen.entry(from, position);
        self.state = State::Visited {
            edge: from,
            turn,
            pointer,
            buttons: vec![],
            keys: vec![],
            stay: false,
        };
        outputs.push(Output::Device(DeviceCommand::MoveTo(pointer)));
        outputs
    }

    fn moved(&mut self, from: Edge, motion: Motion) -> Vec<Output> {
        let State::Visited {
            edge,
            turn,
            pointer,
            buttons,
            stay,
            ..
        } = &mut self.state
        else {
            return vec![];
        };
        let sane = motion.dx.is_finite() && motion.dy.is_finite();
        if *edge != from || motion.turn != *turn || !sane {
            return vec![];
        }
        let target = Point {
            x: pointer.x + f64::from(motion.dx),
            y: pointer.y + f64::from(motion.dy),
        };
        // While dragging, the edge is a wall. A button must never be pressed on
        // one computer and released on the other.
        if !*stay
            && buttons.is_empty()
            && let Some(position) = self.screen.crossing(*pointer, target, from, MARGIN)
        {
            let turn = *turn;
            let mut outputs = self.go_local();
            outputs.push(Output::Send(from, Message::Return { turn, position }));
            return outputs;
        }
        *pointer = self.screen.nearest_inside(target, from);
        vec![Output::Device(DeviceCommand::MoveTo(*pointer))]
    }

    /// Number of the running visit from or to `peer`.
    fn turn(&self, peer: Edge) -> Option<u32> {
        match self.state {
            State::Visiting { edge, turn } | State::Visited { edge, turn, .. } if edge == peer => {
                Some(turn)
            }
            _ => None,
        }
    }

    /// Gives the mouse back to its own computer without telling the peer, and
    /// lets go of everything the peer held down here.
    fn go_local(&mut self) -> Vec<Output> {
        let State::Visited { buttons, keys, .. } = (match self.state {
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
        // Last pressed, first released, as fingers do with Ctrl+C.
        let keys = keys
            .into_iter()
            .rev()
            .map(|key| DeviceCommand::Key { key, pressed });
        buttons.chain(keys).map(Output::Device).collect()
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
    use crate::config::Swap;
    use crate::screen::Rect;

    fn engine(peers: &[Edge]) -> Engine {
        let monitor = Rect {
            x: 0,
            y: 0,
            width: 1000,
            height: 500,
        };
        let mut engine = Engine::new(Screen::new(vec![monitor]).unwrap());
        for edge in peers {
            engine.handle(Input::LinkUp(*edge));
        }
        engine
    }

    /// `a` has `b` on its right.
    fn pair() -> (Engine, Engine) {
        (engine(&[Edge::Right]), engine(&[Edge::Left]))
    }

    fn cross(edge: Edge) -> Input {
        let position = 0.5;
        Input::Capture(CaptureEvent::Crossed { edge, position })
    }

    fn motion(turn: u32, dx: f32) -> Input {
        Input::Motion(Edge::Left, Motion { turn, dx, dy: 0.0 })
    }

    fn button(pressed: bool) -> Input {
        let button = Button::Left;
        Input::Message(Edge::Left, Message::Button { button, pressed })
    }

    fn key(code: u16, pressed: bool) -> Input {
        let key = Key(code);
        Input::Message(Edge::Left, Message::Key { key, pressed })
    }

    fn enter(engine: &mut Engine, from: Edge, turn: u32) -> Vec<Output> {
        let position = 0.5;
        engine.handle(Input::Message(from, Message::Enter { turn, position }))
    }

    fn key_up(code: u16) -> Output {
        Output::Device(DeviceCommand::Key {
            key: Key(code),
            pressed: false,
        })
    }

    /// Delivers what one engine sends to the other, which knows the sender as
    /// `from`, and returns the rest.
    fn deliver(outputs: Vec<Output>, to: &mut Engine, from: Edge) -> Vec<Output> {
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
        let arrived = deliver(a.handle(cross(Edge::Right)), &mut b, Edge::Left);
        let entry = Point { x: 2.0, y: 249.5 };
        assert_eq!(arrived, [Output::Device(DeviceCommand::MoveTo(entry))]);
        assert_eq!(a.place(), Place::Away(Edge::Right));
        assert_eq!(b.place(), Place::Visited(Edge::Left));

        let push = |dx| Input::Capture(CaptureEvent::Motion { dx, dy: 0.0 });
        let moved = deliver(a.handle(push(100.0)), &mut b, Edge::Left);
        let point = Point { x: 102.0, y: 249.5 };
        assert_eq!(moved, [Output::Device(DeviceCommand::MoveTo(point))]);

        let back = deliver(a.handle(push(-200.0)), &mut b, Edge::Left);
        let home = deliver(back, &mut a, Edge::Right);
        let point = Point { x: 997.0, y: 249.5 };
        assert_eq!(home, [release(Some(point))]);
        assert_eq!((a.place(), b.place()), (Place::Home, Place::Home));
    }

    #[test]
    fn speed_and_scroll_direction_apply_over_there() {
        let mut a = engine(&[Edge::Right]);
        let (speed, invert_scroll) = (2.0, true);
        let feel = Feel {
            speed,
            invert_scroll,
            swap: Swap::AltMeta,
        };
        a.feels = vec![(Edge::Left, Feel::default()), (Edge::Right, feel)];
        a.handle(cross(Edge::Right));
        let moved = a.handle(Input::Capture(CaptureEvent::Motion { dx: 3.0, dy: -1.0 }));
        let expected = Motion {
            turn: 1,
            dx: 6.0,
            dy: -2.0,
        };
        assert_eq!(moved, [Output::SendMotion(Edge::Right, expected)]);
        let scrolled = a.handle(Input::Capture(CaptureEvent::Scroll { x: 0, y: 120 }));
        let expected = Message::Scroll { x: 0, y: -120 };
        assert_eq!(scrolled, [Output::Send(Edge::Right, expected)]);
        // Alt arrives as Meta and the other way round, the rest as it is.
        for (code, expected) in [(56, 125), (125, 56), (100, 100), (30, 30)] {
            let pressed = true;
            let key = Key(code);
            let typed = a.handle(Input::Capture(CaptureEvent::Key { key, pressed }));
            let key = Key(expected);
            let expected = Message::Key { key, pressed };
            assert_eq!(typed, [Output::Send(Edge::Right, expected)]);
        }
    }

    #[test]
    fn a_kept_mouse_does_not_come_back_through_the_edge() {
        let (mut a, mut b) = pair();
        let stay = || Input::Capture(CaptureEvent::Stay);
        let push = |dx| Input::Capture(CaptureEvent::Motion { dx, dy: 0.0 });
        deliver(a.handle(cross(Edge::Right)), &mut b, Edge::Left);
        deliver(a.handle(stay()), &mut b, Edge::Left);
        assert!(a.stays());
        deliver(a.handle(push(-200.0)), &mut b, Edge::Left);
        assert_eq!(b.place(), Place::Visited(Edge::Left));
        // Also after a shortcut has brought it home and there again.
        deliver(
            a.handle(Input::Capture(CaptureEvent::Stopped)),
            &mut b,
            Edge::Left,
        );
        deliver(a.handle(cross(Edge::Right)), &mut b, Edge::Left);
        deliver(a.handle(push(-200.0)), &mut b, Edge::Left);
        assert_eq!(b.place(), Place::Visited(Edge::Left));

        deliver(a.handle(stay()), &mut b, Edge::Left);
        assert!(!a.stays());
        let back = a.handle(push(-200.0));
        let back = back.into_iter().flat_map(|output| match output {
            Output::SendMotion(_, motion) => b.handle(Input::Motion(Edge::Left, motion)),
            _ => vec![],
        });
        deliver(back.collect(), &mut a, Edge::Right);
        assert_eq!((a.place(), b.place()), (Place::Home, Place::Home));
    }

    #[test]
    fn a_lost_link_frees_the_mouse() {
        let mut a = engine(&[Edge::Right, Edge::Top]);
        a.handle(cross(Edge::Right));
        assert!(a.handle(Input::LinkLost(Edge::Top)).is_empty());
        assert_eq!(a.handle(Input::LinkLost(Edge::Right)), [release(None)]);
        assert_eq!(a.handle(cross(Edge::Right)), [release(None)]);
    }

    #[test]
    fn a_lost_link_releases_everything_held() {
        let mut b = engine(&[Edge::Left]);
        enter(&mut b, Edge::Left, 1);
        for input in [button(true), key(29, true), key(46, true)] {
            assert_eq!(b.handle(input).len(), 1);
        }
        let up = DeviceCommand::Button {
            button: Button::Left,
            pressed: false,
        };
        let released = b.handle(Input::LinkLost(Edge::Left));
        assert_eq!(released, [Output::Device(up), key_up(46), key_up(29)]);
    }

    #[test]
    fn a_held_key_does_not_stay_behind() {
        let mut b = engine(&[Edge::Left]);
        enter(&mut b, Edge::Left, 1);
        // Released here, although it was pressed before the visit.
        assert!(b.handle(key(42, false)).is_empty());
        b.handle(key(42, true));
        assert!(b.handle(key(42, true)).is_empty());
        let left = b.handle(motion(1, -50.0));
        assert_eq!(left[0], key_up(42));
        assert!(matches!(left[1], Output::Send(_, Message::Return { .. })));
    }

    #[test]
    fn dragging_does_not_leave_the_screen() {
        let mut b = engine(&[Edge::Left]);
        enter(&mut b, Edge::Left, 1);
        b.handle(button(true));
        let wall = Point { x: 1.0, y: 249.5 };
        let moved = b.handle(motion(1, -50.0));
        assert_eq!(moved, [Output::Device(DeviceCommand::MoveTo(wall))]);
        b.handle(button(false));
        let left = b.handle(motion(1, -50.0));
        assert!(matches!(
            left[..],
            [Output::Send(Edge::Left, Message::Return { turn: 1, .. })]
        ));
    }

    #[test]
    fn late_datagrams_are_ignored() {
        let mut b = engine(&[Edge::Left]);
        assert!(b.handle(motion(1, 5.0)).is_empty());
        enter(&mut b, Edge::Left, 2);
        assert!(b.handle(motion(1, 5.0)).is_empty());
        assert!(b.handle(motion(2, f32::NAN)).is_empty());
        assert_eq!(b.handle(motion(2, 5.0)).len(), 1);
    }

    #[test]
    fn crossing_at_the_same_time_sends_both_home() {
        let (mut a, mut b) = pair();
        let (from_a, from_b) = (a.handle(cross(Edge::Right)), b.handle(cross(Edge::Left)));
        for (outputs, engine, from) in [(from_a, &mut b, Edge::Left), (from_b, &mut a, Edge::Right)]
        {
            let answer = deliver(outputs, engine, from);
            assert_eq!(answer[0], release(None));
            assert_eq!(engine.place(), Place::Home);
        }
    }

    #[test]
    fn the_emergency_key_ends_the_visit() {
        let mut a = engine(&[Edge::Right]);
        a.handle(cross(Edge::Right));
        let stopped = a.handle(Input::Capture(CaptureEvent::Stopped));
        let leave = Message::Leave { turn: 1 };
        assert_eq!(stopped, [Output::Send(Edge::Right, leave)]);
        assert_eq!(a.place(), Place::Home);
    }

    #[test]
    fn the_visited_mouse_cannot_start_a_visit() {
        let mut b = engine(&[Edge::Left]);
        enter(&mut b, Edge::Left, 1);
        assert_eq!(b.handle(cross(Edge::Left)), [release(None)]);
        assert_eq!(b.handle(motion(1, 5.0)).len(), 1);
    }

    #[test]
    fn a_third_computer_has_to_wait() {
        let refused = Output::Send(Edge::Top, Message::Leave { turn: 9 });
        let mut visited = engine(&[Edge::Left, Edge::Top]);
        enter(&mut visited, Edge::Left, 1);
        let mut away = engine(&[Edge::Left, Edge::Top]);
        away.handle(cross(Edge::Left));
        for mut engine in [visited, away] {
            let place = engine.place();
            assert_eq!(
                enter(&mut engine, Edge::Top, 9),
                std::slice::from_ref(&refused)
            );
            assert_eq!(engine.place(), place);
        }
    }

    #[test]
    fn only_the_visitor_may_type() {
        let mut b = engine(&[Edge::Left, Edge::Top]);
        enter(&mut b, Edge::Top, 1);
        assert!(b.handle(key(30, true)).is_empty());
        assert!(b.handle(button(true)).is_empty());
        assert!(b.handle(motion(1, 5.0)).is_empty());
    }
}
