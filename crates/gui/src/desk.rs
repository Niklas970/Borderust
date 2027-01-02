//! Draws all screens the way they stand on the desk, with the pointer on the
//! one it controls. Every screen can be dragged to another place.

use borderust_core::{
    config::Config,
    engine::Place,
    plan::{Placed, Plan, Way, Who},
    protocol::Edge,
    screen::{self, Rect, Side},
    share::{LinkState, Overview},
    tr,
};
use iced::{
    Element, Event, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, Vector, alignment,
    keyboard::{self, key::Named},
    mouse,
    widget::{
        Action,
        canvas::{self, Canvas, Path, Stroke, Text},
        text::Alignment,
    },
};

use crate::{
    style::{self, BOLD},
    window::Message,
};

/// Around all screens.
const MARGIN: f32 = 6.0;
/// Between the screens of two computers, on each side.
const GAP: f32 = 7.0;
/// Between two screens of the same one.
const SEAM: f32 = 1.5;
/// A click does not move anything.
const THRESHOLD: f32 = 4.0;
/// Stands for the screens of a computer that has never been connected.
const UNKNOWN: Rect = Rect {
    x: 0,
    y: 0,
    width: 1920,
    height: 1080,
};

pub struct Desk<'a> {
    pub overview: &'a Overview,
    pub config: &'a Config,
}

/// How a computer is drawn.
struct Look<'a> {
    name: String,
    lit: bool,
    pointer: bool,
    monitors: &'a [Rect],
}

/// Turns places on the desk into places in the window.
#[derive(Debug, Clone, Copy)]
struct View {
    scale: f32,
    origin: Vector,
}

/// What is being dragged.
#[derive(Debug, Clone)]
struct Drag {
    screens: Vec<Placed>,
    /// The desk without them.
    rest: Plan,
    /// From where it was grabbed to its middle, on the desk.
    grip: Vector,
    from: Point,
    to: Point,
}

#[derive(Debug, Default)]
pub struct State {
    drag: Option<Drag>,
    shift: bool,
}

fn bounds(areas: impl IntoIterator<Item = Rect>) -> Rectangle {
    let areas = areas.into_iter().map(|r| {
        let at = Point::new(r.x as f32, r.y as f32);
        Rectangle::new(at, Size::new(r.width as f32, r.height as f32))
    });
    areas.reduce(|a, b| a.union(&b)).unwrap_or_default()
}

impl View {
    /// Shows all of `desk` in the middle of `area`.
    fn new(desk: Rectangle, area: Size) -> Self {
        let room = |space: f32| (space - 2.0 * MARGIN).max(1.0);
        let scale =
            (room(area.width) / desk.width.max(1.0)).min(room(area.height) / desk.height.max(1.0));
        let middle = Point::new(area.width / 2.0, area.height / 2.0);
        let origin = middle - Point::ORIGIN - (desk.center() - Point::ORIGIN) * scale;
        Self { scale, origin }
    }

    fn area(&self, rect: &Rect) -> Rectangle {
        let at = Vector::new(rect.x as f32, rect.y as f32) * self.scale + self.origin;
        let size = Size::new(rect.width as f32, rect.height as f32) * self.scale;
        Rectangle::new(Point::ORIGIN + at, size)
    }

    fn on_desk(&self, point: Point) -> Point {
        Point::ORIGIN + (point - Point::ORIGIN - self.origin) * (1.0 / self.scale)
    }
}

/// The plan together with the computers that never told about their screens.
fn complete(overview: &Overview, config: &Config) -> Plan {
    let mut plan = config.plan.clone();
    if !plan.knows(None) {
        plan.place(None, &overview.monitors, Edge::Right, None);
    }
    for computer in overview.computers.iter().filter(|c| !c.phone) {
        let who = Some(computer.fingerprint);
        if !plan.knows(who) {
            let monitors = match &computer.monitors[..] {
                [] => &[UNKNOWN],
                known => known,
            };
            plan.place(who, monitors, computer.edge, None);
        }
    }
    plan
}

impl<'a> Desk<'a> {
    pub fn view(self) -> Element<'a, Message> {
        Canvas::new(self)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn plan(&self) -> Plan {
        complete(self.overview, self.config)
    }

