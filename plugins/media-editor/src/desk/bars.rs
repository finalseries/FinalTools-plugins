//! What is around the picture: its name above it, the tools below it, and what the program asks and says.

use gpui::{
    div, hsla, svg, AnyElement, AnyView, BoxShadow, Div, ElementId, FontWeight, Hsla, MouseButton,
    Stateful,
};

use super::*;
use crate::icons;

const TOOLS: [(Tool, &str, &str, &str); 7] = [
    (Tool::Cut, "裁剪", icons::CROP, "留下要的部分，也可以旋转"),
    (Tool::Pen, "画笔", icons::PEN, "随手画"),
    (Tool::Arrow, "箭头", icons::ARROW, "按住 Shift 画直的"),
    (Tool::Frame, "方框", icons::FRAME, "按住 Shift 画正方形"),
    (Tool::Words, "文字", icons::WORDS, "点一下就能打字"),
    (Tool::Cover, "遮挡", icons::COVER, "盖住不想给人看的地方"),
    (Tool::Size, "尺寸", icons::SIZE, "改成多宽多高"),
];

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

fn tip(words: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let words = words.into();
    move |_, cx| AnyView::from(cx.new(|_| Tip(words.clone())))
}

fn icon(data: &'static str, color: Hsla) -> gpui::Svg {
    svg()
        .data(data.as_bytes())
        .size(px(19.))
        .flex_none()
        .text_color(color)
}

fn lies<D: Styled>(d: D) -> D {
    let shadow = BoxShadow::new(px(0.), px(6.), gpui::black().opacity(0.14));
    d.bg(theme::bar()).shadow(vec![shadow.blur_radius(px(24.))])
}

fn row() -> Div {
    div().flex().flex_none().items_center()
}

