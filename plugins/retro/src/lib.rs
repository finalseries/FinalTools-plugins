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
pub use plugin::Retro;

mod plugin {
    use ft_plugin_guest::core::protocol::{Level, ToPlugin};
    use ft_plugin_guest::{Host, Plugin};

    use crate::app::{self, Ask};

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
