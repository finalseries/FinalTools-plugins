//! TinyImg, the first official FinalTools plug-in: pictures in, smaller ones beside them. A picture dropped, chosen or
//! pasted is compressed and written at once as `<name>.min.<ext>`; the original is not touched, so there is nothing to
//! confirm first. Only when the person chose so does the result take the original's place, and the original is then in the
//! recycle bin. Compression is this computer's own (`tinyimg-core`); with Tinify chosen and the person's own key, the
//! picture goes to that service instead (`https://api.tinify.com`), and the panel says so.
//!
//! [`state`] is what there is and what happens to it, [`panel`] how it is shown, [`work`] the threads that do the work,
//! [`files`] what is written, [`tinify`] the service, [`desktop`] what Windows is asked for.

#![deny(unsafe_code)]

mod desktop;
mod files;
mod panel;
mod settings;
mod state;
mod tinify;
mod typed;
mod work;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ft_plugin_guest::core::protocol::{Level as Loud, ToPlugin};
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::{Host, Plugin};

use desktop::Desktop;
use settings::Level;
use state::{Found, State};
use work::Shared;

/// What the end waits for a file being written; FinalTools gives two seconds.
const LAST: Duration = Duration::from_millis(1_500);

pub struct TinyImg {
    shared: Arc<Shared>,
    desktop: Arc<dyn Desktop>,
    /// The work goes on by itself. Off in tests, which do it step by step.
    threads: bool,
    started: bool,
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
            threads,
            started: false,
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
            Event::Dropped { files, .. } => state.add(
                files
                    .into_iter()
                    .map(|f| Found {
                        path: f.path.map(PathBuf::from),
                        name: f.name,
                        size: f.size,
                    })
                    .collect(),
            ),
            Event::Clicked { id } => match id.as_str() {
                "choose" if !state.choosing => {
                    state.choosing = true;
                    drop(state);
                    self.aside(|shared, desktop| {
                        let chosen = desktop.choose();
                        shared.change(|s| s.choosing = false);
                        take_in(shared, chosen);
                    });
                }
                "paste" => {
                    drop(state);
                    self.aside(|shared, desktop| {
                        let copied = desktop.copied();
                        if copied.is_empty() {
                            let how = "没有已复制的图片：先在资源管理器里选中图片，按 Ctrl+C";
                            shared.lock().warn(how);
                        }
                        take_in(shared, copied);
                    });
                }
                "copy" => {
                    let mut files = state.results();
                    files.retain(|f| f.exists());
                    if !files.is_empty() && self.desktop.copy(&files) {
                        let said = format!("已复制 {} 个文件，可以直接粘贴", files.len());
                        state.remote.notify(&said, Loud::Info);
                    } else {
                        state.warn("没有复制：剪贴板正被占用，或文件已不在原处");
                    }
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
                        state.set_level(level);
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

/// Adds the pictures among files the host did not look at.
fn take_in(shared: &Shared, paths: Vec<PathBuf>) {
    let all = paths.len();
    let found: Vec<Found> = paths
        .into_iter()
        .filter(|p| files::is_picture(p))
        .filter_map(|p| {
            let meta = std::fs::metadata(&p).ok().filter(|m| m.is_file())?;
            Some(Found {
                name: p.file_name()?.to_string_lossy().into_owned(),
                size: meta.len(),
                path: Some(p),
            })
        })
        .collect();
    shared.change(|s| {
        let passed_over = all - found.len();
        if passed_over > 0 && s.open {
            s.warn(&format!(
                "{passed_over} 个不是 PNG、JPG、WebP 图片，没有加入"
            ));
        }
        if s.open {
            s.add(found);
        }
    });
}

impl Plugin for TinyImg {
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
                    }
                    ToPlugin::Close => state.closed(),
                    ToPlugin::Input { text } => state.type_in(&text),
                    ToPlugin::Http { request, outcome } => state.on_http(request, outcome, payload),
                    ToPlugin::Saved { request, outcome } => state.on_saved(request, outcome),
                    _ => {}
                }
            }
        }
        let mut state = self.shared.lock();
        state.pump();
        state.save();
        state.draw();
        drop(state);
        self.shared.wake();
    }

    fn quit(&mut self, _: &mut Host) {
        self.shared.lock().closed();
        self.shared.settle(LAST);
    }
}

#[cfg(test)]
mod tests;
