//! How a value, the lack of one, and the text of others are drawn and said. What this program says of a value has an edge
//! round it, and so has a mark: neither can be taken for text of others, with or without colours (SM-REQ-322 to 324, 335
//! to 339).

use gpui::accesskit::Node;
use gpui::prelude::*;
use gpui::{div, relative, rems, AnyElement, Context, Div, Role, SharedString, Stateful, Window};

#[cfg(feature = "trial")]
use super::view::words_of;
use super::Shell;
use crate::metrics::outside::{mark, Outside, Piece};
use crate::processes::field::{before, members, missing, Cell, Part, State};
#[cfg(feature = "trial")]
use crate::source::Shown;
use crate::theme::{color, font, Palette};
use crate::words;

/// What this program says beside a text of others.
fn boxed(words: SharedString, colors: Palette) -> gpui::Div {
    div()
        .flex_none()
        .px(rems(0.4))
        .rounded(rems(0.4))
        .text_color(color(colors.faint))
        .map(|d| match colors.contrast {
            true => d
                .border_1()
                .border_dashed()
                .border_color(color(colors.edge)),
            false => d.bg(color(colors.fill)),
        })
        .child(words)
}

/// A few letters of this program on a ground of their own, such as how many something is.
pub fn pill(words: SharedString, colors: Palette) -> gpui::Div {
    boxed(words, colors).text_xs().rounded_full()
}

/// Each piece is an element of its own, so that letters written from the right move nothing beside them. In a line what
/// there is no room for is left out, which is to be seen.
fn pieces(of: &Outside, is_line: bool, colors: Palette) -> Vec<AnyElement> {
    if of.is_empty() {
        return vec![boxed(words::BLANK.text(), colors).into_any_element()];
    }
    let pieces = of.pieces().into_iter().enumerate();
    let pieces = pieces.map(|(n, piece)| match piece {
        // How it begins says the most: what comes after that gives way first.
        Piece::Plain(text) => div()
            .min_w_0()
            .when(is_line, |d| d.truncate())
            .when(is_line && n > 0, |d| d.flex_shrink(1000.))
            .child(text)
            .into_any_element(),
        Piece::Mark(c) => div()
            .flex_none()
            .px_1()
            .rounded_sm()
            .border_1()
            .border_color(color(colors.edge))
            .bg(color(colors.hover))
            .text_xs()
            .child(mark(c))
            .into_any_element(),
    });
    let cut = of.is_cut().then(|| boxed(words::CUT.text(), colors));
    pieces
        .chain(cut.map(IntoElement::into_any_element))
        .collect()
}

/// All of a cell, for the pointer.
struct Tip {
    view: Box<dyn Fn() -> AnyElement>,
    colors: Palette,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().pl_2().pt_3().child(
            div()
                .max_w(rems(26.))
                .px(rems(0.75))
                .py(rems(0.45))
                .rounded(rems(0.625))
                .border_1()
                .border_color(color(match self.colors.contrast {
                    true => self.colors.edge,
                    false => self.colors.line,
                }))
                .bg(color(self.colors.card))
                .shadow_lg()
                .text_color(color(self.colors.text))
                .font(font())
                .text_size(rems(0.8125))
                .line_height(relative(1.45))
                .child((self.view)()),
        )
    }
}

/// All of a cell, in as many lines as it needs, and the reasons of its states.
pub fn full(cell: &Cell, colors: Palette) -> gpui::Div {
    let part = |part: &Part| match part {
        Part::Own(text) | Part::Small(text) | Part::Unseen(text) => {
            vec![div().min_w_0().child(text.clone()).into_any_element()]
        }
        Part::Members(count) => vec![div().child(members(*count)).into_any_element()],
        Part::Outside(of) => pieces(of, false, colors),
        Part::Missing(count) => {
            vec![div().child(missing(*count)).into_any_element()]
        }
        Part::State(state) => vec![boxed(state.whole(), colors).min_w_0().into_any_element()],
    };
    let parts: Vec<_> = cell.iter().flat_map(part).collect();
    div()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .children(parts)
}

