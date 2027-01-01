//! 查词, a FinalTools plug-in: what an English or Japanese word means and how it is said, and either for a Chinese expression.
//!
//! Where FinalTools is in English it is the other way about: what a Chinese word means, and the Chinese for an English one.
//!
//! The common words come with it ([`words`], [`japanese`], [`chinese`]) and need no net. Youdao ([`youdao`]) has the rest. The [`panel::Panel`] is all
//! the plug-in knows: one for the whole process, since the panel and the settings may be open at the same time and are about
//! the same record.

#![cfg(windows)]
#![deny(unsafe_code)]

mod answer;
mod chinese;
mod japanese;
mod kept;
mod kinds;
mod panel;
mod terms;
mod view;
mod words;
mod youdao;

#[allow(unsafe_code)]
mod sound;
#[allow(unsafe_code)]
mod win;

use std::time::Instant;

use ft_plugin_guest::core::process::AskFrom;
use ft_plugin_guest::core::protocol::{Level, RecordOutcome, ToPlugin};
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::{Host, Plugin};

use kinds::Lang;
use panel::{Books, Desktop, Panel, Timed};

struct Windows {
    /// There while looking words up on the net is off.
    offline: std::path::PathBuf,
    player: sound::Player,
    began: Instant,
}

impl Desktop for Windows {
    fn copy(&self, text: &str) -> bool {
        win::copy(text)
    }

    fn browse(&self, url: &str) -> bool {
        win::browse(url)
    }

    fn play(&self, sound: &[u8]) {
        self.player.play(sound.into());
    }

    fn hush(&self) {
        self.player.stop();
    }

    fn now(&self) -> u64 {
        win::now()
    }

    fn east(&self) -> i64 {
        win::east()
    }

    fn is_offline(&self) -> bool {
        self.offline.exists()
    }

    fn set_offline(&self, off: bool) {
        // Told again with the next record, where this fails.
        let _ = match (off, self.is_offline()) {
            (true, false) => std::fs::write(&self.offline, []),
            (false, true) => std::fs::remove_file(&self.offline),
            _ => Ok(()),
        };
    }

    fn millis(&self) -> u64 {
        self.began.elapsed().as_millis() as u64
    }
}

#[derive(Default)]
pub struct Dictionary {
    /// From the first message on: before it there is no way back to the host.
    panel: Option<Timed>,
}

impl Dictionary {
    fn with<R>(&mut self, host: &Host, act: impl FnOnce(&mut Panel) -> R) -> R {
        let panel = self.panel.get_or_insert_with(|| {
            let remote = host.remote();
            let silent = move || {
                let text = Lang::of(&remote.language()).say(
                    "放不出发音，请检查扬声器",
                    "Couldn’t play the pronunciation. Check your speakers",
                );
                remote.notify(text, Level::Warning);
            };
            let windows = Windows {
                offline: host.data_dir().join("offline"),
                player: sound::Player::new(silent),
                began: Instant::now(),
            };
            let windows = Box::new(windows);
            let mut panel = Panel::new(host.remote(), windows, Books::default());
            panel.set_lang(Lang::of(&host.language()));
            Timed::new(panel)
        });
        panel.with(act)
    }
}

impl Plugin for Dictionary {
    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        self.with(host, |p| p.hear(message, payload));
    }

    fn language(&mut self, language: &str, host: &mut Host) {
        self.with(host, |p| p.set_lang(Lang::of(language)));
    }

    fn ask(&mut self, ask: u32, text: &str, from: AskFrom, host: &mut Host) {
        let answer = self.with(host, |p| p.answer(text, from));
        host.answer(ask, answer);
    }

    fn settings_open(&mut self, record: Option<RecordOutcome>, bytes: &[u8], host: &mut Host) {
        self.with(host, |p| p.settings_open(record, bytes));
    }

    fn settings(&mut self, host: &mut Host) -> Page {
        self.with(host, |p| p.settings())
    }

    fn changed(&mut self, id: &str, value: Value, host: &mut Host) -> Result<(), String> {
        self.with(host, |p| p.changed(id, &value))
    }

    fn settings_closed(&mut self, host: &mut Host) {
        self.with(host, Panel::settings_closed);
    }
}