impl Desk {
    /// Something to press. What is typed is done before, if `act` does not say otherwise.
    fn button(
        &self,
        id: impl Into<ElementId>,
        name: &'static str,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        row()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(name)
            .justify_center()
            .whitespace_nowrap()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                // The focus stays where it is, so that words that are typed are not done by it.
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |desk, _, window, cx| {
                act(desk, window, cx);
                cx.notify();
            }))
    }

    /// A button with words on it.
    fn says(
        &self,
        id: &'static str,
        says: &'static str,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        self.button(id, says, cx, act)
            .h(px(32.))
            .px(px(14.))
            .rounded(px(8.))
            .child(says)
    }

    fn pill(
        &self,
        id: &'static str,
        says: &'static str,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        self.says(id, says, cx, act)
            .text_color(theme::text())
            .hover(|d| d.bg(theme::hover()))
    }

    /// The one that is most likely wanted.
    fn main(
        &self,
        id: &'static str,
        says: &'static str,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        self.says(id, says, cx, act)
            .font_weight(FontWeight::SEMIBOLD)
            .bg(theme::accent())
            .text_color(gpui::white())
            .hover(|d| d.bg(hsla(13. / 360., 0.72, 0.5, 1.)))
    }

    fn sign(
        &self,
        id: &'static str,
        data: &'static str,
        says: &'static str,
        can: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        let color = if can { theme::text() } else { theme::pale() };
        let act = move |desk: &mut Desk, window: &mut Window, cx: &mut Context<Desk>| {
            if can {
                act(desk, window, cx);
            }
        };
        self.button(id, says, cx, act)
            .w(px(34.))
            .h(px(32.))
            .rounded(px(8.))
            .when(can, |d| d.hover(|d| d.bg(theme::hover())))
            .when(!can, |d| d.cursor_default().opacity(0.6))
            .tooltip(tip(says))
            .child(icon(data, color))
    }

    /// Choices beside each other, one of which is chosen.
    fn choices(
        &self,
        id: &'static str,
        all: &[&'static str],
        is: usize,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, usize, &mut Window, &mut Context<Desk>) + 'static,
    ) -> Div {
        let act = Rc::new(act);
        let each = all.iter().enumerate().map(|(n, says)| {
            let act = act.clone();
            self.button((id, n), says, cx, move |desk, window, cx| {
                act(desk, n, window, cx)
            })
            .h(px(28.))
            .px(px(11.))
            .rounded(px(6.))
            .text_color(theme::text())
            .when(n == is, |d| d.bg(theme::chosen()).shadow_sm())
            .child(*says)
        });
        let each: Vec<_> = each.collect();
        row()
            .p(px(2.))
            .gap(px(1.))
            .rounded(px(8.))
            .bg(theme::well())
            .children(each)
    }

    fn top(&self, cx: &mut Context<Self>) -> Div {
        let open = self.sign(
            "open",
            icons::OPEN,
            "打开图片（Ctrl+O）",
            true,
            cx,
            |d, w, cx| d.choose(w, cx),
        );
        let bar = row()
            .h(px(46.))
            .w_full()
            .gap(px(4.))
            .px(px(10.))
            .child(open);
        let Some(work) = &self.work else {
            return bar;
        };
        let (w, h) = match self.cut {
            Some(cut) => work.steps.now.size_of(cut),
            None => work.steps.now.size(),
        };
        let name = match work.pasted {
            true => "刚贴上的图".into(),
            false => work.path.file_name().unwrap_or_default().to_string_lossy(),
        };
        let name = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_baseline()
            .gap(px(8.))
            .pl(px(4.))
            .child(div().min_w_0().truncate().child(name.into_owned()))
            .child(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(theme::faint())
                    .child(format!("{w} × {h}")),
            );
        let (can_undo, can_redo) = work.steps.can();
        let can_undo = can_undo || self.typing.is_some() || self.can_go_back();
        let can_redo = can_redo || self.can_go_on();
        let free = self.saving.is_none();
        // One button is the one to press, and while something is chosen below that is there.
        let busy = matches!(self.tool, Some(Tool::Cut | Tool::Size));
        let export = match busy || !free {
            true => self
                .pill("export", "导出…", cx, |d, w, cx| d.show_export(w, cx))
                .font_weight(FontWeight::SEMIBOLD)
                .bg(theme::well()),
            false => self.main("export", "导出…", cx, |d, w, cx| d.show_export(w, cx)),
        };
        bar.child(name)
            .when(!self.view.fits, |d| {
                let near = (self.view.k * 100.).round();
                let whole = self
                    .pill("whole", "看整张", cx, |d, _, _| d.view.fits = true)
                    .text_color(theme::faint())
                    .tooltip(tip("Ctrl+0"));
                let says = div().text_size(px(12.)).text_color(theme::faint());
                d.child(says.child(format!("{near}%"))).child(whole)
            })
            .child(self.sign(
                "undo",
                icons::UNDO,
                "撤销（Ctrl+Z）",
                can_undo,
                cx,
                |d, w, cx| d.back_or_on(false, w, cx),
            ))
            .child(self.sign(
                "redo",
                icons::REDO,
                "重做（Ctrl+Y）",
                can_redo,
                cx,
                |d, w, cx| d.back_or_on(true, w, cx),
            ))
            .child(
                self.pill("copy", "复制", cx, |d, w, cx| d.copy(w, cx))
                    .when(!free, |d| d.text_color(theme::pale()))
                    .tooltip(tip("复制改好的图，直接贴到聊天里（Ctrl+C）")),
            )
            .child(export.tooltip(tip("存成新的文件，原来的不变（Ctrl+S）")))
    }

    /// What there is to choose about the tool that is in the hand.
    fn options(&self, cx: &mut Context<Self>) -> Div {
        let line = div()
            .flex()
            .flex_none()
            .h(px(40.))
            .items_center()
            .justify_center()
            .gap(px(10.))
            .text_color(theme::faint());
        match self.tool {
            Some(Tool::Cut) => {
                let names = RATIOS.map(|r| r.0);
                line.child(
                    self.choices("ratio", &names, self.ratio, cx, |d, n, w, cx| {
                        d.ratio = n;
                        d.renew(w, cx);
                    }),
                )
                .child(self.pill("turn", "旋转 90°", cx, |d, w, cx| d.turn(w, cx)))
                .child(self.main("cut", "完成", cx, |d, w, cx| d.finish_cut(w, cx)))
            }
            Some(Tool::Cover) => {
                let says = match self.mosaic {
                    false => "完全盖住，看不回来",
                    true => "只是看不清，重要的内容请用实色",
                };
                let is = usize::from(self.mosaic);
                line.child(
                    self.choices("cover", &["实色", "马赛克"], is, cx, |d, n, _, _| {
                        d.mosaic = n == 1
                    }),
                )
                .child(says)
            }
            Some(Tool::Size) => {
                let size = self.typed_size(cx).or_else(|| self.look().map(Look::size));
                let high = size.map_or(String::new(), |s| format!("×　{}", s.1));
                let part = |d: &mut Desk, by: f32, w: &mut Window, cx: &mut Context<Desk>| {
                    if let Some(size) = d.look().map(Look::size) {
                        d.widen_to(((size.0 as f32 * by).round() as u32).max(1), w, cx);
                    }
                };
                let field = div()
                    .w(px(78.))
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(theme::line())
                    .bg(theme::bar())
                    .child(self.wide.clone());
                line.child("宽")
                    .child(field)
                    .child(div().min_w(px(64.)).child(high))
                    .child(self.pill("half", "50%", cx, move |d, w, cx| part(d, 0.5, w, cx)))
                    .child(self.pill("most", "75%", cx, move |d, w, cx| part(d, 0.75, w, cx)))
                    .child(self.main("size", "改好", cx, |d, w, cx| d.widen(w, cx)))
            }
            None if self.chosen().is_none() => {
                let marks = self.look().map_or(0, |l| l.marks.len());
                let says = match (self.picked, marks) {
                    (Some(_), _) => "拖动移到别处，按 Delete 删掉",
                    (None, 0) => "滚轮放大缩小，Ctrl+V 换一张",
                    (None, _) => "拖动可以移动画好的东西，按 Delete 删掉",
                };
                line.child(says)
            }
            _ => line.child(self.colors(cx)).child(self.slider(cx)),
        }
    }

    fn colors(&self, cx: &mut Context<Self>) -> Div {
        let is = self.chosen().map_or(COLORS[self.color], |m| m.color);
        let each = COLORS.iter().enumerate().map(|(n, [r, g, b])| {
            let hex = u32::from_be_bytes([0, *r, *g, *b]);
            let name = ["红", "黄", "绿", "蓝", "黑", "白"][n];
            let ring = if COLORS[n] == is {
                theme::accent()
            } else {
                gpui::transparent_black()
            };
            self.button(("color", n), name, cx, move |d, _, _| {
                d.color = n;
                d.change(false, |mark| mark.color = COLORS[n]);
            })
            .size(px(30.))
            .rounded_full()
            .border_2()
            .border_color(ring)
            .child(
                div()
                    .size(px(22.))
                    .rounded_full()
                    .bg(gpui::rgb(hex))
                    .border_1()
                    .border_color(hsla(0., 0., 0.5, 0.4)),
            )
        });
        let each: Vec<_> = each.collect();
        row().gap(px(3.)).children(each)
    }

    fn slider(&self, cx: &mut Context<Self>) -> Div {
        const LONG: f32 = 120.;
        const KNOB: f32 = 18.;
        let is = self.chosen().map_or(self.width, |m| m.width);
        let part = ((is - WIDTHS.0) / (WIDTHS.1 - WIDTHS.0)).clamp(0., 1.);
        let rail = self.rail.clone();
        let words = match self.chosen() {
            _ if self.typing.is_some() => true,
            Some(mark) => matches!(mark.shape, Shape::Words { .. }),
            None => self.tool == Some(Tool::Words),
        };
        let name = if words { "大小" } else { "粗细" };
        let knob = BoxShadow::new(px(0.), px(1.), gpui::black().opacity(0.3));
        // What the mouse is over is where the knob can be, and a little more to take hold of.
        let line = div()
            .id("width")
            .role(gpui::Role::Slider)
            .aria_label(name)
            .relative()
            .flex()
            .items_center()
            .w(px(LONG))
            .h(px(32.))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|desk, e, window, cx| desk.press_rail(e, window, cx)),
            )
            .child(
                gpui::canvas(move |bounds, _, _| rail.set(bounds), |_, _, _, _| ())
                    .absolute()
                    .size_full(),
            )
            .child(div().w_full().h(px(5.)).rounded_full().bg(theme::well()))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .w(px(LONG * part))
                    .h(px(5.))
                    .rounded_full()
                    .bg(theme::accent()),
            )
            .child(
                div()
                    .absolute()
                    .left(px(LONG * part - KNOB / 2.))
                    .size(px(KNOB))
                    .rounded_full()
                    .bg(gpui::white())
                    .shadow(vec![knob.blur_radius(px(4.))]),
            );
        row().ml(px(12.)).gap(px(14.)).child(name).child(line)
    }

    fn tools(&self, cx: &mut Context<Self>) -> Div {
        let each = TOOLS
            .iter()
            .enumerate()
            .map(|(n, (tool, name, data, says))| {
                let is = self.tool == Some(*tool);
                let color = if is { gpui::white() } else { theme::text() };
                self.button(("tool", n), name, cx, move |d, w, cx| {
                    let same = d.tool == Some(*tool);
                    d.pick((!same).then_some(*tool), w, cx);
                })
                .flex_col()
                .w(px(62.))
                .h(px(50.))
                .gap(px(3.))
                .rounded(px(10.))
                .text_size(px(11.5))
                .text_color(color)
                .when(is, |d| d.bg(theme::accent()))
                .when(!is, |d| d.hover(|d| d.bg(theme::hover())))
                .tooltip(tip(*says))
                .child(icon(data, color))
                .child(*name)
            });
        let each: Vec<_> = each.collect();
        lies(row().gap(px(2.)).p(px(5.)).rounded(px(14.)).children(each))
    }

    /// Nothing is open.
    fn empty(&self, cx: &mut Context<Self>) -> Div {
        let middle = div()
            .absolute()
            .size_full()
            .flex()
            .items_center()
            .justify_center();
        if self.opening.is_some() {
            return middle.text_color(theme::faint()).child("正在打开…");
        }
        middle.child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .px(px(56.))
                .py(px(42.))
                .rounded(px(16.))
                .border_2()
                .border_dashed()
                .border_color(theme::pale())
                .child(icon(icons::PICTURE, theme::faint()).size(px(38.)))
                .child(
                    div()
                        .mt(px(14.))
                        .text_size(px(17.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("拖一张图片进来"),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .mb(px(20.))
                        .text_color(theme::faint())
                        .child("也可以按 Ctrl+V 贴上刚截的图"),
                )
                .child(self.main("choose", "选择文件", cx, |d, w, cx| d.choose(w, cx))),
        )
    }

    /// The words that are typed, where they will be.
    fn typed(&self, cx: &App) -> Option<AnyElement> {
        let (typing, look) = (self.typing.as_ref()?, self.look()?);
        let to_pixels = self.view.k / look.per_dot();
        let size = typing.mark.letter() * to_pixels;
        let text = typing.field.read(cx).text();
        let letters = Letters::of(if text.is_empty() { " " } else { text });
        let has = Mark {
            shape: Shape::Words {
                at: typing.at,
                text: String::new(),
                letters: Arc::new(letters),
                turns: typing.turns,
            },
            ..typing.mark.clone()
        };
        let at = has.bounds().through(look.transform());
        let (left, top) = (
            self.view.left + at.left * self.view.k,
            self.view.top + at.top * self.view.k,
        );
        // Room for what the input method composes.
        let wide = (at.wide().max(at.tall()) * self.view.k + 7. * size).max(140.);
        let line = div()
            .absolute()
            .left(px(left - 1.))
            .top(px(top - 1.))
            .w(px(wide))
            .h(px(size * 1.32 + 2.))
            .border_1()
            .border_dashed()
            .border_color(theme::accent())
            .font_weight(FontWeight::BOLD)
            .child(typing.field.clone());
        Some(line.into_any_element())
    }

    fn card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = lies(div())
            .id("card")
            .occlude()
            .absolute()
            .p(px(16.))
            .rounded(px(14.))
            .border_1()
            .border_color(theme::line())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        match self.card.as_ref()? {
            Card::Export => {
                let work = self.work.as_ref()?;
                let stem = work.path.file_stem().unwrap_or_default().to_string_lossy();
                let more = if work.pasted { "" } else { "-编辑" };
                let kind = if work.jpeg { "jpg" } else { "png" };
                let place = match work.pasted {
                    true => "放在「图片」文件夹里。",
                    false => "放在原图旁边，原来的图不变。",
                };
                let about = match (work.jpeg, work.source.clear) {
                    (true, true) => "透明的地方会变成白色。",
                    _ => "里面没有拍摄地点和相机信息。",
                };
                let is = usize::from(work.jpeg);
                let form = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child("格式")
                    .child(self.choices("form", &["PNG", "JPG"], is, cx, |d, n, _, _| {
                        if let Some(work) = &mut d.work {
                            work.jpeg = n == 1;
                        }
                    }));
                let says = div()
                    .my(px(14.))
                    .text_size(px(12.))
                    .text_color(theme::faint())
                    .child(format!("存成「{stem}{more}.{kind}」，{place}{about}"));
                let save = self.main("save", "导出", cx, |d, w, cx| d.save(w, cx));
                let card = card.right(px(10.)).top(px(46.)).w(px(300.));
                Some(
                    card.child(form)
                        .child(says)
                        .child(save.w_full())
                        .into_any_element(),
                )
            }
            Card::Lose(next) => {
                let work = self.work.as_ref()?;
                let copied = if work.is_copied() {
                    "它只复制过。"
                } else {
                    ""
                };
                let place = if work.pasted {
                    "「图片」文件夹"
                } else {
                    "原图旁边"
                };
                let (then, lose, export) = match next {
                    Next::Close => ("关掉", "不要了", "导出并关掉"),
                    Next::Open(_) => ("换一张", "不要了", "导出再换"),
                };
                let says = format!("{copied}{then}以后，改过的就没有了。\n导出的图会放在{place}。");
                let export = self.main("first", export, cx, |d, w, cx| d.export_first(w, cx));
                let stay = self.pill("stay", "继续改", cx, |d, _, _| d.card = None);
                let lose = self
                    .pill("lose", lose, cx, |d, w, cx| d.lose(w, cx))
                    .text_color(theme::danger());
                let card = card.relative().w(px(360.)).p(px(20.));
                let card = card
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("这张图还没有导出"),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .mb(px(18.))
                            .text_color(theme::faint())
                            .child(says),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(6.))
                            .child(lose)
                            .child(stay)
                            .child(export),
                    );
                let behind = div()
                    .occlude()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::black().opacity(0.35))
                    .child(card);
                Some(behind.into_any_element())
            }
        }
    }

    fn note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let saving = self.saving.is_some() && self.card.is_none();
        let busy = saving || (self.opening.is_some() && self.work.is_some());
        let (text, file, bad) = match &self.note {
            _ if busy && saving => ("正在处理…".into(), None, false),
            _ if busy => ("正在打开…".into(), None, false),
            Some(note) => (note.text.clone(), note.file.clone(), note.bad),
            None => return None,
        };
        let show = file.map(|file| {
            self.button("show", "在文件夹里显示", cx, move |_, _, cx| {
                cx.reveal_path(&file)
            })
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::accent())
            .child("在文件夹里显示")
        });
        let line = lies(row())
            .occlude()
            .max_w(gpui::relative(0.9))
            .gap(px(14.))
            .px(px(16.))
            .py(px(9.))
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line())
            .text_color(if bad { theme::danger() } else { theme::text() })
            .child(div().min_w_0().truncate().child(text))
            .children(show);
        let place = div()
            .absolute()
            .top(px(54.))
            .w_full()
            .flex()
            .justify_center();
        Some(place.child(line).into_any_element())
    }
}

