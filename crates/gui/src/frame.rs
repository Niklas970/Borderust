//! The own title bar and the edges to resize the window, in the looks of
//! Faderust.

use iced::{
    Alignment, Background, Border, Color, Element, Length, Point, Rectangle, Renderer, Size, Theme,
    color,
    mouse::{Cursor, Interaction},
    widget::{
        Canvas, button,
        canvas::{self, Geometry, LineCap, LineJoin, Path, Stroke},
        container, image, mouse_area, row, space, stack, text,
    },
    window::Direction,
};

use crate::{
    ICON, ICON_SIZE,
    style::{self, BOLD},
    window::Message,
};

const HEIGHT: f32 = 48.0;
const LOGO: f32 = 28.0;
const BUTTON_WIDTH: f32 = 44.0;
const EDGE: f32 = 5.0;
const CORNER: f32 = 12.0;
const CLOSE: Color = color!(0xc42b1c);

/// What the title bar and the edges do to the window.
#[derive(Debug, Clone, Copy)]
pub enum Action {
    /// The mouse button went down on the title bar, moved there or went up.
    Press,
    Move(Point),
    LetGo,
    Resize(Direction),
    Minimize,
    Maximize,
    Close,
}

/// Whether the title bar is held. The window only starts to follow the mouse
/// after a few pixels: moving it at once would swallow the double click.
#[derive(Debug, Clone, Copy, Default)]
pub struct Hold {
    held: bool,
    from: Option<Point>,
}

impl Hold {
    const PLAY: f32 = 4.0;

    /// True once the window should follow the mouse.
    pub fn update(&mut self, action: Action) -> bool {
        match action {
            Action::Press => {
                *self = Self {
                    held: true,
                    from: None,
                }
            }
            Action::Move(point) if self.held => {
                let from = *self.from.get_or_insert(point);
                if point.distance(from) >= Self::PLAY {
                    *self = Self::default();
                    return true;
                }
            }
            Action::Move(_) => {}
            _ => *self = Self::default(),
        }
        false
    }
}

/// The picture of the program. Made once, or it would be loaded anew each time.
pub fn logo() -> image::Handle {
    image::Handle::from_rgba(ICON_SIZE, ICON_SIZE, ICON)
}

pub fn title_bar<'a>(
    logo: &image::Handle,
    choice: Element<'a, Message>,
    maximized: bool,
) -> Element<'a, Message> {
    let c = style::colors();
    let bar = row![
        image(logo.clone()).width(LOGO).height(LOGO),
        text("BORDERUST").size(14).font(BOLD),
        text(format!("v{}", borderust_core::VERSION))
            .size(12)
            .color(c.muted),
        space::horizontal(),
        choice,
        row![
            window_button(Glyph::Minimize, Action::Minimize),
            window_button(
                if maximized {
                    Glyph::Restore
                } else {
                    Glyph::Maximize
                },
                Action::Maximize
            ),
            window_button(Glyph::Close, Action::Close),
        ],
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    let bar = container(bar)
        .padding(iced::Padding::ZERO.left(12))
        .height(HEIGHT)
        .style(move |_| container::background(c.card));
    mouse_area(bar)
        .on_press(Message::Frame(Action::Press))
        .on_move(|point| Message::Frame(Action::Move(point)))
        .on_release(Message::Frame(Action::LetGo))
        .on_double_click(Message::Frame(Action::Maximize))
        .into()
}

