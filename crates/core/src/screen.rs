//! Geometry of all monitors of one computer.

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::protocol::Edge;

/// Distance to the edge at which a visiting pointer appears. More than
/// [`MARGIN`], so a trembling hand does not send it straight back.
const ENTRY_DEPTH: f64 = 2.0;

/// A visiting pointer stays this far away from the edge it came from.
/// Otherwise the visited desktop would see its own pointer hit that edge and
/// start a handover in the other direction.
pub const MARGIN: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    /// First and last pixel in horizontal direction.
    fn columns(&self) -> (f64, f64) {
        (self.x.into(), f64::from(self.x + self.width - 1))
    }

    fn rows(&self) -> (f64, f64) {
        (self.y.into(), f64::from(self.y + self.height - 1))
    }

    fn nearest(&self, point: Point) -> Point {
        let (left, right) = self.columns();
        let (top, bottom) = self.rows();
        Point {
            x: point.x.clamp(left, right),
            y: point.y.clamp(top, bottom),
        }
    }

    /// Pixel line at `edge`, on the axis that crosses it.
    fn line(&self, edge: Edge) -> f64 {
        match edge {
            Edge::Left => self.columns().0,
            Edge::Right => self.columns().1,
            Edge::Top => self.rows().0,
            Edge::Bottom => self.rows().1,
        }
    }

    /// First and last pixel along `edge`.
    fn span(&self, edge: Edge) -> (f64, f64) {
        match edge {
            Edge::Left | Edge::Right => self.rows(),
            Edge::Top | Edge::Bottom => self.columns(),
        }
    }
}

/// Splits a point into the part across `edge` and the part along it.
fn split(edge: Edge, point: Point) -> (f64, f64) {
    match edge {
        Edge::Left | Edge::Right => (point.x, point.y),
        Edge::Top | Edge::Bottom => (point.y, point.x),
    }
}

fn join(edge: Edge, across: f64, along: f64) -> Point {
    match edge {
        Edge::Left | Edge::Right => Point {
            x: across,
            y: along,
        },
        Edge::Top | Edge::Bottom => Point {
            x: along,
            y: across,
        },
    }
}

/// +1 when coordinates grow towards the outside of `edge`, otherwise -1.
fn outward(edge: Edge) -> f64 {
    match edge {
        Edge::Left | Edge::Top => -1.0,
        Edge::Right | Edge::Bottom => 1.0,
    }
}

/// The part of an edge that leads to the other computer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Passage {
    /// From 0.0 to 1.0 along the edge of the monitor.
    pub start: f32,
    pub end: f32,
    pub monitor: Rect,
}

/// A straight piece of the way out at one edge.
#[derive(Debug, Clone, Copy)]
pub struct Segment {
    /// The last pixel line inside.
    pub line: f64,
    /// First and last pixel along it.
    pub first: f64,
    pub last: f64,
    /// Both ends of the edge of the monitor.
    pub ends: (f64, f64),
    /// The opposite side of the monitor.
    back: f64,
}

impl Segment {
    fn along(&self, value: f64) -> bool {
        (self.first..=self.last).contains(&value)
    }

    /// Whether the point is on the monitor and next to this piece.
    fn has(&self, edge: Edge, point: Point) -> bool {
        let (across, along) = split(edge, point);
        let across = across.round();
        let (low, high) = (self.line.min(self.back), self.line.max(self.back));
        self.along(along.round()) && (low..=high).contains(&across)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    monitors: Vec<Rect>,
    /// Edges that only partly lead to another computer.
    passages: Vec<(Edge, Passage)>,
}

impl Screen {
    pub fn new(monitors: Vec<Rect>) -> Result<Self> {
        ensure!(
            !monitors.is_empty() && monitors.iter().all(|m| m.width > 4 && m.height > 4),
            "Kein nutzbarer Bildschirm gefunden"
        );
        let passages = vec![];
        Ok(Self { monitors, passages })
    }

