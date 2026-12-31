//! 复古游戏, a FinalTools plug-in: the person's own games for the GBA, the GB and the GBC, played in the panel,
//! and those for other consoles, which their own emulators play.
//!
//! [`library`] finds the games and has a picture made of each, [`wall`] says where the covers are, and [`play`] runs one of them on a
//! thread of its own, with [`hands`] and [`sound`]. [`esde`] knows of the other consoles. Nothing goes to the internet, and the files of the games are only read.
#![cfg(windows)]
#![deny(unsafe_code)]

mod app;
mod esde;
mod find;
#[allow(unsafe_code)]
mod hands;
mod kept;
mod library;
#[path = "../../../shared/mail.rs"]
mod mail;
mod picture;
mod play;
mod settings;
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
use plugin::page;
pub use plugin::Retro;

mod plugin {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};

    use ft_plugin_guest::core::protocol::{Level, ToPlugin};
    use ft_plugin_guest::core::settings::{Page, Value};
    use ft_plugin_guest::{Host, Plugin, Remote};

    use crate::app::{self, Ask};
    use crate::find::EmuDeck;
    use crate::kept::Folder;
    use crate::settings::{self, Wish};
    use crate::{esde, win};

    /// Whether a window to choose a folder in is open. One is enough.
    static ASKS: AtomicBool = AtomicBool::new(false);

    /// The settings as they are now.
    pub fn page(folder: &Folder) -> Page {
        let asks = ASKS.load(Ordering::Acquire);
        settings::page(folder, EmuDeck::here().as_ref(), asks)
    }

    fn open(place: &Path) -> Result<(), String> {
        match esde::open(&place.to_string_lossy()) {
            true => Ok(()),
            false => Err("没能打开这个文件夹".into()),
        }
    }

    /// Waits for the person on a thread of its own.
    fn ask(folder: Folder, remote: Remote) {
        if ASKS.swap(true, Ordering::AcqRel) {
            return;
        }
        std::thread::spawn(move || {
            let chosen = win::ask_for_folders();
            let done = chosen.is_empty() || folder.add_places(&chosen).is_ok();
            ASKS.store(false, Ordering::Release);
            let mut page = page(&folder);
            if !done {
                page.trouble = Some(ft_plugin_guest::core::settings::Trouble {
                    row: "add".into(),
                    text: "没能记住，磁盘可能满了或不能写入".into(),
                });
            } else if !chosen.is_empty() {
                app::ask(Ask::Look(chosen));
            }
            remote.settings(page);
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
            page(&Folder::new(host.data_dir()))
        }

        fn changed(&mut self, id: &str, _: Value, host: &mut Host) -> Result<(), String> {
            let folder = Folder::new(host.data_dir());
            let wish = settings::wish(id, &folder, EmuDeck::here().as_ref());
            match wish.ok_or("这个文件夹已经不在列表里了")? {
                Wish::Add => ask(folder, host.remote()),
                Wish::Make => {
                    let made = settings::make(&folder, win::documents().as_deref())?;
                    app::ask(Ask::Look(Vec::new()));
                    open(&made)?;
                }
                Wish::Open(place) => open(&place)?,
                Wish::Forget(place) => {
                    let done = folder.forget_place(&place);
                    done.map_err(|_| "没能记住，磁盘可能满了或不能写入")?;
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
