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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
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
    /// Whether nothing overflows when this is moved around.
    pub fn is_sane(&self) -> bool {
        const FAR: i32 = 1 << 24;
        let near = |value: i32| (-FAR..FAR).contains(&value);
        near(self.x)
            && near(self.y)
            && self.width > 4
            && self.height > 4
            && near(self.width)
            && near(self.height)
    }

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

    fn has(&self, point: Point) -> bool {
        let (x, y) = (point.x.round(), point.y.round());
        let ((left, right), (top, bottom)) = (self.columns(), self.rows());
        (left..=right).contains(&x) && (top..=bottom).contains(&y)
    }

    pub fn center(&self) -> Point {
        Point {
            x: f64::from(self.x + self.width / 2),
            y: f64::from(self.y + self.height / 2),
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

/// Up to 0.2 the only part of an edge that led to a peer. Read once, to place
/// the peer there.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Passage {
    /// From 0.0 to 1.0 along the edge of the monitor.
    pub start: f32,
    pub end: f32,
    pub monitor: Rect,
}

/// A piece of the edge of one monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Side {
    pub monitor: Rect,
    pub edge: Edge,
    /// First and last pixel along it.
    pub first: i32,
    pub last: i32,
}

impl Side {
    pub fn whole(monitor: Rect, edge: Edge) -> Self {
        let (first, last) = monitor.span(edge);
        Self {
            monitor,
            edge,
            first: first as i32,
            last: last as i32,
        }
    }

    fn line(&self) -> f64 {
        self.monitor.line(self.edge)
    }

    /// Whether a point lies between both ends, however far away.
    pub fn is_beside(&self, point: Point) -> bool {
        let along = split(self.edge, point).1.round();
        (f64::from(self.first)..=f64::from(self.last)).contains(&along)
    }

    /// Whether the point is on the monitor and next to this piece.
    fn has(&self, point: Point) -> bool {
        self.monitor.has(point) && self.is_beside(point)
    }

    /// Where a point lies along this piece, from 0.0 to 1.0.
    pub fn position(&self, point: Point) -> f32 {
        let (start, end) = (f64::from(self.first), f64::from(self.last));
        let along = split(self.edge, point).1;
        ((along - start) / (end - start).max(1.0)).clamp(0.0, 1.0) as f32
    }

    /// Where the pointer appears when it comes in here.
    pub fn entry(&self, position: f32) -> Point {
        let position = if position.is_finite() {
            f64::from(position.clamp(0.0, 1.0))
        } else {
            0.5
        };
        let (start, end) = (f64::from(self.first), f64::from(self.last));
        let across = self.line() - outward(self.edge) * ENTRY_DEPTH;
        join(self.edge, across, start + position * (end - start))
    }

    /// Whether a movement pushes the pointer out here, and where. `margin`
    /// moves the line inwards.
    pub fn crossing(&self, from: Point, to: Point, margin: f64) -> Option<f32> {
        let across = split(self.edge, to).0;
        let is_out = (across - self.line()) * outward(self.edge) > -margin;
        (is_out && self.has(from)).then(|| self.position(to))
    }

    /// Whether a place is less than `size` pixels away from a corner of the
    /// monitor.
    pub fn in_corner(&self, position: f32, size: f64) -> bool {
        let along = split(self.edge, self.entry(position)).1;
        let (first, last) = self.monitor.span(self.edge);
        along - first < size || last - along < size
    }

    /// How far a point is from this piece.
    pub fn distance(&self, point: Point) -> f64 {
        let (across, along) = split(self.edge, point);
        let beside = along.clamp(self.first.into(), self.last.into());
        (across - self.line()).hypot(along - beside)
    }

    /// `steps` pixels further out than `point`.
    pub fn outwards(&self, point: Point, steps: f64) -> Point {
        let (across, along) = split(self.edge, point);
        join(self.edge, across + outward(self.edge) * steps, along)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    monitors: Vec<Rect>,
}

impl Screen {
    pub fn new(monitors: Vec<Rect>) -> Result<Self> {
        ensure!(
            !monitors.is_empty() && monitors.iter().all(|m| m.width > 4 && m.height > 4),
            "Kein nutzbarer Bildschirm gefunden"
        );
        Ok(Self { monitors })
    }

    /// Of a phone: no mouse can go there.
    pub const fn none() -> Self {
        Self { monitors: vec![] }
    }

    pub fn monitors(&self) -> &[Rect] {
        &self.monitors
    }