    pub fn monitors(&self) -> &[Rect] {
        &self.monitors
    }

    /// The same monitors with these passages. One whose monitor is gone does
    /// not count, so the way to the other computer cannot get lost.
    pub fn with_passages(&self, passages: &[(Edge, Passage)]) -> Self {
        let usable = |(edge, passage): &&(Edge, Passage)| {
            let sane = passage.start >= 0.0 && passage.end <= 1.0 && passage.start < passage.end;
            sane && self.is_free(*edge, &passage.monitor)
        };
        Self {
            monitors: self.monitors.clone(),
            passages: passages.iter().filter(usable).copied().collect(),
        }
    }

    /// Whether `monitor` has no neighbour beyond `edge`.
    pub fn is_free(&self, edge: Edge, monitor: &Rect) -> bool {
        let line = monitor.line(edge) + outward(edge);
        let (first, last) = monitor.span(edge);
        let is_beyond = |other: &Rect| {
            let (from, to) = other.span(edge);
            other.line(edge.opposite()) == line && from <= last && to >= first
        };
        self.monitors.contains(monitor) && !self.monitors.iter().any(is_beyond)
    }

    /// Whether a place along `edge` is less than `size` pixels away from one
    /// of its ends.
    pub fn in_corner(&self, edge: Edge, position: f32, size: f64) -> bool {
        let (start, end) = self.span(edge);
        let along = start + f64::from(position) * (end - start);
        let (first, last) = match self.passage(edge) {
            Some(passage) => passage.monitor.span(edge),
            None => (start, end),
        };
        along - first < size || last - along < size
    }

    fn passage(&self, edge: Edge) -> Option<&Passage> {
        let mut passages = self.passages.iter();
        passages.find(|(at, _)| *at == edge).map(|(_, p)| p)
    }

    /// Where the pointer can leave through `edge`.
    pub fn segments(&self, edge: Edge) -> Vec<Segment> {
        let segment = |monitor: &Rect| {
            let (first, last) = monitor.span(edge);
            Segment {
                line: monitor.line(edge),
                first,
                last,
                ends: (first, last),
                back: monitor.line(edge.opposite()),
            }
        };
        let Some(passage) = self.passage(edge) else {
            return self.outermost(edge).map(segment).collect();
        };
        let whole = segment(&passage.monitor);
        let at = |part: f32| (whole.first + f64::from(part) * (whole.last - whole.first)).round();
        vec![Segment {
            first: at(passage.start),
            last: at(passage.end),
            ..whole
        }]
    }

    /// The edge closest to a point.
    pub fn closest_edge(&self, point: Point, among: &[Edge]) -> Option<Edge> {
        let distance = |edge: &Edge| (split(*edge, point).0 - self.line(*edge)).abs();
        among
            .iter()
            .copied()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }

    /// The monitors that touch the outermost line at `edge`.
    fn outermost(&self, edge: Edge) -> impl Iterator<Item = &Rect> {
        let line = self.furthest(edge);
        self.monitors.iter().filter(move |m| m.line(edge) == line)
    }

    fn line(&self, edge: Edge) -> f64 {
        match self.passage(edge) {
            Some(passage) => passage.monitor.line(edge),
            None => self.furthest(edge),
        }
    }

    fn furthest(&self, edge: Edge) -> f64 {
        let sign = outward(edge);
        let furthest = self
            .monitors
            .iter()
            .map(|m| m.line(edge) * sign)
            .fold(f64::NEG_INFINITY, f64::max);
        furthest * sign
    }

    fn span(&self, edge: Edge) -> (f64, f64) {
        self.segments(edge)
            .iter()
            .map(|s| (s.first, s.last))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |a, b| {
                (a.0.min(b.0), a.1.max(b.1))
            })
    }

    /// Whether a point at `edge` lies where the way out is.
    pub fn leads_out(&self, edge: Edge, point: Point) -> bool {
        let along = split(edge, point).1.round();
        self.segments(edge).iter().any(|s| s.along(along))
    }

