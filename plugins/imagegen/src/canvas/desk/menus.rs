//! What opens above the box, and the list of canvases.

use gpui::{div, px, AnyElement, CursorStyle, FontWeight, Hsla, Stateful};
use lang::{tr, trf, Text};

use super::parts::{icon, panel};
use super::talk::{dollars, Box_};
use super::*;
use crate::api::Shape;
use crate::canvas::graph::{MAX_COUNT, OFFERED};
use crate::canvas::icons;
use crate::canvas::page::AT;

type Doing = Box<dyn Fn(&mut Desk, &mut Context<Desk>)>;

/// A line that does something.
struct Row {
    data: &'static str,
    name: SharedString,
    note: SharedString,
    color: Hsla,
    does: Doing,
}

fn row(
    data: &'static str,
    name: impl Into<SharedString>,
    does: impl Fn(&mut Desk, &mut Context<Desk>) + 'static,
) -> Row {
    Row {
        data,
        name: name.into(),
        note: SharedString::default(),
        color: theme::faint(),
        does: Box::new(does),
    }
}

fn split() -> AnyElement {
    let line = div().h(px(1.)).mx(px(8.)).my(px(5.)).bg(theme::edge());
    line.into_any_element()
}

/// A question with its answer on the right.
fn line(name: &'static str) -> gpui::Div {
    div()
        .min_h(px(42.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(name)
}

fn choices() -> gpui::Div {
    div().flex().p(px(2.)).rounded(px(10.)).bg(theme::fill())
}

fn choice(id: impl Into<gpui::ElementId>, now: bool) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(28.))
        .min_w(px(38.))
        .px(px(9.))
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .whitespace_nowrap()
        .cursor(CursorStyle::PointingHand)
        .when(now, |s| {
            s.bg(theme::chosen())
                .shadow_sm()
                .font_weight(FontWeight::SEMIBOLD)
        })
}

/// A switch, which is on or off.
fn switch(on: bool) -> gpui::Div {
    div()
        .w(px(40.))
        .h(px(24.))
        .p(px(2.))
        .flex_none()
        .flex()
        .rounded(px(12.))
        .bg(if on { theme::text() } else { theme::fill() })
        .when(on, |s| s.justify_end())
        .child(
            div()
                .size(px(20.))
                .rounded(px(10.))
                .bg(if on { theme::panel() } else { gpui::white() })
                .shadow_sm(),
        )
}

/// A small picture of a shape.
fn shape(shape: &Shape, now: bool) -> AnyElement {
    let Some((w, h)) = shape.ratio.split_once(':') else {
        return div().child(tr!("自动", "Auto")).into_any_element();
    };
    let of = |v: &str| v.parse::<f32>().unwrap_or(1.);
    let (w, h) = (of(w), of(h));
    let k = 15. / (w * h).sqrt();
    let (w, h) = ((w * k).min(22.), (h * k).min(19.));
    div()
        .w(px(w))
        .h(px(h))
        .rounded(px(3.))
        .border(px(1.5))
        .border_color(if now { theme::text() } else { theme::faint() })
        .into_any_element()
}

