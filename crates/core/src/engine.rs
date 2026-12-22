//! Decides which computer the mouse controls. Pure logic without input or
//! output, so every handover can be tested without real devices.

use crate::{
    device::{CaptureEvent, DeviceCommand},
    protocol::{Button, Edge, Message, Motion},
    screen::{MARGIN, Point, Screen},
};

#[derive(Debug)]
pub enum Input {
    Capture(CaptureEvent),
    Message(Message),
    Motion(Motion),
    LinkUp,
    LinkLost,
}

#[derive(Debug, PartialEq)]
pub enum Output {
    Send(Message),
    SendMotion(Motion),
    Device(DeviceCommand),
}

#[derive(Debug)]
enum State {
    /// The mouse controls its own computer.
    Local,
    /// The own mouse controls the peer.
    Visiting { turn: u32 },
    /// The peer's mouse controls this computer.
    Visited {
        turn: u32,
        edge: Edge,
        pointer: Point,
        held: Vec<Button>,
    },
}

pub struct Engine {
    /// The side on which the peer's screen lies.
    edge: Edge,
    screen: Screen,
    linked: bool,
    last_turn: u32,
    state: State,
}

impl Engine {
    pub fn new(edge: Edge, screen: Screen) -> Self {
        Self {
            edge,
            screen,
            linked: false,
            last_turn: 0,
            state: State::Local,
        }
    }

    /// Whether the own mouse currently controls the peer.
    pub fn is_visiting(&self) -> bool {
        matches!(self.state, State::Visiting { .. })
    }

    pub fn handle(&mut self, input: Input) -> Vec<Output> {
        match input {
            Input::Capture(event) => self.captured(event),
            Input::Message(message) => self.received(message),
            Input::Motion(motion) => self.moved(motion),
            Input::LinkUp => {
                self.linked = true;
                vec![]
            }
            Input::LinkLost => {
                self.linked = false;
                self.go_local()
            }
        }
    }

    fn captured(&mut self, event: CaptureEvent) -> Vec<Output> {
        if let CaptureEvent::ScreenChanged(screen) = event {
            if let State::Visited { edge, pointer, .. } = &mut self.state {
                *pointer = screen.nearest_inside(*pointer, *edge);
            }
            self.screen = screen;
            return vec![];
        }
        if let CaptureEvent::Crossed { position } = event {
            if !self.linked || !matches!(self.state, State::Local) {
                return vec![release(None)];
            }
            self.last_turn = self.last_turn.wrapping_add(1);
            let turn = self.last_turn;
            self.state = State::Visiting { turn };
            return vec![Output::Send(Message::Enter {
                turn,
                edge: self.edge.opposite(),
                position,
            })];
        }
        let State::Visiting { turn } = self.state else {
            // Leftovers from a visit that just ended.
            return vec![];
        };
        vec![match event {
            CaptureEvent::Motion { dx, dy } => Output::SendMotion(Motion { turn, dx, dy }),
            CaptureEvent::Button { button, pressed } => {
                Output::Send(Message::Button { button, pressed })
            }
            CaptureEvent::Scroll { x, y } => Output::Send(Message::Scroll { x, y }),
            CaptureEvent::Stopped => {
                self.state = State::Local;
                Output::Send(Message::Leave { turn })
            }
            CaptureEvent::Crossed { .. } | CaptureEvent::ScreenChanged(_) => return vec![],
        }]
    }

