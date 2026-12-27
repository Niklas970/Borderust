//! Draws all screens the way they stand on the desk, with the pointer on the
//! one it controls. Other computers can be dragged to another side.

use borderust_core::{
    config::Config,
    engine::Place,
    identity::Fingerprint,
    protocol::Edge,
    screen::{Passage, Rect},
    session::Command,
    share::{LinkState, Overview},
    tr,
};
use iced::{
    Element, Event, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, Vector, alignment,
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

/// Between two computers.
const GAP: f32 = 22.0;
/// Around all of them.
const MARGIN: f32 = 6.0;
/// Stands for the screens of a computer that is not connected.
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

/// One computer with all its screens.
#[derive(Debug, Clone)]
struct Group<'a> {
    /// Missing for this computer.
    who: Option<(Fingerprint, Edge)>,
    name: String,
    monitors: &'a [Rect],
    lit: bool,
    pointer: bool,
    area: Rectangle,
    scale: f32,
}

/// The computer that is being dragged.
#[derive(Debug, Clone, Copy)]
pub struct Drag {
    who: Fingerprint,
    from: Point,
    to: Point,
}

fn bounds(monitors: &[Rect]) -> Rectangle {
    let left = monitors.iter().map(|m| m.x).min().unwrap_or(0);
    let top = monitors.iter().map(|m| m.y).min().unwrap_or(0);
    let right = monitors.iter().map(|m| m.x + m.width).max();
    let bottom = monitors.iter().map(|m| m.y + m.height).max();
    Rectangle {
        x: left as f32,
        y: top as f32,
        width: (right.unwrap_or(1) - left) as f32,
        height: (bottom.unwrap_or(1) - top) as f32,
    }
}

fn known(monitors: &[Rect]) -> &[Rect] {
    if monitors.is_empty() {
        &[UNKNOWN]
    } else {
        monitors
    }
}

/// The side of `own` that is closest to `point`.
fn side(own: Rectangle, point: Point) -> Edge {
    let away = point - own.center();
    let (x, y) = (away.x / own.width, away.y / own.height);
    match (x.abs() > y.abs(), x > 0.0, y > 0.0) {
        (true, true, _) => Edge::Right,
        (true, false, _) => Edge::Left,
        (false, _, true) => Edge::Bottom,
        (false, _, false) => Edge::Top,
    }
}

impl<'a> Desk<'a> {
    pub fn view(self) -> Element<'a, Message> {
        Canvas::new(self)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// This computer first.
    fn groups(&self, area: Size) -> Vec<Group<'a>> {
        let overview = self.overview;
        let own_size = bounds(known(&overview.monitors)).size();
        let size = |edge| {
            let peer = overview.computers.iter().find(|c| c.edge == edge);
            peer.map(|c| bounds(known(&c.monitors)).size())
        };
        let [left, right, top, bottom] =
            [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom].map(size);
        // How far everything reaches from the middle of the own screens, in
        // their pixels.
        let half = own_size * 0.5;
        let beside = |s: Option<Size>| half.width + s.map_or(0.0, |s| s.width);
        let above = |s: Option<Size>| half.height + s.map_or(0.0, |s| s.height);
        let widest = |s: Option<Size>| s.map_or(0.0, |s| s.width / 2.0);
        let highest = |s: Option<Size>| s.map_or(0.0, |s| s.height / 2.0);
        let (wide, high) = (
            widest(top).max(widest(bottom)),
            highest(left).max(highest(right)),
        );
        let reach = [
            beside(left).max(wide),
            beside(right).max(wide),
            above(top).max(high),
            above(bottom).max(high),
        ];
        let room = |space: f32| (space - 2.0 * (GAP + MARGIN)).max(1.0);
        let scale = [
            room(area.width) / (reach[0] + reach[1]),
            room(area.height) / (reach[2] + reach[3]),
        ]
        .into_iter()
        .fold(f32::MAX, f32::min);

