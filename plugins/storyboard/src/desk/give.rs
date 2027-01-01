//! Handing the board over: pages for people, and for programs the line art and what is said about it.

use gpui::{
    canvas, fill, img, list, size, AnyElement, BoxShadow, ContentMask, FontWeight, ListAlignment,
    ListState, ObjectFit,
};

use super::bars::{icon, tip};
use super::cards::well;
use super::paper::Writes;
use super::row::told;
use super::*;
use crate::board::Layout;
use crate::sheet::{self, per, Sheet};
use crate::{icons, pdf, print, prompt, theme};

/// How high the top is, and how wide what is beside the page.
const TOP: f32 = 60.;
const SIDE: f32 = 212.;
/// How large the small pages are.
const MINI: f32 = 56.;

/// The page on which the board is handed over.
pub(super) struct Give {
    /// Something on the paper itself that is being written.
    pub writes: Option<Writes>,
    /// To a program.
    pub ai: bool,
    pub page: usize,
    list: ListState,
}

/// What is copied or saved as one image.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Taken {
    /// As it is seen.
    Picture(Slot),
    /// Only the line art.
    Plain(Slot),
    Page(usize),
}

impl Taken {
    fn made(self, board: &Board, show: Show, lines: bool) -> Made {
        match self {
            Taken::Picture(slot) => export::cell(board, slot, show),
            Taken::Plain(slot) => export::cell(board, slot, Show::PLAIN),
            Taken::Page(page) => export::page(board, page, show, lines),
        }
    }

    fn name(self, board: &Board) -> String {
        let number = |slot: Slot| board.number(slot.shot);
        let end = |slot: Slot| {
            if slot.last {
                tr!(" 尾帧", " Last Frame")
            } else {
                ""
            }
        };
        match self {
            Taken::Picture(slot) => trf!("镜头 {}{}", "Shot {}{}", number(slot), end(slot)),
            Taken::Plain(slot) => trf!(
                "镜头 {}{} 线稿",
                "Shot {}{} Line Art",
                number(slot),
                end(slot)
            ),
            Taken::Page(page) => trf!("第 {} 页", "Page {}", page + 1),
        }
    }
}

impl Desk {
    pub(super) fn hand_over(&mut self, ai: bool, cx: &mut Context<Self>) {
        self.settle(cx);
        self.end_typing(cx);
        self.end_film(cx);
        (self.picked, self.card) = (None, None);
        let shots = self.board.used();
        let page = match (&self.give, ai) {
            (Some(give), _) => give.page,
            // The one with the shot that is worked on.
            _ => self.board.layout.cell(self.slot) / per(self.board.layout),
        };
        self.give = Some(Give {
            ai,
            page: page.min(self.pages() - 1),
            writes: None,
            list: ListState::new(shots, ListAlignment::Top, px(400.)),
        });
        cx.notify();
    }

    /// Back to the picture.
    pub(super) fn take_back_board(&mut self, cx: &mut Context<Self>) {
        self.give = None;
        self.forget_prints(|_, kind| !matches!(kind, Print::Page | Print::Plain));
        cx.notify();
    }

    fn pages(&self) -> usize {
        sheet::pages(&self.board)
    }

    fn turn(&mut self, by: isize, cx: &mut Context<Self>) {
        let pages = self.pages();
        if let Some(give) = &mut self.give {
            give.page = give.page.saturating_add_signed(by).min(pages - 1);
            cx.notify();
        }
    }

