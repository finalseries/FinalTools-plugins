//! What a window shows around the document: the buttons, the line below, questions, and the page it begins with.

use gpui::{AnyElement, AnyView, Div, ElementId, FontWeight, Stateful};

use super::*;

/// What a button says when the mouse rests on it.
struct Tip(SharedString);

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

fn gap() -> Div {
    div()
        .w(px(1.))
        .h(px(18.))
        .mx(px(4.))
        .flex_none()
        .bg(theme::line())
}

type Act = fn(&mut Desk, &mut Window, &mut Context<Desk>);

impl Desk {
    /// Does something when it is clicked, and the document has the keys again.
    fn button(
        &self,
        id: impl Into<ElementId>,
        label: &'static str,
        tip: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .flex_none()
            .h(px(28.))
            .min_w(px(28.))
            .px(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .text_size(px(13.))
            .line_height(px(18.))
            .cursor_pointer()
            .when(on, |d| d.bg(theme::pressed()))
            .when(!on, |d| d.hover(|d| d.bg(theme::hover())))
            .child(label)
            .when(!tip.is_empty(), |d| {
                d.tooltip(move |_, cx| AnyView::from(cx.new(|_| Tip(tip.into()))))
            })
            .on_click(cx.listener(move |desk, _, window, cx| {
                act(desk, window, cx);
                cx.notify();
            }))
    }

    fn tool(
        &self,
        (label, tip): (&'static str, &'static str),
        on: bool,
        cx: &mut Context<Self>,
        act: Act,
    ) -> AnyElement {
        self.button(label, label, tip, on, cx, act)
            .into_any_element()
    }

    pub(super) fn tools(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use gpdoc_plugin_code_block::Language;
        use gpdoc_plugin_heading::Level;
        use gpdoc_plugin_table as table;

        if matches!(self.page, Page::Start) {
            return None;
        }
        let mut all = vec![
            self.tool(
                ("打开", "打开文件　Ctrl+O"),
                false,
                cx,
                |d, w, cx| d.ask_file(w, cx),
            ),
            self.tool(
                ("保存", "保存　Ctrl+S（另存 Ctrl+Shift+S）"),
                false,
                cx,
                |d, w, cx| d.save(w, cx),
            ),
            gap().into_any_element(),
            self.tool(("撤销", "Ctrl+Z"), false, cx, |d, w, cx| {
                d.undo(false, w, cx)
            }),
            self.tool(("重做", "Ctrl+Y"), false, cx, |d, w, cx| {
                d.undo(true, w, cx)
            }),
        ];
        if let Page::Rich { view, .. } = &self.page {
            let editor = view.read(cx).editor();
            let here = rich::around(editor);
            let mark = |kind| editor.mark_active(kind).unwrap_or(false);
            let (bold, italic, strike) = (mark("bold"), mark("italic"), mark("strike"));
            let (code, link) = (mark("code"), mark("link"));
            let last = here.kinds.last().map_or("", String::as_str);
            let level = if last == "heading" { here.level } else { 0 };
            let plain = last == "paragraph";
            let (cell, fence) = (here.has("table"), last == "codeBlock");
            all.push(gap().into_any_element());
            all.extend([
                self.tool(("正文", "Ctrl+Alt+0"), plain, cx, |d, w, cx| {
                    d.run(gpdoc_plugin_paragraph::Set, w, cx)
                }),
                self.tool(
                    ("标题1", "Ctrl+Alt+1，或在行首输入“# ”"),
                    level == 1,
                    cx,
                    |d, w, cx| d.run(gpdoc_plugin_heading::Toggle(Level::H1), w, cx),
                ),
                self.tool(
                    ("标题2", "Ctrl+Alt+2，或在行首输入“## ”"),
                    level == 2,
                    cx,
                    |d, w, cx| d.run(gpdoc_plugin_heading::Toggle(Level::H2), w, cx),
                ),
                self.tool(
                    ("标题3", "Ctrl+Alt+3，或在行首输入“### ”"),
                    level == 3,
                    cx,
                    |d, w, cx| d.run(gpdoc_plugin_heading::Toggle(Level::H3), w, cx),
                ),
                gap().into_any_element(),
                self.button("粗", "粗", "粗体　Ctrl+B", bold, cx, |d, w, cx| {
                    d.run(gpdoc_plugin_bold::Toggle, w, cx)
                })
                .font_weight(FontWeight::BOLD)
                .into_any_element(),
                self.button("斜", "斜", "斜体　Ctrl+I", italic, cx, |d, w, cx| {
                    d.run(gpdoc_plugin_italic::Toggle, w, cx)
                })
                .italic()
                .into_any_element(),
                self.button("删", "删", "删除线", strike, cx, |d, w, cx| {
                    d.run(gpdoc_plugin_strike::Toggle, w, cx)
                })
                .line_through()
                .into_any_element(),
                self.tool(("代码", "行内代码　Ctrl+E"), code, cx, |d, w, cx| {
                    d.run(rich::ToggleCode, w, cx)
                }),
                self.tool(
                    ("链接", "Ctrl+K；按住 Ctrl 单击可以打开"),
                    link,
                    cx,
                    |d, w, cx| d.enter(For::Link, w, cx),
                ),
            ]);
            if fence {
                all.push(self.tool(
                    ("语言", "这段代码是什么语言"),
                    false,
                    cx,
                    |d, w, cx| d.enter(For::Language, w, cx),
                ));
            }
            // In a table there is room for one line only.
            if cell {
                all.extend([
                    gap().into_any_element(),
                    self.tool(("加行", "在下面加一行"), false, cx, |d, w, cx| {
                        d.run(table::AddRowAfter, w, cx)
                    }),
                    self.tool(("加列", "在右边加一列"), false, cx, |d, w, cx| {
                        d.run(table::AddColumnAfter, w, cx)
                    }),
                    self.tool(("删行", "删除这一行"), false, cx, |d, w, cx| {
                        d.run(table::DeleteRow, w, cx)
                    }),
                    self.tool(("删列", "删除这一列"), false, cx, |d, w, cx| {
                        d.run(table::DeleteColumn, w, cx)
                    }),
                    self.tool(
                        ("删表格", "删除整个表格"),
                        false,
                        cx,
                        |d, w, cx| d.run(table::Delete, w, cx),
                    ),
                ]);
            } else {
                all.extend([
                    gap().into_any_element(),
                    self.tool(
                        ("列表", "或在行首输入“- ”"),
                        here.has("bulletList"),
                        cx,
                        |d, w, cx| d.run(gpdoc_plugin_bullet_list::Toggle, w, cx),
                    ),
                    self.tool(
                        ("编号", "或在行首输入“1. ”"),
                        here.has("orderedList"),
                        cx,
                        |d, w, cx| d.run(gpdoc_plugin_ordered_list::Toggle::default(), w, cx),
                    ),
                    self.tool(
                        ("待办", "或在行首输入“[ ] ”"),
                        here.has("taskList"),
                        cx,
                        |d, w, cx| d.run(gpdoc_plugin_task_list::Toggle, w, cx),
                    ),
                    self.tool(
                        ("引用", "或在行首输入“> ”"),
                        here.has("blockquote"),
                        cx,
                        |d, w, cx| d.run(gpdoc_plugin_blockquote::Toggle, w, cx),
                    ),
                    self.tool(
                        ("代码块", "或在行首输入“``` ”"),
                        fence,
                        cx,
                        |d, w, cx| d.run(gpdoc_plugin_code_block::Toggle(Language::Keep), w, cx),
                    ),
                    self.tool(
                        ("表格", "放一个三行三列的表格"),
                        false,
                        cx,
                        |d, w, cx| d.run(table::Insert::default(), w, cx),
                    ),
                    self.tool(
                        ("横线", "分隔线，或在空行输入“---”"),
                        false,
                        cx,
                        |d, w, cx| d.run(gpdoc_plugin_horizontal_rule::Set, w, cx),
                    ),
                ]);
            }
        }
        let source = matches!(self.page, Page::Plain(_));
        let right = div()
            .flex_1()
            .flex()
            .justify_end()
            .gap(px(1.))
            .child(self.tool(
                ("查找", "Ctrl+F"),
                self.entry.as_ref().is_some_and(|e| e.0 == For::Find),
                cx,
                |d, w, cx| d.enter(For::Find, w, cx),
            ));
        let turns = self.kind == Kind::Markdown && self.file.locked.is_none();
        let right = right.when(turns, |d| {
            d.child(self.tool(
                ("源码", "在排版和源码之间切换　Ctrl+/"),
                source,
                cx,
                |d, w, cx| d.turn(w, cx),
            ))
        });
        let bar = bar().border_b_1().flex_wrap().children(all).child(right);
        Some(bar.into_any_element())
    }

    pub(super) fn entry_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (what, field) = self.entry.as_ref()?;
        let name = match what {
            For::Find => "查找",
            For::Link => "链接地址",
            For::Language => "代码语言",
        };
        let field = div()
            .w(px(if *what == For::Link { 420. } else { 260. }))
            .h(px(28.))
            .flex_shrink(1.)
            .overflow_hidden()
            .rounded(px(5.))
            .border_1()
            .border_color(theme::accent())
            .child(field.clone());
        let bar = bar()
            .border_b_1()
            .child(div().px(px(6.)).child(name))
            .child(field);
        let bar = match what {
            For::Find => bar
                .child(self.tool(("上一个", "Shift+Enter"), false, cx, |d, w, cx| {
                    d.entered(true, w, cx)
                }))
                .child(self.tool(("下一个", "Enter"), false, cx, |d, w, cx| {
                    d.entered(false, w, cx)
                })),
            _ => bar.child(self.tool(("确定", "Enter"), false, cx, |d, w, cx| {
                d.entered(false, w, cx)
            })),
        };
        Some(bar.child(self.tool(("关闭", "Esc"), false, cx, |d, w, cx| d.leave(w, cx))))
    }

