//! What is around the drawing: the bar above it, the tools, what is known of the shot, and the line below.

use std::rc::Rc;

use gpui::{
    svg, AnyElement, AnyView, ClickEvent, Div, ElementId, Entity, Focusable, FontWeight, Hsla,
    Stateful,
};

use super::words::Field;
use super::*;
use crate::board::{seconds, LONGEST, RATIOS, SIZES, WAYS};
use crate::hand::REACH;
use crate::{icons, theme};

const FONT: &str = "Microsoft YaHei UI";
const TOP: f32 = 48.;
const LEFT: f32 = 60.;
const RIGHT: f32 = 272.;
pub(super) const BELOW: f32 = 28.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    Boards,
    Ratios,
}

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
            .rounded(px(5.))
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

/// A part of the panel, and what it is called.
fn part(name: &'static str, inside: impl IntoElement) -> Div {
    let name = div()
        .text_size(px(12.))
        .text_color(theme::faint())
        .child(name);
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(8.))
        .child(name)
        .child(inside)
}

fn chips(all: impl IntoIterator<Item = AnyElement>) -> Div {
    div().flex().flex_wrap().gap(px(6.)).children(all)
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
                act(desk, event, window, cx);
                window.focus(&desk.focus, cx);
                cx.notify();
            }))
    }

    pub(super) fn icon_button(
        &self,
        data: &'static str,
        says: &'static str,
        can: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        let color = if can {
            theme::text()
        } else {
            theme::faint().opacity(0.45)
        };
        self.button(says, cx, move |desk, _, _, cx| act(desk, cx))
            .size(px(30.))
            .rounded(px(7.))
            .hover(|d| d.bg(theme::hover()))
            .tooltip(tip(says))
            .child(icon(data, color))
    }

    /// One of some that lie next to each other.
    fn chip(
        &self,
        name: &'static str,
        group: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Context<Desk>) + 'static,
    ) -> AnyElement {
        let id = SharedString::from(format!("{group} {name}"));
        self.button(ElementId::Name(id), cx, move |desk, _, _, cx| act(desk, cx))
            .h(px(28.))
            .px(px(10.))
            .rounded(px(7.))
            .bg(if on { theme::text() } else { theme::well() })
            .text_color(if on { theme::bar() } else { theme::text() })
            .when(!on, |d| d.hover(|d| d.bg(theme::hover())))
            .child(name)
            .into_any_element()
    }

    fn top(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (undo, redo) = self.history.can();
        let layouts = Layout::ALL.map(|(layout, _, name)| {
            let on = layout == self.board.layout;
            self.button(name, cx, move |desk, _, _, cx| desk.set_layout(layout, cx))
                .h(px(28.))
                .px(px(11.))
                .rounded(px(7.))
                .text_color(if on { theme::text() } else { theme::faint() })
                .when(on, |d| d.bg(theme::chosen()).shadow_sm())
                .child(name)
        });
        let kinds = [
            ("给人看", false, "整页都有：字、箭头、画框、草稿"),
            ("给 AI", true, "只有线稿，给会做视频的 AI。字写在提示词里"),
        ];
        let kinds = kinds.map(|(name, plain, says)| {
            let on = plain == self.plain;
            self.button(name, cx, move |desk, _, _, cx| desk.set_plain(plain, cx))
                .h(px(28.))
                .px(px(11.))
                .rounded(px(7.))
                .text_color(if on { theme::text() } else { theme::faint() })
                .when(on, |d| d.bg(theme::chosen()).shadow_sm())
                .tooltip(tip(says))
                .child(name)
        });
        let well = || {
            let well = div().flex().flex_none().p(px(2.)).rounded(px(9.));
            well.bg(theme::well())
        };
        // The two frames of a shot are given to a program one by one.
        let one = self.plain && self.board.layout == Layout::Pairs;
        let (copy, says) = match (one, self.slot.last) {
            (true, false) => ("复制首帧", "把这一格复制成图片（Ctrl+Shift+C）"),
            (true, true) => ("复制尾帧", "把这一格复制成图片（Ctrl+Shift+C）"),
            _ => ("复制整页", "把这一页复制成图片（Ctrl+C）"),
        };
        let (page, pages) = (self.page, self.pages());
        div()
            .h(px(TOP))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .bg(theme::bar())
            .border_b_1()
            .border_color(theme::line())
            .child(
                self.opener(Menu::Boards, name(&self.path).into(), cx)
                    .flex_shrink(1.)
                    .min_w(px(70.))
                    .max_w(px(220.)),
            )
            .child(well().children(layouts))
            .child(self.opener(Menu::Ratios, RATIOS[self.board.ratio].0.into(), cx))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .child(self.icon_button(
                        icons::LEFT,
                        "上一页（PageUp）",
                        page > 0,
                        cx,
                        move |desk, cx| desk.go_page(page.saturating_sub(1), cx),
                    ))
                    .child(
                        div()
                            .min_w(px(44.))
                            .text_center()
                            .child(format!("{} / {pages}", page + 1)),
                    )
                    .child(self.icon_button(
                        icons::RIGHT,
                        "下一页（PageDown）",
                        page + 1 < pages,
                        cx,
                        move |desk, cx| desk.go_page(page + 1, cx),
                    )),
            )
            .child(div().flex_1())
            .child(
                self.button("play", cx, |desk, _, window, cx| desk.play(window, cx))
                    .h(px(30.))
                    .pl(px(9.))
                    .pr(px(12.))
                    .gap(px(5.))
                    .rounded(px(8.))
                    .bg(theme::well())
                    .hover(|d| d.bg(theme::hover()))
                    .tooltip(tip("从这个镜头开始按秒数播放，还能拖动改时长（P）"))
                    .child(icon(icons::PLAY, theme::text()).size(px(13.)))
                    .child("播放"),
            )
            .child(
                self.icon_button(icons::UNDO, "撤销（Ctrl+Z）", undo, cx, |desk, cx| {
                    desk.step(true, cx)
                }),
            )
            .child(
                self.icon_button(icons::REDO, "重做（Ctrl+Y）", redo, cx, |desk, cx| {
                    desk.step(false, cx)
                }),
            )
            .child(well().children(kinds))
            .when(self.plain, |d| {
                let button = self.button("prompt", cx, |desk, _, _, cx| desk.copy_prompt(cx));
                d.child(
                    button
                        .h(px(30.))
                        .px(px(12.))
                        .rounded(px(8.))
                        .bg(theme::well())
                        .hover(|d| d.bg(theme::hover()))
                        .tooltip(tip(
                            "把景别、运镜、秒数、内容、台词写成一段话，和图片一起交给 AI",
                        ))
                        .child("复制提示词"),
                )
            })
            .child(
                self.button("copy", cx, move |desk, _, window, cx| {
                    desk.copy(one, window, cx)
                })
                .h(px(30.))
                .px(px(14.))
                .rounded(px(8.))
                .bg(theme::accent())
                .text_color(gpui::white())
                .hover(|d| d.bg(theme::accent().opacity(0.88)))
                .tooltip(tip(says))
                .child(copy),
            )
    }

    /// The bar above the film.
    fn film_top(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (undo, redo) = self.history.can();
        div()
            .h(px(TOP))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .bg(theme::bar())
            .border_b_1()
            .border_color(theme::line())
            .child(
                self.button("leave", cx, |desk, _, _, cx| desk.leave(cx))
                    .h(px(30.))
                    .pl(px(6.))
                    .pr(px(12.))
                    .gap(px(3.))
                    .rounded(px(8.))
                    .bg(theme::well())
                    .hover(|d| d.bg(theme::hover()))
                    .tooltip(tip("回到画面（Esc）"))
                    .child(icon(icons::LEFT, theme::text()))
                    .child("继续画"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_center()
                    .font_weight(FontWeight::MEDIUM)
                    .child(name(&self.path)),
            )
            .child(
                self.icon_button(icons::UNDO, "撤销（Ctrl+Z）", undo, cx, |desk, cx| {
                    desk.play_step(true, cx)
                }),
            )
            .child(
                self.icon_button(icons::REDO, "重做（Ctrl+Y）", redo, cx, |desk, cx| {
                    desk.play_step(false, cx)
                }),
            )
    }

    fn opener(&self, menu: Menu, says: SharedString, cx: &mut Context<Self>) -> Stateful<Div> {
        let open = self.menu == Some(menu);
        let id = format!("{menu:?}");
        self.button(ElementId::Name(id.into()), cx, move |desk, _, _, _| {
            // The press on what lies under an open menu has closed it.
            desk.menu = if open { None } else { Some(menu) };
        })
        .h(px(30.))
        .px(px(10.))
        .gap(px(4.))
        .rounded(px(8.))
        .when(open, |d| d.bg(theme::hover()))
        .hover(|d| d.bg(theme::hover()))
        .child(div().min_w_0().truncate().child(says))
        .child(icon(icons::DOWN, theme::faint()).size(px(14.)))
        .when(menu == Menu::Ratios, |d| {
            let at = self.ratios.clone();
            let see =
                move |bounds: Bounds<Pixels>, _: &mut Window, _: &mut App| at.set(bounds.left());
            d.child(
                gpui::canvas(see, |_, _, _, _| ())
                    .absolute()
                    .left_0()
                    .size_full(),
            )
        })
    }

    fn item(
        &self,
        says: impl Into<SharedString>,
        keys: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Context<Desk>) + 'static,
    ) -> AnyElement {
        let says = says.into();
        self.button(ElementId::Name(says.clone()), cx, move |desk, _, _, cx| {
            desk.menu = None;
            act(desk, cx);
        })
        .justify_start()
        .h(px(30.))
        .px(px(10.))
        .gap(px(8.))
        .rounded(px(6.))
        .hover(|d| d.bg(theme::hover()))
        .child(div().flex_1().min_w_0().truncate().child(says))
        .when(on, |d| {
            d.child(icon(icons::CHECK, theme::accent()).size(px(15.)))
        })
        .when(!keys.is_empty(), |d| {
            d.child(div().text_color(theme::faint()).child(keys))
        })
        .into_any_element()
    }

    fn menu(&self, menu: Menu, cx: &mut Context<Self>) -> impl IntoElement {
        let line = || {
            let line = div().h(px(1.)).my(px(4.)).mx(px(6.)).flex_none();
            line.bg(theme::line()).into_any_element()
        };
        let (left, width, items) = match menu {
            Menu::Boards => {
                let mut items = vec![
                    self.item("新建分镜", "Ctrl+N", false, cx, |desk, cx| {
                        desk.begin_new(cx)
                    }),
                    self.item("打开…", "Ctrl+O", false, cx, |desk, cx| {
                        desk.ask_open(cx)
                    }),
                    self.item("另存为…", "Ctrl+Shift+S", false, cx, |desk, cx| {
                        desk.ask_save_as(cx)
                    }),
                    self.item(
                        "把这一页存成图片…",
                        "Ctrl+S",
                        false,
                        cx,
                        |desk, cx| desk.ask_save_picture(false, cx),
                    ),
                    self.item("把这一格存成图片…", "", false, cx, |desk, cx| {
                        desk.ask_save_picture(true, cx)
                    }),
                    self.item(
                        "把全部页存成 PDF…",
                        "Ctrl+E",
                        false,
                        cx,
                        |desk, cx| desk.ask_save_pdf(cx),
                    ),
                    self.item(
                        "导出给 AI 的图和提示词…",
                        "Ctrl+Shift+E",
                        false,
                        cx,
                        |desk, cx| desk.ask_files(cx),
                    ),
                    self.item(
                        "打开分镜所在的文件夹",
                        "",
                        false,
                        cx,
                        |desk, cx| {
                            let folder = desk.path.parent().unwrap_or(&desk.store.folder);
                            if folder.is_dir() {
                                cx.open_with_system(folder);
                            } else {
                                desk.say("还没有存过分镜，画一笔就会有", cx);
                            }
                        },
                    ),
                ];
                let recent = file::list(&self.store.folder);
                if !recent.is_empty() {
                    items.push(line());
                }
                for path in recent.into_iter().take(8) {
                    let on = path == self.path;
                    items.push(self.item(name(&path), "", on, cx, move |desk, cx| {
                        desk.open(&path, cx)
                    }));
                }
                (10., 300., items)
            }
            Menu::Ratios => {
                let items = (0..RATIOS.len()).map(|n| {
                    let on = n == self.board.ratio;
                    self.item(RATIOS[n].0, "", on, cx, move |desk, cx| {
                        desk.set_ratio(n, cx)
                    })
                });
                (f32::from(self.ratios.get()), 130., items.collect())
            }
        };
        let list = div()
            .absolute()
            .left(px(left))
            .top(px(TOP - 4.))
            .w(px(width))
            .p(px(5.))
            .flex()
            .flex_col()
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line())
            .bg(theme::bar())
            .shadow_lg()
            .occlude()
            .children(items);
        // A press anywhere else closes it.
        div()
            .id("under the menu")
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|desk, _, _, cx| {
                    desk.menu = None;
                    cx.notify();
                }),
            )
            .child(list.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation()))
    }

    fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tools = [
            (Tool::Hand, icons::HAND, "选中和移动标记（V）"),
            (Tool::Pen, icons::PEN, "笔（B）"),
            (Tool::Eraser, icons::ERASER, "橡皮（E）"),
            (Tool::Camera, icons::CAMERA, "运镜箭头（A）"),
            (Tool::Subject, icons::SUBJECT, "主体箭头（S）"),
            (Tool::Frame, icons::FRAME, "画框（R）"),
            (Tool::Words, icons::WORDS, "文字（T）"),
        ];
        let tools = tools.map(|(tool, data, says)| {
            let on = self.tool == tool;
            let color = if on { theme::accent() } else { theme::text() };
            self.button(says, cx, move |desk, _, _, cx| desk.take(tool, cx))
                .size(px(36.))
                .rounded(px(9.))
                .when(on, |d| d.bg(theme::tinted()))
                .when(!on, |d| d.hover(|d| d.bg(theme::hover())))
                .tooltip(tip(says))
                .child(icon(data, color).size(px(20.)))
        });
        let layers = [
            (Layer::Draft, "草稿", "画在草稿层（1）"),
            (Layer::Ink, "线稿", "画在线稿层（2）"),
        ];
        let layers = layers.map(|(layer, name, says)| {
            let on = self.layer == layer;
            self.button(name, cx, move |desk, _, _, cx| desk.draw_on(layer, cx))
                .w(px(44.))
                .h(px(30.))
                .rounded(px(8.))
                .text_size(px(12.))
                .when(on, |d| d.bg(theme::tinted()).text_color(theme::accent()))
                .when(!on, |d| d.hover(|d| d.bg(theme::hover())))
                .tooltip(tip(says))
                .child(name)
        });
        let line = || {
            div()
                .w(px(32.))
                .h(px(1.))
                .my(px(4.))
                .flex_none()
                .bg(theme::line())
        };
        let steady = REACH[self.store.steady].0;
        let steadies = matches!(self.tool, Tool::Pen | Tool::Subject).then(|| {
            let color = match self.store.steady {
                0 => theme::faint(),
                _ => theme::accent(),
            };
            self.button("steady", cx, |desk, _, _, cx| desk.steady(cx))
                .flex_col()
                .w(px(44.))
                .h(px(40.))
                .mt(px(2.))
                .rounded(px(8.))
                .text_size(px(12.))
                .line_height(px(16.))
                .hover(|d| d.bg(theme::hover()))
                .tooltip(tip("手抖时让线更顺，越强线跟得越慢。点一下换一级"))
                .child("防抖")
                .child(div().text_color(color).child(steady))
        });
        // Which widths and which colours the tool has.
        let has = match self.tool {
            Tool::Pen => Some((0, Some(self.layer))),
            Tool::Eraser => Some((1, None)),
            Tool::Words => Some((2, Some(Layer::Ink))),
            _ => None,
        };
        div()
            .id("tools")
            .overflow_y_scroll()
            .w(px(LEFT))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.))
            .pt(px(8.))
            .bg(theme::bar())
            .border_r_1()
            .border_color(theme::line())
            .children(tools)
            .child(line())
            .children(layers)
            .when_some(has, |d, (which, layer)| {
                let d = d.child(line()).child(self.widths(which, cx));
                d.when_some(layer, |d, layer| d.child(self.colours(layer, cx)))
            })
            .children(steadies)
    }

    fn widths(&self, which: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let all = match which {
            2 => [("小", 5.), ("中", 9.), ("大", 14.)],
            _ => [("细", 5.), ("中", 9.), ("粗", 14.)],
        };
        let all = USUAL.into_iter().zip(all).map(|(n, (says, dot))| {
            let on = self.widths[which] == n;
            let color = if on { theme::accent() } else { theme::faint() };
            self.button(says, cx, move |desk, _, _, _| desk.widths[which] = n)
                .size(px(26.))
                .rounded(px(7.))
                .when(on, |d| d.bg(theme::tinted()))
                .when(!on, |d| d.hover(|d| d.bg(theme::hover())))
                .tooltip(tip(format!("{says}（[ 和 ] 调小调大）")))
                .child(div().size(px(dot)).rounded_full().bg(color))
        });
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.))
            .children(all)
    }

    fn colours(&self, layer: Layer, cx: &mut Context<Self>) -> impl IntoElement {
        let draft = layer == Layer::Draft;
        let which = usize::from(!draft);
        let all = if draft { DRAFTS } else { INKS };
        let all = all.into_iter().enumerate().map(|(n, color)| {
            let on = self.colors[which] == n;
            self.button(("colour", n), cx, move |desk, _, _, _| {
                desk.colors[which] = n
            })
            .size(px(22.))
            .rounded_full()
            .border_2()
            .border_color(if on {
                theme::accent()
            } else {
                gpui::transparent_black()
            })
            .child(
                div()
                    .size(px(14.))
                    .rounded_full()
                    .border_1()
                    .border_color(theme::line())
                    .bg(gpui::rgb(color)),
            )
        });
        div()
            .pt(px(6.))
            .flex()
            .flex_wrap()
            .justify_center()
            .w(px(50.))
            .gap(px(2.))
            .children(all)
    }

    /// What can be done with the shot as a whole.
    fn shot_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let shot = self.slot.shot;
        let used = self.board.used();
        let there = shot < used;
        type Act = fn(&mut Desk, &mut Context<Desk>);
        let all: [(&str, &str, bool, Act); 5] = [
            (
                icons::BACK,
                "往前移（Ctrl+←）",
                there && shot > 0,
                |d, cx| d.shift_shot(true, cx),
            ),
            (
                icons::ON,
                "往后移（Ctrl+→）",
                shot + 1 < used,
                |d, cx| d.shift_shot(false, cx),
            ),
            (
                icons::ADD,
                "后面加一个空镜头（Ctrl+Enter）",
                there,
                |d, cx| d.insert_shot(cx),
            ),
            (
                icons::DOUBLE,
                "复制这个镜头（Ctrl+D）",
                there,
                |d, cx| d.double_shot(cx),
            ),
            (
                icons::REMOVE,
                "删掉这个镜头（Ctrl+Delete）",
                there,
                |d, cx| d.remove_shot(cx),
            ),
        ];
        let all = all.map(|(data, says, can, act)| {
            let button = self.icon_button(data, says, can, cx, act);
            button.size(px(26.))
        });
        div().flex().flex_none().children(all)
    }

    /// A box for text.
    fn field(&self, field: &Entity<Field>, tall: f32, window: &Window, cx: &App) -> Div {
        let on = field.focus_handle(cx).is_focused(window);
        div()
            .h(px(tall))
            .px(px(9.))
            .rounded(px(8.))
            .border_1()
            .border_color(if on {
                theme::accent()
            } else {
                gpui::transparent_black()
            })
            .bg(theme::well())
            .child(field.clone())
    }

    fn time(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let time = self.board.shot(self.slot.shot).time;
        let by = |time: u32| move |shot: &mut Shot| shot.time = time;
        // The next half of a second.
        let (less, more) = (time.div_ceil(5).saturating_sub(1) * 5, (time / 5 + 1) * 5);
        let more = if time == 0 { 10 } else { more.min(LONGEST) };
        let step = |data, says, can, to: u32, cx: &mut Context<Self>| {
            self.icon_button(data, says, can, cx, move |desk, cx| {
                desk.edit_shot(cx, by(to))
            })
            .bg(theme::well())
        };
        let less = step(icons::LESS, "少半秒", time > 0, less, cx);
        let more = step(icons::ADD, "多半秒", time < LONGEST, more, cx);
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(less)
            .child(self.field(&self.fields.time, 30., window, cx).w(px(64.)))
            .child(more)
            .child(div().text_color(theme::faint()).child("秒"))
    }

    fn panel(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shot = self.board.shot(self.slot.shot);
        let picture = self.board.picture(self.slot);
        let sizes = SIZES.map(|name| {
            let on = shot.size == name;
            self.chip(name, "size", on, cx, move |desk, cx| {
                desk.edit_shot(cx, |shot| shot.size = if on { "" } else { name });
            })
        });
        let ways = WAYS.map(|name| {
            let on = shot.way == name;
            self.chip(name, "way", on, cx, move |desk, cx| {
                desk.edit_shot(cx, |shot| shot.way = if on { "" } else { name });
            })
        });
        let show = self.show;
        type Which = fn(&mut Show) -> &mut bool;
        let shows: [(&str, bool, Which); 4] = [
            ("草稿", show.draft, |s| &mut s.draft),
            ("线稿", show.ink, |s| &mut s.ink),
            ("标记", show.marks, |s| &mut s.marks),
            ("参考图", show.reference, |s| &mut s.reference),
        ];
        let shows = shows.map(|(name, on, which)| {
            self.chip(name, "show", on, cx, move |desk, _| {
                desk.show_part(which, !on);
            })
        });
        let small = |says: &'static str| {
            let says = div().text_size(px(12.)).line_height(px(18.)).child(says);
            says.text_color(theme::faint())
        };
        let shows = if self.plain {
            let says = "现在是给 AI 的画面：只有线稿，没有字、箭头、画框、草稿和参考图。按 Ctrl+Shift+E 一次导出全部单格图和提示词";
            part("显示", small(says))
        } else {
            part("显示（复制出来的也一样）", chips(shows))
        };
        let reference = match picture.reference {
            None => {
                let says = "按 Ctrl+V 粘贴，或把图片拖到格子里";
                part("参考图", small(says))
            }
            Some(_) => {
                let steps = [("25%", 25), ("50%", 50), ("75%", 75), ("100%", 100)];
                let steps = steps.map(|(name, opacity)| {
                    let on = picture.opacity == opacity;
                    self.chip(name, "opacity", on, cx, move |desk, cx| {
                        desk.edit(desk.slot, cx, |p| p.opacity = opacity);
                    })
                });
                let away = self.chip("拿掉", "reference", false, cx, |desk, cx| {
                    desk.edit(desk.slot, cx, |p| p.reference = None);
                });
                part("参考图", chips(steps.into_iter().chain([away])))
            }
        };
        let pair = (self.board.layout == Layout::Pairs).then(|| {
            let copy = self.chip("把首帧复制到尾帧", "pair", false, cx, |desk, cx| {
                desk.last_from_first(cx)
            });
            part("首尾帧", chips([copy]))
        });
        div()
            .id("panel")
            .w(px(RIGHT))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(16.))
            .p(px(14.))
            .overflow_y_scroll()
            .bg(theme::bar())
            .border_l_1()
            .border_color(theme::line())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(16.))
                            .font_weight(FontWeight::BOLD)
                            .child(self.title()),
                    )
                    .child(self.shot_buttons(cx)),
            )
            .children(pair)
            .child(part("景别", chips(sizes)))
            .child(part("运镜", chips(ways)))
            .child(part("时长", self.time(window, cx)))
            .child(part(
                "画面内容",
                self.field(&self.fields.act, 78., window, cx).py(px(8.)),
            ))
            .child(part(
                "台词 / 音效",
                self.field(&self.fields.say, 58., window, cx).py(px(8.)),
            ))
            .child(reference)
            .child(shows)
    }

    /// The line at the bottom: what was said last, or how it is with the file.
    fn below(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let line = div()
            .h(px(BELOW))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(14.))
            .text_size(px(12.))
            .text_color(theme::faint())
            .bg(theme::bar())
            .border_t_1()
            .border_color(theme::line());
        if self.warns && self.said.is_empty() {
            let says =
                "没有收到笔的压力。到数位板的驱动里打开 Windows Ink：Wacom 在笔的「映射」页，绘王（Huion）找写着 Windows Ink 的那一项";
            return line
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(theme::text())
                        .child(says),
                )
                .child(
                    self.button("knows", cx, |desk, _, _, _| {
                        (desk.warns, desk.store.knows) = (false, true);
                        desk.store.keep();
                    })
                    .text_color(theme::accent())
                    .child("不再提醒"),
                );
        }
        let kept = match () {
            () if self.alarm => "没有存下来",
            () if self.changes != self.saved => "正在保存…",
            () if self.store.last.as_ref() == Some(&self.path) => "已自动保存",
            () => "画了就会自动保存",
        };
        let color = if self.alarm {
            theme::danger()
        } else {
            theme::faint()
        };
        let film = self.player.is_some();
        let hint = match self.tool {
            _ if film => {
                "空格播放和暂停 · ← → 换镜头 · 滚轮左右移动时间轴，按住 Ctrl 缩放 · Esc 继续画"
            }
            _ if self.picked.is_some() => "拖动它来移动 · Delete 删掉 · 文字再点一下可以改",
            Tool::Hand => "点一下箭头、画框或文字来选中它 · 拖动镜号可以换镜头的顺序",
            Tool::Words => "点一下画面就可以写字 · 回车写完",
            _ => {
                "滚轮缩放 · 按住空格拖动 · F 放大这一格 · Tab 下一格 · [ ] 调粗细 · 按住 Alt 画直线"
            }
        };
        let used = self.board.used();
        let all: u32 = self.board.shots.iter().map(|s| s.time).sum();
        let sum = match (used, all) {
            (0, _) => String::new(),
            // The film has a length of its own, for it guesses those that nobody has said.
            (_, 0) => format!("{used} 个镜头"),
            _ if film => format!("{used} 个镜头"),
            _ => format!("{used} 个镜头 · {} 秒", seconds(all)),
        };
        let says = if self.said.is_empty() {
            hint.into()
        } else {
            self.said.clone()
        };
        line.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(!self.said.is_empty(), |d| d.text_color(theme::text()))
                .child(says),
        )
        .child(div().flex_none().child(sum))
        .child(div().flex_none().text_color(color).child(kept))
        .when(!film, |d| {
            let zoom = self
                .button("zoom", cx, |desk, _, _, cx| desk.look(false, cx))
                .tooltip(tip("回到整页（0）"))
                .child(format!("{}%", (self.view.k * 100.).round()));
            d.child(zoom)
        })
    }
}

impl Render for Desk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let inside = match self.player {
            Some(_) => [self.film_top(cx).into_any_element(), self.film(window, cx)],
            None => [
                self.top(cx).into_any_element(),
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.tools(cx))
                    .child(self.drawing(cx))
                    .child(self.panel(window, cx))
                    .into_any_element(),
            ],
        };
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_key_up(cx.listener(Self::key_up))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family(FONT)
            .text_size(px(13.))
            .line_height(px(18.))
            .text_color(theme::text())
            .bg(theme::bar())
            .children(inside)
            .child(self.below(cx))
            .when_some(self.menu, |d, menu| d.child(self.menu(menu, cx)))
    }
}
