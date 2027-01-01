//! The document as another kind of file, beside the one that is open.
use lang::{tr, trf};

use super::menus::Menu;
use super::tools::{Face, Tool};
use super::*;
use crate::export::{self, Format, Next, Taken};
use crate::icons;

/// Whether two paths lead to one file.
fn same(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    a == b || real(a).is_some_and(|a| Some(a) == real(b))
}

impl Desk {
    pub(super) fn export_tool() -> Tool {
        Tool::menu(
            Face::Both(icons::EXPORT, tr!("导出", "Export")),
            tr!("导出", "Export"),
            Menu::Export,
        )
    }

    pub(super) fn formats(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let all = Format::from(self.kind).iter().map(|&format| {
            let name = match (self.kind, format) {
                (Kind::Pdf, Format::Word) => {
                    tr!("Word 文档（仅文字）", "Word Document (Text Only)")
                }
                _ => format.name(),
            };
            let end = div().flex_none().text_color(theme::faint());
            self.choice(format.end(), name, false, cx, move |d, w, cx| {
                d.export(format, w, cx)
            })
            .child(end.child(format!(".{}", format.end())))
            .into_any_element()
        });
        all.collect()
    }

    /// Asks for a place in the system's own window, and writes the file there.
    pub(super) fn export(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        match self.settle(window, cx) {
            Settlement::Blocked => return,
            Settlement::Finished => {
                return cx.defer_in(window, move |desk, window, cx| {
                    desk.export(format, window, cx)
                });
            }
            Settlement::Idle => {}
        }
        if self.question.is_some() {
            // What was typed did not go in, and there is a question about it.
            return;
        }
        let (folder, stem) = match self.path() {
            Some(path) => (
                path.parent().unwrap_or(path).to_owned(),
                path.file_stem().unwrap_or_default().to_string_lossy(),
            ),
            None => (documents(), tr!("未命名", "Untitled").into()),
        };
        let name = format!("{stem}.{}", format.end());
        let path = cx.prompt_for_new_path(&folder, Some(&name));
        let page = self.leaf();
        cx.spawn_in(window, async move |desk, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let begun = desk.update_in(cx, |desk, window, cx| {
                cx.notify();
                if desk.leaf() != page {
                    desk.warn(Text::new(
                        "文件已经重新打开过，没有导出，请再试一次",
                        "Not exported, because the file was opened again in the meantime. Try again"
                    ));
                    return None;
                }
                let begun = desk.begin_export(path, format, window, cx);
                match begun {
                    Ok(_) => desk.say(Text::new("正在导出…", "Exporting…")),
                    Err(ref why) => desk.warn(why.clone()),
                }
                begun.ok()
            });
            let Ok(Some((mut taken, to, there, backups))) = begun else {
                return;
            };
            let done = loop {
                let make = cx.background_executor().spawn(async move { taken.make() });
                match make.await {
                    Ok(Next::Made(made)) => {
                        let to = to.clone();
                        let write = async move {
                            export::write(&made, &to, there, &backups).map(|()| made.lacks)
                        };
                        break cx.background_executor().spawn(write).await;
                    }
                    Ok(Next::Lay(bytes)) => {
                        match cx.update(|window, _| export::lay(bytes, window)) {
                            Ok(Ok(next)) => taken = next,
                            Ok(Err(why)) => break Err(why),
                            // The window is gone.
                            Err(_) => return,
                        }
                    }
                    Err(why) => break Err(why),
                }
            };
            let _ = desk.update(cx, |desk, cx| {
                let name = to.file_name().unwrap_or_default().to_string_lossy();
                match done {
                    Ok(None) => desk.say(Spoken::of(|| trf!("已导出 {name}", "Exported {name}"))),
                    Ok(Some(lacks)) => desk.say(Spoken::of(|| {
                        trf!("已导出 {name}。{lacks}", "Exported {name}. {lacks}")
                    })),
                    Err(why) => desk.warn(why),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The view of the document, which is another one when the file is read again.
    fn leaf(&self) -> Option<gpui::EntityId> {
        match &self.page {
            Page::Start => None,
            Page::Rich { view, .. } => Some(view.entity_id()),
            Page::Plain(view) => Some(view.entity_id()),
            Page::Word(_) | Page::Pdf(_) => self.shown(),
        }
    }

    /// What is to be written, where, what is there now, and where that goes.
    #[allow(clippy::type_complexity)]
    fn begin_export(
        &self,
        path: PathBuf,
        format: Format,
        window: &Window,
        cx: &App,
    ) -> Result<(Taken, PathBuf, Option<u64>, PathBuf), Spoken> {
        let (to, other) = export::place(path, format);
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        if self.path().is_some_and(|path| same(path, &to)) {
            return Err(Text::new(
                "这是正在编辑的文件，不能导出到它自己上面，请换个名字",
                "This is the file you’re editing, so it can’t be exported over itself. Choose another name"
            ).into());
        }
        if app::with_file(&to, cx).is_some() {
            return Err(Text::new(
                "这个文件正在另一个窗口里打开，没有导出",
                "Not exported, because this file is open in another window",
            )
            .into());
        }
        if other && to.exists() {
            // The system asked about the name as it was typed.
            return Err(Spoken::of(|| {
                trf!(
                    "“{name}”已经存在，没有导出，请换个名字",
                    "Not exported, because “{name}” already exists. Choose another name"
                )
            }));
        }
        // From here on nobody may put another file there, which the person would not have been asked about.
        let there = if other { None } else { file::seen(&to) };
        let folder = self.path().and_then(Path::parent);
        let taken = match &self.page {
            Page::Start => return Err(Text::new("没有打开的文档", "No document is open").into()),
            Page::Word(view) => export::word(&view.read(cx).editor, format, &to, window),
            Page::Pdf(view) => Taken::Pages(crate::pdf::Words::of(&view.read(cx).paper), format),
            Page::Rich { view, .. } => {
                let blocks = view.read(cx).editor().document().blocks();
                export::text(nodes::from_nodes(blocks), folder, format, &to)
            }
            Page::Plain(view) => {
                let text = view.read(cx).buffer.text();
                let blocks = match self.kind {
                    Kind::Markdown => Source::new(&text).blocks,
                    _ => export::of_text(&text),
                };
                export::text(blocks, folder, format, &to)
            }
        };
        let backups = cx.global::<Shared>().store.backups();
        Ok((taken, to, there, backups))
    }
}