    pub(super) fn status_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let shown = !matches!(self.page, Page::Start);
        if !shown && self.status.is_empty() {
            return None;
        }
        let color = if self.alarm {
            theme::danger()
        } else {
            theme::faint()
        };
        let status = div().flex_1().min_w_0().truncate().text_color(color);
        let status = status.child(self.status.clone());
        let bar = bar()
            .border_t_1()
            .text_size(px(12.))
            .text_color(theme::faint());
        let bar = bar.px(px(12.)).child(status);
        if !shown {
            return Some(bar);
        }
        let zoom = format!("{:.0}%", self.zoom * 100.);
        let folder = self.path().and_then(Path::parent);
        let folder = folder
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let bar = bar
            .gap(px(16.))
            .child(div().flex_shrink(1.).min_w_0().truncate().child(folder))
            .child(div().flex_none().child(self.file.form.name()))
            .child(
                div()
                    .id("zoom")
                    .flex_none()
                    .cursor_pointer()
                    .child(zoom)
                    .tooltip(|_, cx| {
                        let tip = "Ctrl+滚轮缩放，点一下回到 100%";
                        AnyView::from(cx.new(|_| Tip(tip.into())))
                    })
                    .on_click(cx.listener(|desk, _, _, cx| desk.set_zoom(1., cx))),
            );
        Some(bar)
    }

    pub(super) fn question_box(&self, cx: &mut Context<Self>) -> Option<Div> {
        let question = self.question.as_ref()?;
        let answers = question
            .answers
            .iter()
            .enumerate()
            .map(|(i, (label, then))| {
                let then = *then;
                let act = move |desk: &mut Desk, window: &mut Window, cx: &mut Context<Desk>| {
                    desk.answer(then, window, cx);
                };
                self.button(("answer", i), label, "", false, cx, act)
                    .px(px(16.))
                    .border_1()
                    .border_color(theme::line())
                    .when(i == 0, |d| {
                        d.bg(theme::button())
                            .border_color(theme::button())
                            .text_color(gpui::white())
                    })
            });
        let answers: Vec<_> = answers.collect();
        let card = div()
            .w(px(420.))
            .max_w_full()
            .p(px(20.))
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line())
            .bg(theme::paper())
            .shadow_lg()
            .text_size(px(15.))
            .line_height(px(23.))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child(question.text.clone()),
            )
            .when(!question.detail.is_empty(), |d| {
                let detail = div()
                    .pt(px(6.))
                    .text_size(px(13.))
                    .text_color(theme::faint());
                d.child(detail.child(question.detail.clone()))
            })
            .child(
                div()
                    .pt(px(18.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .children(answers),
            );
        let shade = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::black().opacity(0.35))
            .occlude();
        Some(shade.child(card))
    }

    pub(super) fn start_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let heading = |text: &'static str| {
            div()
                .pt(px(26.))
                .pb(px(6.))
                .text_size(px(13.))
                .text_color(theme::faint())
                .child(text)
        };
        let big = |d: Stateful<Div>| {
            d.h(px(36.))
                .px(px(16.))
                .border_1()
                .border_color(theme::line())
                .text_size(px(14.))
        };
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(10.))
            .child(big(self.button(
                "open",
                "打开文件…",
                "Ctrl+O",
                false,
                cx,
                |d, w, cx| d.ask_file(w, cx),
            )))
            .child(big(self.button(
                "md",
                "新建 Markdown",
                "Ctrl+N",
                false,
                cx,
                |d, w, cx| d.open(Begin::New(Kind::Markdown), w, cx),
            )))
            .child(big(self.button(
                "txt",
                "新建文本",
                "Ctrl+Shift+N",
                false,
                cx,
                |d, w, cx| d.open(Begin::New(Kind::Text), w, cx),
            )));
        let drafts = self.drafts.iter().enumerate().map(|(i, (place, draft))| {
            let name = draft.path.as_deref().map_or("未命名".into(), short);
            let (one, two) = (place.clone(), place.clone());
            let draft = draft.clone();
            row(("draft", i))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(
                    self.button(("back", i), "恢复", "", false, cx, move |d, w, cx| {
                        d.open(Begin::Draft(one.clone(), draft.clone()), w, cx);
                    }),
                )
                .child(
                    self.button(("drop", i), "丢弃", "", false, cx, move |d, _, cx| {
                        let _ = std::fs::remove_file(&two);
                        d.home(cx);
                    }),
                )
        });
        let drafts: Vec<_> = drafts.collect();
        let recent = self.recent.iter().enumerate().map(|(i, path)| {
            let folder = path.parent().map(|f| f.to_string_lossy().into_owned());
            let path = path.clone();
            row(("recent", i))
                .cursor_pointer()
                .hover(|d| d.bg(theme::hover()))
                .child(
                    div()
                        .flex_none()
                        .max_w(px(320.))
                        .truncate()
                        .child(short(&path)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(theme::faint())
                        .child(folder.unwrap_or_default()),
                )
                .on_click(cx.listener(move |desk, _, window, cx| {
                    if !path.exists() {
                        cx.global::<Shared>().store.forget(&path);
                        desk.home(cx);
                        desk.warn(format!("“{}”已经不在原来的位置", short(&path)));
                        return;
                    }
                    desk.open(Begin::File(path.clone()), window, cx);
                }))
        });
        let recent: Vec<_> = recent.collect();
        let backups = cx.global::<Shared>().store.backups();
        let page = div()
            .w_full()
            .max_w(px(680.))
            .px(px(28.))
            .py(px(44.))
            .line_height(px(22.))
            .child(
                div()
                    .pb(px(18.))
                    .text_size(px(22.))
                    .line_height(px(32.))
                    .child("文件编辑器"),
            )
            .child(buttons)
            .child(
                div()
                    .pt(px(12.))
                    .text_size(px(13.))
                    .text_color(theme::faint())
                    .child("也可以把 .md、.txt 和别的文本文件拖进来。"),
            )
            .when(!drafts.is_empty(), |d| {
                d.child(heading("上次没有保存的修改")).children(drafts)
            })
            .when(!recent.is_empty(), |d| {
                d.child(heading("最近打开")).children(recent)
            })
            .when(backups.exists(), |d| {
                let open = self.button(
                    "backups",
                    "打开备份文件夹",
                    "保存前的旧文件，留最近 50 份",
                    false,
                    cx,
                    move |_, _, cx: &mut Context<Desk>| cx.open_with_system(&backups),
                );
                d.child(
                    div()
                        .pt(px(20.))
                        .flex()
                        .child(open.text_color(theme::faint())),
                )
            });
        div()
            .id("start")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .justify_center()
            .items_start()
            .child(page)
    }
}

fn short(path: impl AsRef<Path>) -> String {
    path.as_ref()
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into()
}

fn row(id: impl Into<ElementId>) -> Stateful<Div> {
    let row = div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(10.))
        .h(px(34.))
        .px(px(10.));
    row.mx(px(-10.)).rounded(px(6.)).text_size(px(14.))
}

fn bar() -> Div {
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(1.))
        .px(px(8.))
        .py(px(4.))
        .text_size(px(13.))
        .line_height(px(18.))
        .bg(theme::bar())
        .border_color(theme::line())
}
