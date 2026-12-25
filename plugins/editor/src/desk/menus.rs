//! What opens below a button: styles, fonts, colours, the size of a new table.

use gpui::{AnyElement, Div, ElementId, Stateful};

use super::tools::{icon, size_name, Does, Face, Tool, ROW};
use super::*;
use crate::icons;
use crate::word::edit::{style_name, Heading, Line};
use crate::word::styles::{Align, HIGHLIGHTS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    /// The kinds of file the document can become.
    Export,
    Style,
    Font,
    Size,
    Color,
    Marker,
    Align,
    Spacing,
    Table,
    /// The signatures there are, and the pad to write one on.
    Sign,
    Draw,
    /// The tools from this one on.
    More(usize),
}

/// Words in these: the paper's own colour of ink first.
const INKS: &[Option<u32>] = &[
    None,
    Some(0x7f7f7f),
    Some(0xc00000),
    Some(0xff0000),
    Some(0xed7d31),
    Some(0xffc000),
    Some(0x00b050),
    Some(0x00b0f0),
    Some(0x0070c0),
    Some(0x002060),
    Some(0x7030a0),
    Some(0xffffff),
];
/// Behind words: what these are called in a file.
const MARKERS: &[&str] = &["yellow", "green", "cyan", "magenta", "red", "lightGray"];
/// The fonts Chinese documents have most. The ones this computer lacks are left out.
const FONTS: &[(&str, &str)] = &[
    ("微软雅黑", "Microsoft YaHei"),
    ("宋体", "SimSun"),
    ("黑体", "SimHei"),
    ("楷体", "KaiTi"),
    ("仿宋", "FangSong"),
    ("等线", "DengXian"),
    ("Times New Roman", "Times New Roman"),
    ("Arial", "Arial"),
    ("Calibri", "Calibri"),
    ("Consolas", "Consolas"),
];
/// What a font is called in Chinese, however a file calls it.
pub(super) fn font_name(name: &str) -> &str {
    let known = FONTS.iter().find(|f| f.1.eq_ignore_ascii_case(name));
    known.map_or(name, |f| f.0)
}

/// Rows and columns of a new table at most.
const TABLE: (usize, usize) = (8, 8);

fn row(id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
    let mark = div().w(px(14.)).flex_none();
    let mark = mark.when(on, |d| d.child(icon(icons::CHECK).size(px(13.))));
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .h(px(30.))
        .px(px(8.))
        .rounded(px(5.))
        .cursor_pointer()
        .hover(|d| d.bg(theme::hover()))
        .child(mark)
}

pub(super) fn line() -> AnyElement {
    let line = div().h(px(1.)).my(px(4.)).mx(px(6.)).flex_none();
    line.bg(theme::line()).into_any_element()
}

impl Desk {
    pub(super) fn toggle(&mut self, menu: Menu, x: f32) {
        self.pick = (0, 0);
        let same = |m: &(Menu, f32)| std::mem::discriminant(&m.0) == std::mem::discriminant(&menu);
        self.menu = match &self.menu {
            Some(open) if same(open) => None,
            _ => Some((menu, x)),
        };
    }

    /// A line of a menu. The menu is gone when it is clicked.
    pub(super) fn choice(
        &self,
        id: impl Into<ElementId>,
        words: impl Into<SharedString>,
        on: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        let words = div().flex_1().min_w_0().truncate().child(words.into());
        row(id, on)
            .child(words)
            .on_click(cx.listener(move |desk, _, window, cx| {
                desk.menu = None;
                desk.focus_page(window, cx);
                act(desk, window, cx);
                cx.notify();
            }))
    }

