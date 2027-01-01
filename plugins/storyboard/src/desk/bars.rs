//! What is around the picture: the names above it, the line below it, and what the program says.

use gpui::{
    list, svg, AnyElement, AnyView, BoxShadow, ClickEvent, Div, ElementId, FontWeight, Hsla,
    MouseButton, MouseDownEvent, Stateful,
};
use lang::Lang;

use super::cards::card_body;
use super::frame::LEFT;
use super::row::told;
use super::*;
use crate::board::{named, seconds, RATIOS};
use crate::{film, theme};

const FONT: &str = "Microsoft YaHei UI";
/// How high what lies behind the line below the picture is.
const BAND: f32 = 44.;

/// What a button says when the mouse rests on it.
struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .font_family(FONT)
            .text_size(px(12.))
            .line_height(px(18.))
            .px(px(8.))
            .py(px(3.))
            .rounded(px(6.))
            .border_1()
            .border_color(theme::line())
            .bg(theme::bar())
            .text_color(theme::text())
            .child(self.0.clone())
    }
}

pub(super) fn tip(words: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let words = words.into();
    move |_, cx| AnyView::from(cx.new(|_| Tip(words.clone())))
}

pub(super) fn icon(data: &'static str, color: Hsla) -> gpui::Svg {
    svg()
        .data(data.as_bytes())
        .size(px(18.))
        .flex_none()
        .text_color(color)
}

/// Where it lies nothing is drawn.
pub(super) fn over(solid: &Rc<RefCell<Vec<Bounds<Pixels>>>>) -> impl IntoElement {
    let solid = solid.clone();
    told(move |at| solid.borrow_mut().push(at))
}

/// A soft shadow under what lies on the desk.
fn lies(d: Stateful<Div>) -> Stateful<Div> {
    let shadow = BoxShadow::new(px(0.), px(3.), gpui::black().opacity(0.13));
    d.bg(theme::bar()).shadow(vec![shadow.blur_radius(px(14.))])
}

type Act = dyn Fn(&mut Desk, &ClickEvent, &mut Window, &mut Context<Desk>);

impl Desk {
    pub(super) fn button(
        &self,
        id: impl Into<ElementId>,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &ClickEvent, &mut Window, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        let act: Rc<Act> = Rc::new(act);
        div()
            .id(id)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_click(cx.listener(move |desk, event, window, cx| {
                desk.settle(cx);
                window.focus(&desk.focus, cx);
                act(desk, event, window, cx);
                cx.notify();
            }))
    }