    /// Where a point lies along `edge`, from 0.0 to 1.0.
    pub fn position(&self, edge: Edge, point: Point) -> f32 {
        let (start, end) = self.span(edge);
        let along = split(edge, point).1;
        ((along - start) / (end - start)).clamp(0.0, 1.0) as f32
    }

    /// Where the pointer appears when it comes in through `edge`.
    pub fn entry(&self, edge: Edge, position: f32) -> Point {
        let position = if position.is_finite() {
            f64::from(position.clamp(0.0, 1.0))
        } else {
            0.5
        };
        let (start, end) = self.span(edge);
        let along = start + position * (end - start);
        let line = self.line(edge);
        // Monitors at the edge can have a gap between them.
        let along = self
            .segments(edge)
            .iter()
            .map(|s| along.clamp(s.first, s.last))
            .min_by(|a, b| (a - along).abs().total_cmp(&(b - along).abs()))
            .unwrap_or(along);
        join(edge, line - outward(edge) * ENTRY_DEPTH, along)
    }

    /// Whether a movement pushes the pointer out through `edge`, and where.
    /// `margin` moves the line inwards.
    pub fn crossing(&self, from: Point, to: Point, edge: Edge, margin: f64) -> Option<f32> {
        let (across, _) = split(edge, to);
        if (across - self.line(edge)) * outward(edge) <= -margin {
            return None;
        }
        self.segments(edge)
            .iter()
            .any(|segment| segment.has(edge, from))
            .then(|| self.position(edge, to))
    }

    /// The closest visible point.
    pub fn nearest(&self, point: Point) -> Point {
        let distance = |p: &Point| (p.x - point.x).powi(2) + (p.y - point.y).powi(2);
        self.monitors
            .iter()
            .map(|m| m.nearest(point))
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .unwrap_or(point)
    }

    /// Like [`Self::nearest`], but keeps [`MARGIN`] to the way out at `edge`.
    pub fn nearest_inside(&self, point: Point, edge: Edge) -> Point {
        let point = self.nearest(point);
        if !self.segments(edge).iter().any(|s| s.has(edge, point)) {
            return point;
        }
        let (across, along) = split(edge, point);
        let sign = outward(edge);
        let limit = self.line(edge) * sign - MARGIN;
        join(edge, (across * sign).min(limit) * sign, along)
    }

