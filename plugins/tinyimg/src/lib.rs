//! TinyImg, the first official FinalTools plug-in: pictures in, smaller ones beside them. A picture dropped, chosen or
//! pasted is compressed and written at once as `<name>.min.<ext>`; the original is not touched, so there is nothing to
//! confirm first. Only when the person chose so does the result take the original's place, and the original is then in the
//! recycle bin. Compression is this computer's own (`tinyimg-core`); with Tinify chosen and the person's own key, the
//! picture goes to that service instead (`https://api.tinify.com`), and the panel says so.
//!
//! [`state`] is what there is and what happens to it, [`panel`] how it is shown, [`page`] its settings in FinalTools, [`work`]
//! the threads that do the work, [`files`] what is written, [`tinify`] the service, [`desktop`] what Windows is asked for.

#![deny(unsafe_code)]

mod desktop;
mod files;
mod page;
mod panel;
mod settings;
mod state;
mod tinify;
mod typed;
mod work;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ft_plugin_guest::core::protocol::{Level as Loud, RecordOutcome, ToPlugin};
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::{Host, Plugin};

use desktop::Desktop;
use lang::{tr, trf};
use settings::Level;
use state::{Found, Order, State};
use work::Shared;

/// What the end waits for a file being written; FinalTools gives two seconds.
const LAST: Duration = Duration::from_millis(1_500);

pub struct TinyImg {
    shared: Arc<Shared>,
    desktop: Arc<dyn Desktop>,
    copies: Arc<Copies>,
    /// The work goes on by itself. Off in tests, which do it step by step.
    threads: bool,
    started: bool,
    /// Whether this FinalTools has a page for the settings, so that the panel has none.
    apart: fn(&Host) -> bool,
}

#[cfg(windows)]
impl Default for TinyImg {
    fn default() -> Self {
        TinyImg::on(Arc::new(desktop::Windows), true)
    }
}

impl TinyImg {
    fn on(desktop: Arc<dyn Desktop>, threads: bool) -> TinyImg {
        let nowhere = Host::default().remote();
        TinyImg {
            shared: Arc::new(Shared::new(State::new(nowhere), desktop.clone())),
            desktop,
            copies: Arc::default(),
            threads,
            started: false,
            apart: |host| host.takes_settings(),
        }
    }

    /// Something that may take its time.
    fn aside(&self, work: impl FnOnce(&Shared, &dyn Desktop) + Send + 'static) {
        let (shared, desktop) = (self.shared.clone(), self.desktop.clone());
        if self.threads {
            std::thread::spawn(move || work(&shared, &*desktop));
        } else {
            work(&shared, &*desktop);
        }
    }