impl Desk {
    fn rows(&self, rows: Vec<Row>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let each = rows.into_iter().enumerate().map(|(n, row)| {
            let does = row.does;
            div()
                .id(("row", n))
                .h(px(34.))
                .pl(px(8.))
                .pr(px(14.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(10.))
                .whitespace_nowrap()
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.bg(theme::fill()))
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.menu = None;
                    does(d, cx);
                    cx.notify();
                }))
                .child(icon(row.data, 18., row.color))
                .child(div().flex_1().child(row.name))
                .child(div().text_color(theme::pale()).child(row.note))
                .into_any_element()
        });
        each.collect()
    }

    /// What is open above the box, which is there.
    pub(super) fn open_menu(&mut self, place: Box_, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.clone()?;
        if matches!(menu, Menu::Boards { .. }) {
            return None;
        }
        let comes = self.moves.from(Key::Menu, 0., 1.);
        let (wide, inside, on_left) = match menu {
            Menu::Add => (None, self.add_rows(cx), true),
            Menu::More => (None, self.more_rows(cx), false),
            Menu::Set => (Some(330.), self.settings(cx), false),
            Menu::Model => (Some(330.), self.models(cx), false),
            Menu::Better => (Some(420.), self.better(cx)?, false),
            Menu::Boards { .. } => return None,
        };
        let right = self.room.0 - place.left - place.wide;
        let all = panel(16.)
            .absolute()
            .bottom(px(place.above - 10. * (1. - comes)))
            .when(on_left, |s| s.left(px(place.left)))
            .when(!on_left, |s| s.right(px(right)))
            .when_some(wide, |s, w| s.w(px(w)))
            .opacity(comes.clamp(0., 1.))
            .p(px(6.))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(inside);
        Some(all.into_any_element())
    }

    fn add_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let draws = self.takes_pictures();
        let rows = vec![
            row(
                icons::PICTURE,
                tr!("从图库拿一张图", "Choose from Library"),
                |d, cx| {
                    d.open_shelf(true, true, cx);
                },
            ),
            row(
                icons::FOLDER,
                tr!("从电脑选图片", "Choose from PC…"),
                Desk::choose_files,
            ),
            row(
                icons::WORDS,
                tr!("一句共用的描述", "Shared Description"),
                move |d, cx| {
                    d.add_words(draws, cx);
                },
            ),
        ];
        self.rows(rows, cx)
    }

    /// A card, which says something for the drawing `to` if there is one.
    fn add_words(&mut self, to: Option<Id>, cx: &mut Context<Self>) {
        let kind = Kind::Words {
            text: String::new(),
        };
        let own = to.and_then(|to| self.board.graph.node(to));
        let Some(own) = own.map(|n| layout::area(&self.board, n)) else {
            self.add_here(kind, cx);
            return;
        };
        let (w, h) = Self::size_of(&kind);
        let at = (own.x - 110. - w, own.y + (own.h - h) / 2.);
        let at = layout::free(&self.board, at, (w, h));
        let id = self.add(kind, at, None, cx);
        if let Some(Err(why)) = to.map(|to| self.board.graph.link(id, to)) {
            self.say(why, cx);
        }
        self.reveal(id);
    }

    fn more_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(id) = self.one() else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        if self.board.picture(id).is_some() {
            rows.push(row(
                icons::FULL,
                tr!("看大图", "View Full Size"),
                move |d, cx| d.enlarge(id, cx),
            ));
            rows.push(row(
                icons::BRUSH,
                tr!("只改一处…", "Change One Area…"),
                move |d, cx| {
                    d.enlarge(id, cx);
                    d.begin_paint(cx);
                },
            ));
            if let Some(file) = self.file_of(id) {
                let liked = self.likes(&file);
                let (data, name) = if liked {
                    (icons::LIKED, tr!("取消收藏", "Remove from Favorites"))
                } else {
                    (icons::HEART, tr!("收藏", "Add to Favorites"))
                };
                let files = [file.clone()];
                rows.push(row(data, name, move |d, cx| d.like(&files, cx)));
                rows.push(row(
                    icons::FOLDER,
                    tr!("在文件夹里看", "Show in Folder"),
                    move |d, cx| {
                        d.show_file(Some(file.clone()), cx);
                    },
                ));
            } else if self.made(id).is_some() {
                rows.push(row(
                    icons::FOLDER,
                    tr!("存到下载", "Save to Downloads"),
                    move |d, cx| {
                        d.save_again(id, cx);
                    },
                ));
            }
            rows.push(row(
                icons::COPY,
                tr!("复制图片", "Copy Image"),
                move |d, cx| {
                    d.copy_picture(d.own_file(id), cx);
                },
            ));
        }
        if self.made(id).is_some_and(|m| m.said.is_some()) {
            rows.push(row(
                icons::WORDS,
                tr!("看改写后的提示词", "View Improved Prompt"),
                |d, cx| {
                    d.toggle(Menu::Better, cx);
                },
            ));
        }
        let mut all = self.rows(rows, cx);
        if !all.is_empty() {
            all.push(split());
        }
        let last = div().id("last").children(self.rows(
            vec![row(
                icons::TRASH,
                tr!("从画布拿掉", "Remove from Canvas"),
                Desk::remove,
            )],
            cx,
        ));
        all.push(last.into_any_element());
        all
    }

    fn settings(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let own = self.one().and_then(|id| self.board.graph.draw(id));
        let draw = own.cloned().unwrap_or_else(|| self.usual());
        let faint = theme::faint();
        let counts = (1..=MAX_COUNT).map(|n| {
            choice(("count", n), draw.count == n)
                .on_click(cx.listener(move |d, _, _, cx| d.set(|own| own.count = n, cx)))
                .child(n.to_string())
        });
        let now = draw.shape();
        let english = lang::current() == lang::Lang::En;
        let shapes = crate::api::shapes(draw.lane).iter().enumerate();
        let shapes = shapes.map(|(n, s)| {
            let ratio = s.ratio;
            choice(("shape", n), now.ratio == ratio)
                .min_w(px(26.))
                .px(px(3.))
                // The word takes more room than the shapes do.
                .when(english && n == 0, |s| s.flex_none().w(px(46.)))
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.set(|own| own.shape = ratio.into(), cx);
                }))
                .child(shape(s, now.ratio == ratio))
        });
        let qualities = draw.qualities().iter().enumerate();
        let qualities = qualities.map(|(n, (id, name))| {
            choice(("quality", n), draw.quality == *id)
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.set(|own| own.quality = (*id).into(), cx);
                }))
                .child(name.s())
        });
        let model = div()
            .id("model")
            .h(px(30.))
            .pl(px(10.))
            .pr(px(4.))
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(9.))
            .text_color(faint)
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.bg(theme::fill()))
            .on_click(cx.listener(|d, _, _, cx| {
                d.menu = Some(Menu::Model);
                cx.notify();
            }))
            .child(draw.model_name().to_string())
            .child(icon(icons::RIGHT, 14., theme::pale()));
        let better = {
            let on = draw.rewrite;
            div()
                .id("rewrite")
                .cursor(CursorStyle::PointingHand)
                .on_click(cx.listener(move |d, _, _, cx| d.set(|own| own.rewrite = !on, cx)))
                .child(line(tr!("自动改写提示词", "Improve prompt automatically")).child(switch(on)))
                .child(
                    div()
                        .mt(px(-7.))
                        .pb(px(6.))
                        .text_size(px(12.))
                        .text_color(faint)
                        .child(tr!(
                            "先替你把话说清楚再画，原话留着",
                            "Makes your description clearer before creating. Your own words are kept."
                        )),
                )
        };
        let clear = draw.params().can().then(|| {
            let on = draw.clear;
            div()
                .id("clear")
                .cursor(CursorStyle::PointingHand)
                .on_click(cx.listener(move |d, _, _, cx| d.set(|own| own.clear = !on, cx)))
                .child(line(tr!("透明背景", "Transparent background")).child(switch(on)))
        });
        let cost = match (draw.lane, draw.price()) {
            (Lane::Account, _) if draw.rewrite => tr!(
                "用订阅额度，不另收费；改写也算一点用量",
                "Uses your plan, at no extra cost. Improving the prompt uses a little, too."
            )
            .to_string(),
            (Lane::Account, _) => {
                tr!("用订阅额度，不另收费", "Uses your plan, at no extra cost").into()
            }
            (_, Some(price)) => {
                let with = if draw.rewrite {
                    tr!("（含改写）", " with the improved prompt")
                } else {
                    ""
                };
                trf!(
                    "约 {}{with}，从你的密钥扣",
                    "About {}{with}, charged to your key",
                    dollars(price)
                )
            }
            (_, None) => tr!(
                "从你的密钥扣，价格看画质和尺寸",
                "Charged to your key. The price depends on quality and size."
            )
            .into(),
        };
        let name = now.label.s();
        let all = div()
            .px(px(9.))
            .pt(px(4.))
            .pb(px(6.))
            .child(line(tr!("张数", "Images")).child(choices().children(counts)))
            .child(line(tr!("比例", "Shape")).child(div().text_color(faint).child(name)))
            .child(choices().mb(px(6.)).children(shapes))
            .child(
                line(if draw.lane == Lane::Gemini {
                    tr!("清晰度", "Resolution")
                } else {
                    tr!("画质", "Quality")
                })
                .child(choices().children(qualities)),
            )
            .child(line(tr!("用什么画", "Create with")).child(model))
            .child(div().h(px(1.)).my(px(5.)).bg(theme::edge()))
            .child(better)
            .children(clear)
            .child(
                div()
                    .pt(px(6.))
                    .text_size(px(12.))
                    .text_color(faint)
                    .child(cost),
            );
        vec![all.into_any_element()]
    }

    fn models(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let own = self.one().and_then(|id| self.board.graph.draw(id));
        let draw = own.cloned().unwrap_or_else(|| self.usual());
        let rows = OFFERED.iter().map(|(lane, model, name)| {
            let (lane, model) = (*lane, *model);
            let now = (draw.lane, draw.model.as_str()) == (lane, model);
            let pays = self.can_pay(lane);
            let note = match (pays, lane) {
                (true, _) => "",
                (false, Lane::Account) => tr!("要先登录", "Sign in first"),
                (false, _) => tr!("要先填密钥", "Add a key first"),
            };
            let mut one = row(
                if now {
                    icons::CHECK
                } else {
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 20 20\"/>"
                },
                name.s(),
                move |d, cx| {
                    if !d.can_pay(lane) {
                        return d.open_sheet_to(lane, cx);
                    }
                    d.set(|own| own.take_model(lane, model), cx);
                    d.menu = Some(Menu::Set);
                },
            );
            one.color = theme::text();
            one.note = note.into();
            one
        });
        let mut all = self.rows(rows.collect(), cx);
        all.push(split());
        all.push(self.to_account("account", cx));
        all
    }

    /// The way to who pays, or where that is.
    fn to_account(&self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        if self.apart {
            let said = div()
                .px(px(10.))
                .py(px(7.))
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(theme::faint())
                .child(tr!("登录和密钥：", "Sign-in and keys:"))
                .child(AT.s());
            return said.into_any_element();
        }
        let way = vec![row(
            icons::KEY,
            tr!("登录和密钥…", "Sign-In and Keys…"),
            Desk::open_sheet,
        )];
        let way = div().id(id).children(self.rows(way, cx));
        way.into_any_element()
    }

    /// The better words of the picture that is seen.
    fn better(&self, cx: &mut Context<Self>) -> Option<Vec<AnyElement>> {
        let id = self.one()?;
        let said = self.made(id)?.said.clone()?;
        let copied = said.clone();
        let button = |name: &'static str, text: &'static str| {
            div()
                .id(name)
                .h(px(32.))
                .px(px(13.))
                .flex()
                .items_center()
                .rounded(px(16.))
                .bg(theme::fill())
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.opacity(0.8))
                .child(text)
        };
        let all = div()
            .px(px(10.))
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(tr!(
                "这张是照这段画的",
                "This image was created from this prompt"
            )))
            .child(
                div()
                    .id("better_text")
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .line_height(px(21.))
                    .child(said),
            )
            .child(
                div()
                    .pt(px(4.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("better_copy", tr!("复制", "Copy")).on_click(cx.listener(
                            move |d, _, _, cx| {
                                let text = ClipboardItem::new_string(copied.clone());
                                cx.write_to_clipboard(text);
                                d.menu = None;
                                d.say(Text::new("已复制", "Copied"), cx);
                            },
                        )),
                    )
                    .child(
                        button("better_not", tr!("用我的原话重画", "Redo with My Words")).on_click(
                            cx.listener(move |d, _, _, cx| {
                                d.menu = None;
                                d.set(|own| own.rewrite = false, cx);
                                d.draw(id, cx);
                            }),
                        ),
                    ),
            );
        Some(vec![all.into_any_element()])
    }

    /// The canvases there are, below the name of this one.
    pub(super) fn boards(&mut self, left: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Some(Menu::Boards { all, sure }) = self.menu.clone() else {
            return None;
        };
        let comes = self.moves.from(Key::Menu, 0., 1.);
        let mut rows = Vec::new();
        for one in all {
            let now = one.path == self.path;
            let path = one.path.clone();
            let mut row = row(
                if now { icons::CHECK } else { icons::PICTURE },
                one.title,
                move |d, cx| d.open(&path, cx),
            );
            if now {
                row.color = theme::text();
            }
            rows.push(row);
        }
        let list = div()
            .id("boards")
            .max_h(px(300.))
            .overflow_y_scroll()
            .children(self.rows(rows, cx));
        let rest = div().id("boards_rest").children(self.rows(
            vec![row(
                icons::ADD,
                tr!("新画布", "New Canvas"),
                Desk::new_board,
            )],
            cx,
        ));
        // An empty canvas has no models to choose from, where this is otherwise.
        let sign_in = self.to_account("boards_account", cx);
        let away = div()
            .id("boards_away")
            .h(px(34.))
            .pl(px(8.))
            .pr(px(14.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(10.))
            .cursor(CursorStyle::PointingHand)
            .when(sure, |s| s.text_color(theme::danger()))
            .hover(|s| s.bg(theme::fill()))
            .on_click(cx.listener(|d, _, _, cx| {
                match &mut d.menu {
                    Some(Menu::Boards { sure, .. }) if !*sure => *sure = true,
                    _ => d.delete_board(cx),
                }
                cx.notify();
            }))
            .child(icon(
                icons::TRASH,
                18.,
                if sure {
                    theme::danger()
                } else {
                    theme::faint()
                },
            ))
            .child(if sure {
                tr!(
                    "再点一次就删掉，图还在「下载」里",
                    "Click again to delete. Images are kept."
                )
            } else {
                tr!("删掉这张画布", "Delete This Canvas")
            });
        let menu = panel(16.)
            .absolute()
            .left(px(left))
            .top(px(58. - 10. * (1. - comes)))
            .min_w(px(230.))
            .max_w(px(330.))
            .p(px(6.))
            .opacity(comes.clamp(0., 1.))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(list)
            .child(split())
            .child(rest)
            .child(away)
            .child(split())
            .child(sign_in);
        Some(menu.into_any_element())
    }
}