    /// Whether the desktop itself moves the pointer on to another monitor
    /// somewhere beyond `edge`.
    pub fn is_inner(&self, edge: Edge, monitor: &Rect) -> bool {
        is_inner(&self.monitors, edge, monitor)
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

    /// Like [`Self::nearest`], but keeps [`MARGIN`] to these ways out. Not
    /// between two monitors, where the pointer has to get across.
    pub fn nearest_inside<'a>(
        &self,
        point: Point,
        ways: impl IntoIterator<Item = &'a Side>,
    ) -> Point {
        let mut point = self.nearest(point);
        for side in ways {
            let (across, along) = split(side.edge, point);
            let sign = outward(side.edge);
            let limit = side.line() * sign - MARGIN;
            let beyond = join(side.edge, side.line() + sign, along);
            if side.has(point)
                && across * sign > limit
                && !self.monitors.iter().any(|m| m.has(beyond))
            {
                point = join(side.edge, limit * sign, along);
            }
        }
        point
    }

    /// Middle of the first monitor.
    pub fn center(&self) -> Point {
        let first = self.monitors.first();
        first.map_or(Point { x: 0.0, y: 0.0 }, Rect::center)
    }
}

/// Whether another one of `monitors` lies right beyond `edge` of this one.
pub fn is_inner(monitors: &[Rect], edge: Edge, monitor: &Rect) -> bool {
    let line = monitor.line(edge) + outward(edge);
    let (first, last) = monitor.span(edge);
    monitors.iter().any(|other| {
        let (from, to) = other.span(edge);
        other.line(edge.opposite()) == line && from <= last && to >= first
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    const BIG: Rect = Rect {
        x: 0,
        y: 0,
        width: 2560,
        height: 1440,
    };
    /// Left of the big one, aligned at the bottom.
    const SMALL: Rect = Rect {
        x: -1280,
        y: 416,
        width: 1280,
        height: 1024,
    };

    fn at(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    fn double() -> Screen {
        Screen::new(vec![BIG, SMALL]).unwrap()
    }

    #[test]
    fn entering_does_not_leave_again() {
        for edge in Edge::ALL {
            let side = Side::whole(BIG, edge);
            for position in [0.0, 0.25, 1.0] {
                let point = side.entry(position);
                assert_eq!(double().nearest_inside(point, [&side]), point);
                assert_eq!(side.crossing(point, point, MARGIN), None);
                assert!((side.position(point) - position).abs() < 0.001);
            }
        }
    }

    #[test]
    fn slow_movement_still_leaves() {
        let side = Side::whole(SMALL, Edge::Left);
        let mut point = side.entry(0.5);
        for _ in 0..10 {
            let next = at(point.x - 0.4, point.y);
            if side.crossing(point, next, MARGIN).is_some() {
                return;
            }
            point = double().nearest_inside(next, [&side]);
        }
        panic!("pointer is stuck at {point:?}");
    }

    #[test]
    fn only_the_piece_leads_out() {
        let side = Side {
            first: 100,
            last: 500,
            ..Side::whole(BIG, Edge::Right)
        };
        let out = |x: f64, y: f64, dx: f64| side.crossing(at(x, y), at(x + dx, y), 0.0);
        assert_eq!(out(2559.0, 300.0, 5.0), Some(0.5));
        assert_eq!(out(2559.0, 300.0, 0.0), None);
        assert_eq!(out(2559.0, 600.0, 5.0), None);
        // Fast, and from another monitor.
        assert!(out(2400.0, 300.0, 400.0).is_some());
        assert_eq!(out(-10.0, 450.0, 4000.0), None);
        // Its ends are no corners of the monitor.
        assert!(!side.in_corner(0.0, 50.0) && side.in_corner(0.0, 150.0));
    }

    #[test]
    fn between_two_monitors_the_pointer_gets_across() {
        let screen = double();
        assert!(screen.is_inner(Edge::Left, &BIG) && screen.is_inner(Edge::Right, &SMALL));
        assert!(!screen.is_inner(Edge::Left, &SMALL) && !screen.is_inner(Edge::Top, &BIG));
        let side = Side::whole(BIG, Edge::Left);
        assert!(
            side.crossing(at(3.0, 700.0), at(-4.0, 700.0), MARGIN)
                .is_some()
        );
        // Only above the small one there is nothing.
        assert_eq!(
            screen.nearest_inside(at(0.0, 700.0), [&side]),
            at(0.0, 700.0)
        );
        assert_eq!(
            screen.nearest_inside(at(0.0, 100.0), [&side]),
            at(1.0, 100.0)
        );
    }

    #[test]
    fn nonsense_positions_stay_on_screen() {
        for position in [f32::NAN, f32::INFINITY, -3.0, 7.0] {
            let point = Side::whole(BIG, Edge::Top).entry(position);
            assert_eq!(double().nearest(point), point);
        }
    }

    #[test]
    fn a_screen_needs_monitors() {
        assert!(Screen::new(vec![]).is_err());
        assert!(Screen::new(vec![rect(0, 0, 0, 0)]).is_err());
    }
}