    fn look(&self, who: Who) -> Look<'a> {
        let place = self.overview.place;
        let Some(who) = who else {
            return Look {
                name: tr!("Dieser Rechner", "This computer"),
                lit: true,
                pointer: !matches!(place, Place::Away(_)),
                monitors: &self.overview.monitors,
            };
        };
        let mut computers = self.overview.computers.iter();
        let computer = computers.find(|c| c.fingerprint == who);
        Look {
            name: computer.map(|c| c.name.clone()).unwrap_or_default(),
            lit: computer.is_some_and(|c| c.state == LinkState::Linked),
            pointer: place == Place::Away(who),
            monitors: computer.map_or(&[], |c| &c.monitors),
        }
    }

    fn is_linked(&self, who: Who) -> bool {
        self.look(who).lit
    }

    fn draw_screens<'p>(
        &self,
        frame: &mut canvas::Frame,
        view: View,
        screens: impl Iterator<Item = &'p Placed> + Clone,
    ) {
        for screen in screens.clone() {
            let look = self.look(screen.who);
            let area = inset(screen, screens.clone(), view);
            let size = |s: &&Placed| i64::from(s.monitor.width) * i64::from(s.monitor.height);
            // The largest one has the pointer.
            let own = screens.clone().filter(|s| s.who == screen.who);
            let main = own.min_by_key(|s| (-size(s), s.monitor.x, s.monitor.y));
            let number = look.monitors.iter().position(|m| *m == screen.monitor);
            look.draw(
                frame,
                area,
                &screen.monitor,
                number.filter(|_| look.monitors.len() > 1),
                main == Some(screen),
            );
        }
    }

    /// The ways that work, once for both directions.
    fn draw_ways(&self, frame: &mut canvas::Frame, view: View, plan: &Plan) {
        let place = self.overview.place;
        for way in plan.ways() {
            let is_first = way.from < way.to;
            if !is_first || !self.is_linked(way.from) || !self.is_linked(way.to) {
                continue;
            }
            // Nobody knows what goes on between two others.
            let used = way.from.is_none()
                && way
                    .to
                    .is_some_and(|who| place == Place::Away(who) || place == Place::Visited(who));
            if let Some(bar) = bar(plan, &way, view) {
                draw_way(frame, bar, used);
            }
        }
    }
}

/// The screen on the window, with some distance to its neighbours.
fn inset<'p>(
    screen: &Placed,
    all: impl Iterator<Item = &'p Placed> + Clone,
    view: View,
) -> Rectangle {
    let (area, own) = (view.area(&screen.area()), screen.area());
    let gap = |edge| {
        let mut neighbours = all
            .clone()
            .filter(|other| screen::is_inner(&[other.area()], edge, &own) && *other != screen);
        let gap = if neighbours.any(|other| other.who != screen.who) {
            GAP
        } else {
            SEAM
        };
        gap.min(area.width / 4.0).min(area.height / 4.0)
    };
    let (left, top) = (gap(Edge::Left), gap(Edge::Top));
    Rectangle {
        x: area.x + left,
        y: area.y + top,
        width: area.width - left - gap(Edge::Right),
        height: area.height - top - gap(Edge::Bottom),
    }
}

/// The bar on the line where both screens of a way touch.
fn bar(plan: &Plan, way: &Way, view: View) -> Option<Rectangle> {
    const THICK: f32 = 4.0;
    let part = |who, side: &Side| {
        let screen = plan
            .screens()
            .find(|s| s.who == who && s.monitor == side.monitor)?;
        let area = view.area(&screen.area());
        let at = |pixel: i32, start: i32| (pixel - start) as f32 * view.scale;
        let (x, y) = (side.monitor.x, side.monitor.y);
        Some(match side.edge {
            Edge::Left | Edge::Right => (
                area.y + at(side.first, y),
                area.y + at(side.last + 1, y),
                area,
            ),
            Edge::Top | Edge::Bottom => (
                area.x + at(side.first, x),
                area.x + at(side.last + 1, x),
                area,
            ),
        })
    };
    let (from, to, area) = part(way.from, &way.exit)?;
    let (other_from, other_to, _) = part(way.to, &way.entrance)?;
    // Where both lead over, or at least where one does.
    let (start, end) = (from.max(other_from), to.min(other_to));
    let (start, end) = (start + SEAM, end - SEAM);
    let length = (end - start).max(THICK);
    let half = THICK / 2.0;
    let at = match way.exit.edge {
        Edge::Left => Point::new(area.x - half, start),
        Edge::Right => Point::new(area.x + area.width - half, start),
        Edge::Top => Point::new(start, area.y - half),
        Edge::Bottom => Point::new(start, area.y + area.height - half),
    };
    let size = match way.exit.edge {
        Edge::Left | Edge::Right => Size::new(THICK, length),
        Edge::Top | Edge::Bottom => Size::new(length, THICK),
    };
    Some(Rectangle::new(at, size))
}

impl Drag {
    fn is_moving(&self) -> bool {
        self.from.distance(self.to) >= THRESHOLD
    }

