//! The row of buttons above a document. It never wraps: what there is no room for goes under `···`.

use gpui::{svg, AnyElement, AnyView, Div, ElementId, Stateful};
use lang::{tr, trf, Lang};

use super::menus::{font_name, Menu};
use super::*;
use crate::icons;
use crate::word::styles::Align;

/// How high the row is.
pub(super) const ROW: f32 = 38.;

pub(super) type Act = Rc<dyn Fn(&mut Desk, &mut Window, &mut Context<Desk>)>;

/// What a button says when the mouse rests on it.
pub(crate) struct Tip(pub SharedString);

/// Shows it.
pub(crate) fn tip(words: &'static str) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |_, cx| AnyView::from(cx.new(|_| Tip(words.into())))
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .font_family("Microsoft YaHei UI")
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

pub(crate) fn icon(data: &'static str) -> gpui::Svg {
    svg()
        .data(data.as_bytes())
        .size(px(17.))
        .flex_none()
        .text_color(theme::text())
}

#[derive(Clone)]
pub(super) enum Face {
    Icon(&'static str),
    /// A picture with a line of the colour it gives.
    Color(&'static str, Hsla),
    /// Words in a box of this width.
    Words(SharedString, f32),
    /// A picture and what it means, for tools that are not in every program.
    Both(&'static str, &'static str),
}

#[derive(Clone)]
pub(super) struct Tool {
    pub face: Face,
    /// What it does, in the menu of what there is no room for. Also what it is known by.
    pub name: &'static str,
    pub keys: &'static str,
    pub on: bool,
    pub does: Does,
}

#[derive(Clone)]
pub(super) enum Does {
    Act(Act),
    Menu(Menu),
    /// Nothing: it parts two groups.
    Gap,
}

/// English needs more room than Chinese.
pub(super) fn room(zh: f32, en: f32) -> f32 {
    match lang::current() {
        Lang::Zh => zh,
        Lang::En => en,
    }
}

impl Tool {
    pub(super) fn new(
        face: &'static str,
        name: &'static str,
        keys: &'static str,
        f: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
    ) -> Tool {
        Tool {
            face: Face::Icon(face),
            name,
            keys,
            on: false,
            does: Does::Act(Rc::new(f)),
        }
    }

    pub(super) fn menu(face: Face, name: &'static str, menu: Menu) -> Tool {
        Tool {
            face,
            name,
            keys: "",
            on: false,
            does: Does::Menu(menu),
        }
    }

    fn on(mut self, on: bool) -> Tool {
        self.on = on;
        self
    }

    fn gap() -> Tool {
        Tool {
            face: Face::Icon(""),
            name: "",
            keys: "",
            on: false,
            does: Does::Gap,
        }
    }

    fn width(&self) -> f32 {
        match (&self.does, &self.face) {
            (Does::Gap, _) => 9.,
            (_, Face::Words(_, width)) => *width,
            (Does::Menu(_), Face::Both(_, words)) => room(78., 52. + 7. * words.len() as f32),
            (_, Face::Both(_, words)) => room(60., 34. + 7. * words.len() as f32),
            (Does::Menu(_), _) => 40.,
            _ => 28.,
        }
    }
}

/// How many of the tools fit into a width, with room for `···` where some do not.
fn fit(tools: &[Tool], room: f32) -> usize {
    let mut used = 0.;
    let fits = tools.iter().take_while(|t| {
        used += t.width() + 1.;
        used <= room
    });
    let mut n = fits.count();
    if n < tools.len() {
        // A line with nothing after it parts nothing.
        while n > 0 && matches!(tools[n - 1].does, Does::Gap) {
            n -= 1;
        }
    }
    n
}

impl Desk {
    /// Does something when it is clicked, and the document has the keys again.
    pub(super) fn button(
        &self,
        id: impl Into<ElementId>,
        tip: impl Into<SharedString>,
        on: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        let tip = tip.into();
        div()
            .id(id)
            .flex_none()
            .h(px(28.))
            .min_w(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .text_size(px(13.))
            .line_height(px(18.))
            .cursor_pointer()
            .when(on, |d| d.bg(theme::pressed()))
            .when(!on, |d| d.hover(|d| d.bg(theme::hover())))
            .when(!tip.is_empty(), |d| {
                d.tooltip(move |_, cx| {
                    let tip = Tip(tip.clone());
                    AnyView::from(cx.new(|_| tip))
                })
            })
            .on_click(cx.listener(move |desk, _, window, cx| {
                act(desk, window, cx);
                cx.notify();
            }))
    }

    /// `x` is where it stands, for its menu.
    fn tool(&self, tool: &Tool, x: f32, cx: &mut Context<Self>) -> AnyElement {
        let tip = match tool.keys {
            // It would be over the menu.
            _ if self.menu.is_some() => String::new(),
            "" => tool.name.to_owned(),
            keys => trf!("{}　{keys}", "{}  {keys}", tool.name),
        };
        let open = match &tool.does {
            Does::Gap => {
                let line = div().w(px(1.)).h(px(16.)).mx(px(4.)).flex_none();
                return line.bg(theme::line()).into_any_element();
            }
            Does::Menu(menu) => self
                .menu
                .is_some_and(|m| m.0 == *menu || (m.0, *menu) == (Menu::Draw, Menu::Sign)),
            Does::Act(_) => false,
        };
        let does = tool.does.clone();
        let button = self.button(
            tool.name,
            tip,
            tool.on || open,
            cx,
            move |desk, window, cx| match &does {
                Does::Act(act) => {
                    desk.menu = None;
                    act(desk, window, cx);
                }
                Does::Menu(menu) => desk.toggle(*menu, x),
                Does::Gap => {}
            },
        );
        let button = button.w(px(tool.width()));
        let arrow = || icon(icons::DOWN).size(px(12.)).text_color(theme::faint());
        let menu = matches!(tool.does, Does::Menu(_));
        match &tool.face {
            Face::Icon(data) => button.child(icon(data)),
            Face::Color(data, color) => {
                let line = div().absolute().bottom(px(5.)).w(px(15.)).h(px(3.));
                let line = line.left(px(6.)).bg(*color);
                button.relative().child(icon(data).mb(px(3.))).child(line)
            }
            Face::Both(data, words) => {
                // Beside an arrow all of it is closer, which is too close for a longer word.
                let beside = if menu { room(0., 3.) } else { 0. };
                let picture = icon(data).mr(px(beside));
                button.gap(px(4.)).child(picture).child(*words)
            }
            Face::Words(words, _) => button
                .justify_between()
                .px(px(6.))
                .child(div().min_w_0().truncate().child(words.clone())),
        }
        .when(menu, |d| d.gap(px(1.)).child(arrow()))
        .into_any_element()
    }

    pub(super) fn tools(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if matches!(self.page, Page::Start) {
            return None;
        }
        let (left, right) = (self.left(cx), self.right(cx));
        let wide = f32::from(window.viewport_size().width) - 16.;
        let at_right: f32 = right.iter().map(|t| t.width() + 1.).sum::<f32>() + 29.;
        let n = fit(&left, wide - at_right);
        let mut x = 8.;
        let row = |tools: &[Tool], x: &mut f32, cx: &mut Context<Self>| -> Vec<AnyElement> {
            let one = |tool: &Tool| {
                let at = *x;
                *x += tool.width() + 1.;
                self.tool(tool, at, cx)
            };
            tools.iter().map(one).collect()
        };
        let shown = row(&left[..n], &mut x, cx);
        x = 8. + wide - at_right;
        let mut others = row(&right, &mut x, cx);
        let open = matches!(self.menu, Some((Menu::More(_), _)));
        let tip = if open { "" } else { tr!("更多", "More") };
        let more = self.button(tr!("更多", "More"), tip, open, cx, move |desk, _, _| {
            desk.toggle(Menu::More(n), x);
        });
        others.push(more.child(icon(icons::MORE)).into_any_element());
        let bar = bar()
            .h(px(ROW))
            .border_b_1()
            .overflow_hidden()
            .children(shown)
            .child(div().flex_1())
            .children(others);
        Some(bar.into_any_element())
    }

    /// The tools there was no room for, and the ones that are wanted seldom.
    pub(super) fn rest(&self, from: usize, cx: &App) -> Vec<Tool> {
        let mut all: Vec<Tool> = self.left(cx).split_off(from);
        while all.first().is_some_and(|t| matches!(t.does, Does::Gap)) {
            all.remove(0);
        }
        if !all.is_empty() {
            all.push(Tool::gap());
        }
        all.extend(self.seldom(cx));
        all
    }

    /// Whether the document may be changed.
    pub(super) fn free(&self, cx: &App) -> bool {
        match &self.page {
            Page::Start => false,
            Page::Word(view) => !view.read(cx).locked,
            Page::Rich { .. } => true,
            Page::Plain(view) => !view.read(cx).locked,
            Page::Pdf(view) => !view.read(cx).locked(),
        }
    }

    fn left(&self, cx: &App) -> Vec<Tool> {
        let mut all = vec![
            Tool::new(icons::OPEN, tr!("打开", "Open"), "Ctrl+O", |d, w, cx| {
                d.ask_file(w, cx)
            }),
            Tool::new(icons::SAVE, tr!("保存", "Save"), "Ctrl+S", |d, w, cx| {
                d.save(w, cx)
            }),
            Desk::export_tool(),
        ];
        if self.free(cx) {
            all.extend([
                Tool::gap(),
                Tool::new(icons::UNDO, tr!("撤销", "Undo"), "Ctrl+Z", |d, w, cx| {
                    d.undo(false, w, cx)
                }),
                Tool::new(icons::REDO, tr!("重做", "Redo"), "Ctrl+Y", |d, w, cx| {
                    d.undo(true, w, cx)
                }),
            ]);
            match &self.page {
                Page::Rich { view, .. } => all.extend(markdown(view.read(cx).editor())),
                Page::Word(view) => all.extend(word(view.read(cx))),
                Page::Pdf(view) => all.extend(pdf(view.read(cx))),
                _ => {}
            }
        }
        all
    }

    pub(super) fn right(&self, cx: &App) -> Vec<Tool> {
        let finding = self.entry.as_ref().is_some_and(|e| e.what == For::Find);
        let find = Tool::new(
            icons::FIND,
            tr!("查找", "Find"),
            if self.kind == Kind::Pdf {
                "Ctrl+F"
            } else {
                tr!("Ctrl+F，替换 Ctrl+H", "Ctrl+F, or Ctrl+H to replace")
            },
            |d, w, cx| {
                if d.entry.as_ref().is_some_and(|e| e.what == For::Find) {
                    d.leave(w, cx);
                } else {
                    d.enter(For::Find, w, cx);
                }
            },
        );
        let mut all = vec![find.on(finding)];
        if let Page::Pdf(view) = &self.page {
            let panel = Tool::new(
                icons::PANEL,
                tr!("页面", "Pages"),
                "Ctrl+\\",
                |d, _, cx| d.toggle_pages(cx),
            );
            all.push(panel.on(view.read(cx).panel));
        }
        if self.kind == Kind::Markdown && self.file.locked.is_none() {
            let source = matches!(self.page, Page::Plain(_));
            let turn = Tool::new(
                icons::SOURCE,
                tr!("源码", "Source"),
                "Ctrl+/",
                |d, w, cx| d.turn(w, cx),
            );
            all.push(turn.on(source));
        }
        all
    }

    fn seldom(&self, cx: &App) -> Vec<Tool> {
        let mut all = Vec::new();
        if let (Page::Word(view), true) = (&self.page, self.free(cx)) {
            let look = view.read(cx).here().look;
            let word = |icon, name, keys, f: fn(&mut Editor)| {
                Tool::new(icon, name, keys, move |d, _, cx| d.word(cx, f))
            };
            all.extend([
                word(
                    icons::STRIKE,
                    tr!("删除线", "Strikethrough"),
                    "",
                    Editor::strike,
                )
                .on(look.strike),
                word("", tr!("上标", "Superscript"), "", |e| e.shift(true)).on(look.shift > 0),
                word("", tr!("下标", "Subscript"), "", |e| e.shift(false)).on(look.shift < 0),
                word(
                    "",
                    tr!("清除文字格式", "Clear Formatting"),
                    tr!("Ctrl+空格", "Ctrl+Space"),
                    Editor::plain,
                ),
                Tool::gap(),
                word(
                    "",
                    tr!("首行缩进两字", "Indent First Line"),
                    "",
                    Editor::first_line,
                ),
                word(
                    icons::INDENT,
                    tr!("增加缩进", "Increase Indent"),
                    "",
                    |e| e.indent(true),
                ),
                word(
                    icons::OUTDENT,
                    tr!("减少缩进", "Decrease Indent"),
                    "",
                    |e| e.indent(false),
                ),
                word(
                    "",
                    tr!("分页符", "Page Break"),
                    "Ctrl+Enter",
                    Editor::page_break,
                ),
                Tool::new(icons::LINK, tr!("链接", "Link"), "Ctrl+K", |d, w, cx| {
                    d.enter(For::Link, w, cx)
                }),
                Tool::gap(),
            ]);
        }
        all.push(Tool::new(
            "",
            tr!("另存为…", "Save As…"),
            "Ctrl+Shift+S",
            |d, w, cx| d.ask_place(false, w, cx),
        ));
        if self.replaces(cx) {
            all.push(Tool::new(
                icons::REPLACE,
                tr!("替换", "Replace"),
                "Ctrl+H",
                |d, w, cx| d.enter_replace(w, cx),
            ));
        }
        if self.path().is_some() {
            all.push(Tool::new(
                "",
                tr!("在文件夹中显示", "Show in Folder"),
                "",
                |d, _, cx| {
                    if let Some(path) = d.path() {
                        cx.reveal_path(path);
                    }
                },
            ));
        }
        all
    }
}

fn markdown(editor: &gpdoc_plugin::prelude::Editor) -> Vec<Tool> {
    use gpdoc_plugin_code_block::Language;
    let here = rich::around(editor);
    let mark = |kind| editor.mark_active(kind).unwrap_or(false);
    let last = here.kinds.last().map_or("", String::as_str);
    let name = match (last, here.level) {
        ("heading", 1) => tr!("标题 1", "Heading 1"),
        ("heading", 2) => tr!("标题 2", "Heading 2"),
        ("heading", _) => tr!("标题 3", "Heading 3"),
        ("codeBlock", _) => tr!("代码块", "Code Block"),
        _ if here.has("blockquote") => tr!("引用", "Quote"),
        _ => tr!("正文", "Normal"),
    };
    fn run<C: Command + Clone + 'static>(
        icon: &'static str,
        name: &'static str,
        keys: &'static str,
        command: C,
    ) -> Tool {
        Tool::new(icon, name, keys, move |d, w, cx| {
            d.run(command.clone(), w, cx)
        })
    }
    let mut all = vec![
        Tool::gap(),
        Tool::menu(
            Face::Words(name.into(), room(78., 98.)),
            tr!("段落样式", "Paragraph Style"),
            Menu::Style,
        ),
        Tool::gap(),
        run(
            icons::BOLD,
            tr!("粗体", "Bold"),
            "Ctrl+B",
            gpdoc_plugin_bold::Toggle,
        )
        .on(mark("bold")),
        run(
            icons::ITALIC,
            tr!("斜体", "Italic"),
            "Ctrl+I",
            gpdoc_plugin_italic::Toggle,
        )
        .on(mark("italic")),
        run(
            icons::STRIKE,
            tr!("删除线", "Strikethrough"),
            "",
            gpdoc_plugin_strike::Toggle,
        )
        .on(mark("strike")),
        run(
            icons::CODE,
            tr!("行内代码", "Inline Code"),
            "Ctrl+E",
            rich::ToggleCode,
        )
        .on(mark("code")),
        Tool::new(icons::LINK, tr!("链接", "Link"), "Ctrl+K", |d, w, cx| {
            d.enter(For::Link, w, cx)
        })
        .on(mark("link")),
        Tool::gap(),
    ];
    if last == "codeBlock" {
        all.push(Tool::new(
            "",
            tr!("代码语言", "Code Language"),
            "",
            |d, w, cx| d.enter(For::Language, w, cx),
        ));
        let words = Face::Words(tr!("代码语言", "Language").into(), room(68., 76.));
        all.last_mut().unwrap().face = words;
        return all;
    }
    // In a table there is room for one line only.
    if !here.has("table") {
        let numbers = gpdoc_plugin_ordered_list::Toggle::default();
        all.extend([
            run(
                icons::BULLETS,
                tr!("列表", "Bulleted List"),
                tr!("行首输入“- ”", "Start a line with “- ”"),
                gpdoc_plugin_bullet_list::Toggle,
            )
            .on(here.has("bulletList")),
            run(
                icons::NUMBERS,
                tr!("编号", "Numbered List"),
                tr!("行首输入“1. ”", "Start a line with “1. ”"),
                numbers,
            )
            .on(here.has("orderedList")),
            run(
                icons::TODO,
                tr!("待办", "Checklist"),
                tr!("行首输入“[ ] ”", "Start a line with “[ ] ”"),
                gpdoc_plugin_task_list::Toggle,
            )
            .on(here.has("taskList")),
            Tool::gap(),
        ]);
    }
    let table = Tool::menu(Face::Icon(icons::TABLE), tr!("表格", "Table"), Menu::Table);
    all.push(table.on(here.has("table")));
    all.push(Tool::new(
        icons::PICTURE,
        tr!("图片", "Image"),
        "",
        |d, w, cx| d.ask_picture(w, cx),
    ));
    if !here.has("table") {
        let rule = gpdoc_plugin_horizontal_rule::Set;
        all.push(run(
            icons::MINUS,
            tr!("分隔线", "Divider"),
            tr!("空行输入“---”", "Type “---” on a blank line"),
            rule,
        ));
        let code = gpdoc_plugin_code_block::Toggle(Language::Keep);
        all.push(run(
            icons::CODE_BLOCK,
            tr!("代码块", "Code Block"),
            tr!("行首输入“``` ”", "Start a line with “``` ”"),
            code,
        ));
    }
    all
}

fn pdf(view: &PdfView) -> Vec<Tool> {
    use crate::pdf::Tool as Use;
    let tool = |icon, name, words, keys, tool: Use| {
        let mut one = Tool::new(icon, name, keys, move |d, _, cx| {
            if let Page::Pdf(view) = &d.page {
                view.update(cx, |v, cx| {
                    // Once more puts it away.
                    let same = v.tool == tool;
                    v.set_tool(if same { Use::Look } else { tool }, cx);
                });
            }
        });
        one.face = Face::Both(icon, words);
        one.on(view.at_work() == tool)
    };
    let mut look = tool(icons::LOOK, tr!("选择", "Select"), "", "V", Use::Look);
    look.face = Face::Icon(icons::LOOK);
    let mut picture = Tool::new(
        icons::PICTURE,
        tr!("放一张图片", "Add an Image"),
        "",
        |d, w, cx| d.ask_picture(w, cx),
    );
    picture.face = Face::Both(icons::PICTURE, tr!("图片", "Image"));
    vec![
        Tool::gap(),
        look,
        tool(
            icons::MARKER,
            tr!("高亮文字", "Highlight Text"),
            tr!("高亮", "Highlight"),
            "H",
            Use::Mark,
        ),
        tool(
            icons::ADD_TEXT,
            tr!("在页面上加字", "Add Text to the Page"),
            tr!("加字", "Add Text"),
            "T",
            Use::Write,
        ),
        tool(
            icons::EDIT_TEXT,
            tr!("改页面原有的字", "Edit Text Already on the Page"),
            tr!("改字", "Edit Text"),
            "E",
            Use::Retype,
        ),
        Tool::gap(),
        Tool::menu(
            Face::Both(icons::SIGN, tr!("签名", "Signature")),
            tr!("签名", "Signature"),
            Menu::Sign,
        ),
        picture,
    ]
}

/// A size as Chinese documents name it, or in points.
pub(super) fn size_name(half: u32) -> String {
    let known = word::SIZES.iter().find(|s| s.1 == half);
    let known = known.filter(|_| lang::current() == Lang::Zh);
    let named = known.filter(|s| !s.0.starts_with(|c: char| c.is_ascii_digit()));
    named.map_or_else(|| format!("{}", half as f32 / 2.), |s| s.0.into())
}

fn word(view: &WordView) -> Vec<Tool> {
    let here = view.here();
    let word = |icon, name, keys, f: fn(&mut Editor)| {
        Tool::new(icon, name, keys, move |d, _, cx| d.word(cx, f))
    };
    let of = |color: Option<u32>, other: Hsla| color.map_or(other, |c| gpui::rgb(c).into());
    let align = match here.set.align {
        Align::Left => icons::LEFT,
        Align::Center => icons::CENTER,
        Align::Right => icons::RIGHT,
        Align::Justify => icons::JUSTIFY,
    };
    vec![
        Tool::gap(),
        Tool::menu(
            Face::Words(here.style.clone().into(), room(80., 98.)),
            tr!("样式", "Style"),
            Menu::Style,
        ),
        Tool::menu(
            Face::Words(
                font_name(&here.look.east).to_owned().into(),
                room(100., 134.),
            ),
            tr!("字体", "Font"),
            Menu::Font,
        ),
        Tool::menu(
            Face::Words(size_name(here.look.size).into(), 54.),
            tr!("字号", "Font Size"),
            Menu::Size,
        ),
        Tool::gap(),
        word(icons::BOLD, tr!("粗体", "Bold"), "Ctrl+B", Editor::bold).on(here.look.bold),
        word(
            icons::ITALIC,
            tr!("斜体", "Italic"),
            "Ctrl+I",
            Editor::italic,
        )
        .on(here.look.italic),
        word(
            icons::UNDERLINE,
            tr!("下划线", "Underline"),
            "Ctrl+U",
            Editor::underline,
        )
        .on(here.look.underline),
        Tool::menu(
            Face::Color(icons::COLOR, of(here.look.color, theme::text())),
            tr!("文字颜色", "Text Color"),
            Menu::Color,
        ),
        Tool::menu(
            Face::Color(icons::MARKER, of(here.look.back, gpui::transparent_black())),
            tr!("突出显示", "Highlight Color"),
            Menu::Marker,
        ),
        Tool::gap(),
        Tool::menu(Face::Icon(align), tr!("对齐", "Alignment"), Menu::Align),
        word(
            icons::BULLETS,
            tr!("项目符号", "Bulleted List"),
            tr!("行首输入“- ”", "Start a line with “- ”"),
            |e| {
                let on = e.here().list == Some(true);
                e.set_list((!on).then_some(true));
            },
        )
        .on(here.list == Some(true)),
        word(
            icons::NUMBERS,
            tr!("编号", "Numbered List"),
            tr!("行首输入“1. ”", "Start a line with “1. ”"),
            |e| {
                let on = e.here().list == Some(false);
                e.set_list((!on).then_some(false));
            },
        )
        .on(here.list == Some(false)),
        Tool::menu(
            Face::Icon(icons::SPACING),
            tr!("行距", "Line Spacing"),
            Menu::Spacing,
        ),
        Tool::gap(),
        Tool::menu(Face::Icon(icons::TABLE), tr!("表格", "Table"), Menu::Table),
        Tool::new(icons::PICTURE, tr!("图片", "Image"), "", |d, w, cx| {
            d.ask_picture(w, cx)
        }),
    ]
}

/// A row of buttons, above the document or below it.
pub(super) fn bar() -> Div {
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(1.))
        .px(px(8.))
        .text_size(px(13.))
        .line_height(px(18.))
        .bg(theme::bar())
        .border_color(theme::line())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_does_not_fit_goes_under_more() {
        let tool = || Tool::new("", "x", "", |_, _, _| ());
        let all = [tool(), tool(), Tool::gap(), tool(), tool()];
        assert_eq!(fit(&all, 1000.), 5);
        assert_eq!(fit(&all, 97.), 4);
        assert_eq!(fit(&all, 70.), 2, "no line at the end");
        assert_eq!(fit(&all, 0.), 0);
        assert_eq!(size_name(24), "小四");
        assert_eq!(size_name(23), "11.5");
        assert_eq!(size_name(22), "11");
    }
}