        let middle = Point::new(
            (area.width + (reach[0] - reach[1]) * scale) / 2.0,
            (area.height + (reach[2] - reach[3]) * scale) / 2.0,
        );
        let own = Rectangle::new(
            middle - Vector::new(half.width * scale, half.height * scale),
            own_size * scale,
        );
        let mut groups = vec![Group {
            who: None,
            name: tr!("Dieser Rechner", "This computer"),
            monitors: known(&overview.monitors),
            lit: true,
            pointer: !matches!(overview.place, Place::Away(_)),
            area: own,
            scale,
        }];
        for computer in &overview.computers {
            let monitors = known(&computer.monitors);
            let size = bounds(monitors).size() * scale;
            let (x, y) = (middle.x - size.width / 2.0, middle.y - size.height / 2.0);
            let at = match computer.edge {
                Edge::Left => Point::new(own.x - GAP - size.width, y),
                Edge::Right => Point::new(own.x + own.width + GAP, y),
                Edge::Top => Point::new(x, own.y - GAP - size.height),
                Edge::Bottom => Point::new(x, own.y + own.height + GAP),
            };
            groups.push(Group {
                who: Some((computer.fingerprint, computer.edge)),
                name: computer.name.clone(),
                monitors,
                lit: computer.state == LinkState::Linked,
                pointer: overview.place == Place::Away(computer.edge),
                area: Rectangle::new(at, size),
                scale,
            });
        }
        groups
    }
}

impl canvas::Program<Message> for Desk<'_> {
    type State = Option<Drag>;

    fn update(
        &self,
        drag: &mut Option<Drag>,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let Event::Mouse(event) = event else {
            return None;
        };
        match event {
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                let at = cursor.position_in(bounds)?;
                let groups = self.groups(bounds.size());
                let hit = groups.iter().find(|g| g.area.contains(at))?;
                let (who, _) = hit.who?;
                *drag = Some(Drag {
                    who,
                    from: at,
                    to: at,
                });
                Some(Action::capture())
            }
            mouse::Event::CursorMoved { .. } => {
                let drag = drag.as_mut()?;
                drag.to = cursor.position_from(bounds.position())?;
                Some(Action::request_redraw().and_capture())
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) => {
                let drag = drag.take()?;
                let groups = self.groups(bounds.size());
                let edge = drag.target(&groups)?;
                let command = Command::Arrange(drag.who, edge);
                Some(Action::publish(Message::Send(command)).and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        drag: &Option<Drag>,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        // The software renderer only repaints what lies inside the old shapes
        // and misses their blurred outermost pixels. This shape covers them.
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), style::colors().background);
        let groups = self.groups(bounds.size());
        let dragged = |g: &&Group| drag.is_some_and(|d| g.is(d.who));
        for group in groups.iter().filter(|g| !dragged(g)) {
            group.draw(&mut frame);
        }
        // Above the screens, below what is being dragged.
        for computer in &self.overview.computers {
            let here = Some(computer.fingerprint) == drag.map(|d| d.who);
            if computer.state == LinkState::Linked && !here {
                let (now, edge) = (self.overview.place, computer.edge);
                let used = now == Place::Away(edge) || now == Place::Visited(edge);
                // While its values are being changed, the config is ahead.
                let passage = self.config.peer(computer.fingerprint);
                let passage = passage.and_then(|peer| peer.passage);
                let own = groups[0].way(edge, passage);
                draw_way(&mut frame, own, edge, used);
            }
        }
        // Above all others.
        if let (Some(drag), Some(group)) = (drag, groups.iter().find(dragged)) {
            if let Some(edge) = drag.target(&groups) {
                draw_target(&mut frame, groups[0].area, edge);
            }
            let mut group = group.clone();
            group.area = group.area + (drag.to - drag.from);
            group.draw(&mut frame);
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        drag: &Option<Drag>,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if drag.is_some() {
            return mouse::Interaction::Grabbing;
        }
        let Some(at) = cursor.position_in(bounds) else {
            return mouse::Interaction::default();
        };
        let groups = self.groups(bounds.size());
        let hit = groups.iter().find(|g| g.area.contains(at));
        if hit.is_some_and(|g| g.who.is_some()) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::default()
        }
    }
}

