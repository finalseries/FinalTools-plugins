//! 浏览历史, a FinalTools plug-in: one search over the history of every browser on the computer.
//!
//! The histories are read when the panel opens ([`read`], where [`browsers`] says they are), put together and kept in memory
//! ([`pages`]) as long as it is open; [`panel`] shows what is found. The pictures of the sites on show are read as they are
//! needed ([`icons`]). A thread does each kind of reading, and nothing runs in between.
//! Nothing is written to a browser's files, and the plug-in connects to nothing.

#![deny(unsafe_code)]

pub mod browsers;

#[cfg(windows)]
#[allow(unsafe_code)]
mod desktop;
#[cfg(windows)]
pub mod icons;
#[cfg(windows)]
pub mod pages;
#[cfg(windows)]
pub mod panel;
#[cfg(windows)]
pub mod read;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod sqlite;
#[cfg(test)]
mod testing;

#[cfg(windows)]
pub use plugin::History;

#[cfg(windows)]
mod plugin {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use ft_plugin_guest::core::protocol::ToPlugin;
    use ft_plugin_guest::{Host, Plugin};

    use crate::browsers::{Folders, Source};
    use crate::desktop::Windows;
    use crate::icons::{Icons, Look};
    use crate::pages::Pages;
    use crate::panel::Panel;
    use crate::read::read;

    /// How long `Open` waits for the histories and the pictures, so that the first tree has the pages with them.
    const FIRST: Duration = Duration::from_millis(250);

    #[derive(Default)]
    pub struct History {
        open: Option<Arc<Mutex<Panel>>>,
        /// How many panels there were.
        opened: u32,
        /// The threads that read, until they have ended.
        readers: Vec<JoinHandle<()>>,
    }

    fn lock(panel: &Mutex<Panel>) -> MutexGuard<'_, Panel> {
        panel.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where copies are made, each in a folder of its own.
    fn copies(host: &Host) -> PathBuf {
        host.data_dir().join("copy")
    }

    impl History {
        fn open(&mut self, host: &Host) {
            self.close();
            if self.opened == 0 {
                // Of a process that was ended while it read.
                let _ = fs::remove_dir_all(copies(host));
            }
            self.opened += 1;
            let own = copies(host).join(self.opened.to_string());
            let (ask, asked) = channel();
            let (look, looks) = channel();
            let panel = Panel::new(host.remote(), Box::new(Windows), ask, look);
            let panel = Arc::new(Mutex::new(panel));
            let (first, looked) = channel();
            self.readers.retain(|reader| !reader.is_finished());
            let (shown, copies, done) = (Arc::downgrade(&panel), own.clone(), first.clone());
            self.readers.push(std::thread::spawn(move || {
                work(&asked, &shown, &copies, || {
                    let _ = done.send(());
                });
            }));
            let shown = Arc::downgrade(&panel);
            self.readers.push(std::thread::spawn(move || {
                look_up(&looks, &shown, own.join("icons"), || {
                    let _ = first.send(());
                });
            }));
            let _ = looked.recv_timeout(FIRST);
            lock(&panel).opened();
            self.open = Some(panel);
        }

        fn close(&mut self) {
            if let Some(panel) = self.open.take() {
                lock(&panel).close();
            }
        }
    }

    /// Reads the histories each time the panel asks for them. It ends with the panel, which has the other end of `asked`.
    fn work(asked: &Receiver<()>, panel: &Weak<Mutex<Panel>>, own: &Path, done: impl Fn()) {
        for () in asked {
            let sources = Folders::own().sources();
            // Side by side: it takes as long as the largest, and not as all of them.
            let read = std::thread::scope(|scope| {
                let one = |(n, source): (usize, Source)| {
                    let own = own.join(n.to_string());
                    scope.spawn(move || {
                        let wants = || panel.strong_count() > 0;
                        let pages = read(source.browser.engine, &source.file, &own, &wants);
                        (source, pages.ok())
                    })
                };
                let all: Vec<_> = sources.into_iter().enumerate().map(one).collect();
                all.into_iter().filter_map(|one| one.join().ok()).collect()
            });
            // Skip the merge after close, without keeping the panel alive during it.
            if panel.strong_count() == 0 {
                return;
            }
            let pages = Pages::new(read);
            let Some(shown) = panel.upgrade() else { return };
            if !lock(&shown).loaded(pages) {
                done();
            }
        }
    }

    /// Finds the pictures of the sites that the panel asks for, and ends as [`work`] does. It never holds up a search: that
    /// shows what there is until they come.
    fn look_up(looks: &Receiver<Look>, panel: &Weak<Mutex<Panel>>, own: PathBuf, done: impl Fn()) {
        let mut icons = Icons::new(own);
        while let Ok(look) = looks.recv() {
            // Of a person who types on all at once.
            let look = looks.try_iter().fold(look, Look::with);
            let found = icons.find(&look, &|| panel.strong_count() > 0);
            let Some(shown) = panel.upgrade() else { return };
            lock(&shown).pictured(look, found);
            done();
        }
    }

    impl Plugin for History {
        fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
            match (message, &self.open) {
                (ToPlugin::Open { .. }, _) => self.open(host),
                (ToPlugin::Close, _) => self.close(),
                (ToPlugin::Input { text }, Some(panel)) => lock(panel).typed(&text),
                (ToPlugin::Event { event }, Some(panel)) => lock(panel).event(event),
                _ => {}
            }
        }

        fn started(&mut self, host: &mut Host) {
            lang::told(&host.language());
        }

        fn language(&mut self, language: &str, _: &mut Host) {
            lang::told(language);
            if let Some(panel) = &self.open {
                lock(panel).language();
            }
        }

        fn quit(&mut self, host: &mut Host) {
            self.close();
            // They stop when the panel is gone, and take their copies along.
            for reader in self.readers.drain(..) {
                let _ = reader.join();
            }
            let _ = fs::remove_dir_all(copies(host));
        }
    }
}
