//! 文件预览, in five roles that are five processes of the one program:
//!
//! - the plug-in ([`Preview`]), which stays with FinalTools, hears Space in File Explorer (`explorer_trigger`) and holds
//!   nothing of any file. FinalTools tells it as well which file is selected among its results;
//! - the windows ([`show`], `preview_window`), which live from the first file to the last close, so that all they took goes
//!   with them: those of File Explorer's files, and the one that FinalTools puts beside its results. One process without a file
//!   waits for the next one, as to start it may take longer than whoever wants it waits;
//! - a reader for each file (`safe_read::worker`), which may crash or hang on it;
//! - one that opens a file with the program it belongs to, and ends ([`open`]);
//! - one that puts a picture on the clipboard, and ends ([`copy`]).
//!
//! What has a content to be seen is what there is a decoder for ([`DECODERS`]). Of all others there is a card with what is
//! known of them.

#![cfg(windows)]
#![forbid(unsafe_code)]

#[cfg(test)]
#[path = "../tests/common/folder.rs"]
mod folder;
mod page;
mod panel;
mod resident;
mod settings;
mod shown;

use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

use ft_plugin_guest::core::protocol::{RecordOutcome, ToPlugin};
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::{Host, Plugin, Shown};
use lang::tr;
use safe_read::worker::Decoder;

pub use preview_image::copy::run as copy;
use resident::Word;
pub use shown::{open, show, COPY, OPEN, READ, SHOW};

/// What can show a content.
pub const DECODERS: &[&dyn Decoder] = &[
    &preview_image::Pictures,
    &preview_archive::Archives,
    &preview_pdf::Pdf,
    // Before the text, which has some of the same names.
    &preview_markdown::Markdown,
    // Before the films: only it knows whether a `.ts` is code.
    &preview_text::Text,
    &preview_media::Films,
];

/// The windows have a second to end by themselves.
const LAST: Duration = Duration::from_secs(3);

pub struct Preview {
    words: Sender<Word>,
}

impl Default for Preview {
    /// `ft_plugin_guest::run` has a panic written to `crash.txt`, message and all, and calls this next. What a panic says may
    /// have a file's name in it, so that is undone before anything else.
    ///
    /// The keys are heard from here on: FinalTools says nothing before somebody opens the panel. It starts the program in the
    /// folder for its data.
    fn default() -> Preview {
        safe_read::quiet();
        Preview {
            words: resident::start(std::env::current_dir().unwrap_or_default()),
        }
    }
}

impl Preview {
    fn tell(&self, word: Word) {
        let _ = self.words.send(word);
    }

    /// Waits until that is done, but not for good.
    fn hear<T>(&self, word: impl FnOnce(Sender<T>) -> Word) -> Option<T> {
        let (done, is_done) = channel();
        self.tell(word(done));
        is_done.recv_timeout(LAST).ok()
    }
}

impl Plugin for Preview {
    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
        self.tell(Word::Language);
    }

    /// The panel, the page of the settings and the windows are all sent again by what stays.
    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        self.tell(Word::Language);
    }

    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        match message {
            // An empty panel would be seen for a moment, and take no file.
            ToPlugin::Open { .. } => {
                self.hear(|done| Word::Open(host.remote(), done));
            }
            ToPlugin::Event { event } => self.tell(Word::Event(event)),
            ToPlugin::Close => self.tell(Word::Close),
            _ => {}
        }
    }

    fn theme(&mut self, _: bool, host: &mut Host) {
        self.tell(Word::Way(host.remote()));
    }

    /// Only sent on, whatever the windows are at: FinalTools waits for this to return.
    fn preview(&mut self, file: Option<Shown>, host: &mut Host) {
        self.tell(Word::Beside(host.remote(), host.dark(), file));
    }

    fn settings_open(&mut self, _: Option<RecordOutcome>, _: &[u8], host: &mut Host) {
        self.tell(Word::Sheet(Some(host.remote())));
    }

    fn settings(&mut self, _: &mut Host) -> Page {
        // One that comes later is shown when it does.
        self.hear(Word::Page).unwrap_or_default()
    }

    fn changed(&mut self, id: &str, value: Value, _: &mut Host) -> Result<(), String> {
        let set = self.hear(|done| Word::Set(id.into(), value, done));
        set.unwrap_or_else(|| {
            Err(tr!(
                "文件预览没有响应，请再试一次",
                "File Preview isn’t responding. Try again."
            )
            .into())
        })
    }

    fn settings_closed(&mut self, _: &mut Host) {
        self.tell(Word::Sheet(None));
    }

    fn quit(&mut self, _: &mut Host) {
        self.hear(Word::End);
    }
}
