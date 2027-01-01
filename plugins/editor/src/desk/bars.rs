//! What a window shows around the document besides the buttons: the row to find things with, the line below, questions,
//! and the page it begins with.

use gpui::{Div, ElementId, FontWeight, Stateful};
use lang::{tr, trf};

use super::tools::{bar, icon, tip};
use super::*;
use crate::icons;

impl Desk {
    /// A button of words in the row to find things with.
    fn words(
        &self,
        words: &'static str,
        tip: &'static str,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Window, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        self.button(words, tip, false, cx, act)
            .h(px(26.))
            .px(px(8.))
            .border_1()
            .border_color(theme::line())
            .child(words)
    }

    pub(super) fn entry_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let Entry {
            what,
            field,
            with,
            nth,
            ..
        } = self.entry.as_ref()?;
        let boxed = |field: &Entity<PlainView>, most: f32, cx: &App| {
            div()
                .flex_1()
                .min_w(px(60.))
                .max_w(px(most))
                .h(px(26.))
                .overflow_hidden()
                .rounded(px(5.))
                .border_1()
                .border_color(if field.focus_handle(cx).is_focused(window) {
                    theme::accent()
                } else {
                    theme::line()
                })
                .child(field.clone())
        };
        let name = |name: &'static str| {
            let name = div().flex_none().px(px(4.)).child(name);
            name.text_color(theme::faint())
        };
        // In a narrow window there is not room for all of it in one line.
        let bar = bar().min_h(px(36.)).flex_wrap().py(px(3.));
        let bar = bar.border_b_1().gap(px(3.));
        let bar = match what {
            For::Find => {
                let count = match nth {
                    Some((0, _)) => tr!("没有找到", "Not found").into(),
                    Some((nth, all)) => format!("{nth}/{all}"),
                    None => String::new(),
                };
                let up = self.button(
                    tr!("上一个", "Previous"),
                    tr!("上一个　Shift+Enter", "Previous  Shift+Enter"),
                    false,
                    cx,
                    |d, w, cx| d.entered(true, w, cx),
                );
                let down = self.button(
                    tr!("下一个", "Next"),
                    tr!("下一个　Enter", "Next  Enter"),
                    false,
                    cx,
                    |d, w, cx| d.entered(false, w, cx),
                );
                let bar = bar
                    .child(name(tr!("查找", "Find")))
                    .child(boxed(field, 260., cx))
                    .child(up.child(icon(icons::UP)))
                    .child(down.child(icon(icons::DOWN)))
                    .child(
                        div()
                            .flex_none()
                            .px(px(4.))
                            .min_w(px(48.))
                            .text_color(theme::faint())
                            .child(count),
                    );
                match with {
                    Some(with) => bar
                        .child(name(tr!("替换为", "With")))
                        .child(boxed(with, 260., cx))
                        .child(self.words(tr!("替换", "Replace"), "Enter", cx, |d, w, cx| {
                            d.replace(false, w, cx)
                        }))
                        .child(self.words(
                            tr!("全部替换", "Replace All"),
                            "Ctrl+Enter",
                            cx,
                            |d, w, cx| d.replace(true, w, cx),
                        )),
                    None if self.replaces(cx) => bar.child(self.words(
                        tr!("替换…", "Replace…"),
                        "Ctrl+H",
                        cx,
                        |d, w, cx| d.enter_replace(w, cx),
                    )),
                    None => bar,
                }
            }
            For::Link | For::Language => {
                let words = if *what == For::Link {
                    tr!("链接地址", "Link Address")
                } else {
                    tr!("代码语言", "Code Language")
                };
                let bar = bar.child(name(words)).child(boxed(field, 460., cx));
                bar.child(self.words(tr!("确定", "OK"), "Enter", cx, |d, w, cx| {
                    d.entered(false, w, cx)
                }))
            }
        };
        let close = self.button(
            tr!("关闭", "Close"),
            tr!("关闭　Esc", "Close  Esc"),
            false,
            cx,
            |d, w, cx| d.leave(w, cx),
        );
        Some(
            bar.child(div().flex_1())
                .child(close.child(icon(icons::CLOSE))),
        )
    }

    /// What the line below says of the document, at its right.
    pub(super) fn facts(&self, cx: &App) -> String {
        match &self.page {
            Page::Start => String::new(),
            Page::Word(view) => {
                let editor = &view.read(cx).editor;
                let (known, count) = self.count.get();
                let now = editor.revision() + 1;
                let count = if known == now {
                    count
                } else {
                    editor.word_count()
                };
                self.count.set((now, count));
                trf!(
                    zh: ("{count} 字"),
                    en: ("{}", lang::count(count, "word", "words"))
                )
            }
            Page::Pdf(view) => {
                let view = view.read(cx);
                trf!(
                    "第 {} / {} 页",
                    "Page {} of {}",
                    view.here() + 1,
                    view.paper.leaves().len()
                )
            }
            _ => self.file.form.name(),
        }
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
        let status = status.child(self.status.to_string());
        let bar = bar()
            .h(px(26.))
            .border_t_1()
            .text_size(px(12.))
            .text_color(theme::faint());
        let bar = bar.px(px(12.)).child(status);
        if !shown {
            return Some(bar);
        }
        let step = |id: &'static str, data, up, cx: &mut Context<Self>| {
            let button = self.button(id, "", false, cx, move |d, _, cx| d.step_zoom(Some(up), cx));
            let picture = icon(data).size(px(13.)).text_color(theme::faint());
            button.h(px(20.)).min_w(px(20.)).child(picture)
        };
        let less = step("smaller", icons::MINUS, false, cx);
        let more = step("larger", icons::PLUS, true, cx);
        let zoom = div()
            .id("zoom")
            .flex_none()
            .w(px(38.))
            .text_center()
            .cursor_pointer()
            .child(format!("{:.0}%", self.zoom(cx) * 100.))
            .tooltip(tip(if self.kind == Kind::Pdf {
                tr!(
                    "Ctrl+滚轮缩放，点一下适合窗口",
                    "Ctrl+scroll to zoom. Click to fit the window"
                )
            } else {
                tr!(
                    "Ctrl+滚轮缩放，点一下回到 100%",
                    "Ctrl+scroll to zoom. Click for 100%"
                )
            }))
            .on_click(cx.listener(|desk, _, _, cx| desk.step_zoom(None, cx)));
        let zoom = div()
            .flex()
            .items_center()
            .children([less.into_any_element()])
            .child(zoom)
            .child(more);
        let bar = bar
            .gap(px(14.))
            .child(div().flex_none().child(self.facts(cx)))
            .child(zoom);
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
                self.button(("answer", i), "", false, cx, act)
                    .child(label.s())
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
                    .child(question.text.to_string()),
            )
            .when_some(question.detail, |d, words| {
                let detail = div()
                    .pt(px(6.))
                    .text_size(px(13.))
                    .text_color(theme::faint());
                d.child(detail.child(words.s()))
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
                .pt(px(28.))
                .pb(px(6.))
                .text_size(px(13.))
                .text_color(theme::faint())
                .child(text)
        };
        let open = self
            .button("open", "Ctrl+O", true, cx, |d, w, cx| d.ask_file(w, cx))
            .h(px(40.))
            .px(px(18.))
            .gap(px(8.))
            .text_size(px(14.))
            .bg(theme::button())
            .hover(|d| d.bg(theme::button().opacity(0.88)))
            .text_color(gpui::white())
            .child(icon(icons::OPEN).text_color(gpui::white()))
            .child(tr!("打开文件", "Open File"));
        let new = [
            (tr!("新建 Word", "New Word Document"), "", Kind::Word),
            (
                tr!("新建 Markdown", "New Markdown File"),
                "Ctrl+N",
                Kind::Markdown,
            ),
            (tr!("新建文本", "New Text File"), "Ctrl+Shift+N", Kind::Text),
        ];
        let new = new.map(|(name, keys, kind)| {
            self.button(name, keys, false, cx, move |d, w, cx| {
                d.open(Begin::New(kind), w, cx)
            })
            .h(px(40.))
            .px(px(14.))
            .border_1()
            .border_color(theme::line())
            .text_size(px(14.))
            .child(name)
        });
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(10.))
            .child(open)
            .children(new);
        let drafts = self.drafts.iter().enumerate().map(|(i, (place, draft))| {
            let (one, path) = (place.clone(), draft.path.clone());
            let called = move || {
                let path = path.as_deref();
                path.map_or(tr!("未命名", "Untitled").into(), short)
            };
            let name = called();
            let kind = draft.kind;
            // Keep the snapshot this button shows. Only copy its contents on restore.
            let draft = Rc::clone(draft);
            row(("draft", i))
                .mx_0()
                .child(badge(kind))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(
                    self.button(
                        ("drop", i),
                        tr!("不要这份修改了", "Discard these changes"),
                        false,
                        cx,
                        move |d, w, cx| {
                            d.ask(
                                Spoken::of(|| {
                                    trf!(
                                        "丢弃“{}”没保存的修改？",
                                        "Discard the unsaved changes to “{}”?",
                                        called()
                                    )
                                }),
                                Some(Text::new("丢掉就找不回来了。", "You can’t get them back.")),
                                vec![
                                    (Text::new("丢弃", "Discard"), Then::Drop(i)),
                                    (CANCEL, Then::Nothing),
                                ],
                                w,
                                cx,
                            );
                        },
                    )
                    .debug_selector(|| format!("drop-{i}"))
                    .px(px(10.))
                    .child(tr!("丢弃", "Discard")),
                )
                .child(
                    self.button(("back", i), "", true, cx, move |d, w, cx| {
                        d.open(Begin::Draft(one.clone(), draft.as_ref().clone()), w, cx);
                    })
                    .debug_selector(|| format!("restore-{i}"))
                    .px(px(12.))
                    .bg(theme::button())
                    .hover(|d| d.bg(theme::button().opacity(0.88)))
                    .text_color(gpui::white())
                    .child(tr!("恢复", "Restore")),
                )
        });
        let drafts: Vec<_> = drafts.collect();
        let recent = self.recent.iter().take(8).enumerate().map(|(i, path)| {
            let folder = path.parent().map(|f| f.to_string_lossy().into_owned());
            let path = path.clone();
            row(("recent", i))
                .cursor_pointer()
                .hover(|d| d.bg(theme::hover()))
                .child(badge(Kind::of(&path)))
                .child(
                    div()
                        .flex_none()
                        .max_w(px(340.))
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
                        desk.warn(Spoken::of(|| {
                            trf!(
                                "“{}”已经不在原来的位置",
                                "“{}” is no longer where it was",
                                short(&path)
                            )
                        }));
                        return;
                    }
                    desk.open(Begin::File(path.clone()), window, cx);
                }))
        });
        let recent: Vec<_> = recent.collect();
        let backups = cx.global::<Shared>().store.backups();
        let empty = drafts.is_empty() && recent.is_empty();
        let page = div()
            .w_full()
            .max_w(px(680.))
            .px(px(28.))
            .py(px(48.))
            .line_height(px(22.))
            .when(!drafts.is_empty(), |d| {
                let card = div()
                    .mb(px(28.))
                    .p(px(14.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(theme::accent().opacity(0.45))
                    .bg(theme::accent().opacity(0.07))
                    .child(div().px(px(10.)).pb(px(4.)).child(tr!(
                        "上次有没保存的修改",
                        "You have unsaved changes from last time"
                    )));
                d.child(card.text_size(px(14.)).children(drafts))
            })
            .child(buttons)
            .child(
                div()
                    .pt(px(12.))
                    .text_size(px(13.))
                    .text_color(theme::faint())
                    .child(tr!(
                        "Word、PDF、Markdown 和文本文件，拖进来也能打开。",
                        "Opens Word, PDF, Markdown, and text files. You can also drag them here."
                    )),
            )
            .when(!recent.is_empty(), |d| {
                d.child(heading(tr!("最近打开", "Recent"))).children(recent)
            })
            .when(backups.exists(), |d| {
                let open = self.button(
                    "backups",
                    tr!(
                        "保存前的旧文件，留最近 50 份",
                        "Files as they were before you saved, up to the last 50"
                    ),
                    false,
                    cx,
                    move |_, _, cx: &mut Context<Desk>| cx.open_with_system(&backups),
                );
                let open = open
                    .px(px(10.))
                    .ml(px(-10.))
                    .child(tr!("打开备份文件夹", "Open Backups Folder"));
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
            .when(empty, |d| d.items_center())
            .when(!empty, |d| d.items_start())
            .child(page)
    }
}

/// What kind of file it is, in the colour that program has.
fn badge(kind: Kind) -> Div {
    let (name, color) = match kind {
        Kind::Word => ("Word", 0x2b579a),
        Kind::Pdf => ("PDF", 0xc43e2f),
        Kind::Markdown => ("MD", 0x4b5563),
        Kind::Text => ("TXT", 0x7a828c),
    };
    div()
        .flex_none()
        .w(px(40.))
        .h(px(18.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .bg(gpui::rgb(color))
        .text_color(gpui::white())
        .text_size(px(10.5))
        .line_height(px(14.))
        .child(name)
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
        .h(px(36.))
        .px(px(10.));
    row.mx(px(-10.)).rounded(px(6.)).text_size(px(14.))
}
