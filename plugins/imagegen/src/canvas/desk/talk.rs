//! The one box where all is said: what a new drawing is of, how a picture is to be changed, what a card says. What is picked
//! decides which of these it is.

use gpui::{div, font, px, AnyElement, CursorStyle, FontWeight, TextRun};
use lang::{tr, trf, Text};

use super::parts::{colored, filled, icon, panel, round, tip, FONT};
use super::shown::Look;
use super::*;
use crate::canvas::icons;

/// A line of the text, how large its letters are, and as many lines as it grows to.
const LINE: f32 = 22.5;
const LETTER: f32 = 15.;
const MOST: usize = 6;
/// Around everything in it, between its parts, and the height of its second row.
const PAD: f32 = 8.;
const GAP: f32 = 6.;
const ROW: f32 = 36.;
const SECOND: f32 = 42.;
/// How far it is from the window's edge, and from what opens above it.
const OFF: f32 = 16.;
const MENU: f32 = 10.;

pub(super) const WHAT: Text = Text::new("想画什么？", "What do you want to create?");

/// What the text in it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edits {
    /// Of the first drawing on an empty canvas.
    First,
    /// Of a drawing that is to be made.
    New,
    /// Of one that is to be made of all the pictures that are picked.
    Several,
    /// What a card or a drawing has itself.
    Own(Id),
    /// Of a drawing that is to be made of this picture.
    Change(Id),
    /// Of one in which only the painted part is another one.
    Paint,
}

/// Where the box is.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Box_ {
    pub left: f32,
    pub wide: f32,
    /// From the bottom of the window to where something may open above it.
    pub above: f32,
}

/// "2 张 · 约 $0.07", or what it is paid with where the price is not known.
pub(super) fn fee(draw: &Draw) -> String {
    let count = draw.count;
    let images = lang::count(count, "image", "images");
    match (draw.lane, draw.price()) {
        (Lane::Account, _) => trf!("订阅 · {count} 张", "Plan · {images}"),
        (_, Some(price)) => trf!("{count} 张 · 约 {}", "{images} · ~{}", dollars(price)),
        (_, None) => trf!("密钥 · {count} 张", "Key · {images}"),
    }
}

pub(super) fn dollars(price: f64) -> String {
    let places = if price < 0.1 { 3 } else { 2 };
    format!("${price:.places$}")
}