    /// Middle of the first monitor.
    pub fn center(&self) -> Point {
        let m = self.monitors[0];
        Point {
            x: f64::from(m.x + m.width / 2),
            y: f64::from(m.y + m.height / 2),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDGES: [Edge; 4] = [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom];

    fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn single() -> Screen {
        Screen::new(vec![rect(0, 0, 1920, 1080)]).unwrap()
    }

    /// A small monitor left of a big one, aligned at the bottom.
    fn double() -> Screen {
        Screen::new(vec![rect(0, 0, 2560, 1440), rect(-1280, 416, 1280, 1024)]).unwrap()
    }

    #[test]
    fn entering_does_not_leave_again() {
        for screen in [single(), double()] {
            for edge in EDGES {
                let point = screen.entry(edge, 0.3);
                assert_eq!(screen.nearest_inside(point, edge), point);
                assert_eq!(screen.crossing(point, point, edge, MARGIN), None);
            }
        }
    }

    #[test]
    fn position_survives_a_visit() {
        for screen in [single(), double()] {
            for edge in EDGES {
                for position in [0.0, 0.25, 1.0] {
                    let back = screen.position(edge, screen.entry(edge, position));
                    assert!((back - position).abs() < 0.001, "{edge:?} {position}");
                }
            }
        }
    }

    #[test]
    fn only_the_chosen_edge_is_crossed() {
        let screen = single();
        let from = Point {
            x: 1919.0,
            y: 540.0,
        };
        let to = Point {
            x: 1922.0,
            y: 540.0,
        };
        assert!(screen.crossing(from, to, Edge::Right, 0.0).is_some());
        assert_eq!(screen.crossing(from, from, Edge::Right, 0.0), None);
        for edge in [Edge::Left, Edge::Top, Edge::Bottom] {
            assert_eq!(screen.crossing(from, to, edge, 0.0), None);
        }
    }

    #[test]
    fn slow_movement_still_leaves() {
        let screen = single();
        let mut point = screen.entry(Edge::Left, 0.5);
        for _ in 0..10 {
            let next = Point {
                x: point.x - 0.4,
                y: point.y,
            };
            if screen.crossing(point, next, Edge::Left, MARGIN).is_some() {
                return;
            }
            point = screen.nearest_inside(next, Edge::Left);
        }
        panic!("pointer is stuck at {point:?}");
    }

    #[test]
    fn inner_borders_are_no_edges() {
        let screen = double();
        let from = Point { x: 0.0, y: 100.0 };
        let to = Point { x: -5.0, y: 100.0 };
        assert_eq!(screen.crossing(from, to, Edge::Left, 0.0), None);
        assert_eq!(screen.nearest(to), from);
        assert_eq!(screen.outermost(Edge::Left).count(), 1);
        assert_eq!(screen.outermost(Edge::Bottom).count(), 2);
    }

    #[test]
    fn a_passage_is_the_only_way_out() {
        let small = rect(-1280, 416, 1280, 1024);
        let screen = double();
        // The big one has free space above the small one, but not beside it.
        assert!(screen.is_free(Edge::Left, &small));
        assert!(!screen.is_free(Edge::Left, &rect(0, 0, 2560, 1440)));
        assert!(!screen.is_free(Edge::Right, &small));

        // The top edge of the small monitor lies below that of the big one.
        let (start, end) = (0.5, 1.0);
        let monitor = small;
        let passage = Passage {
            start,
            end,
            monitor,
        };
        let screen = screen.with_passages(&[(Edge::Top, passage)]);
        let at = |x: f64, y: f64| Point { x, y };
        let up = |x: f64, y: f64| screen.crossing(at(x, y), at(x, y - 5.0), Edge::Top, 0.0);
        assert!(up(-100.0, 416.0).is_some());
        assert_eq!(up(-1000.0, 416.0), None);
        // On the big monitor nothing leads out, not even further up.
        assert_eq!((up(100.0, 0.0), up(100.0, 200.0)), (None, None));
        assert_eq!(
            screen.nearest_inside(at(100.0, 0.0), Edge::Top),
            at(100.0, 0.0)
        );

        for position in [0.0, 0.5, 1.0] {
            let point = screen.entry(Edge::Top, position);
            assert_eq!(screen.nearest_inside(point, Edge::Top), point);
            assert!((screen.position(Edge::Top, point) - position).abs() < 0.001);
            assert_eq!(point.y, 418.0);
        }
        // Its start is no corner of the monitor.
        assert!(!screen.in_corner(Edge::Top, 0.0, 50.0) && screen.in_corner(Edge::Top, 1.0, 50.0));
    }

    #[test]
    fn a_passage_on_a_missing_monitor_does_not_count() {
        let passage = Passage {
            start: 0.0,
            end: 0.5,
            monitor: rect(5000, 0, 800, 600),
        };
        let screen = single().with_passages(&[(Edge::Left, passage)]);
        assert_eq!(screen, single());
    }

    #[test]
    fn nonsense_positions_stay_on_screen() {
        let screen = single();
        for position in [f32::NAN, f32::INFINITY, -3.0, 7.0] {
            let point = screen.entry(Edge::Top, position);
            assert_eq!(screen.nearest(point), point);
        }
    }

    #[test]
    fn a_screen_needs_monitors() {
        assert!(Screen::new(vec![]).is_err());
        assert!(Screen::new(vec![rect(0, 0, 0, 0)]).is_err());
    }
}