    fn received(&mut self, message: Message) -> Vec<Output> {
        match message {
            Message::Enter {
                turn,
                edge,
                position,
            } => {
                let mut outputs = self.go_local();
                if !outputs.is_empty() && outputs.contains(&release(None)) {
                    // Both mice crossed at the same moment. Both stay at home.
                    outputs.push(Output::Send(Message::Leave { turn }));
                    return outputs;
                }
                let pointer = self.screen.entry(edge, position);
                self.state = State::Visited {
                    turn,
                    edge,
                    pointer,
                    held: vec![],
                };
                outputs.push(Output::Device(DeviceCommand::MoveTo(pointer)));
                outputs
            }
            Message::Leave { turn } if self.turn() == Some(turn) => self.go_local(),
            Message::Return { turn, position } => match self.state {
                State::Visiting { turn: own } if own == turn => {
                    self.state = State::Local;
                    vec![release(Some(self.screen.entry(self.edge, position)))]
                }
                _ => vec![],
            },
            Message::Button { button, pressed } => {
                let State::Visited { held, .. } = &mut self.state else {
                    return vec![];
                };
                held.retain(|b| *b != button);
                if pressed {
                    held.push(button);
                }
                vec![Output::Device(DeviceCommand::Button { button, pressed })]
            }
            Message::Scroll { x, y } if matches!(self.state, State::Visited { .. }) => {
                vec![Output::Device(DeviceCommand::Scroll { x, y })]
            }
            _ => vec![],
        }
    }

    fn moved(&mut self, motion: Motion) -> Vec<Output> {
        let State::Visited {
            turn,
            edge,
            pointer,
            held,
        } = &mut self.state
        else {
            return vec![];
        };
        if motion.turn != *turn || !motion.dx.is_finite() || !motion.dy.is_finite() {
            return vec![];
        }
        let target = Point {
            x: pointer.x + f64::from(motion.dx),
            y: pointer.y + f64::from(motion.dy),
        };
        // While dragging, the edge is a wall. A button must never be pressed on
        // one computer and released on the other.
        if held.is_empty()
            && let Some(position) = self.screen.crossing(*pointer, target, *edge, MARGIN)
        {
            let turn = *turn;
            self.state = State::Local;
            return vec![Output::Send(Message::Return { turn, position })];
        }
        *pointer = self.screen.nearest_inside(target, *edge);
        vec![Output::Device(DeviceCommand::MoveTo(*pointer))]
    }

    fn turn(&self) -> Option<u32> {
        match self.state {
            State::Local => None,
            State::Visiting { turn } | State::Visited { turn, .. } => Some(turn),
        }
    }

    /// Gives the mouse back to its own computer without telling the peer.
    fn go_local(&mut self) -> Vec<Output> {
        match std::mem::replace(&mut self.state, State::Local) {
            State::Local => vec![],
            State::Visiting { .. } => vec![release(None)],
            State::Visited { held, .. } => held
                .into_iter()
                .map(|button| {
                    Output::Device(DeviceCommand::Button {
                        button,
                        pressed: false,
                    })
                })
                .collect(),
        }
    }
}