    fn size(&self) -> Rectangle {
        bounds(self.screens.iter().map(Placed::area))
    }

    /// Leaves room for what is being dragged on every side. Stays the same
    /// during the whole movement.
    fn view(&self, area: Size) -> View {
        let size = self.size();
        let desk = bounds(self.rest.screens().map(Placed::area));
        let desk = Rectangle {
            x: desk.x - size.width,
            y: desk.y - size.height,
            width: desk.width + 2.0 * size.width,
            height: desk.height + 2.0 * size.height,
        };
        View::new(desk, area)
    }

    /// Where its middle is on the desk.
    fn middle(&self, view: View) -> Point {
        view.on_desk(self.to) + self.grip
    }

    /// The desk if it is dropped now.
    fn dropped(&self, area: Size) -> Plan {
        let middle = self.middle(self.view(area));
        let wish = screen::Point {
            x: middle.x.into(),
            y: middle.y.into(),
        };
        self.rest.put(self.screens.clone(), wish, |_, _| true)
    }

    fn holds(&self, screen: &Placed) -> bool {
        let mut own = self.screens.iter();
        own.any(|s| s.who == screen.who && s.monitor == screen.monitor)
    }
}

impl canvas::Program<Message> for Desk<'_> {
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &Event,
        area: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(keys)) => {
                state.shift = keys.shift();
                None
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(Named::Escape),
                ..
            }) => {
                state.drag.take()?;
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let at = cursor.position_in(area)?;
                let plan = self.plan();
                let view = View::new(bounds(plan.screens().map(Placed::area)), area.size());
                let hit = plan.screens().find(|s| view.area(&s.area()).contains(at))?;
                let taken = |s: &Placed| s.who == hit.who && (state.shift || s == hit);
                let screens: Vec<_> = plan.screens().filter(|s| taken(s)).cloned().collect();
                if screens.len() == plan.screens().count() {
                    return None;
                }
                let middle = bounds(screens.iter().map(Placed::area)).center();
                state.drag = Some(Drag {
                    grip: middle - view.on_desk(at),
                    rest: plan.lift(taken),
                    screens,
                    from: at,
                    to: at,
                });
                Some(Action::capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let drag = state.drag.as_mut()?;
                drag.to = cursor.position_from(area.position())?;
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let drag = state.drag.take()?;
                if !drag.is_moving() {
                    return Some(Action::request_redraw());
                }
                let plan = drag.dropped(area.size());
                Some(Action::publish(Message::Arrange(plan)).and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &State,
        renderer: &Renderer,
        _: &Theme,
        area: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, area.size());
        // The software renderer only repaints what lies inside the old shapes
        // and misses their blurred outermost pixels. This shape covers them.
        frame.fill_rectangle(Point::ORIGIN, area.size(), style::colors().background);
        let Some(drag) = state.drag.as_ref().filter(|drag| drag.is_moving()) else {
            let plan = self.plan();
            let view = View::new(bounds(plan.screens().map(Placed::area)), area.size());
            self.draw_screens(&mut frame, view, plan.screens());
            self.draw_ways(&mut frame, view, &plan);
            return vec![frame.into_geometry()];
        };
        // The others already make room, and a frame shows where it will land.
        let plan = drag.dropped(area.size());
        let view = drag.view(area.size());
        // What was pushed away on the left moves everything else to the right.
        let others = |plan: &Plan| {
            let mut others = plan.screens().filter(|s| !drag.holds(s));
            others.next().map(|s| (s.x, s.y))
        };
        let view = match (others(&drag.rest), others(&plan)) {
            (Some(before), Some(now)) => View {
                origin: view.origin
                    + Vector::new((before.0 - now.0) as f32, (before.1 - now.1) as f32)
                        * view.scale,
                ..view
            },
            _ => view,
        };
        let others = plan.screens().filter(|s| !drag.holds(s));
        self.draw_screens(&mut frame, view, others);
        for screen in plan.screens().filter(|s| drag.holds(s)) {
            draw_target(&mut frame, inset(screen, plan.screens(), view));
        }
        let still = drag.view(area.size());
        let shift = drag.middle(still) - drag.size().center();
        let floating = View {
            origin: still.origin + shift * still.scale,
            ..still
        };
        self.draw_screens(&mut frame, floating, drag.screens.iter());
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &State,
        area: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.drag.is_some() {
            return mouse::Interaction::Grabbing;
        }
        let Some(at) = cursor.position_in(area) else {
            return mouse::Interaction::default();
        };
        let plan = self.plan();
        let view = View::new(bounds(plan.screens().map(Placed::area)), area.size());
        let mut areas = plan.screens().map(|s| view.area(&s.area()));
        if plan.screens().count() > 1 && areas.any(|a| a.contains(at)) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::default()
        }
    }
}

