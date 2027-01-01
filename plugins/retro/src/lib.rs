//! 复古游戏, a FinalTools plug-in: the person's own games for the GBA, the GB and the GBC, played in the panel,
//! and those for other consoles, which their own emulators play.
//!
//! [`library`] finds the games and has a picture made of each, [`wall`] says where the covers are, and [`play`] runs one of them on a
//! thread of its own, with [`hands`] and [`sound`]. [`esde`] knows of the other consoles. [`sort`] tells which of them a file is for, and [`carry`] takes it to its folder when the person says so.
//! Otherwise the files of the games are only read. Nothing goes to the internet.
#![cfg(windows)]
#![deny(unsafe_code)]

mod app;
mod carry;
mod esde;
mod find;
#[allow(unsafe_code)]
mod hands;
#[allow(unsafe_code)]
mod inside;
mod kept;
mod library;
mod looks;
#[path = "../../../shared/mail.rs"]
mod mail;
mod picture;
mod play;
mod settings;
mod sort;
#[allow(unsafe_code)]
mod sound;
#[cfg(test)]
mod tiny;
mod view;
mod wall;
#[allow(unsafe_code)]
mod when;
#[allow(unsafe_code)]
mod win;

pub use app::run;
use plugin::tell;
pub use plugin::Retro;