fn plain(text: &str) -> TextRun {
    TextRun {
        len: text.len(),
        font: font(FONT),
        color: theme::text(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// How long that is on the button.
fn fee_long(fee: &str, window: &Window) -> f32 {
    let (fee, run) = (SharedString::from(fee.to_string()), plain(fee));
    let line = window.text_system().shape_line(fee, px(13.), &[run], None);
    f32::from(line.width).ceil()
}

impl Desk {
    pub(super) fn edits_now(&self) -> Edits {
        if self.large.as_ref().is_some_and(Large::paints) {
            return Edits::Paint;
        }
        match self.picked[..] {
            [id] => match self.board.graph.node(id).map(|n| &n.kind) {
                Some(Kind::Picture(_)) => Edits::Change(id),
                Some(_) => Edits::Own(id),
                None => Edits::New,
            },
            [] if self.board.graph.nodes.is_empty() => Edits::First,
            [] => Edits::New,
            _ if self.several().is_empty() => Edits::New,
            _ => Edits::Several,
        }
    }

    /// The boxes with pictures among those that are picked, as many as go into one drawing.
    fn several(&self) -> Vec<Id> {
        let has = |id: &&Id| self.board.picture(**id).is_some();
        let all = self.picked.iter().filter(has).copied();
        all.take(crate::MAX_REFERENCES).collect()
    }

    /// What the box asks for while nothing is in it.
    pub(super) fn hint(&self) -> &'static str {
        let graph = &self.board.graph;
        match self.edits {
            Edits::First => tr!("写一句，按回车就画", "Describe an image, then press Enter"),
            Edits::New => WHAT.s(),
            Edits::Several => tr!(
                "想怎么改？选中的图都会用上",
                "Describe the change. All selected images are used."
            ),
            Edits::Change(_) => tr!(
                "想怎么改？会另画一张",
                "Describe the change for a new image"
            ),
            Edits::Own(id) => match graph.draw(id) {
                None => tr!(
                    "写一句，连着的图都会用上",
                    "Describe something all linked images use"
                ),
                Some(_) if graph.references(id).is_empty() => WHAT.s(),
                Some(_) => tr!("想怎么改？", "What do you want to change?"),
            },
            Edits::Paint => tr!(
                "涂过的地方要变成什么？",
                "What should the painted area become?"
            ),
        }
    }

    /// The box has the text that it is for now.
    pub(super) fn refill(&mut self, cx: &mut Context<Self>) {
        self.edits = self.edits_now();
        let text = match self.edits {
            Edits::First | Edits::New | Edits::Several => &self.draft[..],
            Edits::Change(id) => self.says.get(&id).map_or("", |s| s),
            Edits::Own(id) => self.board.graph.text(id).unwrap_or_default(),
            Edits::Paint => self.large.as_ref().map_or("", |l| &l.text),
        };
        let hint = self.hint();
        let text = text.to_string();
        self.fresh = true;
        self.field.update(cx, |f, cx| {
            f.hint(hint);
            if f.text() == text {
                f.forget();
            } else {
                f.set(&text, cx);
            }
        });
    }

    pub(super) fn typed(&mut self, said: &Said, window: &mut Window, cx: &mut Context<Self>) {
        match said {
            Said::Changed => {
                (self.fresh, self.menu) = (false, None);
                let text = self.field.read(cx).text().to_string();
                match self.edits {
                    Edits::First | Edits::New | Edits::Several => self.draft = text,
                    Edits::Change(id) => {
                        self.says.insert(id, text);
                    }
                    Edits::Paint => {
                        if let Some(large) = &mut self.large {
                            large.text = text;
                        }
                    }
                    Edits::Own(id) => {
                        if self.typing != Some(id) {
                            self.keep(cx);
                            self.typing = Some(id);
                        }
                        if let Some(own) = self.board.graph.text_mut(id) {
                            *own = text;
                        }
                        self.changed(cx);
                    }
                }
                cx.notify();
            }
            Said::Files(paths) => {
                let to = self.takes_pictures();
                self.add_files(paths.clone(), to, None, cx);
            }
            Said::Full => self.say(Text::new("太长了，放不下", "This is too long to fit"), cx),
            Said::Enter => self.send(window, cx),
        }
    }

    /// Draws what is said.
    pub(super) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let text = self.field.read(cx).text().trim().to_string();
        let draws = match self.edits {
            Edits::Paint => return self.send_paint(text, window, cx),
            Edits::Own(id) if self.board.graph.draw(id).is_some() => {
                if self.busy(id).is_some() {
                    return self.say(
                        Text::new(
                            "这张还在画，画好了再改",
                            "This image is still being created. Change it when it’s done.",
                        ),
                        cx,
                    );
                }
                return self.draw(id, cx);
            }
            _ if text.is_empty() => return,
            Edits::First | Edits::New => {
                self.draft.clear();
                let draw = Draw {
                    text,
                    ..self.usual()
                };
                Some(self.add_here(Kind::Draw(draw), cx))
            }
            Edits::Several => {
                let all = self.several();
                self.draft.clear();
                let new = self.go_on(all[0], text, None, cx);
                for from in &all[1..] {
                    if let Some(id) = new {
                        let _ = self.board.graph.link(*from, id);
                    }
                }
                new
            }
            Edits::Change(id) => {
                self.says.remove(&id);
                self.go_on(id, text, None, cx)
            }
            // The words of a card, drawn as they are.
            Edits::Own(id) => self.go_on(id, String::new(), None, cx),
        };
        if let Some(id) = draws {
            self.draw(id, cx);
        }
    }

    /// Something of the text it says can be drawn.
    fn ready(&self, cx: &gpui::App) -> bool {
        match self.edits {
            Edits::Own(id) if self.board.graph.draw(id).is_some() => {
                !self.board.graph.prompt(id).is_empty()
            }
            Edits::Paint => {
                let painted = self.large.as_ref().is_some_and(Large::is_painted);
                painted && !self.field.read(cx).text().trim().is_empty()
            }
            _ => !self.field.read(cx).text().trim().is_empty(),
        }
    }

    /// The button that draws. It is orange if something is to be done, and dark if what is there is right already.
    fn go(&self, cx: &mut Context<Self>) -> AnyElement {
        let own = match self.edits {
            Edits::Own(id) => self.board.graph.draw(id).map(|d| (id, d.count)),
            _ => None,
        };
        let busy = own.and_then(|(id, _)| self.busy(id));
        let stops = busy.is_some_and(|b| b.can_stop());
        let (dark, light) = (theme::text(), theme::panel());
        let white = gpui::white();
        let done = own.is_some_and(|(id, _)| self.board.right(id));
        let (back, color, says) = match (busy, self.ready(cx)) {
            (Some(_), _) if stops => (
                dark,
                light,
                tr!("停下还没送出的", "Stop what hasn’t been sent").to_string(),
            ),
            (Some(_), _) => (
                theme::fill(),
                theme::pale(),
                tr!("正在画，已经送出", "Creating. It’s already been sent.").to_string(),
            ),
            (None, false) => (
                theme::fill(),
                theme::pale(),
                tr!("先写下想画什么", "Describe what you want first").to_string(),
            ),
            (None, true) if done => {
                let count = own.map_or(1, |o| o.1);
                (
                    dark,
                    light,
                    trf!(
                        zh: ("再画 {count} 张，加在后面"),
                        en: ("Create {} and keep the ones here", lang::count(count, "more image", "more images"))
                    ),
                )
            }
            (None, true) => (
                theme::accent(),
                white,
                tr!("画（回车）", "Create (Enter)").to_string(),
            ),
        };
        let button = div()
            .id("send")
            .size(px(34.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(17.))
            .bg(back)
            .tooltip(tip(says))
            .child(icon(
                if stops { icons::STOP } else { icons::SEND },
                19.,
                color,
            ));
        let works = stops || (busy.is_none() && self.ready(cx));
        let button = if works {
            let over = if back == theme::accent() {
                theme::accent_over()
            } else {
                back.opacity(0.85)
            };
            button
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(over))
                .on_click(cx.listener(move |d, _, window, cx| match own {
                    Some((id, _)) if stops => d.stop(Some(id), cx),
                    _ => d.send(window, cx),
                }))
        } else {
            button
        };
        button.into_any_element()
    }

    /// What the button draws, as far as it is known before.
    fn next(&self) -> Draw {
        let own = |id| self.board.graph.draw(id).cloned();
        let one = |draw| Draw { count: 1, ..draw };
        let draw = match (self.edits, self.large.as_ref().map(Large::draws)) {
            (Edits::Own(id), _) | (Edits::Paint, Some(Ok(id))) => own(id),
            (Edits::Paint, Some(Err(Some(id)))) => own(id).map(one),
            _ => None,
        };
        draw.unwrap_or_else(|| self.usual())
    }

    /// What the next one costs, with the shape it gets if that is set.
    fn fee_text(&self) -> String {
        let draw = self.next();
        let (fee, shape) = (fee(&draw), draw.shape().ratio);
        if self.edits == Edits::Paint || shape == "auto" {
            return fee;
        }
        format!("{shape} · {fee}")
    }

    fn fee_button(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.edits == Edits::Paint {
            let row = div().px(px(6.)).flex_none().whitespace_nowrap();
            let row = row.text_color(theme::faint()).child(self.fee_text());
            return row.into_any_element();
        }
        let open = matches!(self.menu, Some(Menu::Set | Menu::Model));
        div()
            .id("fee")
            .h(px(32.))
            .px(px(10.))
            .flex_none()
            .flex()
            .items_center()
            .rounded(px(16.))
            .whitespace_nowrap()
            .text_color(theme::faint())
            .cursor(CursorStyle::PointingHand)
            .when(open, |s| s.bg(theme::fill()))
            .hover(|s| s.bg(theme::fill()))
            .tooltip(tip(tr!(
                "张数、比例、画质、改写",
                "Images, shape, quality, and prompt"
            )))
            .on_click(cx.listener(|d, _, _, cx| d.toggle(Menu::Set, cx)))
            .child(self.fee_text())
            .into_any_element()
    }

    pub(super) fn toggle(&mut self, menu: Menu, cx: &mut Context<Self>) {
        let same = |a: &Menu, b: &Menu| std::mem::discriminant(a) == std::mem::discriminant(b);
        let open = self.menu.as_ref().is_some_and(|m| same(m, &menu));
        self.menu = (!open).then_some(menu);
        self.moves.forget(|k| *k == Key::Menu);
        cx.notify();
    }

    /// The picture of what is picked, or what stands for it.
    fn me(&mut self, id: Id, cx: &mut Context<Self>) -> AnyElement {
        let name = self.board.picture(id).map(String::from);
        let shown = name.map(|n| self.own(&n, Look::Tiny, cx));
        let picture = shown.as_ref().and_then(|s| filled(s, 11.));
        let stands = picture.is_none().then(|| {
            let data = match self.board.graph.is_words(id) {
                true => icons::WORDS,
                false => icons::DRAW,
            };
            icon(data, 19., theme::faint())
        });
        div()
            .relative()
            .size(px(ROW))
            .flex_none()
            .rounded(px(11.))
            .bg(theme::fill())
            .flex()
            .items_center()
            .justify_center()
            .children(stands)
            .children(picture)
            .into_any_element()
    }

    /// What goes into a drawing: cards, and pictures, each of which can be taken off.
    fn parts(&mut self, id: Id, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut all = Vec::new();
        let paint = self.board.graph.draw(id).is_some_and(|d| d.paint.is_some());
        for (n, from) in self.board.graph.words(id).into_iter().enumerate() {
            let text = self.board.graph.text(from).unwrap_or_default().trim();
            let text = if text.is_empty() {
                tr!("空的描述", "Empty description")
            } else {
                text
            }
            .to_string();
            let chip = div()
                .h(px(30.))
                .max_w(px(150.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(10.))
                .bg(theme::fill())
                .text_size(px(12.))
                .text_color(theme::faint())
                .child(div().min_w_0().truncate().child(text));
            all.push(self.part(("words", n), chip, Link { from, to: id }, cx));
        }
        for (n, from) in self.board.graph.references(id).into_iter().enumerate() {
            let name = self.board.picture(from).map(String::from);
            let shown = name.map(|n| self.own(&n, Look::Tiny, cx));
            let picture = shown.as_ref().and_then(|s| filled(s, 9.));
            let brush = (n == 0 && paint).then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(9.))
                    .bg(gpui::black().opacity(0.35))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(icons::BRUSH, 17., gpui::white()))
            });
            let chip = div()
                .relative()
                .size(px(30.))
                .rounded(px(9.))
                .bg(theme::fill())
                .flex()
                .items_center()
                .justify_center()
                .children(
                    picture
                        .is_none()
                        .then(|| icon(icons::PICTURE, 15., theme::pale())),
                )
                .children(picture)
                .children(brush);
            all.push(self.part(("reference", n), chip, Link { from, to: id }, cx));
        }
        all
    }

    fn part(
        &self,
        name: (&'static str, usize),
        chip: gpui::Div,
        link: Link,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let take = div()
            .id(("off", name.1 * 2 + usize::from(name.0 == "words")))
            .absolute()
            .right(px(-4.))
            .top(px(-4.))
            .size(px(16.))
            .rounded(px(8.))
            .bg(theme::text())
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::PointingHand)
            .invisible()
            .group_hover("part", |s| s.visible())
            .on_click(cx.listener(move |d, _, _, cx| {
                cx.stop_propagation();
                d.take_off(link, cx);
            }))
            .child(icon(icons::CLOSE, 10., theme::panel()));
        let painted = name == ("reference", 0)
            && self
                .board
                .graph
                .draw(link.to)
                .is_some_and(|d| d.paint.is_some());
        let says = match (name.0, painted) {
            ("words", _) => tr!(
                "一句共用的描述，点一下去改",
                "Shared description. Click to edit."
            ),
            (_, true) => tr!(
                "只改涂过的地方，点一下重新涂",
                "Changes only the painted area. Click to paint again."
            ),
            _ => tr!(
                "参考图，点一下找到它",
                "Reference image. Click to go to it."
            ),
        };
        div()
            .id(name)
            .group("part")
            .relative()
            .flex_none()
            .cursor(CursorStyle::PointingHand)
            .tooltip(tip(says))
            .on_click(cx.listener(move |d, _, _, cx| {
                if painted {
                    return d.paint_again(link.to, cx);
                }
                d.pick(link.from);
                d.reveal(link.from);
                cx.notify();
            }))
            .child(chip)
            .child(take)
            .into_any_element()
    }

    /// Something does not go into a drawing any more. What was painted on it goes with it.
    pub(super) fn take_off(&mut self, link: Link, cx: &mut Context<Self>) {
        self.keep(cx);
        let first = self.board.graph.references(link.to).first() == Some(&link.from);
        if let Some(draw) = self.board.graph.draw_mut(link.to).filter(|_| first) {
            draw.paint = None;
        }
        self.board.graph.unlink(link);
        self.changed(cx);
    }

    /// How many lines the text takes in a box that is so wide.
    fn count_lines(&self, wide: f32, window: &Window, cx: &gpui::App) -> usize {
        let field = self.field.read(cx);
        let text = SharedString::from(field.text().to_string());
        if text.is_empty() {
            return 1;
        }
        let run = plain(&text);
        let system = window.text_system();
        let laid = system.shape_text(text, px(LETTER), &[run], Some(px(wide)), None);
        let rows = laid.unwrap_or_default();
        let rows = rows.iter().map(|l| l.wrap_boundaries().len() + 1);
        rows.sum::<usize>().clamp(1, MOST)
    }

    pub(super) fn composer(
        &mut self,
        left: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Box_) {
        let empty = self.board.graph.nodes.is_empty();
        let paints = self.edits == Edits::Paint;
        let own = match self.edits {
            Edits::Own(id) | Edits::Change(id) => Some(id),
            _ => None,
        };
        let draws = own.filter(|id| self.board.graph.draw(*id).is_some());
        let left = if paints { 0. } else { left };
        let wide: f32 = match (own, empty) {
            (Some(_), _) => 520.,
            (None, true) => 540.,
            _ => 460.,
        };
        let wide = wide.min(self.room.0 - left - 24.);
        let wide = self.moves.to(Key::Wide, wide);
        let middle = left + (self.room.0 - left) / 2.;
        // While it is on its way with the library, that is what moves it.
        let x = middle - wide / 2.;
        // A new one can be set before it is made, once something is said.
        let sets = draws.is_none() && !self.field.read(cx).text().trim().is_empty();
        // The text, what is around it in the button, and the space on both sides of that.
        let fee_wide = match sets {
            true => (fee_long(&self.fee_text(), window) + 20. + 2. * GAP).max(128.),
            false => 0.,
        };
        let inside = wide - 2. * PAD - 2.;
        let beside = match (draws, self.edits) {
            (Some(_), _) => ROW + GAP,
            (None, Edits::Paint | Edits::Several) => 34. + GAP + 8.,
            (None, Edits::Change(_) | Edits::Own(_)) => ROW + 36. + 34. + 3. * GAP,
            _ => 36. + 34. + 2. * GAP,
        };
        let room = inside - beside - fee_wide - 12.;
        let lines = self.count_lines(room, window, cx);
        let first = (lines as f32 * LINE + 12.).max(ROW);
        let high = first + 2. * PAD + 2. + if draws.is_some() { SECOND } else { 0. };
        let high = self.moves.to(Key::High, high);
        let up = if empty && !paints {
            self.room.1 / 2. - 122.
        } else {
            0.
        };
        let up = self.moves.to(Key::Up, up);
        let text = div()
            .w(px(room))
            .h(px(lines as f32 * LINE))
            .my(px(6.))
            .mx(px(6.))
            .flex_none()
            // Whoever puts the caret somewhere wants to write.
            .capture_any_mouse_down(cx.listener(|d, _, _, _| d.fresh = false))
            .child(self.field.clone());
        let me = own.map(|id| self.me(id, cx));
        let mut row = div()
            .min_h(px(ROW))
            .flex()
            .items_end()
            .gap(px(GAP))
            .when(lines == 1, |s| s.items_center());
        let more = matches!(self.menu, Some(Menu::More));
        let more = round("more", icons::MORE, 36., tr!("更多", "More"))
            .when(more, |s| s.bg(theme::fill()))
            .on_click(cx.listener(|d, _, _, cx| d.toggle(Menu::More, cx)));
        let second = match draws {
            Some(id) => {
                row = row.children(me).child(text);
                let parts = self.parts(id, cx);
                let add = colored(
                    "add_to",
                    icons::ADD,
                    30.,
                    tr!(
                        "加一张参考图或一句描述",
                        "Add a reference image or description"
                    ),
                    theme::faint(),
                )
                .on_click(cx.listener(|d, _, _, cx| d.toggle(Menu::Add, cx)));
                let second = div()
                    .h(px(SECOND))
                    .pt(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(GAP))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(px(3.))
                            .pt(px(4.))
                            .mt(px(-4.))
                            .flex()
                            .items_center()
                            .gap(px(GAP))
                            .overflow_hidden()
                            .children(parts)
                            .child(add),
                    )
                    .child(self.fee_button(cx))
                    .child(more)
                    .child(self.go(cx));
                Some(second)
            }
            None => {
                let add = matches!(self.edits, Edits::First | Edits::New).then(|| {
                    round(
                        "add",
                        icons::ADD,
                        36.,
                        tr!(
                            "加一张图，或一句共用的描述",
                            "Add an image or a shared description"
                        ),
                    )
                    .on_click(cx.listener(|d, _, _, cx| d.toggle(Menu::Add, cx)))
                });
                let has = me.is_some();
                row = row
                    .children(me)
                    .children(add)
                    .when(matches!(self.edits, Edits::Paint | Edits::Several), |s| {
                        s.pl(px(8.))
                    })
                    .child(text)
                    .child(div().flex_1())
                    .children(sets.then(|| self.fee_button(cx)))
                    .children(has.then_some(more))
                    .child(self.go(cx));
                None
            }
        };
        let place = Box_ {
            left: x,
            wide,
            above: OFF + high + up + MENU,
        };
        let all = panel(25.)
            .absolute()
            .left(px(x))
            .bottom(px(OFF + up))
            .w(px(wide))
            .h(px(high))
            .p(px(PAD))
            .overflow_hidden()
            .font_weight(FontWeight::NORMAL)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(row)
            .children(second);
        (all.into_any_element(), place)
    }
}
