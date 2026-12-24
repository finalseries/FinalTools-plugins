//! 文件预览, in three roles that are three processes of the one program:
//!
//! - the plug-in ([`Preview`]), which stays with FinalTools, hears Space in File Explorer (`explorer_trigger`) and holds
//!   nothing of any file;
//! - the preview itself ([`show`]), which lives from the first file to the close, so that all it took goes with it;
//! - a reader for each file (`safe_read::worker`), which may crash or hang on it.
//!
//! There is no window and no decoder yet. In place of the one is the plug-in's panel, which says what a window would, and in
//! place of the other [`Count`], which reads a file and says how much that was.

#![cfg(windows)]
#![forbid(unsafe_code)]

mod count;
mod panel;
mod resident;
mod settings;
mod shown;

use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::{Host, Plugin};

pub use count::Count;
use resident::Word;
pub use shown::{show, READ, SHOW};

/// The preview has a second to end by itself.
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
    fn ask(&self, word: impl FnOnce(Sender<()>) -> Word) {
        let (done, is_done) = channel();
        self.tell(word(done));
        let _ = is_done.recv_timeout(LAST);
    }
}

impl Plugin for Preview {
    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        match message {
            // An empty panel would be seen for a moment, and take no file.
            ToPlugin::Open { .. } => self.ask(|done| Word::Open(host.remote(), done)),
            ToPlugin::Event { event } => self.tell(Word::Event(event)),
            ToPlugin::Close => self.tell(Word::Close),
            _ => {}
        }
    }

    fn theme(&mut self, _: bool, host: &mut Host) {
        self.tell(Word::Way(host.remote()));
    }

    fn quit(&mut self, _: &mut Host) {
        self.ask(Word::End);
    }
}