impl Look<'_> {
    fn draw(
        &self,
        frame: &mut canvas::Frame,
        area: Rectangle,
        monitor: &Rect,
        number: Option<usize>,
        main: bool,
    ) {
        let c = style::colors();
        let line = match (self.lit, self.pointer) {
            (true, true) => c.signal,
            (true, false) => c.muted,
            (false, _) => c.border,
        };
        let (at, size) = (area.position(), area.size());
        draw_monitor(frame, area, line, self.lit);
        if let Some(number) = number.filter(|_| size.height > 40.0) {
            frame.fill_text(Text {
                content: format!("{}", number + 1),
                position: at + Vector::new(8.0, 6.0),
                color: c.muted,
                size: Pixels(11.0),
                ..Text::default()
            });
        }
        if self.lit && size.width > 90.0 && size.height > 84.0 {
            frame.fill_text(Text {
                content: format!("{} × {}", monitor.width, monitor.height),
                position: at + Vector::new(size.width / 2.0, size.height - 8.0),
                color: c.muted,
                size: Pixels(11.0),
                align_x: Alignment::Center,
                align_y: alignment::Vertical::Bottom,
                ..Text::default()
            });
        }
        if size.width < 48.0 || size.height < 26.0 {
            return;
        }
        let middle = area.center();
        let letters = (size.height / 9.0).clamp(11.0, 20.0);
        let pointer = self.pointer && main;
        let above = if pointer { letters } else { 0.0 };
        frame.fill_text(Text {
            content: shorten(&self.name, size.width, letters),
            position: Point::new(middle.x, middle.y - above),
            color: if self.lit { c.text } else { c.muted },
            size: Pixels(letters),
            font: BOLD,
            align_x: Alignment::Center,
            align_y: alignment::Vertical::Center,
            ..Text::default()
        });
        if pointer {
            draw_pointer(frame, Point::new(middle.x - 6.0, middle.y));
        }
    }
}

fn draw_monitor(frame: &mut canvas::Frame, area: Rectangle, line: iced::Color, lit: bool) {
    let c = style::colors();
    let shape = Path::rounded_rectangle(area.position(), area.size(), 5.0.into());
    frame.fill(&shape, if lit { c.well } else { c.card });
    let stroke = Stroke::default().with_color(line).with_width(2.0);
    frame.stroke(&shape, stroke);
}

fn fill_bar(frame: &mut canvas::Frame, bar: Rectangle, color: iced::Color) {
    let round = bar.width.min(bar.height) / 2.0;
    let shape = Path::rounded_rectangle(bar.position(), bar.size(), round.into());
    frame.fill(&shape, color);
}

/// Shows where a dragged screen will land.
fn draw_target(frame: &mut canvas::Frame, area: Rectangle) {
    let c = style::colors();
    let shape = Path::rounded_rectangle(area.position(), area.size(), 5.0.into());
    frame.fill(&shape, c.accent.scale_alpha(0.2));
    let stroke = Stroke::default().with_color(c.accent).with_width(2.0);
    frame.stroke(&shape, stroke);
}

/// A line over which the mouse can go. It glows while the mouse is over there,
/// or came from there.
fn draw_way(frame: &mut canvas::Frame, bar: Rectangle, used: bool) {
    const GLOW: [(f32, f32); 3] = [(6.0, 0.1), (4.0, 0.15), (2.0, 0.25)];
    let c = style::colors();
    if used {
        for (wider, alpha) in GLOW {
            fill_bar(frame, bar.expand(wider), c.accent.scale_alpha(alpha));
        }
        fill_bar(frame, bar, c.accent);
    } else {
        fill_bar(frame, bar, c.signal.scale_alpha(0.6));
    }
}

/// Cuts the name to about what fits into `width`.
fn shorten(name: &str, width: f32, letters: f32) -> String {
    /// Compared to the height.
    const LETTER: f32 = 2.0 / 3.0;
    const FREE: f32 = 12.0;
    let longest = (((width - FREE) / (LETTER * letters)) as usize).max(4);
    if name.chars().count() <= longest {
        return name.to_owned();
    }
    let start: String = name.chars().take(longest - 1).collect();
    format!("{start}…")
}

