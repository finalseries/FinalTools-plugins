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
mod edition;
mod esde;
mod find;
#[allow(unsafe_code)]
mod hands;
#[allow(unsafe_code)]
mod inside;
mod kept;
mod library;
mod link;
mod looks;
#[path = "../../../shared/mail.rs"]
mod mail;
mod picture;
mod play;
mod settings;
mod setup;
mod share;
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

    use ft_plugin_guest::core::protocol::{Level, RecordOutcome, ToPlugin};
    use ft_plugin_guest::core::settings::{Page, Trouble, Value};
    use ft_plugin_guest::{Host, Plugin, Remote};
    use lang::tr;

    use crate::app::{self, Ask};
    use crate::kept::{Folder, CANNOT};
    use crate::looks::Looks;
    use crate::settings::{self, Now, Wish};
    use crate::setup::Setup;
    use crate::share::{Found, Others};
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

    /// What the panel can show, as it was when the settings were opened or another folder was chosen.
    static LOOKS: Mutex<Option<Looks>> = Mutex::new(None);

    /// Looks at what the panel can show, for the page that comes after this.
    fn see(folder: &Folder) {
        // A later one is to have the last word.
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let setup = Setup::here(folder);
        let looks = esde::program(setup.deck.as_ref()).map(|program| {
            let games = library::ids(folder, &setup);
            // As it was the last time, or else as those who made the theme show it.
            let own = Some(folder.es_de_file()).filter(|f| f.is_file());
            Looks::of(folder, games, own.or_else(|| esde::theme(&program)))
        });
        *LOOKS.lock().unwrap_or_else(PoisonError::into_inner) = looks;
        let found = Others::of(setup).found().clone();
        *FOUND.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
    }

    /// The emulators of this computer, as they were when the settings were opened.
    static FOUND: Mutex<Option<Found>> = Mutex::new(None);

    fn found() -> Found {
        let found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
        found.clone().unwrap_or_default()
    }

    fn page(folder: &Folder) -> Page {
        let now = Now {
            found: found(),
            looks: LOOKS.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            asks: ASKS.load(Ordering::Acquire),
            turned: TURNED.load(Ordering::Relaxed),
        };
        settings::page(folder, &Setup::here(folder), &now)
    }

    fn open(place: &Path) -> Result<(), String> {
        match esde::open(&place.to_string_lossy()) {
            true => Ok(()),
            false => Err(tr!("没能打开这个文件夹", "Couldn’t open this folder").into()),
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
            if done.is_ok() && !chosen.is_empty() {
                see(&folder);
            }
            ASKS.store(false, Ordering::Release);
            let row = of.as_ref().map_or("add", |(row, _)| row);
            tell(
                &folder,
                &remote,
                done.as_ref().err().map(|_| (row, CANNOT.s())),
            );
            if done.is_ok() && !chosen.is_empty() {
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
                    host.notify(
                        tr!(
                            "复古游戏需要新一点的 FinalTools，请先更新",
                            "Retro Games needs a newer version of FinalTools. Update it first."
                        ),
                        Level::Warning,
                    );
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

        fn settings_open(&mut self, _: Option<RecordOutcome>, _: &[u8], host: &mut Host) {
            see(&Folder::new(host.data_dir()));
        }

        fn settings(&mut self, host: &mut Host) -> Page {
            let folder = Folder::new(host.data_dir());
            page(&folder)
        }

        fn changed(&mut self, id: &str, value: Value, host: &mut Host) -> Result<(), String> {
            let folder = Folder::new(host.data_dir());
            if let Some(front) = settings::front(id, &value) {
                return Ok(folder.set_front(front).map_err(|_| CANNOT)?);
            }
            let wish = settings::wish(id, &folder, &Setup::here(&folder), &found());
            match wish.ok_or(tr!(
                "这个文件夹已经不在列表里了",
                "This folder is no longer in the list"
            ))? {
                Wish::Add => ask(folder, host.remote(), None),
                Wish::Change(place) => ask(folder, host.remote(), Some((id.into(), place))),
                Wish::Next => {
                    TURNED.fetch_add(1, Ordering::Relaxed);
                }
                Wish::Make => {
                    let made = settings::make(&folder, Setup::here(&folder).made)?;
                    see(&folder);
                    app::ask(Ask::Look(Vec::new()));
                    open(&made)?;
                }
                Wish::Open(place) => open(&place)?,
                Wish::Saves(place) => {
                    std::fs::create_dir_all(&place).map_err(|_| CANNOT)?;
                    open(&place)?;
                }
                Wish::Forget(place) => {
                    let done = folder.forget_place(&place);
                    done.map_err(|_| CANNOT)?;
                    see(&folder);
                    app::ask(Ask::Look(Vec::new()));
                }
            }
            Ok(())
        }

        fn started(&mut self, host: &mut Host) {
            lang::told(&host.language());
        }

        fn language(&mut self, language: &str, host: &mut Host) {
            lang::told(language);
            app::ask(Ask::Language);
            tell(&Folder::new(host.data_dir()), &host.remote(), None);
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
