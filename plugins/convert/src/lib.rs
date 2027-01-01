//! 格式转换, in three roles that are processes of the one program:
//!
//! - the plug-in ([`Convert`]), which stays with FinalTools for the ring (`drag_ring`) and the menu (`file_menu`), and opens no
//!   file. Where 快捷圆环 is there too, that has the ring, and hands over what is dropped on it (`ring_link`);
//! - one for a question ([`ask`]): how large a picture is to be, or which colour is where. It shows the file, so it reads it;
//! - one for each piece of work ([`work`]), which reads files from anywhere, may crash on them, and takes all its memory with it
//!   when it is done.

#![cfg(windows)]
#![deny(unsafe_code)]

mod ask;
mod hub;
mod menu;
mod panel;
mod settings;
mod work;

use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::{Host, Plugin};

pub use ask::{run as ask, ASK};
use hub::Word;
use lang::tr;
pub use work::{run as work, WORK};

/// The work has a moment to take away what it was making.
const LAST: Duration = Duration::from_secs(3);

pub struct Convert {
    words: Sender<Word>,
}

impl Default for Convert {
    /// The ring and the menu are there from here on. FinalTools starts the program in the folder for its data.
    fn default() -> Convert {
        Convert {
            words: hub::start(std::env::current_dir().unwrap_or_default()),
        }
    }
}

impl Convert {
    /// What `word` is answered with, but not waited for for good.
    fn hear<T>(&self, word: impl FnOnce(Sender<T>) -> Word) -> Option<T> {
        let (answer, answered) = channel();
        let _ = self.words.send(word(answer));
        answered.recv_timeout(LAST).ok()
    }
}

impl Plugin for Convert {
    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        match message {
            // An empty panel would be seen for a moment, and take no file.
            ToPlugin::Open { .. } => {
                self.hear(|done| Word::Open(host.remote(), done));
            }
            ToPlugin::Event { event } => {
                let _ = self.words.send(Word::Event(event));
            }
            ToPlugin::Close => {
                let _ = self.words.send(Word::Close);
            }
            _ => {}
        }
    }

    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
        let _ = self.words.send(Word::Language);
        let _ = self.words.send(Word::Dark(host.dark()));
    }

    fn theme(&mut self, dark: bool, _: &mut Host) {
        let _ = self.words.send(Word::Dark(dark));
    }

    fn language(&mut self, language: &str, host: &mut Host) {
        lang::told(language);
        let _ = self.words.send(Word::Language);
        let page = self.settings(host);
        host.settings(page);
    }

    fn settings(&mut self, _: &mut Host) -> Page {
        self.hear(Word::Page).unwrap_or_default()
    }

    fn changed(&mut self, id: &str, value: Value, _: &mut Host) -> Result<(), String> {
        let (id, late) = (
            id.to_owned(),
            Err(tr!("没有保存，请再试一次", "That wasn’t saved. Try again.").into()),
        );
        self.hear(|done| Word::Set(id, value, done)).unwrap_or(late)
    }

    fn quit(&mut self, _: &mut Host) {
        self.hear(Word::End);
    }
}