impl Shell {
    pub(super) fn tip(
        &self,
        view: impl Fn() -> AnyElement + Clone + 'static,
    ) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
        let colors = self.colors();
        move |_, cx| {
            let view = view.clone();
            let tip = Tip {
                view: Box::new(view),
                colors,
            };
            cx.new(|_| tip).into()
        }
    }

    /// Something this program says in the place of a value.
    #[cfg(feature = "trial")]
    pub(super) fn state(&self, id: SharedString, words: SharedString) -> AnyElement {
        let colors = self.colors();
        div()
            .px_1()
            .rounded_sm()
            .border_1()
            .border_dashed()
            .border_color(color(colors.edge))
            .text_color(color(colors.faint))
            .child(words_of(id, words))
            .into_any_element()
    }

    #[cfg(feature = "trial")]
    pub(super) fn shown<T>(
        &self,
        id: impl Into<SharedString>,
        shown: Shown<T>,
        value: impl FnOnce(&Self, SharedString, T) -> AnyElement,
    ) -> AnyElement {
        let id = id.into();
        match shown {
            Shown::Reading => self.state(id, words::READING.text()),
            Shown::Unavailable(lack) => self.state(id, State::Unavailable(lack).whole()),
            Shown::Value(of) => value(self, id, of),
        }
    }

    /// A cell in one line, with states without their reasons. Where all is this program's own no edge is needed.
    pub(super) fn in_line(
        &self,
        cell: &Cell,
        is_of_others: bool,
        colors: Palette,
    ) -> Vec<AnyElement> {
        let part = |part: &Part| match part {
            Part::Outside(of) => pieces(of, true, colors),
            Part::Unseen(_) => Vec::new(),
            Part::Small(text) => {
                let small = div().flex_none().text_xs().text_color(color(colors.faint));
                vec![small.child(text.clone()).into_any_element()]
            }
            Part::Members(count) => vec![pill(count.to_string().into(), colors).into_any_element()],
            Part::Own(text) if is_of_others => {
                vec![boxed(text.clone(), colors).text_xs().into_any_element()]
            }
            Part::Own(text) => {
                let own = div().min_w_0().truncate().child(text.clone());
                vec![own.into_any_element()]
            }
            Part::Missing(count) => {
                let short = words::MISSING_SHORT.with(&[&count.to_string()]);
                let short = boxed(short, colors).flex_shrink(1.).min_w_0().truncate();
                vec![short.text_xs().into_any_element()]
            }
            // It is one of its kind for nearly all columns of a group.
            Part::State(State::None) => {
                let none = div().text_color(color(colors.faint)).child("\u{2014}");
                vec![none.into_any_element()]
            }
            Part::State(state) if is_of_others => {
                let state = boxed(state.text(), colors)
                    .flex_shrink(1.)
                    .min_w_0()
                    .truncate();
                vec![state.into_any_element()]
            }
            Part::State(state) => {
                let state = div().min_w_0().truncate().child(state.text());
                vec![state.text_color(color(colors.faint)).into_any_element()]
            }
        };
        cell.iter().flat_map(part).collect()
    }

    pub(super) fn in_full(&self, cell: &Cell) -> gpui::Div {
        full(cell, self.colors())
    }

    #[cfg(feature = "trial")]
    pub(super) fn outside(&self, id: SharedString, of: &Outside) -> AnyElement {
        let colors = self.colors();
        div()
            .id(id)
            .role(Role::Label)
            // Of a label this is the name.
            .aria_value(of.spoken())
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .children(pieces(of, false, colors))
            .into_any_element()
    }
}

/// A text of others by itself, in as many lines as it needs.
pub fn whole_of(of: &Outside, colors: Palette) -> gpui::Div {
    div()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .children(pieces(of, false, colors))
}

/// The name of something the keyboard may be at while its values change. Said of the element itself, each change would be told
/// to a screen reader, and some read that out though nobody asked (SM-REQ-440). So the name is of a part of it that is not
/// to be seen: whoever asks has it as it is now, and nobody is told.
pub fn named_quietly(of: Stateful<Div>, name: String) -> Stateful<Div> {
    of.a11y_synthetic_children(move |parts| {
        let id = parts.synthetic_node_id("name");
        let mut part = Node::new(Role::Label);
        part.set_value(name);
        part.set_hidden();
        if parts.push_child(id, part) {
            parts.parent_node().set_labelled_by(vec![id]);
        }
    })
}

/// A part of a cell where there is one text for all of it.
pub fn within(part: &Part) -> String {
    match part {
        Part::Own(text) | Part::Small(text) | Part::Unseen(text) => text.to_string(),
        Part::Members(count) => members(*count).to_string(),
        Part::Missing(count) => missing(*count).to_string(),
        Part::Outside(of) => of.within(),
        Part::State(state) => state.text().to_string(),
    }
}

/// A cell as a screen reader says it.
pub fn spoken(cell: &Cell) -> String {
    let part = |part: &Part| match part {
        Part::Own(text) | Part::Small(text) | Part::Unseen(text) => text.to_string(),
        Part::Members(count) => members(*count).to_string(),
        Part::Missing(count) => missing(*count).to_string(),
        Part::Outside(of) => of.spoken(),
        Part::State(state) => state.whole().to_string(),
    };
    let mut all = String::new();
    for (n, of) in cell.iter().enumerate() {
        all.push_str(&before(cell, n));
        all.push_str(&part(of));
    }
    all
}