impl Drag {
    /// The side it would move to, if it leaves its own.
    fn target(&self, groups: &[Group]) -> Option<Edge> {
        let (_, now) = groups.iter().find(|g| g.is(self.who))?.who?;
        let moved = self.to - self.from;
        let edge = side(groups[0].area, self.to);
        (moved != Vector::ZERO && edge != now).then_some(edge)
    }
}

impl Group<'_> {
    fn is(&self, who: Fingerprint) -> bool {
        self.who.is_some_and(|(own, _)| own == who)
    }

    /// The part of its screens from which the mouse goes over.
    fn way(&self, edge: Edge, passage: Option<Passage>) -> Rectangle {
        let Some(passage) = passage.filter(|p| self.monitors.contains(&p.monitor)) else {
            return self.area;
        };
        let area = self.place(&passage.monitor);
        let (start, long) = (passage.start, passage.end - passage.start);
        match edge {
            Edge::Left | Edge::Right => Rectangle {
                y: area.y + start * area.height,
                height: long * area.height,
                ..area
            },
            Edge::Top | Edge::Bottom => Rectangle {
                x: area.x + start * area.width,
                width: long * area.width,
                ..area
            },
        }
    }

    /// Where one of its screens is drawn.
    fn place(&self, monitor: &Rect) -> Rectangle {
        let origin = bounds(self.monitors).position();
        let at = Vector::new(monitor.x as f32 - origin.x, monitor.y as f32 - origin.y);
        Rectangle::new(
            self.area.position() + at * self.scale,
            Size::new(monitor.width as f32, monitor.height as f32) * self.scale,
        )
    }

    fn draw(&self, frame: &mut canvas::Frame) {
        let c = style::colors();
        let line = match (self.lit, self.pointer) {
            (true, true) => c.signal,
            (true, false) => c.muted,
            (false, _) => c.border,
        };
        for (monitor, number) in self.monitors.iter().zip(1..) {
            let area = self.place(monitor);
            let (at, size) = (area.position(), area.size());
            draw_monitor(frame, area, line, self.lit);
            if self.monitors.len() > 1 && size.height > 40.0 {
                frame.fill_text(Text {
                    content: format!("{number}"),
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
        }
        // The largest one has the most room for the name.
        let size = |m: &&Rect| i64::from(m.width) * i64::from(m.height);
        let Some(main) = self.monitors.iter().rev().max_by_key(size) else {
            return;
        };
        let main = self.place(main);
        let middle = main.center();
        if main.width < 60.0 || main.height < 30.0 {
            return;
        }
        let letters = (main.height / 9.0).clamp(12.0, 20.0);
        let above = if self.pointer { letters } else { 0.0 };
        frame.fill_text(Text {
            content: shorten(&self.name, main.width, letters),
            position: Point::new(middle.x, middle.y - above),
            color: if self.lit { c.text } else { c.muted },
            size: Pixels(letters),
            font: BOLD,
            align_x: Alignment::Center,
            align_y: alignment::Vertical::Center,
            ..Text::default()
        });
        if self.pointer {
            draw_pointer(frame, Point::new(middle.x - 6.0, middle.y));
        }
    }
}

fn draw_monitor(frame: &mut canvas::Frame, area: Rectangle, line: iced::Color, lit: bool) {
    let c = style::colors();
    let area = area.shrink(1.5);
    let shape = Path::rounded_rectangle(area.position(), area.size(), 5.0.into());
    frame.fill(&shape, if lit { c.well } else { c.card });
    let stroke = Stroke::default().with_color(line).with_width(2.0);
    frame.stroke(&shape, stroke);
}

const THICK: f32 = 4.0;

/// A bar in the gap at `edge` of the own screens.
fn bar(own: Rectangle, edge: Edge) -> Rectangle {
    let away = (GAP + THICK) / 2.0;
    let (x, y, width, height) = match edge {
        Edge::Left => (own.x - away, own.y, THICK, own.height),
        Edge::Right => (own.x + own.width + away - THICK, own.y, THICK, own.height),
        Edge::Top => (own.x, own.y - away, own.width, THICK),
        Edge::Bottom => (own.x, own.y + own.height + away - THICK, own.width, THICK),
    };
    Rectangle::new(Point::new(x, y), Size::new(width, height))
}

fn fill_bar(frame: &mut canvas::Frame, bar: Rectangle, color: iced::Color) {
    let round = bar.width.min(bar.height) / 2.0;
    let shape = Path::rounded_rectangle(bar.position(), bar.size(), round.into());
    frame.fill(&shape, color);
}

/// Shows where a dragged computer will land.
fn draw_target(frame: &mut canvas::Frame, own: Rectangle, edge: Edge) {
    fill_bar(frame, bar(own, edge), style::colors().accent);
}

/// An edge over which the mouse can go. It glows while the mouse is over
/// there, or came from there.
fn draw_way(frame: &mut canvas::Frame, own: Rectangle, edge: Edge, used: bool) {
    const GLOW: [(f32, f32); 3] = [(6.0, 0.1), (4.0, 0.15), (2.0, 0.25)];
    let c = style::colors();
    let bar = bar(own, edge);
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
    use borderust_core::{identity::Identity, share::Computer};

    use super::*;

    const AREA: Size = Size::new(480.0, 260.0);

    fn monitor(x: i32, width: i32, height: i32) -> Rect {
        Rect {
            x,
            y: 0,
            width,
            height,
        }
    }

    fn overview(edges: &[Edge]) -> Overview {
        let computer = |edge: &Edge| Computer {
            fingerprint: Identity::generate().unwrap().fingerprint(),
            name: "b".into(),
            edge: *edge,
            state: LinkState::Linked,
            monitors: vec![monitor(-2560, 2560, 1440), monitor(0, 1920, 1080)],
            latency: None,
            can_wake: false,
            transfer: None,
            version: None,
        };
        Overview {
            monitors: vec![monitor(0, 1920, 1080)],
            place: Place::Home,
            stay: false,
            computers: edges.iter().map(computer).collect(),
        }
    }

    #[test]
    fn everything_fits_without_overlap() {
        let area = Rectangle::with_size(AREA);
        for count in 0..=Edge::ALL.len() {
            let overview = overview(&Edge::ALL[..count]);
            let desk = Desk {
                config: &Config::default(),
                overview: &overview,
            };
            let groups = desk.groups(AREA);
            for (i, group) in groups.iter().enumerate() {
                assert!(group.area.is_within(&area), "{count}: {:?}", group.area);
                for other in &groups[..i] {
                    assert!(group.area.intersection(&other.area).is_none());
                }
            }
        }
    }

    #[test]
    fn dropping_picks_the_nearest_side() {
        let overview = overview(&[Edge::Right]);
        let desk = Desk {
            config: &Config::default(),
            overview: &overview,
        };
        let groups = desk.groups(AREA);
        let own = groups[0].area.center();
        let drag = |x, y| Drag {
            who: overview.computers[0].fingerprint,
            from: groups[1].area.center(),
            to: own + Vector::new(x, y),
        };
        assert_eq!(drag(-90.0, 5.0).target(&groups), Some(Edge::Left));
        assert_eq!(drag(5.0, -90.0).target(&groups), Some(Edge::Top));
        assert_eq!(drag(-5.0, 90.0).target(&groups), Some(Edge::Bottom));
        assert_eq!(drag(90.0, 5.0).target(&groups), None);
    }

    #[test]
    fn long_names_fit() {
        assert_eq!(shorten("wohnzimmer", 160.0, 12.0), "wohnzimmer");
        let short = shorten("ein-sehr-langer-rechnername", 156.0, 12.0);
        assert_eq!(short.chars().count(), 18);
        assert!(short.ends_with('…'));
    }
}