    fn event(&self, event: Event) {
        let mut state = self.shared.lock();
        if !matches!(&event, Event::Changed { id, .. } if id == "key") {
            state.leave_key_field();
        }
        match event {
            Event::Dropped { files, .. } => {
                let found = files.into_iter().map(|f| Found {
                    path: f.path.map(PathBuf::from),
                    name: f.name,
                    size: f.size,
                });
                let order = state.order();
                state.add(found.collect(), order);
            }
            Event::Clicked { id } => match id.as_str() {
                "choose" if state.choosing.is_none() => {
                    let opening = state.opening;
                    state.choosing = Some(state.order());
                    drop(state);
                    self.aside(move |shared, desktop| {
                        let chosen = desktop.choose();
                        let order = shared.change(|s| s.dialog_closed(opening, chosen.is_empty()));
                        if let Some(order) = order {
                            take_in(shared, chosen, order);
                        }
                    });
                }
                "paste" => {
                    let order = state.order();
                    drop(state);
                    // What is there now is meant, and not what another program puts there meanwhile.
                    let at = self.desktop.clipboard();
                    self.aside(move |shared, desktop| {
                        let why = match desktop.copied(at) {
                            Some(paths) if !paths.is_empty() => {
                                return take_in(shared, paths, order)
                            }
                            Some(_) => tr!(
                                "没有已复制的图片：先在资源管理器里选中图片，按 Ctrl+C",
                                "There are no copied images. Select images in File Explorer and press Ctrl+C first"
                            ),
                            None => tr!(
                                "没有添加：剪贴板正被占用，或内容刚变了，请再试一次",
                                "Nothing was added. Another app is using the clipboard, or its contents just changed. Try again"
                            ),
                        };
                        let state = shared.lock();
                        if state.open && state.opening == order.opening {
                            state.warn(why);
                        }
                    });
                }
                "copy" => {
                    let files: Vec<PathBuf> = state.results().map(Path::to_path_buf).collect();
                    drop(state);
                    let copies = self.copies.clone();
                    let asked = copies.ask(&*self.desktop);
                    // A drive that is gone takes its time to say so.
                    self.aside(move |shared, desktop| {
                        let there = files.iter().map(PathBuf::as_path).filter(|f| f.exists());
                        let there: Vec<&Path> = there.collect();
                        let Some(copied) = copies.copy(asked, desktop, &there) else {
                            return;
                        };
                        let state = shared.lock();
                        if copied {
                            let said = trf!(
                                zh: ("已复制 {} 个文件，可以直接粘贴", there.len()),
                                en: ("{} copied and ready to paste", lang::count(there.len(), "file", "files"))
                            );
                            state.remote.notify(&said, Loud::Info);
                        } else {
                            state
                                .warn(tr!(
                                    "没有复制：剪贴板正被占用或刚有了别的内容，或文件已不在原处",
                                    "Nothing was copied. Another app is using or just changed the clipboard, or the files were moved"
                                ));
                        }
                    });
                }
                "redo" => state.redo(),
                "clear" => state.clear(),
                "local" => state.settings.cloud = false,
                "cloud" => state.settings.cloud = true,
                "beside" => state.settings.replace = false,
                "replace" => state.settings.replace = true,
                "change_key" => state.change_key(),
                id => {
                    if let Some(level) = Level::ALL.into_iter().find(|l| l.id() == id) {
                        state.settings.level = level;
                    }
                }
            },
            Event::Changed { id, value } if id == "key" => state.type_key(value, false),
            Event::Submitted { id, value } if id == "key" => state.type_key(value, true),
            Event::RowClicked { row, .. } => {
                if let Ok(id) = row.parse() {
                    state.toggle_look(id);
                }
            }
            Event::RowButton { row, button, .. } => {
                let Ok(id) = row.parse() else { return };
                match button.as_str() {
                    "look" => state.toggle_look(id),
                    "retry" => state.retry(id),
                    "remove" => state.remove(id),
                    "reveal" => {
                        let written = state.entry(id).and_then(|e| e.written.clone());
                        drop(state);
                        if let Some(written) = written {
                            self.aside(move |_, desktop| desktop.reveal(&written.path));
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

/// The copies asked for, each on a thread of its own: only the last one counts.
#[derive(Default)]
struct Copies {
    last: AtomicU32,
    /// The clipboard's numbers from before the last of these copies, or several in a row, until after it.
    ours: Mutex<(u32, u32)>,
}

/// A copy that was asked for.
#[derive(Clone, Copy)]
struct Asked {
    copy: u32,
    /// The clipboard's number then. What is put there later is newer than this copy, and stays.
    at: u32,
}

impl Copies {
    fn ask(&self, desktop: &dyn Desktop) -> Asked {
        Asked {
            copy: self.last.fetch_add(1, Ordering::SeqCst) + 1,
            at: desktop.clipboard(),
        }
    }

    /// Whether the files are on the clipboard now; not when another program has put something there since the copy was asked
    /// for. `None` when another copy was asked for since.
    fn copy(&self, asked: Asked, desktop: &dyn Desktop, files: &[&Path]) -> Option<bool> {
        // One that is asked for from here on writes after this one.
        let mut ours = self.ours.lock().unwrap_or_else(PoisonError::into_inner);
        if self.last.load(Ordering::SeqCst) != asked.copy {
            return None;
        }
        // The copy before this one may have been written only after this one was asked for.
        let (from, at) = if (ours.0..=ours.1).contains(&asked.at) {
            *ours
        } else {
            (asked.at, asked.at)
        };
        let there = (!files.is_empty()).then(|| desktop.copy(files, at));
        let Some(now) = there.flatten() else {
            return Some(false);
        };
        *ours = (from, now);
        Some(true)
    }
}

/// Adds the pictures among files the host did not look at.
fn take_in(shared: &Shared, paths: Vec<PathBuf>, order: Order) {
    let (mut found, mut others, mut gone) = (Vec::new(), 0, 0);
    for path in paths {
        if !files::is_picture(&path) {
            others += 1;
            continue;
        }
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_file() => found.push(Found {
                name: path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
                size: meta.len(),
                path: Some(path),
            }),
            Err(_) => gone += 1,
            Ok(_) => others += 1,
        }
    }
    shared.change(|s| {
        if !s.open || s.opening != order.opening {
            return;
        }
        if others > 0 {
            s.warn(&trf!(
                zh: ("{others} 个不是 PNG、JPG、WebP 图片，没有加入"),
                en: ("Couldn’t add {}. Only PNG, JPG, and WebP images are supported", lang::count(others, "item", "items"))
            ));
        }
        if gone > 0 {
            s.warn(&trf!(
                zh: ("{gone} 张图片不见了或无法访问，没有加入"),
                en: ("Couldn’t add {}. The file is missing or can’t be opened", lang::count(gone, "image", "images"))
            ));
        }
        s.add(found, order);
    });
}

impl TinyImg {
    /// What came of something the person or FinalTools did is saved, shown and worked on.
    fn go_on(&self, mut state: MutexGuard<'_, State>) {
        state.pump();
        state.save();
        state.draw();
        drop(state);
        self.shared.wake();
    }

    /// The same, and the page of the settings if it is open: how often Tinify was used this month is there too.
    fn show(&self) {
        self.go_on(self.shared.lock());
        let mut state = self.shared.lock();
        if state.page.is_some() {
            let page = page::page(&state);
            if state.page.as_ref() != Some(&page) {
                state.remote.settings(page.clone());
                state.page = Some(page);
            }
        }
    }
}

impl Plugin for TinyImg {
    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
    }

    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        self.show();
    }

    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        if self.threads && !self.started {
            self.started = true;
            self.shared.start();
        }
        match message {
            ToPlugin::Event { event } => self.event(event),
            message => {
                let mut state = self.shared.lock();
                match message {
                    ToPlugin::Open { record, .. } => {
                        state.remote = host.remote();
                        state.opened(record, payload);
                        // Not before: that clears away what the panel before left.
                        state.apart = (self.apart)(host);
                    }
                    ToPlugin::Close => state.closed(),
                    ToPlugin::Input { text } => state.type_in(&text),
                    ToPlugin::Http { request, outcome } => state.on_http(request, outcome, payload),
                    ToPlugin::Saved { request, outcome } => state.on_saved(request, outcome),
                    _ => {}
                }
            }
        }
        self.show();
    }

    fn settings_open(&mut self, record: Option<RecordOutcome>, bytes: &[u8], host: &mut Host) {
        let mut state = self.shared.lock();
        state.remote = host.remote();
        state.apart = true;
        state.settings_opened(record, bytes);
    }

    fn settings(&mut self, _: &mut Host) -> Page {
        let mut state = self.shared.lock();
        let page = page::page(&state);
        state.page = Some(page.clone());
        page
    }

    fn changed(&mut self, id: &str, value: Value, _: &mut Host) -> Result<(), String> {
        let mut state = self.shared.lock();
        page::set(&mut state, id, &value)?;
        self.go_on(state);
        Ok(())
    }

    fn settings_closed(&mut self, _: &mut Host) {
        let mut state = self.shared.lock();
        state.page = None;
        state.settings_closed();
    }

    fn quit(&mut self, _: &mut Host) {
        self.shared.lock().closed();
        self.shared.settle(LAST);
    }
}

#[cfg(test)]
mod tests;