    /// The names at the top.
    fn top(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let boards = self
            .opener(Card::Boards, tr!("分镜文件", "Boards"), cx)
            .absolute()
            .left(px(16.))
            .top(px(12.))
            .h(px(36.))
            .max_w(px(260.))
            .pl(px(14.))
            .pr(px(10.))
            .gap(px(6.))
            .rounded(px(10.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(div().min_w_0().truncate().child(name(&self.path)))
            .child(icon(icons::DOWN, theme::faint()).size(px(14.)))
            .child(over(&self.solid));
        // It begins where the name ends, however long that is.
        let after = self.spots.borrow().get("boards").map(|b| b.right());
        let ratios = self
            .opener(Card::Ratios, tr!("画面比例", "Aspect Ratio"), cx)
            .absolute()
            .left(after.unwrap_or(px(100.)) + px(10.))
            .top(px(12.))
            .h(px(36.))
            .px(px(12.))
            .rounded(px(10.))
            .text_color(theme::faint())
            .child(RATIOS[self.board.ratio].0)
            .child(over(&self.solid));
        let give = self
            .button("give", cx, |desk, _, _, cx| desk.hand_over(false, cx))
            .absolute()
            .right(px(20.))
            .top(px(12.))
            .h(px(36.))
            .px(px(18.))
            .rounded_full()
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|d| d.text_color(theme::accent()))
            .tooltip(tip(tr!(
                "打印、存 PDF，或者把线稿交给 AI（Ctrl+E）",
                "Print, save a PDF, or hand the line art to AI (Ctrl+E)"
            )))
            .child(tr!("交付", "Export"))
            .child(over(&self.solid));
        let mut all = vec![
            lies(boards).into_any_element(),
            lies(ratios).into_any_element(),
            lies(give).into_any_element(),
        ];
        if !self.fits && !self.wall {
            let whole = self.frame().stage().w / WIDE;
            let near = (self.view.k / whole * 100.).round();
            let zoom = self
                .button("zoom", cx, |desk, _, _, cx| desk.whole(cx))
                .absolute()
                // Beside the button that exports, which is wider in English.
                .right(px(match lang::current() {
                    Lang::Zh => 114.,
                    Lang::En => 130.,
                }))
                .top(px(12.))
                .h(px(36.))
                .px(px(14.))
                .rounded_full()
                .tooltip(tip(tr!(
                    "回到整格（Esc）",
                    "Back to the whole picture (Esc)"
                )))
                .child(trf!("{near}%　看整格", "{near}%  Fit"))
                .child(over(&self.solid));
            all.push(lies(zoom).into_any_element());
        }
        all
    }

    /// The button that opens one of the things that are known of a shot. Without one it has the name of what is missing.
    fn token(
        &self,
        card: Card,
        says: &'static str,
        what: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let has = !what.is_empty();
        let what = if has { what } else { says };
        self.opener(card, says, cx)
            .h(px(34.))
            .px(px(9.))
            .rounded(px(10.))
            .when(has, |d| d.font_weight(FontWeight::SEMIBOLD))
            .when(!has, |d| d.text_color(theme::pale()))
            .child(what)
    }

    /// How large it is seen, how the camera moves, and how long it is.
    fn tokens(&self, shot: usize, cx: &mut Context<Self>) -> [AnyElement; 4] {
        let is = self.board.shot(shot);
        let size = self.token(Card::Size, tr!("景别", "Shot Size"), named(is.size), cx);
        let way = self.token(Card::Way, tr!("运镜", "Camera Move"), named(is.way), cx);
        let (long, said) = self.long(shot);
        let spots = self.spots.clone();
        // It is dragged, too, so the press is what counts.
        let time = div()
            .id("time")
            .flex_none()
            .flex()
            .items_center()
            .h(px(34.))
            .px(px(9.))
            .rounded(px(10.))
            .cursor(gpui::CursorStyle::ResizeLeftRight)
            .when(self.card == Some(Card::Time), |d| d.bg(theme::well()))
            .hover(|d| d.bg(theme::hover()))
            .when(said, |d| d.font_weight(FontWeight::SEMIBOLD))
            .when(!said, |d| d.text_color(theme::pale()))
            .when(self.card != Some(Card::Time), |d| {
                d.tooltip(tip(tr!(
                    "左右拖动改时长，点一下打字",
                    "Drag left or right to change the duration, or click to type"
                )))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|desk, event: &MouseDownEvent, window, cx| {
                    desk.settle(cx);
                    desk.pause(cx);
                    window.prevent_default();
                    window.focus(&desk.focus, cx);
                    desk.begin_pull(event.position);
                }),
            )
            .child(told(move |at| {
                spots.borrow_mut().insert("time", at);
            }))
            .child(long);
        [
            size.into_any_element(),
            way.into_any_element(),
            time.into_any_element(),
            self.mic(shot, cx).into_any_element(),
        ]
    }

    /// The first picture and the last one, what is seen, and all shots.
    fn sides(&self, cx: &mut Context<Self>) -> Div {
        let last = &self.board.shot(self.slot.shot).last;
        let has = self.slot.last || !last.blank();
        let chosen = |on: bool, d: Stateful<Div>| {
            let d = d.h(px(32.)).px(px(11.)).rounded(px(9.));
            d.when(on, |d| {
                let d = d.bg(theme::chosen()).shadow_sm();
                d.font_weight(FontWeight::SEMIBOLD)
            })
            .when(!on, |d| d.text_color(theme::faint()))
        };
        let ends = div()
            .flex()
            .flex_none()
            .p(px(2.))
            .mr(px(4.))
            .rounded(px(11.))
            .bg(theme::well());
        let ends = if has {
            let first = self.button("first", cx, |desk, _, _, cx| {
                let shot = desk.slot.shot;
                desk.go(Slot { shot, last: false }, cx);
            });
            // `Card::Last` is not beside these buttons: it is always in the middle of the picture's lower edge.
            let last = self.button("end", cx, |desk, _, _, cx| {
                let shot = desk.slot.shot;
                let again = desk.slot.last && !desk.player.timed();
                let shut = desk.shut == Some(Card::Last);
                desk.go(Slot { shot, last: true }, cx);
                let blank = desk.board.shot(shot).last.blank();
                desk.card = ((again || blank) && !shut).then_some(Card::Last);
            });
            let says = if self.slot.last {
                tr!("尾帧　⋯", "Last ⋯")
            } else {
                tr!("尾帧", "Last")
            };
            ends.child(chosen(!self.slot.last, first).child(tr!("首帧", "First")))
                .child(chosen(self.slot.last, last).child(says))
        } else {
            let add = self
                .button("end", cx, |desk, _, _, cx| {
                    let shot = desk.slot.shot;
                    desk.go(Slot { shot, last: true }, cx);
                    desk.card = Some(Card::Last);
                })
                .tooltip(tip(tr!(
                    "这一格结束时的画面",
                    "The picture at the end of this shot"
                )));
            ends.child(chosen(false, add).child(tr!("＋ 尾帧", "+ Last Frame")))
        };
        let guides = self.store.thirds || self.store.safe;
        let eye = self
            .opener(
                Card::Eye,
                tr!(
                    "看什么：旁边的格、镜头表、草稿、参考线",
                    "What is shown: nearby shots, shot list, sketch, guides"
                ),
                cx,
            )
            .size(px(36.))
            .rounded(px(12.))
            .child(icon(icons::EYE, theme::text()).size(px(20.)))
            .when(guides, |d| {
                let dot = div().absolute().right(px(6.)).top(px(6.)).size(px(6.));
                d.child(dot.rounded_full().bg(theme::accent()))
            });
        let (data, says) = if self.wall {
            (icons::ONE, tr!("放大", "Enlarge"))
        } else {
            (icons::ALL, tr!("全部", "All"))
        };
        let all = self
            .button("all", cx, |desk, _, _, cx| desk.show_all(!desk.wall, cx))
            .h(px(36.))
            .pl(px(9.))
            .pr(px(12.))
            .gap(px(6.))
            .rounded(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|d| d.bg(theme::hover()))
            .tooltip(tip(tr!(
                "看全部，或者回到这一格（0）",
                "See all shots, or go back to this one (0)"
            )))
            .child(icon(data, theme::text()))
            .child(says);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .when(!self.wall, |d| d.child(ends))
            .child(self.tune(cx))
            .child(self.speakers(cx))
            .child(eye)
            .child(all)
    }

    /// The line below the picture.
    fn strip(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let at = self.frame().strip();
        let shot = self.player.skims().unwrap_or(self.slot.shot);
        let is = self.board.shot(shot);
        let (can, more) = (shot > 0, shot + 1 < self.count());
        let step = |id: &'static str, data, says, can: bool, by, cx: &mut Context<Self>| {
            let color = if can { theme::faint() } else { theme::line() };
            self.button(id, cx, move |desk, _, _, cx| {
                // From one to the next also in the film, which goes on.
                if desk.player.timed() {
                    let to = desk.slot.shot.checked_add_signed(by);
                    if let Some(to) = to.filter(|n| *n < desk.board.used()) {
                        desk.skip_to(to, cx);
                    }
                } else {
                    desk.go_by(by, cx);
                }
            })
            .w(px(30.))
            .h(px(34.))
            .rounded(px(9.))
            .hover(|d| d.bg(theme::hover()))
            .tooltip(tip(says))
            .child(icon(data, color))
        };
        let back = step(
            "back",
            icons::LEFT,
            tr!("上一格（←）", "Previous Shot (←)"),
            can,
            -1,
            cx,
        );
        let on = if more {
            step(
                "on",
                icons::RIGHT,
                tr!("下一格（→）", "Next Shot (→)"),
                true,
                1,
                cx,
            )
        } else {
            step(
                "on",
                icons::ADD,
                tr!("加一格（→）", "Add Shot (→)"),
                true,
                1,
                cx,
            )
        };
        let number = div()
            .min_w(px(22.))
            .flex_none()
            .text_center()
            .text_size(px(20.))
            .font_weight(FontWeight::BOLD)
            .child(self.board.number(shot).to_string());
        let one = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let texts = [one(&is.act), one(&is.say)];
        let texts: Vec<_> = texts.into_iter().filter(|t| !t.is_empty()).collect();
        let says = match texts.is_empty() {
            true => tr!("写画面和声音", "Describe the action and the sound").to_string(),
            false => texts.join(match lang::current() {
                Lang::Zh => "　",
                Lang::En => " · ",
            }),
        };
        let color = if texts.is_empty() {
            theme::pale()
        } else {
            theme::faint()
        };
        let spots = self.spots.clone();
        let brief = self
            .button("brief", cx, |desk, _, window, cx| {
                desk.pause(cx);
                if desk.shut != Some(Card::Words) {
                    desk.focus_field(What::Act, window, cx);
                }
            })
            .flex_1()
            .min_w_0()
            .justify_start()
            .h(px(34.))
            .px(px(10.))
            .rounded(px(10.))
            .text_color(color)
            .when(self.card == Some(Card::Words), |d| d.bg(theme::well()))
            .hover(|d| d.bg(theme::hover()))
            .child(told(move |at| {
                spots.borrow_mut().insert("words", at);
            }))
            .child(div().min_w_0().truncate().child(says));
        let band = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(at.y + at.h + 2. - BAND))
            .bottom_0()
            .bg(theme::desk())
            .occlude()
            .child(over(&self.solid));
        let strip = div()
            .absolute()
            .left(px(at.x))
            .top(px(at.y))
            .w(px(at.w))
            .h(px(at.h))
            .flex()
            .items_center()
            .gap(px(4.))
            .child(back)
            .child(number)
            .child(on)
            .child(div().w(px(6.)))
            .children(self.tokens(shot, cx))
            .child(brief)
            .child(self.sides(cx));
        vec![band.into_any_element(), strip.into_any_element()]
    }

    /// The button that plays, always in the same place, and how long all is.
    fn play_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let runs = self.player.runs();
        let (data, says) = if runs {
            (icons::PAUSE, tr!("暂停（空格）", "Pause (Space)"))
        } else {
            (icons::PLAY, tr!("播放（空格）", "Play (Space)"))
        };
        let play = self
            .button("play", cx, |desk, _, _, cx| desk.play_or_pause(cx))
            .size(px(52.))
            .rounded_full()
            .bg(theme::text())
            .shadow_md()
            .hover(|d| d.opacity(0.86))
            .tooltip(tip(says))
            .child(icon(data, theme::bar()).size(px(22.)));
        let (at, whole) = self.clock();
        let whole = seconds((whole * 10.).round() as u32);
        let clock = div().flex().text_size(px(12.)).line_height(px(16.));
        let clock = clock.text_color(theme::faint()).whitespace_nowrap();
        let clock = if self.player.timed() {
            let now = div().text_color(theme::text());
            let now = now.font_weight(FontWeight::SEMIBOLD);
            // With the tenths also when there are none, for the numbers run.
            let now = now.child(format!("{:.1}", (at * 10.).floor() / 10.));
            clock.child(now).child(format!(" / {whole}"))
        } else {
            clock.child(trf!("{whole} 秒", "{whole} sec"))
        };
        div()
            .absolute()
            .left_0()
            .bottom_0()
            .w(px(LEFT))
            .h(px(108.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .occlude()
            .child(over(&self.solid))
            .child(play)
            .child(clock)
    }

    // The list of all shots.

    fn panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let shots = self.count();
        if self.list.item_count() != shots + 1 {
            self.list.reset(shots + 1);
        }
        let now = (self.changes, self.slot.shot, shots);
        if self.listed != now {
            self.list.remeasure();
            if self.listed.1 != self.slot.shot {
                self.list.scroll_to_reveal_item(self.slot.shot);
            }
            self.listed = now;
        }
        let me = cx.entity();
        let items = list(self.list.clone(), move |n, window, cx| {
            me.update(cx, |desk, cx| desk.listed_shot(n, window, cx))
        });
        div()
            .id("panel")
            .absolute()
            .right_0()
            .top_0()
            .bottom_0()
            .w(px(self.frame().panel()))
            .bg(theme::bar())
            .border_l_1()
            .border_color(theme::line())
            .occlude()
            .child(over(&self.solid))
            .child(
                div()
                    .absolute()
                    .left(px(10.))
                    .right(px(10.))
                    .top(px(60.))
                    .bottom(px(64.))
                    .child(items.size_full()),
            )
            .child(
                div()
                    .absolute()
                    .right(px(12.))
                    .bottom(px(14.))
                    .child(self.sides(cx)),
            )
            .into_any_element()
    }

    fn listed_shot(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if n >= self.count() {
            let new = self
                .button("new", cx, |desk, _, _, cx| desk.go_new(cx))
                .h(px(48.))
                .mx(px(9.))
                .my(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_dashed()
                .border_color(theme::pale())
                .hover(|d| d.border_color(theme::faint()))
                .child(icon(icons::ADD, theme::faint()));
            return div()
                .w_full()
                .flex()
                .flex_col()
                .child(new)
                .into_any_element();
        }
        const WIDE: f32 = 104.;
        let slot = film::picture(&self.board, n, 0.);
        let wide = (WIDE * window.scale_factor()).round() as u32;
        self.print(slot, Print::Small, wide, cx);
        let on = n == self.slot.shot;
        let is = self.board.shot(n);
        let edge = if on {
            theme::accent()
        } else {
            gpui::transparent_black()
        };
        let picture = div()
            .relative()
            .flex_none()
            .p(px(2.))
            .rounded(px(8.))
            .border_2()
            .border_color(edge)
            .child(
                div()
                    .rounded(px(6.))
                    .overflow_hidden()
                    .bg(gpui::white())
                    .child(self.small(n, WIDE, cx)),
            )
            .children(self.two(n))
            .when(on, |d| d.child(self.more(cx).right(px(6.)).bottom(px(6.))));
        let color = if on { theme::text() } else { theme::faint() };
        let head = div()
            .flex()
            .justify_between()
            .text_size(px(12.))
            .text_color(color)
            .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
            .child(self.board.number(n).to_string())
            .when(!is.blank(), |d| {
                d.child(trf!("{} 秒", "{} sec", seconds(film::long(is))))
            });
        let text = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(head)
            .when(!on, |d| {
                let d = d.child(div().line_height(px(19.)).child(is.act.clone()));
                let say = div().line_height(px(19.)).text_color(theme::faint());
                d.when(!is.say.is_empty(), |d| d.child(say.child(is.say.clone())))
            });
        div()
            .id(("listed", n))
            .w_full()
            .p(px(9.))
            .mb(px(2.))
            .rounded(px(14.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .when(on, |d| d.bg(theme::well()))
            .when(!on, |d| d.cursor_pointer().hover(|d| d.bg(theme::hover())))
            .child(
                div()
                    .id(("held", n))
                    .w_full()
                    .flex()
                    .gap(px(12.))
                    .child(picture)
                    .child(text)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |desk, event: &MouseDownEvent, window, cx| {
                            desk.settle(cx);
                            window.focus(&desk.focus, cx);
                            desk.carry(n, event.position, true);
                        }),
                    ),
            )
            .when(on, |d| {
                let tokens = div()
                    .flex()
                    .flex_wrap()
                    .gap(px(2.))
                    .children(self.tokens(n, cx));
                d.child(tokens).child(self.boxes(window, cx))
            })
            .into_any_element()
    }

    // What the program says.

    fn toast(&self) -> Option<AnyElement> {
        let says = (!self.said.is_empty()).then(|| self.said.clone())?;
        let bubble = div()
            .max_w(px(620.))
            .px(px(16.))
            .py(px(8.))
            .rounded(px(18.))
            .bg(theme::text().opacity(0.94))
            .text_color(theme::bar())
            .child(says);
        // Above the line below the picture, wherever that is.
        let above = self.bounds.size.height - px(self.frame().strip().y - 10.);
        let above = match self.skin() {
            Skin::List => 124.,
            _ => f32::from(above).max(124.),
        };
        let toast = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(above))
            .flex()
            .justify_center()
            .child(bubble);
        Some(toast.into_any_element())
    }

    /// Says that the board is one to look at, and where one's own begins.
    fn about_example(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.example && self.wall && !self.draws).then_some(())?;
        // There are names to the left of it, and in a small window no room for all of it in English.
        let small = f32::from(self.bounds.size.width) < 1300.;
        let about = match lang::current() {
            Lang::En if small => "Example. Press Space to play.",
            _ => tr!(
                "这是示例，按空格播放，也可以随便改",
                "This is an example. Press Space to play it, or change anything you like."
            ),
        };
        let own = self
            .button("own", cx, |desk, _, _, cx| desk.begin_new(cx))
            .h(px(28.))
            .px(px(12.))
            .rounded(px(8.))
            .bg(theme::accent())
            .text_color(gpui::white())
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|d| d.opacity(0.9))
            .child(tr!("新建我的分镜", "Start My Own"));
        let says = div()
            .id("example")
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(36.))
            .pl(px(14.))
            .pr(px(4.))
            .rounded(px(12.))
            .whitespace_nowrap()
            .child(about)
            .child(own)
            .child(over(&self.solid));
        let line = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(12.))
            .flex()
            .justify_center()
            .child(lies(says));
        Some(line.into_any_element())
    }

    /// What is said in the film.
    fn subtitle(&self) -> Option<AnyElement> {
        let seen = self.film_seen()?;
        let shot = self.board.shot(seen.slot.shot);
        let says = if shot.say.is_empty() && self.player.skims().is_some() {
            &shot.act
        } else {
            &shot.say
        };
        if says.trim().is_empty() || self.card == Some(Card::Way) {
            return None;
        }
        let (stage, strip) = (self.frame().stage(), self.frame().strip());
        // The row may be up, and the line below the picture with it.
        let high = match self.skin() {
            Skin::List => stage.h,
            _ => stage.h.min(strip.y - 6. - stage.y),
        };
        let line = div()
            .max_w(px(stage.w * 0.86))
            .px(px(14.))
            .py(px(4.))
            .rounded(px(9.))
            .bg(gpui::rgba(0x1c1c1ed0))
            .text_color(gpui::white())
            .text_size(px(17.))
            .line_height(px(26.))
            .child(SharedString::from(says.clone()));
        let line = div()
            .absolute()
            .left(px(stage.x))
            .w(px(stage.w))
            .top(px(stage.y))
            .h(px(high - 18.))
            .flex()
            .items_end()
            .justify_center()
            .child(line);
        Some(line.into_any_element())
    }

    /// Says that the pen comes without its pressure, and where that is turned on. Not while a line is drawn.
    fn warning(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let maker = self.warns.filter(|_| !self.draws)?;
        let (whose, how) = match maker {
            Maker::Wacom => (
                tr!("检测到 Wacom 数位板", "Wacom tablet detected"),
                tr!("打开「Wacom 数位板属性」，选中你的笔，在「映射」页勾上「使用 Windows Ink」。", "Open Wacom Tablet Properties, select your pen and turn on “Use Windows Ink” on the Mapping tab."),
            ),
            Maker::Huion => (
                tr!("检测到绘王或高漫的数位板", "Huion or Gaomon tablet detected"),
                tr!("打开数位板的驱动，在笔的设置里打开「Windows Ink」那一项，再重开驱动。", "Open the tablet’s driver, turn on “Windows Ink” in the pen settings, and restart the driver."),
            ),
            Maker::XpPen => (
                tr!("检测到 XPPen 数位板", "XPPen tablet detected"),
                tr!("打开 XPPen 的驱动，在笔的设置里打开「Windows Ink」那一项。", "Open the XPPen driver and turn on “Windows Ink” in the pen settings."),
            ),
            Maker::Other => (
                tr!("检测到数位板", "Tablet detected"),
                tr!("打开数位板的驱动，在笔的设置里找到写着「Windows Ink」的那一项，打开它。", "Open the tablet’s driver, find “Windows Ink” in the pen settings, and turn it on."),
            ),
        };
        let mut button = |id, says, act: fn(&mut Desk)| {
            self.button(id, cx, move |desk, _, _, _| {
                desk.warns = None;
                act(desk);
            })
            .h(px(32.))
            .px(px(12.))
            .rounded(px(9.))
            .bg(theme::well())
            .hover(|d| d.bg(theme::line()))
            .child(says)
        };
        let never = button("knows", tr!("不再提醒", "Don’t Remind Me"), |desk| {
            desk.store.knows = true;
            desk.store.keep();
        });
        let title = div().font_weight(FontWeight::SEMIBOLD).child(trf!(
            "{whose}，但笔没有压感",
            "{whose}, but its pen has no pressure"
        ));
        let then = div()
            .text_color(theme::faint())
            .text_size(px(13.))
            .child(tr!("改好后用笔画一下，收到压感会告诉你。没反应就重新打开分镜速写板。", "Then draw something with the pen. Storyboard tells you once it feels the pressure. If nothing happens, open Storyboard again."));
        let buttons = div()
            .flex()
            .justify_end()
            .gap(px(8.))
            .mt(px(6.))
            .child(never)
            .child(button("later", tr!("知道了", "OK"), |_| {}));
        let card = card_body()
            .w(px(470.))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .line_height(px(20.))
            .child(over(&self.solid))
            .child(title)
            .child(how)
            .child(then)
            .child(buttons);
        let card = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(60.))
            .flex()
            .justify_center()
            .child(card);
        Some(card.into_any_element())
    }

    /// The box in which a note is written.
    fn note_box(&self) -> Option<AnyElement> {
        let (note, at) = (self.note.as_ref()?, self.note_place()?);
        let note = div()
            .absolute()
            .left(at.origin.x)
            .top(at.origin.y)
            .w(at.size.width)
            .h(at.size.height)
            .px(px(8.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .border_2()
            .border_color(theme::accent())
            .bg(theme::bar())
            .occlude()
            .child(over(&self.solid))
            .child(note.field.clone());
        Some(note.into_any_element())
    }
}

impl Render for Desk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.solid.borrow_mut().clear();
        self.settle_view(window);
        self.check_caught();
        self.lay_sound(window, cx);
        self.lay_film(window, cx);
        self.drop_old(window);
        self.lay(window, cx);
        let root = div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_key_up(cx.listener(Self::key_up))
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family(FONT)
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(theme::text())
            .bg(theme::desk());
        if self.give.is_some() {
            let page = self.give_page(window, cx);
            return root.child(page).children(self.toast());
        }
        let listed = self.skin() == Skin::List;
        let runs = self.player.runs();
        let quiet = |on: bool, all: Vec<AnyElement>| {
            let layer = div().absolute().size_full().children(all);
            layer.when(on, |d| d.opacity(0.))
        };
        let strip = if listed { Vec::new() } else { self.strip(cx) };
        let row = (!listed).then(|| self.row(window, cx));
        let panel = listed.then(|| self.panel(cx));
        // For a sound that is only tried nothing goes away.
        let film = runs && !self.hears_part();
        let top = if film { Vec::new() } else { self.top(cx) };
        let pens = if film { Vec::new() } else { self.pens(cx) };
        let about = if film { None } else { self.about_example(cx) };
        root.child(self.drawing(cx))
            .children(strip)
            .child(quiet(self.draws, row.into_iter().collect()))
            .children(panel)
            .child(self.play_area(cx))
            .children(pens)
            .child(quiet(self.draws, top))
            .children(about)
            .children(self.subtitle())
            .children(self.note_box())
            .children(self.warning(cx))
            .children(self.ghost(cx))
            .children(self.caught_bar(cx))
            .children(self.card(window, cx))
            .children(self.toast())
    }
}