/// A visible border around the window, with edges to resize it.
pub fn around(content: Element<'_, Message>, maximized: bool) -> Element<'_, Message> {
    if maximized {
        return content;
    }
    let c = style::colors();
    let framed = container(content)
        .padding(1)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::background(c.border));
    let (fill, edge, corner) = (Length::Fill, EDGE.into(), CORNER.into());
    let (left, right) = (Alignment::Start, Alignment::End);
    let (top, bottom) = (Alignment::Start, Alignment::End);
    let grips = [
        (Direction::North, fill, edge, left, top),
        (Direction::South, fill, edge, left, bottom),
        (Direction::West, edge, fill, left, top),
        (Direction::East, edge, fill, right, top),
        (Direction::NorthWest, corner, corner, left, top),
        (Direction::NorthEast, corner, corner, right, top),
        (Direction::SouthWest, corner, corner, left, bottom),
        (Direction::SouthEast, corner, corner, right, bottom),
    ];
    let grips = grips.map(|(direction, width, height, x, y)| {
        container(grip(direction, width, height))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(x)
            .align_y(y)
            .into()
    });
    stack([framed.into()].into_iter().chain(grips)).into()
}

fn grip<'a>(direction: Direction, width: Length, height: Length) -> Element<'a, Message> {
    let cursor = match direction {
        Direction::North | Direction::South => Interaction::ResizingVertically,
        Direction::East | Direction::West => Interaction::ResizingHorizontally,
        Direction::NorthWest | Direction::SouthEast => Interaction::ResizingDiagonallyDown,
        Direction::NorthEast | Direction::SouthWest => Interaction::ResizingDiagonallyUp,
    };
    mouse_area(space().width(width).height(height))
        .on_press(Message::Frame(Action::Resize(direction)))
        .interaction(cursor)
        .into()
}

fn window_button<'a>(glyph: Glyph, action: Action) -> Element<'a, Message> {
    let picture = Canvas::new(glyph).width(Length::Fill).height(Length::Fill);
    button(picture)
        .width(BUTTON_WIDTH)
        .height(Length::Fill)
        .padding(0)
        .on_press(Message::Frame(action))
        .style(move |_, status| {
            let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let fill = if glyph == Glyph::Close {
                CLOSE
            } else {
                style::colors().border
            };
            button::Style {
                background: hot.then_some(Background::Color(fill)),
                border: Border::default(),
                ..button::Style::default()
            }
        })
        .into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Glyph {
    Minimize,
    Maximize,
    Restore,
    Close,
}

impl canvas::Program<Message> for Glyph {
    type State = ();

    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        cursor: Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let hot = cursor.is_over(bounds);
        let color = if hot && *self == Self::Close {
            Color::WHITE
        } else {
            style::colors().text
        };
        let line = Stroke::default()
            .with_color(color)
            .with_width(1.6)
            .with_line_cap(LineCap::Round)
            .with_line_join(LineJoin::Round);
        let center = frame.center();
        let at = |x: f32, y: f32| Point::new(center.x + x, center.y + y);
        let square =
            |x, y, side| Path::rounded_rectangle(at(x, y), Size::new(side, side), 1.5.into());
        match self {
            Self::Minimize => frame.stroke(&Path::line(at(-5.5, 0.0), at(5.5, 0.0)), line),
            Self::Maximize => frame.stroke(&square(-5.5, -5.5, 11.0), line),
            Self::Restore => {
                frame.stroke(&square(-5.5, -2.5, 8.0), line);
                let behind = Path::new(|path| {
                    path.move_to(at(-2.5, -5.5));
                    path.line_to(at(5.5, -5.5));
                    path.line_to(at(5.5, 2.5));
                });
                frame.stroke(&behind, line);
            }
            Self::Close => {
                frame.stroke(&Path::line(at(-5.0, -5.0), at(5.0, 5.0)), line);
                frame.stroke(&Path::line(at(5.0, -5.0), at(-5.0, 5.0)), line);
            }
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_follows_only_a_real_pull() {
        let mut hold = Hold::default();
        let mut moved = |action| hold.update(action);
        let at = |x| Action::Move(Point::new(x, 0.0));
        assert!(!moved(at(0.0)) && !moved(at(50.0)));
        assert!(!moved(Action::Press) && !moved(at(50.0)) && !moved(at(52.0)));
        assert!(!moved(Action::LetGo) && !moved(at(90.0)));
        assert!(!moved(Action::Press) && !moved(at(50.0)) && moved(at(55.0)));
        assert!(!moved(at(90.0)));
    }
}