fn release(at: Option<Point>) -> Output {
    Output::Device(DeviceCommand::Release { at })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::Rect;

    fn engine(edge: Edge) -> Engine {
        let monitor = Rect {
            x: 0,
            y: 0,
            width: 1000,
            height: 500,
        };
        let mut engine = Engine::new(edge, Screen::new(vec![monitor]).unwrap());
        engine.handle(Input::LinkUp);
        engine
    }

    fn cross() -> Input {
        Input::Capture(CaptureEvent::Crossed { position: 0.5 })
    }

    fn motion(turn: u32, dx: f32) -> Input {
        Input::Motion(Motion { turn, dx, dy: 0.0 })
    }

    fn button(pressed: bool) -> Input {
        Input::Message(Message::Button {
            button: Button::Left,
            pressed,
        })
    }

    /// Delivers what one engine sends to the other and returns the rest.
    fn deliver(outputs: Vec<Output>, to: &mut Engine) -> Vec<Output> {
        outputs
            .into_iter()
            .flat_map(|output| match output {
                Output::Send(message) => to.handle(Input::Message(message)),
                Output::SendMotion(motion) => to.handle(Input::Motion(motion)),
                Output::Device(command) => panic!("unexpected {command:?}"),
            })
            .collect()
    }

    #[test]
    fn a_visit_there_and_back() {
        let (mut a, mut b) = (engine(Edge::Right), engine(Edge::Left));
        let arrived = deliver(a.handle(cross()), &mut b);
        let entry = Point { x: 2.0, y: 249.5 };
        assert_eq!(arrived, [Output::Device(DeviceCommand::MoveTo(entry))]);

        let push = |dx| Input::Capture(CaptureEvent::Motion { dx, dy: 0.0 });
        let moved = deliver(a.handle(push(100.0)), &mut b);
        let point = Point { x: 102.0, y: 249.5 };
        assert_eq!(moved, [Output::Device(DeviceCommand::MoveTo(point))]);

        let back = deliver(a.handle(push(-200.0)), &mut b);
        let home = deliver(back, &mut a);
        let point = Point { x: 997.0, y: 249.5 };
        assert_eq!(home, [release(Some(point))]);
        assert!(matches!(a.state, State::Local));
        assert!(matches!(b.state, State::Local));
    }

    #[test]
    fn a_lost_link_frees_the_mouse() {
        let mut a = engine(Edge::Right);
        a.handle(cross());
        assert_eq!(a.handle(Input::LinkLost), [release(None)]);
        assert_eq!(a.handle(cross()), [release(None)]);
    }

    #[test]
    fn a_lost_link_releases_held_buttons() {
        let mut b = engine(Edge::Left);
        enter(&mut b, 1);
        b.handle(button(true));
        let up = DeviceCommand::Button {
            button: Button::Left,
            pressed: false,
        };
        assert_eq!(b.handle(Input::LinkLost), [Output::Device(up)]);
    }

    fn enter(engine: &mut Engine, turn: u32) -> Vec<Output> {
        engine.handle(Input::Message(Message::Enter {
            turn,
            edge: Edge::Left,
            position: 0.5,
        }))
    }

    #[test]
    fn dragging_does_not_leave_the_screen() {
        let mut b = engine(Edge::Left);
        enter(&mut b, 1);
        b.handle(button(true));
        let wall = Point { x: 1.0, y: 249.5 };
        let moved = b.handle(motion(1, -50.0));
        assert_eq!(moved, [Output::Device(DeviceCommand::MoveTo(wall))]);
        b.handle(button(false));
        let left = b.handle(motion(1, -50.0));
        assert!(matches!(
            left[..],
            [Output::Send(Message::Return { turn: 1, .. })]
        ));
    }

    #[test]
    fn late_datagrams_are_ignored() {
        let mut b = engine(Edge::Left);
        assert!(b.handle(motion(1, 5.0)).is_empty());
        enter(&mut b, 2);
        assert!(b.handle(motion(1, 5.0)).is_empty());
        assert!(b.handle(motion(2, f32::NAN)).is_empty());
        assert_eq!(b.handle(motion(2, 5.0)).len(), 1);
    }

    #[test]
    fn crossing_at_the_same_time_sends_both_home() {
        let (mut a, mut b) = (engine(Edge::Right), engine(Edge::Left));
        let (from_a, from_b) = (a.handle(cross()), b.handle(cross()));
        for (outputs, engine) in [(from_a, &mut b), (from_b, &mut a)] {
            let answer = deliver(outputs, engine);
            assert_eq!(answer[0], release(None));
            assert!(matches!(engine.state, State::Local));
        }
    }

    #[test]
    fn the_emergency_key_ends_the_visit() {
        let mut a = engine(Edge::Right);
        a.handle(cross());
        let stopped = a.handle(Input::Capture(CaptureEvent::Stopped));
        assert_eq!(stopped, [Output::Send(Message::Leave { turn: 1 })]);
        assert!(matches!(a.state, State::Local));
    }

    #[test]
    fn the_visited_mouse_cannot_start_a_visit() {
        let mut b = engine(Edge::Left);
        enter(&mut b, 1);
        assert_eq!(b.handle(cross()), [release(None)]);
        assert_eq!(b.handle(motion(1, 5.0)).len(), 1);
    }
}