    pub(super) fn menu_box(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let (menu, x) = self.menu?;
        let (width, inside) = self.inside(menu, window, cx);
        let room = window.viewport_size();
        let x = x.min(f32::from(room.width) - width - 8.).max(8.);
        let card = div()
            .id("menu")
            .absolute()
            .left(px(x))
            .top(px(ROW + 2.))
            .w(px(width))
            .max_h(room.height - px(ROW + 16.))
            .overflow_y_scroll()
            .p(px(5.))
            .flex()
            .flex_col()
            .rounded(px(8.))
            .border_1()
            .border_color(theme::line())
            .bg(theme::paper())
            .shadow_lg()
            .text_size(px(13.))
            .line_height(px(18.))
            .occlude()
            .children(inside);
        let behind = div().absolute().inset_0().occlude().on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|desk, _, window, cx| {
                desk.menu = None;
                desk.focus_page(window, cx);
                cx.notify();
            }),
        );
        Some(div().absolute().inset_0().child(behind).child(card))
    }

    fn inside(
        &self,
        menu: Menu,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (f32, Vec<AnyElement>) {
        let here = match &self.page {
            Page::Word(view) => Some(view.read(cx).here()),
            _ => None,
        };
        let here = here.unwrap_or_default();
        match menu {
            Menu::Export => (220., self.formats(cx)),
            Menu::Style => (190., self.styles(&here.style, cx)),
            Menu::Font => (210., self.fonts(&here.look.east, window, cx)),
            Menu::Size => {
                let all = word::SIZES.iter().map(|&(_, size)| {
                    let points = format!("{}", size as f32 / 2.);
                    let name = size_name(size);
                    let row = self.choice(
                        ("size", size as usize),
                        name.clone(),
                        here.look.size == size,
                        cx,
                        move |d, _, cx| d.word(cx, |e| e.size(size)),
                    );
                    let points = div().text_color(theme::faint()).child(points);
                    row.h(px(26.))
                        .when(!name.starts_with(|c: char| c.is_ascii_digit()), |d| {
                            d.child(points)
                        })
                        .into_any_element()
                });
                (126., all.collect())
            }
            Menu::Color => {
                let all = INKS.iter().enumerate().map(|(i, &ink)| {
                    let color = ink.map_or(gpui::rgb(0x1f1f1f), gpui::rgb).into();
                    let on = here.look.color == ink;
                    self.dot(("ink", i), color, on, cx, move |d, cx| {
                        d.word(cx, |e| e.color(ink))
                    })
                });
                (6. * 30. + 12., vec![dots(all.collect())])
            }
            Menu::Marker => {
                let all = MARKERS.iter().enumerate().map(|(i, &name)| {
                    let color = HIGHLIGHTS.iter().find(|h| h.0 == name).map_or(0, |h| h.1);
                    let on = here.look.back == Some(color);
                    self.dot(
                        ("marker", i),
                        gpui::rgb(color).into(),
                        on,
                        cx,
                        move |d, cx| d.word(cx, |e| e.highlight(Some(name))),
                    )
                });
                let dots = dots(all.collect());
                let none = self.choice("no marker", "不突出显示", false, cx, |d, _, cx| {
                    d.word(cx, |e| e.highlight(None))
                });
                (6. * 30. + 12., vec![dots, none.into_any_element()])
            }
            Menu::Align => {
                let all = [
                    (icons::LEFT, "左对齐", "Ctrl+L", Align::Left),
                    (icons::CENTER, "居中", "Ctrl+E", Align::Center),
                    (icons::RIGHT, "右对齐", "Ctrl+R", Align::Right),
                    (icons::JUSTIFY, "两端对齐", "Ctrl+J", Align::Justify),
                ];
                let all = all.map(|(data, name, keys, align)| {
                    let on = here.set.align == align;
                    self.choice(name, name, on, cx, move |d, _, cx| {
                        d.word(cx, |e| e.align(align))
                    })
                    .child(div().text_color(theme::faint()).child(keys))
                    .child(icon(data))
                    .into_any_element()
                });
                (196., all.into())
            }
            Menu::Spacing => {
                let all = [
                    ("单倍", 240),
                    ("1.15 倍", 276),
                    ("1.25 倍", 300),
                    ("1.5 倍", 360),
                    ("2 倍", 480),
                    ("2.5 倍", 600),
                    ("3 倍", 720),
                ];
                let set = &here.set;
                let all = all.map(|(name, line)| {
                    let on = set.line == line && !set.exact && !set.least;
                    self.choice(name, name, on, cx, move |d, _, cx| {
                        d.word(cx, |e| e.spacing(line))
                    })
                    .into_any_element()
                });
                (126., all.into())
            }
            Menu::Table => self.table_menu(cx),
            Menu::Sign => (244., self.signatures(cx)),
            Menu::Draw => (signing::PAD.0 + 12., self.pad(cx)),
            Menu::More(from) => {
                let all = self.rest(from, cx).into_iter();
                let all = all.map(|tool| self.rare(tool, cx));
                (230., all.collect())
            }
        }
    }

    /// A tool as a line of a menu.
    fn rare(&self, tool: Tool, cx: &mut Context<Self>) -> AnyElement {
        let Tool {
            face,
            name,
            keys,
            on,
            does,
        } = tool;
        if matches!(does, Does::Gap) {
            return line();
        }
        let picture = match face {
            Face::Icon("") | Face::Words(..) => None,
            Face::Icon(data) | Face::Color(data, _) | Face::Both(data, _) => Some(icon(data)),
        };
        let x = self.menu.map_or(8., |m| m.1);
        self.choice(name, name, on, cx, move |d, w, cx| match &does {
            Does::Act(act) => act(d, w, cx),
            Does::Menu(menu) => d.menu = Some((*menu, x)),
            Does::Gap => {}
        })
        .child(div().text_color(theme::faint()).child(keys))
        .children(picture)
        .into_any_element()
    }

    pub(super) fn dot(
        &self,
        id: impl Into<ElementId>,
        color: Hsla,
        on: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Context<Desk>) + 'static,
    ) -> AnyElement {
        let dot = div().size(px(18.)).rounded(px(4.)).bg(color).border_1();
        div()
            .id(id)
            .size(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .cursor_pointer()
            .when(on, |d| d.bg(theme::pressed()))
            .hover(|d| d.bg(theme::hover()))
            .child(dot.border_color(theme::line()))
            .on_click(cx.listener(move |desk, _, window, cx| {
                desk.menu = None;
                act(desk, cx);
                desk.focus_page(window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    fn styles(&self, now: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let keys = |n: u8| {
            let keys = format!("Ctrl+Alt+{n}");
            div().text_color(theme::faint()).child(keys)
        };
        let Page::Word(view) = &self.page else {
            use gpdoc_plugin_code_block::Language;
            use gpdoc_plugin_heading::Level;
            let mut all = vec![self
                .choice("p", "正文", false, cx, |d, w, cx| {
                    d.run(gpdoc_plugin_paragraph::Set, w, cx)
                })
                .child(keys(0))
                .into_any_element()];
            let levels = [
                ("标题 1", Level::H1),
                ("标题 2", Level::H2),
                ("标题 3", Level::H3),
            ];
            for (i, (name, level)) in levels.into_iter().enumerate() {
                let row = self.choice(name, name, false, cx, move |d, w, cx| {
                    d.run(gpdoc_plugin_heading::Toggle(level), w, cx)
                });
                all.push(row.child(keys(i as u8 + 1)).into_any_element());
            }
            all.push(line());
            let quote = self.choice("quote", "引用", false, cx, |d, w, cx| {
                d.run(gpdoc_plugin_blockquote::Toggle, w, cx)
            });
            let code = self.choice("code", "代码块", false, cx, |d, w, cx| {
                d.run(gpdoc_plugin_code_block::Toggle(Language::Keep), w, cx)
            });
            all.extend([quote.into_any_element(), code.into_any_element()]);
            return all;
        };
        let common = [
            ("正文", Heading::Text, Some(0)),
            ("大标题", Heading::Title, None),
            ("标题 1", Heading::Level(1), Some(1)),
            ("标题 2", Heading::Level(2), Some(2)),
            ("标题 3", Heading::Level(3), Some(3)),
        ];
        let mut all: Vec<_> = common
            .into_iter()
            .map(|(name, heading, key)| {
                let row = self.choice(name, name, now == name, cx, move |d, _, cx| {
                    d.word(cx, |e| e.heading(heading))
                });
                row.children(key.map(keys)).into_any_element()
            })
            .collect();
        // The ones of the document itself.
        let styles = view.read(cx).editor.styles().clone();
        let own = styles
            .paragraphs()
            .map(|s| (s.id.clone(), style_name(&s.name)));
        let own = own.filter(|s| !common.iter().any(|c| c.0 == s.1));
        let own: Vec<_> = own.take(60).collect();
        if !own.is_empty() {
            all.push(line());
        }
        all.extend(own.into_iter().enumerate().map(|(i, (id, name))| {
            let on = now == name;
            self.choice(("style", i), name, on, cx, move |d, _, cx| {
                d.word(cx, |e| e.style(&id))
            })
            .into_any_element()
        }));
        all
    }

    fn fonts(&self, now: &str, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Page::Word(view) = &self.page else {
            return Vec::new();
        };
        let mut known = window.text_system().all_font_names();
        known.retain(|n| !n.starts_with(['.', '@']));
        known.sort_by_key(|n| n.to_lowercase());
        known.dedup();
        let has = |name: &str| known.iter().any(|k| k.eq_ignore_ascii_case(name));
        let mut first: Vec<String> = word::edit::fonts(&view.read(cx).editor);
        for (name, file) in FONTS {
            if has(file) && !first.iter().any(|f| f == name || f == file) {
                first.push((*name).into());
            }
        }
        let count = first.len();
        let there = |k: &String| first.iter().any(|f| font_name(f) == font_name(k));
        let rest = known.iter().filter(|k| !there(k)).cloned();
        let all: Vec<String> = first.iter().cloned().chain(rest).collect();
        let mut out = Vec::new();
        for (i, name) in all.into_iter().enumerate() {
            if i == count {
                out.push(line());
            }
            let on = font_name(now) == font_name(&name);
            let font = name.clone();
            let shown = font_name(&name).to_owned();
            let row = self.choice(("font", i), shown, on, cx, move |d, _, cx| {
                d.word(cx, |e| e.font(&font))
            });
            out.push(row.h(px(26.)).into_any_element());
        }
        out
    }

    fn table_menu(&self, cx: &mut Context<Self>) -> (f32, Vec<AnyElement>) {
        use gpdoc_plugin_table as table;
        if let Page::Rich { view, .. } = &self.page {
            if rich::around(view.read(cx).editor()).has("table") {
                let mut all = Vec::new();
                let mut add = |name, act: fn(&mut Desk, &mut Window, &mut Context<Desk>)| {
                    all.push(self.choice(name, name, false, cx, act).into_any_element());
                };
                add("下面加一行", |d, w, cx| {
                    d.run(table::AddRowAfter, w, cx)
                });
                add("右边加一列", |d, w, cx| {
                    d.run(table::AddColumnAfter, w, cx)
                });
                add("删除这一行", |d, w, cx| d.run(table::DeleteRow, w, cx));
                add("删除这一列", |d, w, cx| {
                    d.run(table::DeleteColumn, w, cx)
                });
                add("删除表格", |d, w, cx| d.run(table::Delete, w, cx));
                return (150., all);
            }
        }
        let (rows, columns) = TABLE;
        let words = match self.pick {
            (0, _) => "选择行数和列数".into(),
            (r, c) => format!("{r} 行 × {c} 列"),
        };
        let lines = (1..=rows).map(|r| {
            let cells = (1..=columns).map(|c| {
                let on = r <= self.pick.0 && c <= self.pick.1;
                let (back, edge) = if on {
                    (theme::pressed(), theme::accent())
                } else {
                    (theme::paper(), theme::line())
                };
                let cell = div().size(px(18.)).rounded(px(2.)).border_1();
                div()
                    .id(("cell", r * 100 + c))
                    .p(px(1.5))
                    .cursor_pointer()
                    .child(cell.bg(back).border_color(edge))
                    .on_mouse_move(cx.listener(move |desk, _, _, cx| {
                        if desk.pick != (r, c) {
                            desk.pick = (r, c);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |desk, _, window, cx| {
                        desk.menu = None;
                        desk.focus_page(window, cx);
                        desk.insert_table(r, c, window, cx);
                        cx.notify();
                    }))
            });
            let cells: Vec<_> = cells.collect();
            div().flex().children(cells).into_any_element()
        });
        let mut all: Vec<_> = lines.collect();
        let below = div().pt(px(5.)).px(px(2.)).text_color(theme::faint());
        all.push(below.child(words).into_any_element());
        (columns as f32 * 21. + 12., all)
    }

    /// The buttons of the table around the caret, over its corner.
    pub(super) fn table_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Page::Word(view) = &self.page else {
            return None;
        };
        let (x, y) = view.read(cx).table_corner()?;
        type Change = fn(&mut Editor);
        let all: [(&'static str, &'static str, Change); 7] = [
            ("上加行", "在上面加一行", |e| {
                e.add_line(Line::Above)
            }),
            ("下加行", "在下面加一行", |e| {
                e.add_line(Line::Below)
            }),
            ("左加列", "在左边加一列", |e| {
                e.add_line(Line::Left)
            }),
            ("右加列", "在右边加一列", |e| {
                e.add_line(Line::Right)
            }),
            ("删行", "删除这一行", |e| e.remove_line(true)),
            ("删列", "删除这一列", |e| e.remove_line(false)),
            ("删表格", "删除整个表格", Editor::remove_table),
        ];
        let mut out = Vec::new();
        for (i, (name, tip, change)) in all.into_iter().enumerate() {
            if i == 4 {
                let line = div().w(px(1.)).h(px(14.)).mx(px(3.)).bg(theme::line());
                out.push(line.into_any_element());
            }
            let button = self.button(name, tip, false, cx, move |d, w, cx| {
                d.word(cx, change);
                d.focus_page(w, cx);
            });
            let button = button.h(px(24.)).px(px(6.)).text_size(px(12.));
            let button = button.when(i == 6, |d| d.ml(px(8.)).text_color(theme::danger()));
            out.push(button.child(name).into_any_element());
        }
        // All of it is seen, however far to the right the table is.
        let x = x.min(view.read(cx).wide() - STRIP).max(4.);
        let strip = floating().left(px(x)).top(px(y.max(4.))).children(out);
        Some(strip.into_any_element())
    }
}

/// How wide the buttons of a table are.
const STRIP: f32 = 350.;

/// Buttons over the document.
pub(super) fn floating() -> Div {
    div()
        .absolute()
        .flex()
        .items_center()
        .gap(px(1.))
        .p(px(3.))
        .rounded(px(7.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::paper())
        .shadow_md()
        .text_size(px(12.))
        .line_height(px(18.))
        .occlude()
}

fn dots(all: Vec<AnyElement>) -> AnyElement {
    let dots = div().flex().flex_wrap().children(all);
    dots.into_any_element()
}
