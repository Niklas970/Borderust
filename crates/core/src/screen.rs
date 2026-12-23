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

    pub fn monitors(&self) -> &[Rect] {
        &self.monitors
    }

    /// Whether a place along `edge` is less than `size` pixels away from one
    /// of its ends.
    pub fn in_corner(&self, edge: Edge, position: f32, size: f64) -> bool {
        let (start, end) = self.span(edge);
        let along = f64::from(position) * (end - start);
        along < size || end - start - along < size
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
    pub fn outermost(&self, edge: Edge) -> impl Iterator<Item = &Rect> {
        let line = self.line(edge);
        self.monitors.iter().filter(move |m| m.line(edge) == line)
    }

    fn line(&self, edge: Edge) -> f64 {
        let sign = outward(edge);
        let furthest = self
            .monitors
            .iter()
            .map(|m| m.line(edge) * sign)
            .fold(f64::NEG_INFINITY, f64::max);
        furthest * sign
    }

    fn span(&self, edge: Edge) -> (f64, f64) {
        self.outermost(edge)
            .map(|m| m.span(edge))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |a, b| {
                (a.0.min(b.0), a.1.max(b.1))
            })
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
            .outermost(edge)
            .map(|m| m.span(edge))
            .map(|(first, last)| along.clamp(first, last))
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
        let (_, along) = split(edge, from);
        self.outermost(edge)
            .map(|m| m.span(edge))
            .any(|(first, last)| (first..=last).contains(&along.round()))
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

    /// Like [`Self::nearest`], but keeps [`MARGIN`] to `edge`.
    pub fn nearest_inside(&self, point: Point, edge: Edge) -> Point {
        let point = self.nearest(point);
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