    pub(super) fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        if self.board.layout != layout {
            self.board.layout = layout;
            if let Some(give) = &mut self.give {
                give.page = 0;
            }
            self.changed(cx);
        }
    }

    pub(super) fn give_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let Some((ai, page)) = self.give.as_ref().map(|g| (g.ai, g.page)) else {
            return;
        };
        if self.give.as_ref().is_some_and(|g| g.writes.is_some()) {
            if !key.modifiers.control && self.paper_key(&key.key, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        match (key.modifiers.control, key.key.as_str()) {
            (false, "escape") => self.take_back_board(cx),
            (false, "pageup" | "left") => self.turn(-1, cx),
            (false, "pagedown" | "right") => self.turn(1, cx),
            (true, "e") if !event.is_held => self.hand_over(key.modifiers.shift, cx),
            (true, "c") if !event.is_held && ai => self.copy_prompts(cx),
            (true, "c") if !event.is_held => self.copy(Taken::Page(page), cx),
            (true, "s") if !event.is_held && ai => self.ask_files(cx),
            (true, "s") if !event.is_held => self.ask_save_picture(Taken::Page(page), cx),
            (true, "p") if !event.is_held && !ai => self.ask_print(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    // Copies and files.

    pub(super) fn copy(&mut self, what: Taken, cx: &mut Context<Self>) {
        self.settle(cx);
        let (board, show, lines) = (self.board.clone(), self.show, self.store.lines);
        let made = cx.background_spawn(async move {
            let made = what.made(&board, show, lines);
            made.png().map(|png| (png, made, board))
        });
        let window = self.own;
        self.say(tr!("正在复制…", "Copying…"), cx);
        cx.spawn(async move |this, cx| {
            let made = made.await;
            let _ = window.update(cx, |_, window, cx| {
                let done = made.and_then(|(png, made, board)| {
                    put(&png, &made, window, cx)?;
                    Ok(what.name(&board))
                });
                let _ = this.update(cx, |desk, cx| match done {
                    Ok(named) => desk.say(trf!("已复制{named}", "Copied {named}"), cx),
                    Err(e) => desk.warn(e, cx),
                });
            });
        })
        .detach();
    }

    /// What goes to a program with the pictures of a shot.
    pub(super) fn copy_prompt(&mut self, shot: usize, cx: &mut Context<Self>) {
        match prompt::prompt(&self.board, shot) {
            Ok(text) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                self.say(
                    tr!(
                        "提示词已复制，和图片一起交给 AI",
                        "The prompt was copied. Give it to AI together with the images."
                    ),
                    cx,
                );
            }
            Err(why) => self.warn(why, cx),
        }
    }

    fn copy_prompts(&mut self, cx: &mut Context<Self>) {
        let (_, text) = prompt::files(&self.board);
        if text.is_empty() {
            return self.say(
                tr!(
                    "还没有画东西，没有提示词可以复制",
                    "Nothing is drawn yet, so there are no prompts to copy"
                ),
                cx,
            );
        }
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        self.say(tr!("全部提示词已复制", "All prompts were copied"), cx);
    }

    /// Asks where something is to be saved, and does it there. `done` says what is said then.
    fn ask_save<T: Send + 'static>(
        &mut self,
        named: String,
        end: &'static str,
        make: impl FnOnce(&Path) -> Result<T, String> + Send + 'static,
        done: impl FnOnce(T, String) -> String + 'static,
        cx: &mut Context<Self>,
    ) {
        let folder = self.path.parent().unwrap_or(&self.store.folder);
        let asked = cx.prompt_for_new_path(&existing(folder), Some(&format!("{named}.{end}")));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut path))) = asked.await else {
                return;
            };
            if path.extension().is_none() {
                // The dialog has not asked about this one.
                path = file::free(&path.with_extension(end));
            }
            let _ = this.update(cx, |desk, cx| desk.say(tr!("正在存…", "Saving…"), cx));
            let to = path.clone();
            let made = cx.background_spawn(async move { make(&to) }).await;
            let _ = this.update(cx, |desk, cx| match made {
                Ok(made) => desk.say(done(made, name(&path)), cx),
                Err(e) => desk.warn(e, cx),
            });
        })
        .detach();
    }

    pub(super) fn ask_save_picture(&mut self, what: Taken, cx: &mut Context<Self>) {
        self.settle(cx);
        let (board, show, lines) = (self.board.clone(), self.show, self.store.lines);
        let named = format!("{} {}", name(&self.path), what.name(&board));
        let make = move |to: &Path| {
            let png = what.made(&board, show, lines).png()?;
            file::write(to, &png)
                .map_err(|e| trf!("图片没有存下来：{e}", "Couldn’t save the image: {e}"))
        };
        let done = |(), name| trf!("已存成「{name}」", "Saved as “{name}”");
        self.ask_save(named, "png", make, done, cx);
    }

    /// All pages in one file, to print or to send.
    pub(super) fn ask_save_pdf(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        if self.board.used() == 0 {
            return self.say(
                tr!(
                    "还没有画东西，先画一格再存 PDF",
                    "Nothing is drawn yet. Draw a shot first, then save a PDF."
                ),
                cx,
            );
        }
        let (board, show, lines) = (self.board.clone(), self.show, self.store.lines);
        let make = move |to: &Path| {
            let pages = export::pages(&board, show, lines)?;
            let made = pdf::file(&pages)?;
            file::write(to, &made)
                .map_err(|e| trf!("PDF 没有存下来：{e}", "Couldn’t save the PDF: {e}"))?;
            Ok(pages.len())
        };
        let done = |pages, name| {
            trf!(
                zh: ("已存成「{name}」，共 {pages} 页"),
                en: ("Saved as “{name}”, {}", lang::count(pages, "page", "pages"))
            )
        };
        self.ask_save(name(&self.path), "pdf", make, done, cx);
    }

    /// All pages on paper. The system's window asks for the printer.
    fn ask_print(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        if self.board.used() == 0 {
            return self.say(
                tr!(
                    "还没有画东西，先画一格再打印",
                    "Nothing is drawn yet. Draw a shot first, then print."
                ),
                cx,
            );
        }
        if self.prints_now {
            return self.say(
                tr!("打印窗口已经开着", "The Print window is already open"),
                cx,
            );
        }
        let (board, show, lines) = (self.board.clone(), self.show, self.store.lines);
        let named = name(&self.path);
        let (owner, ask) = (self.own, self.printer);
        self.prints_now = true;
        // The printer takes one page after the other, and all are in one language.
        let lang = lang::current();
        cx.spawn(async move |this, cx| {
            let owner = owner.update(cx, |_, window, _| pen::handle(window));
            let owner = owner.ok().flatten().map_or(0, |w| w.0 as isize);
            let done = cx.background_spawn(async move {
                // The window has a thread of its own, for printers bring windows of their own.
                let print = std::thread::spawn(move || {
                    let sheet = Sheet::new(&board, 0, lines);
                    let job = print::Job {
                        name: &named,
                        pages: sheet::pages(&board),
                        wide: sheet.w > sheet.h,
                        page: &|n| lang::with(lang, || export::page(&board, n, show, lines)),
                    };
                    ask(owner, &job)
                });
                let done = print.join();
                done.unwrap_or_else(|_| Err(tr!("打印没有做完", "Printing didn’t finish").into()))
            });
            let done = done.await;
            let _ = this.update(cx, |desk, cx| {
                desk.prints_now = false;
                match done {
                    Ok(Some(pages)) => desk.say(
                        trf!(
                            zh: ("已交给打印机，共 {pages} 页"),
                            en: ("Sent {} to the printer", lang::count(pages, "page", "pages"))
                        ),
                        cx,
                    ),
                    Ok(None) => {}
                    Err(e) => desk.warn(e, cx),
                }
            });
        })
        .detach();
    }

    /// Every picture for a program, one file each, and what is said about them.
    fn ask_files(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        if prompt::files(&self.board).0.is_empty() {
            return self.say(
                tr!(
                    "线稿层还没有画，没有图可以给 AI",
                    "Nothing is drawn in ink yet, so there are no images for AI"
                ),
                cx,
            );
        }
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr!("存到这里", "Save Here").into()),
        });
        let named = trf!("{} 给 AI", "{} for AI", name(&self.path));
        let board = self.board.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = asked.await else {
                return;
            };
            let Some(folder) = paths.first() else {
                return;
            };
            // Another time it is another folder, so nothing in one is lost.
            let to = file::free(&folder.join(named));
            let _ = this.update(cx, |desk, cx| desk.say(tr!("正在存…", "Saving…"), cx));
            let done = cx.background_spawn({
                let to = to.clone();
                async move { export::files(&board, &to) }
            });
            let done = done.await;
            let _ = this.update(cx, |desk, cx| match done {
                Ok(n) => {
                    let folder = to.file_name().unwrap_or_default().to_string_lossy();
                    let said = trf!(
                        zh: ("已存下 {n} 张图和提示词，在「{folder}」文件夹里"),
                        en: (
                            "{} and the prompts are in the folder “{folder}”",
                            lang::count(n, "image", "images")
                        )
                    );
                    desk.say(said, cx);
                }
                Err(e) => desk.warn(e, cx),
            });
        })
        .detach();
    }

    // What it looks like.

    fn wide_button(
        &self,
        says: &'static str,
        keys: &'static str,
        hot: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Context<Desk>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        self.button(says, cx, move |desk, _, _, cx| act(desk, cx))
            .h(px(36.))
            .px(px(16.))
            .rounded_full()
            .font_weight(FontWeight::SEMIBOLD)
            .when(hot, |d| {
                let d = d.bg(theme::accent()).text_color(gpui::white());
                d.hover(|d| d.opacity(0.88))
            })
            .when(!hot, |d| d.bg(theme::well()).hover(|d| d.bg(theme::line())))
            .when(!keys.is_empty(), |d| d.tooltip(tip(keys)))
            .child(says)
    }

    pub(super) fn give_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some((ai, page)) = self.give.as_ref().map(|g| (g.ai, g.page)) else {
            return div().into_any_element();
        };
        let page = page.min(self.pages() - 1);
        let to = [
            (tr!("给人看", "For People"), false),
            (tr!("给 AI", "For AI"), true),
        ]
        .map(|(name, to)| {
            self.choice(name, "to", to == ai, cx, move |desk, cx| {
                desk.hand_over(to, cx)
            })
            .px(px(18.))
        });
        let back = self
            .button("back", cx, |desk, _, _, cx| desk.take_back_board(cx))
            .absolute()
            .left(px(16.))
            .h(px(36.))
            .pl(px(8.))
            .pr(px(14.))
            .gap(px(2.))
            .rounded(px(10.))
            .hover(|d| d.bg(theme::hover()))
            .tooltip(tip("Esc"))
            .child(icon(icons::LEFT, theme::text()))
            .child(tr!("继续画", "Keep Drawing"));
        let programs = ai.then(|| {
            div()
                .absolute()
                .right(px(20.))
                .flex()
                .gap(px(8.))
                .child(self.wide_button(
                    tr!("复制全部提示词", "Copy All Prompts"),
                    "Ctrl+C",
                    false,
                    cx,
                    |desk, cx| desk.copy_prompts(cx),
                ))
                .child(self.wide_button(
                    tr!("存成文件夹…", "Save to Folder…"),
                    "Ctrl+S",
                    true,
                    cx,
                    |desk, cx| desk.ask_files(cx),
                ))
        });
        let top = div()
            .relative()
            .flex_none()
            .h(px(TOP))
            .flex()
            .items_center()
            .justify_center()
            .child(back)
            .child(well().children(to))
            .children(programs);
        let inside = if ai {
            self.for_programs(window, cx)
        } else {
            self.for_people(page, window, cx)
        };
        div()
            .id("give page")
            .absolute()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::desk())
            .occlude()
            .child(top)
            .child(inside)
            .into_any_element()
    }

    /// The pictures of a page are there, or will be soon.
    fn print_page(
        &mut self,
        board: &Board,
        page: usize,
        kind: Print,
        wide: f32,
        cx: &mut Context<Self>,
    ) {
        let sheet = Sheet::new(board, page, self.store.lines);
        let Some(cell) = sheet.cells.first() else {
            return;
        };
        let width = (cell.w * wide).round() as u32;
        let first = page * per(board.layout);
        for n in 0..sheet.cells.len() {
            let slot = board.layout.slot(first + n);
            if !board.picture(slot).blank() {
                self.print(slot, kind, width, cx);
            }
        }
    }

    fn for_people(&mut self, page: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let layouts = [
            (
                Layout::Japanese,
                tr!("日式直式", "Japanese"),
                tr!("一页 5 格", "5 per page"),
            ),
            (
                Layout::Grid,
                tr!("横式多格", "Grid"),
                tr!("一页 6 格", "6 per page"),
            ),
            (
                Layout::Thumbs,
                tr!("缩图", "Thumbnails"),
                tr!("一页 15 格", "15 per page"),
            ),
            (
                Layout::Pairs,
                tr!("首尾帧", "Frame Pairs"),
                tr!("一页 2 对", "2 pairs per page"),
            ),
        ];
        let scale = window.scale_factor();
        let layouts: Vec<_> = layouts
            .into_iter()
            .map(|(layout, called, says)| {
                let board = Board {
                    layout,
                    ..self.board.clone()
                };
                let on = layout == self.board.layout;
                let sheet = Sheet::new(&board, 0, self.store.lines);
                let k = (MINI / sheet.w).min(MINI / sheet.h);
                self.print_page(&board, 0, Print::Small, 0.25 * scale, cx);
                let mini = self.sheet_of(board, 0, k, Print::Small, cx);
                let mini = div()
                    .size(px(MINI))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(mini);
                let says = div()
                    .text_size(px(12.))
                    .text_color(theme::faint())
                    .child(says);
                self.button(called, cx, move |desk, _, _, cx| {
                    desk.set_layout(layout, cx)
                })
                .justify_start()
                .gap(px(12.))
                .p(px(8.))
                .rounded(px(12.))
                .when(on, |d| {
                    let d = d.bg(theme::well());
                    d.font_weight(FontWeight::SEMIBOLD)
                })
                .hover(|d| d.bg(theme::hover()))
                .child(mini)
                .child(div().child(called).child(says))
            })
            .collect();
        let sheet = Sheet::new(&self.board, page, self.store.lines);
        let room = self.bounds.size;
        let (w, h) = (
            f32::from(room.width) - SIDE * 2. - 40.,
            f32::from(room.height) - TOP - 64.,
        );
        let k = (w / sheet.w).min(h / sheet.h).max(0.05);
        let board = self.board.clone();
        self.print_page(&board, page, Print::Page, k * scale, cx);
        let first = page * per(board.layout);
        let used = board.used();
        let cells: Vec<_> = sheet.cells.iter().enumerate().collect();
        let cells = cells.into_iter().filter_map(|(n, a)| {
            let slot = board.layout.slot(first + n);
            let cell = self.button(("cell", n), cx, move |desk, _, _, cx| {
                desk.draw_again(slot, cx);
            });
            let cell = cell
                .absolute()
                .left(px(a.x * k))
                .top(px(a.y * k))
                .w(px(a.w * k))
                .h(px(a.h * k))
                .hover(|d| d.bg(theme::accent().opacity(0.08)))
                .tooltip(tip(tr!("回去改这一格", "Go back and change this shot")));
            (slot.shot < used).then_some(cell)
        });
        let cells: Vec<_> = cells.collect();
        let shadow = BoxShadow::new(px(0.), px(4.), gpui::black().opacity(0.18));
        let paper = div()
            .relative()
            .flex_none()
            .w(px(sheet.w * k))
            .h(px(sheet.h * k))
            .bg(gpui::white())
            .shadow(vec![shadow.blur_radius(px(22.))])
            .child(self.sheet_of(board, page, k, Print::Page, cx))
            .children(cells)
            .children(self.paper_spots(&sheet, k, cx))
            .when(cfg!(test), |d| {
                let spots = self.spots.clone();
                d.child(told(move |at| {
                    spots.borrow_mut().insert("paper", at);
                }))
            });
        let pages = self.pages();
        let turn = |id: &'static str, data, can: bool, by, cx: &mut Context<Self>| {
            let color = if can { theme::text() } else { theme::pale() };
            self.button(id, cx, move |desk, _, _, cx| desk.turn(by, cx))
                .size(px(36.))
                .rounded(px(12.))
                .hover(|d| d.bg(theme::hover()))
                .child(icon(data, color))
        };
        let turns = (pages > 1).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_color(theme::faint())
                .child(turn("page before", icons::LEFT, page > 0, -1, cx))
                .child(format!("{} / {pages}", page + 1))
                .child(turn("page after", icons::RIGHT, page + 1 < pages, 1, cx))
        });
        let acts = [
            self.wide_button(
                tr!("存成 PDF…", "Save as PDF…"),
                "",
                true,
                cx,
                |desk, cx| desk.ask_save_pdf(cx),
            ),
            self.wide_button(
                tr!("复制这一页", "Copy Page"),
                "Ctrl+C",
                false,
                cx,
                move |desk, cx| desk.copy(Taken::Page(page), cx),
            ),
            self.wide_button(
                tr!("存这一页的图…", "Save as Image…"),
                "Ctrl+S",
                false,
                cx,
                move |desk, cx| desk.ask_save_picture(Taken::Page(page), cx),
            ),
        ];
        let print = self.wide_button(
            tr!("打印…", "Print…"),
            "Ctrl+P",
            false,
            cx,
            |desk, cx| desk.ask_print(cx),
        );
        // Thumbnails have no room to write.
        let lines = (self.board.layout != Layout::Thumbs).then(|| {
            let on = self.store.lines;
            self.switch(
                tr!("手写横线", "Writing Lines"),
                on,
                cx,
                move |desk, _| {
                    desk.store.lines = !on;
                    desk.store.keep();
                },
            )
        });
        let column = || div().w(px(SIDE)).flex_none().flex().flex_col();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(
                column()
                    .pl(px(20.))
                    .pt(px(8.))
                    .gap(px(8.))
                    .children(layouts),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(div().flex_1().min_h_0().flex().items_center().child(paper))
                    .child(div().h(px(56.)).flex().items_center().children(turns)),
            )
            .child(
                column()
                    .pr(px(24.))
                    .pt(px(16.))
                    .gap(px(10.))
                    .children(acts)
                    .child(print)
                    .children(lines),
            )
            .into_any_element()
    }

    /// The shot is drawn on again.
    fn draw_again(&mut self, slot: Slot, cx: &mut Context<Self>) {
        self.take_back_board(cx);
        self.wall = false;
        self.go(slot, cx);
        self.fits = true;
        self.land();
    }

    /// A page of a board, `k` times as large.
    fn sheet_of(
        &self,
        board: Board,
        page: usize,
        k: f32,
        kind: Print,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let me = cx.entity();
        let sheet = Sheet::new(&board, page, self.store.lines);
        let (w, h) = (sheet.w * k, sheet.h * k);
        let paint = move |at: Bounds<Pixels>, (), window: &mut Window, cx: &mut App| {
            let place = |a: Area| Bounds {
                origin: at.origin + point(px(a.x * k), px(a.y * k)),
                size: size(px(a.w * k), px(a.h * k)),
            };
            window.paint_quad(fill(at, gpui::white()));
            let first = page * per(board.layout);
            for (n, area) in sheet.cells.iter().enumerate() {
                let at = place(*area);
                if let Some(image) = me.read(cx).printed(board.layout.slot(first + n), kind) {
                    let _ = window.paint_image(at, at, Default::default(), image, 0, false);
                }
            }
            for rule in &sheet.rules {
                let mut at = place(rule.area());
                // On a small page no line is so thin that it is gone.
                at.size.width = at.size.width.max(px(0.5));
                at.size.height = at.size.height.max(px(0.5));
                window.paint_quad(fill(at, canvas::plain(rule.color)));
            }
            // Letters that nobody can read are not worth the while.
            if k < 0.2 {
                return;
            }
            let mask = ContentMask { bounds: at };
            window.with_content_mask(Some(mask), |window| {
                let blocks = sheet.blocks.iter();
                let blocks = blocks.flat_map(|b| b.wrapped(|c| canvas::letter(c, cx)));
                let blocks: Vec<_> = blocks.collect();
                let mut end = 0.;
                for words in sheet.words.iter().chain(&blocks) {
                    let x = words.after.map_or(words.x, |gap| end + gap);
                    let from = at.origin + point(px(x * k), px(words.base * k));
                    end = x + canvas::write(words, from, k, window, cx) / k;
                }
            });
        };
        canvas(|_, _, _| (), paint).w(px(w)).h(px(h))
    }

    fn for_programs(&mut self, _: &Window, cx: &mut Context<Self>) -> AnyElement {
        let used = self.board.used();
        let Some(give) = &self.give else {
            return div().into_any_element();
        };
        let state = give.list.clone();
        if state.item_count() != used {
            state.reset(used);
        }
        let without = (0..used).filter(|n| {
            let shot = self.board.shot(*n);
            !shot.first.inked() && !shot.last.inked()
        });
        let without = match without.count() {
            _ if used == 0 => Some(
                tr!(
                    "还没有画东西，先画一格。",
                    "Nothing is drawn yet. Draw a shot first."
                )
                .to_string(),
            ),
            0 => None,
            n => Some(trf!(
                zh: ("{n} 格还没有线稿。"),
                en: ("{} no line art yet.", lang::count(n, "shot has", "shots have"))
            )),
        };
        let lead = div()
            .flex()
            .flex_none()
            .pb(px(12.))
            // Two sentences.
            .when(lang::current() == lang::Lang::En, |d| d.gap(px(5.)))
            .text_color(theme::faint())
            .child(tr!(
                "AI 收到的就是这些：只有线稿，没有字、箭头和草稿。",
                "This is all that AI gets: the line art, without text, arrows, or sketches."
            ))
            .children(without.map(|says| {
                let says = div().text_color(theme::accent()).child(says);
                says.font_weight(FontWeight::SEMIBOLD)
            }));
        let me = cx.entity();
        let shots = list(state, move |n, window, cx| {
            me.update(cx, |desk, cx| desk.for_program(n, window, cx))
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .justify_center()
            .px(px(32.))
            .child(
                div()
                    .flex_1()
                    .max_w(px(1000.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .pt(px(8.))
                    .child(lead)
                    .child(shots.flex_1().min_h_0()),
            )
            .into_any_element()
    }

    /// A shot as a program gets it.
    fn for_program(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let shot = self.board.shot(n).clone();
        let two = shot.last.inked();
        let ratio = self.board.ratio();
        let wide = match (two, ratio < 1.) {
            (true, false) => 176.,
            (true, true) => 84.,
            (false, false) => 220.,
            (false, true) => 96.,
        };
        let sides: &[bool] = if two { &[false, true] } else { &[false] };
        let mut pictures = Vec::new();
        for last in sides {
            let slot = Slot {
                shot: n,
                last: *last,
            };
            let inked = self.board.picture(slot).inked();
            if inked {
                let width = (wide * window.scale_factor()).round() as u32;
                self.print(slot, Print::Plain, width, cx);
            }
            let image = self.printed(slot, Print::Plain).filter(|_| inked);
            let picture = self
                .button(
                    ("plain", n * 2 + usize::from(*last)),
                    cx,
                    move |desk, _, _, cx| desk.draw_again(slot, cx),
                )
                .w(px(wide))
                .h(px(wide / ratio))
                .rounded(px(8.))
                .overflow_hidden()
                .bg(gpui::white())
                .tooltip(tip(tr!("回去改这一格", "Go back and change this shot")))
                .when_some(image, |d, image| {
                    let image = img(image).size_full();
                    d.child(image.object_fit(ObjectFit::Fill))
                });
            let which = match (two, last) {
                (false, _) => "",
                (_, false) => tr!(" 首帧", " First"),
                (_, true) => tr!(" 尾帧", " Last"),
            };
            let copy = self
                .button(
                    ("copy", n * 2 + usize::from(*last)),
                    cx,
                    move |desk, _, _, cx| desk.copy(Taken::Plain(slot), cx),
                )
                .h(px(28.))
                .px(px(10.))
                .rounded(px(8.))
                .bg(theme::well())
                .hover(|d| d.bg(theme::line()))
                .child(tr!("复制图", "Copy"));
            let below = div()
                .pt(px(6.))
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(12.))
                .text_color(theme::faint())
                .child(format!("{:02}{which}", self.board.number(n)))
                .when(inked, |d| d.child(copy));
            pictures.push(div().flex_none().child(picture).child(below));
        }
        let (says, can) = match prompt::prompt(&self.board, n) {
            Ok(says) => (says, true),
            Err(why) => (why.into(), false),
        };
        let copy = self
            .button(("prompt", n), cx, move |desk, _, _, cx| {
                desk.copy_prompt(n, cx)
            })
            .h(px(28.))
            .px(px(10.))
            .rounded(px(8.))
            .bg(theme::well())
            .hover(|d| d.bg(theme::line()))
            .text_size(px(12.))
            .child(tr!("复制提示词", "Copy Prompt"));
        let row = div()
            .w_full()
            .p(px(14.))
            .rounded(px(16.))
            .bg(theme::bar())
            .flex()
            .gap(px(14.))
            .children(pictures)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        div()
                            .w_full()
                            .line_height(px(22.))
                            .when(!can, |d| d.text_color(theme::faint()))
                            .child(SharedString::from(says)),
                    )
                    .when(can, |d| d.child(copy)),
            );
        div().w_full().pb(px(10.)).child(row).into_any_element()
    }
}

fn put(png: &[u8], made: &Made, window: &Window, cx: &mut App) -> Result<(), String> {
    // Tests have a clipboard of their own.
    if cfg!(test) {
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png.to_vec());
        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
        return Ok(());
    }
    let window = pen::handle(window).ok_or(tr!("剪贴板用不了", "Couldn’t use the clipboard"))?;
    crate::clip::put(window, png, &made.dib())
}