/// The usual arrow, its tip at `tip`.
fn draw_pointer(frame: &mut canvas::Frame, tip: Point) {
    const SCALE: f32 = 0.8;
    let arrow = Path::new(|path| {
        path.move_to(tip);
        for (x, y) in [
            (0.0, 27.0),
            (6.2, 21.2),
            (10.4, 31.0),
            (15.0, 29.0),
            (10.8, 19.4),
            (19.4, 19.4),
        ] {
            path.line_to(tip + Vector::new(x, y) * SCALE);
        }
        path.close();
    });
    frame.fill(&arrow, style::colors().accent);
}

#[cfg(test)]
mod tests {
    use borderust_core::{
        identity::{Fingerprint, Identity},
        share::Computer,
    };
    use iced::widget::canvas::Program;

    use super::*;

    const AREA: Rectangle = Rectangle {
        x: 0.0,
        y: 0.0,
        width: 480.0,
        height: 260.0,
    };

    fn monitor(x: i32, width: i32, height: i32) -> Rect {
        Rect {
            x,
            y: 0,
            width,
            height,
        }
    }

    fn overview(who: Fingerprint) -> Overview {
        Overview {
            monitors: vec![monitor(0, 1920, 1080), monitor(1920, 1920, 1080)],
            place: Place::Home,
            typing: None,
            stay: false,
            computers: vec![Computer {
                fingerprint: who,
                name: "b".into(),
                edge: Edge::Right,
                state: LinkState::Linked,
                monitors: vec![monitor(0, 1920, 1080)],
                latency: None,
                can_wake: false,
                transfer: None,
                version: None,
                phone: false,
            }],
        }
    }

    /// Drags what is at `from` to `to`, both as parts of the area.
    fn drag(desk: &Desk, state: &mut State, from: Point, to: Point) -> Option<Plan> {
        let mut send = |event, at| {
            let cursor = mouse::Cursor::Available(at);
            desk.update(state, &Event::Mouse(event), AREA, cursor)
        };
        let button = mouse::Button::Left;
        send(mouse::Event::ButtonPressed(button), from);
        send(mouse::Event::CursorMoved { position: to }, to);
        let action = send(mouse::Event::ButtonReleased(button), to)?;
        match action.into_inner().0 {
            Some(Message::Arrange(plan)) => Some(plan),
            _ => None,
        }
    }

    fn order(plan: &Plan) -> Vec<(Who, i32)> {
        let mut screens: Vec<_> = plan.screens().collect();
        screens.sort_by_key(|s| s.x);
        screens.iter().map(|s| (s.who, s.monitor.x)).collect()
    }

    #[test]
    fn a_screen_goes_between_two_others() {
        let who = Identity::generate().unwrap().fingerprint();
        let (overview, config) = (overview(who), Config::default());
        let desk = Desk {
            overview: &overview,
            config: &config,
        };
        assert_eq!(
            order(&desk.plan()),
            [(None, 0), (None, 1920), (Some(who), 0)]
        );
        let mut state = State::default();
        let y = AREA.height / 2.0;
        let (last, middle) = (Point::new(400.0, y), Point::new(240.0, y));
        let plan = drag(&desk, &mut state, last, middle).unwrap();
        let between = [(None, 0), (Some(who), 0), (None, 1920)];
        assert_eq!(order(&plan), between);

        // A click changes nothing, and with Shift both own screens move.
        assert_eq!(drag(&desk, &mut state, last, last), None);
        state.shift = true;
        let first = Point::new(80.0, y);
        let plan = drag(&desk, &mut state, first, Point::new(470.0, y)).unwrap();
        let after = [(Some(who), 0), (None, 0), (None, 1920)];
        assert_eq!(order(&plan), after);
    }

    #[test]
    fn everything_fits_without_overlap() {
        let who = Identity::generate().unwrap().fingerprint();
        let (overview, config) = (overview(who), Config::default());
        let plan = complete(&overview, &config);
        let view = View::new(bounds(plan.screens().map(Placed::area)), AREA.size());
        let areas = plan.screens().map(|s| inset(s, plan.screens(), view));
        let areas: Vec<_> = areas.collect();
        for (i, area) in areas.iter().enumerate() {
            assert!(area.is_within(&AREA), "{area:?}");
            for other in &areas[..i] {
                assert!(area.intersection(other).is_none());
            }
        }
        let ways = plan.ways();
        let bar = bar(&plan, &ways[0], view).unwrap();
        assert!(areas.iter().all(|a| a.intersection(&bar).is_none()));
    }

    #[test]
    fn long_names_fit() {
        assert_eq!(shorten("wohnzimmer", 160.0, 12.0), "wohnzimmer");
        let short = shorten("ein-sehr-langer-rechnername", 156.0, 12.0);
        assert_eq!(short.chars().count(), 18);
        assert!(short.ends_with('…'));
    }
}
