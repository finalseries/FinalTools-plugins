//! 快捷圆环: a ring around the pointer for as long as a hotkey is held, and what the mouse was flicked at is opened. The same
//! ring opens for files that are dragged with Ctrl held, where a plug-in is there that does something with them (`ring_link`).
//!
//! The process stays with FinalTools for both. What is opened is started by another process of the same program ([`open`]),
//! outside of what ends with FinalTools.

#![cfg(windows)]
#![deny(unsafe_code)]

mod apps;
mod hub;
mod keys;
mod page;
mod panel;
mod store;
#[allow(unsafe_code)]
mod win;

use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::{Host, Plugin};

use hub::Word;
pub use win::{open, OPEN};

/// Nothing the hub does takes as long.
const LAST: Duration = Duration::from_secs(3);

pub struct QuickRing {
    words: Sender<Word>,
}

impl Default for QuickRing {
    /// The ring is there from here on. FinalTools starts the program in the folder for its data.
    fn default() -> QuickRing {
        QuickRing {
            words: hub::start(std::env::current_dir().unwrap_or_default()),
        }
    }
}

impl QuickRing {
    /// What `word` is answered with, but not waited for for good.
    fn hear<T>(&self, word: impl FnOnce(Sender<T>) -> Word) -> Option<T> {
        let (answer, answered) = channel();
        let _ = self.words.send(word(answer));
        answered.recv_timeout(LAST).ok()
    }
}

impl Plugin for QuickRing {
    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        match message {
            // An empty panel would be seen for a moment, and take no file.
            ToPlugin::Open { .. } => {
                self.hear(|done| Word::Open(host.remote(), done));
            }
            ToPlugin::Input { text } => {
                let _ = self.words.send(Word::Input(text));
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
        let _ = self.words.send(Word::Dark(host.dark()));
    }

    fn theme(&mut self, dark: bool, _: &mut Host) {
        let _ = self.words.send(Word::Dark(dark));
    }

    fn settings(&mut self, _: &mut Host) -> Page {
        self.hear(Word::Page).unwrap_or_default()
    }

    fn changed(&mut self, id: &str, value: Value, _: &mut Host) -> Result<(), String> {
        let (id, late) = (id.to_owned(), Err("没有保存，请再试一次".into()));
        self.hear(|done| Word::Set(id, value, done)).unwrap_or(late)
    }

    fn quit(&mut self, _: &mut Host) {
        self.hear(Word::End);
    }
}