mod plugin {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Mutex, PoisonError};
    use std::time::Duration;

    use ft_plugin_guest::core::protocol::{Level, ToPlugin};
    use ft_plugin_guest::core::settings::{Page, Trouble, Value};
    use ft_plugin_guest::{Host, Plugin, Remote};

    use crate::app::{self, Ask};
    use crate::find::EmuDeck;
    use crate::kept::{Folder, CANNOT};
    use crate::looks::Looks;
    use crate::settings::{self, Now, Wish};
    use crate::{esde, library, win};

    /// Whether a window to choose a folder in is open. One is enough.
    static ASKS: AtomicBool = AtomicBool::new(false);
    /// How often the next of many folders were asked for.
    static TURNED: AtomicUsize = AtomicUsize::new(0);

    /// One page after the other: an older one is not to come after a newer.
    static TELLS: Mutex<()> = Mutex::new(());

    /// Shows the settings as they are now, if they are open, with what went wrong: at this row, or where a folder is added.
    pub fn tell(folder: &Folder, remote: &Remote, trouble: Option<(&str, &str)>) {
        let _one = TELLS.lock().unwrap_or_else(PoisonError::into_inner);
        let mut page = page(folder);
        page.trouble = trouble.map(|(row, text)| Trouble {
            row: page.row(row).map_or("add", |_| row).into(),
            text: text.into(),
        });
        remote.settings(page);
    }

    /// What the panel can show, as it was made last.
    static LOOKS: Mutex<Option<Looks>> = Mutex::new(None);

    fn looks() -> Looks {
        let last = LOOKS.lock().unwrap_or_else(PoisonError::into_inner);
        last.clone().unwrap_or_else(Looks::blank)
    }

    /// Makes them anew when something is another by now. The folders may be far away: nothing waits for this, and the settings
    /// are shown again when it is done.
    fn see(folder: &Folder, remote: Remote) {
        static WANTED: AtomicBool = AtomicBool::new(false);
        static ONE: Mutex<()> = Mutex::new(());
        // One that has not begun yet sees all that there is now.
        if WANTED.swap(true, Ordering::AcqRel) {
            return;
        }
        let folder = folder.clone();
        std::thread::spawn(move || {
            let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
            WANTED.store(false, Ordering::Release);
            let deck = EmuDeck::here();
            let Some(program) = esde::program(deck.as_ref()) else {
                return;
            };
            let games = library::ids(&folder, deck.as_ref());
            let new = Looks::of(&folder, games, esde::theme(&program));
            if new == looks() {
                return;
            }
            *LOOKS.lock().unwrap_or_else(PoisonError::into_inner) = Some(new);
            // The page that was asked for when this began is to be there before.
            std::thread::sleep(Duration::from_millis(150));
            tell(&folder, &remote, None);
        });
    }

    fn page(folder: &Folder) -> Page {
        let deck = EmuDeck::here();
        let now = Now {
            looks: esde::program(deck.as_ref()).map(|_| looks()),
            asks: ASKS.load(Ordering::Acquire),
            turned: TURNED.load(Ordering::Relaxed),
        };
        settings::page(folder, deck.as_ref(), &now)
    }

    fn open(place: &Path) -> Result<(), String> {
        match esde::open(&place.to_string_lossy()) {
            true => Ok(()),
            false => Err("没能打开这个文件夹".into()),
        }
    }

    /// Waits for the person on a thread of its own. `of`: the row, and the folder whose place the chosen one takes.
    fn ask(folder: Folder, remote: Remote, of: Option<(String, PathBuf)>) {
        if ASKS.swap(true, Ordering::AcqRel) {
            return;
        }
        std::thread::spawn(move || {
            let chosen = win::ask_for_folders(of.is_none());
            let done = match (&of, chosen.first()) {
                (_, None) => Ok(()),
                (Some((_, place)), Some(new)) => folder.change_place(place, new),
                (None, _) => folder.add_places(&chosen),
            };
            ASKS.store(false, Ordering::Release);
            let row = of.as_ref().map_or("add", |(row, _)| row);
            tell(&folder, &remote, done.as_ref().err().map(|_| (row, CANNOT)));
            if done.is_ok() && !chosen.is_empty() {
                see(&folder, remote);
                app::ask(Ask::Look(chosen));
            }
        });
    }

    #[derive(Default)]
    pub struct Retro;

    impl Plugin for Retro {
        fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
            if !host.is_hosted() {
                if matches!(message, ToPlugin::Open { .. }) {
                    host.notify("复古游戏需要新一点的 FinalTools，请先更新", Level::Warning);
                    host.close();
                }
                return;
            }
            app::ask(match message {
                ToPlugin::Open { .. } => Ask::Show(host.remote()),
                ToPlugin::Input { text } => Ask::Typed(text),
                ToPlugin::Event { event } => Ask::Event(event),
                ToPlugin::Close => Ask::Leave,
                _ => return,
            });
        }

        fn settings(&mut self, host: &mut Host) -> Page {
            let folder = Folder::new(host.data_dir());
            see(&folder, host.remote());
            page(&folder)
        }

        fn changed(&mut self, id: &str, value: Value, host: &mut Host) -> Result<(), String> {
            let folder = Folder::new(host.data_dir());
            if let Some(front) = settings::front(id, &value) {
                return Ok(folder.set_front(front).map_err(|_| CANNOT)?);
            }
            let wish = settings::wish(id, &folder, EmuDeck::here().as_ref());
            match wish.ok_or("这个文件夹已经不在列表里了")? {
                Wish::Add => ask(folder, host.remote(), None),
                Wish::Change(place) => ask(folder, host.remote(), Some((id.into(), place))),
                Wish::Next => {
                    TURNED.fetch_add(1, Ordering::Relaxed);
                }
                Wish::Make => {
                    let made = settings::make(&folder, win::documents().as_deref())?;
                    app::ask(Ask::Look(Vec::new()));
                    open(&made)?;
                }
                Wish::Open(place) => open(&place)?,
                Wish::Forget(place) => {
                    let done = folder.forget_place(&place);
                    done.map_err(|_| CANNOT)?;
                    app::ask(Ask::Look(Vec::new()));
                }
            }
            Ok(())
        }

        fn theme(&mut self, dark: bool, _: &mut Host) {
            app::ask(Ask::Theme(dark));
        }

        fn quit(&mut self, host: &mut Host) {
            if host.is_hosted() {
                app::end();
            }
        }
    }
}
