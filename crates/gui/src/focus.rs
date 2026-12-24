//! Lets the keyboard reach what iced only offers to the mouse. Tab moves the
//! focus, a frame shows where it is.

use iced::{
    Border, Color, Element, Event, Length, Rectangle, Renderer, Shadow, Size, Theme, Vector,
    advanced::{
        self, Clipboard, Layout, Shell, Widget,
        layout::{Limits, Node},
        mouse as pointer, overlay,
        renderer::{Quad, Style},
        widget::{
            Operation, Tree,
            operation::Focusable,
            tree::{State as TreeState, Tag},
        },
    },
    keyboard::{self, Key, key::Named},
    mouse,
    widget::Button,
};

use crate::{style, window::Message};

/// Around the content.
const DISTANCE: f32 = 2.0;
const THICK: f32 = 2.0;

/// Something to operate, and what the keys do with it.
pub struct Focus<'a> {
    content: Element<'a, Message>,
    enter: Option<Message>,
    less: Option<Message>,
    more: Option<Message>,
}

/// A button that also listens to enter and space. Without a message it is off.
pub fn press<'a>(
    button: Button<'a, Message>,
    message: impl Into<Option<Message>>,
) -> Element<'a, Message> {
    let enter = message.into();
    let content = button.on_press_maybe(enter.clone()).into();
    let (less, more) = (None, None);
    Element::new(Focus {
        content,
        enter,
        less,
        more,
    })
}

/// Something that is on or off. The arrows, enter and space switch it.
pub fn switch<'a>(
    content: impl Into<Element<'a, Message>>,
    on: bool,
    other: Message,
) -> Element<'a, Message> {
    Element::new(Focus {
        content: content.into(),
        enter: Some(other.clone()),
        less: on.then(|| other.clone()),
        more: (!on).then_some(other),
    })
}

/// The arrows send the other two.
pub fn step<'a>(
    content: impl Into<Element<'a, Message>>,
    less: Option<Message>,
    more: Option<Message>,
) -> Element<'a, Message> {
    let (content, enter) = (content.into(), None);
    Element::new(Focus {
        content,
        enter,
        less,
        more,
    })
}

impl Focus<'_> {
    fn can_focus(&self) -> bool {
        self.enter.is_some() || self.less.is_some() || self.more.is_some()
    }

    fn answer(&self, key: &Key) -> Option<&Message> {
        let Key::Named(key) = key else {
            return None;
        };
        match key {
            Named::Enter | Named::Space => self.enter.as_ref(),
            Named::ArrowLeft | Named::ArrowUp => self.less.as_ref(),
            Named::ArrowRight | Named::ArrowDown => self.more.as_ref(),
            _ => None,
        }
    }
}

#[derive(Default)]
struct State {
    focused: bool,
}

impl Focusable for State {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
    }
}

impl Widget<Message, Theme, Renderer> for Focus<'_> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn tag(&self) -> Tag {
        Tag::of::<State>()
    }

    fn state(&self) -> TreeState {
        TreeState::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let content = self.content.as_widget_mut();
        content.layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if self.can_focus() {
            let state = tree.state.downcast_mut::<State>();
            operation.focusable(None, layout.bounds(), state);
        }
        let content = self.content.as_widget_mut();
        content.operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: pointer::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let state = tree.state.downcast_mut::<State>();
        if !state.focused {
            return;
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                state.focused = false;
                shell.request_redraw();
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
                if modifiers.is_empty() =>
            {
                if let Some(message) = self.answer(key) {
                    shell.publish(message.clone());
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &Style,
        layout: Layout<'_>,
        cursor: pointer::Cursor,
        viewport: &Rectangle,
    ) {
        let content = self.content.as_widget();
        content.draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if self.can_focus() && tree.state.downcast_ref::<State>().focused {
            let frame = Quad {
                bounds: layout.bounds().expand(DISTANCE),
                border: Border {
                    color: style::colors().text,
                    width: THICK,
                    radius: 8.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            };
            advanced::Renderer::fill_quad(renderer, frame, Color::TRANSPARENT);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: pointer::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> pointer::Interaction {
        let content = self.content.as_widget();
        content.mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'a, Message, Theme, Renderer>> {
        let content = self.content.as_widget_mut();
        let tree = &mut tree.children[0];
        content.overlay(tree, layout, renderer, viewport, translation)
    }
}