impl Render for Desk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Before anything is placed by it: how large the letters are that are typed.
        if let (Some(typing), Some(look)) = (&self.typing, self.look()) {
            let size = typing.mark.letter() * self.view.k / look.per_dot();
            typing.field.clone().update(cx, |f, cx| f.resize(size, cx));
        }
        let has = self.work.is_some();
        let stage = div()
            .id("stage")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .cursor(self.cursor())
            .on_any_mouse_down(cx.listener(|d, e, window, cx| d.press(e, window, cx)))
            .on_scroll(cx.listener(|d, e, window, cx| d.scrolled(e, window, cx)))
            .child(self.stage(cx))
            .when(!has, |d| d.child(self.empty(cx)))
            .children(self.typed(cx));
        let foot = div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .w_full()
            .gap(px(6.))
            .pt(px(4.))
            .pb(px(14.))
            .child(self.options(cx))
            .child(self.tools(cx));
        div()
            .id("desk")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::desk())
            .text_color(theme::text())
            .font_family(FONT)
            .text_size(px(13.))
            .line_height(px(20.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_drop(cx.listener(|desk, paths: &ExternalPaths, window, cx| {
                desk.dropped(paths.paths(), window, cx);
            }))
            .child(self.top(cx))
            .child(stage)
            .when(has, |d| d.child(foot))
            .children(self.note(cx))
            .children(self.card(cx))
    }
}
