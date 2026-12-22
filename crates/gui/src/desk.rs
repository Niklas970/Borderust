//! Draws both screens the way they stand on the desk, with the pointer on the
//! one it controls.

use borderust_core::protocol::Edge;
use iced::{
    Element, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, alignment, mouse,
    widget::{
        canvas::{self, Canvas, Path, Text},
        text::Alignment,
    },
};

use crate::style::{self, BOLD};

const SCREEN: Size = Size::new(168.0, 100.0);
const GAP: f32 = 14.0;
/// Room for the stand below a screen.
const STAND: f32 = 14.0;
const HEIGHT: f32 = 2.0 * (SCREEN.height + STAND) + GAP;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointer {
    Here,
    There,
}

pub struct Desk {
    pub peer: String,
    /// The side on which the peer stands.
    pub edge: Edge,
    pub connected: bool,
    pub pointer: Pointer,
}

impl Desk {
    pub fn view<'a, M: 'a>(self) -> Element<'a, M> {
        let height = match self.edge {
            Edge::Left | Edge::Right => SCREEN.height + STAND + 2.0,
            Edge::Top | Edge::Bottom => HEIGHT + 2.0,
        };
        Canvas::new(self).width(Length::Fill).height(height).into()
    }

    /// Top left corners of the own and the peer's screen.
    fn places(&self, area: Size) -> (Point, Point) {
        let (left, center) = (
            area.width / 2.0 - SCREEN.width - GAP / 2.0,
            (area.width - SCREEN.width) / 2.0,
        );
        let right = left + SCREEN.width + GAP;
        let below = 1.0 + SCREEN.height + STAND + GAP;
        match self.edge {
            Edge::Right => (Point::new(left, 1.0), Point::new(right, 1.0)),
            Edge::Left => (Point::new(right, 1.0), Point::new(left, 1.0)),
            Edge::Bottom => (Point::new(center, 1.0), Point::new(center, below)),
            Edge::Top => (Point::new(center, below), Point::new(center, 1.0)),
        }
    }
}

impl<M> canvas::Program<M> for Desk {
    type State = ();

    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        // The software renderer only repaints what lies inside the old shapes
        // and misses their blurred outermost pixels. This shape covers them.
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), style::BACKGROUND);
        let (own, peer) = self.places(bounds.size());
        let here = self.pointer == Pointer::Here;
        draw_screen(&mut frame, own, "Dieser Rechner", true, here);
        draw_screen(&mut frame, peer, &self.peer, self.connected, !here);
        vec![frame.into_geometry()]
    }
}

fn draw_screen(frame: &mut canvas::Frame, at: Point, name: &str, lit: bool, pointer: bool) {
    let line = match (lit, pointer) {
        (true, true) => style::SIGNAL,
        (true, false) => style::MUTED,
        (false, _) => style::BORDER,
    };
    let frame_line = 2.0;
    let inside = Path::rounded_rectangle(
        Point::new(at.x + frame_line, at.y + frame_line),
        Size::new(
            SCREEN.width - 2.0 * frame_line,
            SCREEN.height - 2.0 * frame_line,
        ),
        4.0.into(),
    );
    frame.fill(&Path::rounded_rectangle(at, SCREEN, 6.0.into()), line);
    frame.fill(&inside, if lit { style::WELL } else { style::CARD });
    let middle = at.x + SCREEN.width / 2.0;
    let bottom = at.y + SCREEN.height;
    frame.fill_rectangle(
        Point::new(middle - 5.0, bottom + 1.0),
        Size::new(10.0, STAND - 5.0),
        line,
    );
    frame.fill_rectangle(
        Point::new(middle - 26.0, bottom + STAND - 4.0),
        Size::new(52.0, 3.0),
        line,
    );
    let text_at = if pointer { 30.0 } else { SCREEN.height / 2.0 };
    frame.fill_text(Text {
        content: shorten(name),
        position: Point::new(middle, at.y + text_at),
        color: if lit { style::TEXT } else { style::MUTED },
        size: Pixels(14.0),
        font: BOLD,
        align_x: Alignment::Center,
        align_y: alignment::Vertical::Center,
        ..Text::default()
    });
    if pointer {
        draw_pointer(frame, Point::new(middle - 8.0, at.y + 50.0));
    }
}

fn shorten(name: &str) -> String {
    const LONGEST: usize = 18;
    if name.chars().count() <= LONGEST {
        return name.to_owned();
    }
    let start: String = name.chars().take(LONGEST - 1).collect();
    format!("{start}…")
}

/// The usual arrow, its tip at `tip`.
fn draw_pointer(frame: &mut canvas::Frame, tip: Point) {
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
            path.line_to(Point::new(tip.x + x, tip.y + y));
        }
        path.close();
    });
    frame.fill(&arrow, style::ACCENT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_fit() {
        assert_eq!(shorten("wohnzimmer"), "wohnzimmer");
        let short = shorten("ein-sehr-langer-rechnername");
        assert_eq!(short.chars().count(), 18);
        assert!(short.ends_with('…'));
    }
}
