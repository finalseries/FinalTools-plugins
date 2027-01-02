//! 问 AI, a FinalTools plug-in: what is typed is answered in the panel by Claude, ChatGPT or Grok, through the program of its
//! maker that is signed in on this computer or with the person's own API key, or goes to a new chat in the app or on the page
//! of one of them or Gemini. It began as 问 Gemini, and its id stays `gemini`: what a person
//! has installed and kept is found by that.
//!
//! The [`panel::Panel`] is all the plug-in knows and draws itself. A question for the Gemini app is sent by a thread of its
//! own ([`app::send`] over `win.rs`), since that takes a second or, when the app has to start, many; it ends with the panel.
//! So do the makers' programs ([`cli`]), each of which has a thread as well.

#![deny(unsafe_code)]

mod answer;
mod api;
mod app;
mod cli;
mod offer;
mod panel;
mod route;
mod shot;
mod who;

#[cfg(windows)]
#[allow(unsafe_code)]
mod win;

#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../../../shared/again.rs"]
mod again;

#[cfg(windows)]
pub use plugin::Ask;

#[cfg(windows)]
mod plugin {
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use ft_plugin_guest::core::process::AskFrom;
    use ft_plugin_guest::core::protocol::{RecordOutcome, ToPlugin};
    use ft_plugin_guest::core::settings::{Page, Value};
    use ft_plugin_guest::{Host, Plugin};

    use crate::app::{send, Why};
    use crate::cli::{self, Live, Wish};
    use crate::offer::offer;
    use crate::panel::{Desktop, Left, Panel, Place, Pointing, Question};
    use crate::who::Who;
    use crate::{again, win};

    struct Windows {
        panel: Weak<Mutex<Panel>>,
        /// The plug-in's own, where the makers' programs run.
        folder: PathBuf,
        programs: [Option<PathBuf>; Who::ALL.len()],
    }

    impl Desktop for Windows {
        fn installed(&self, who: Who) -> bool {
            win::installed(who)
        }

        fn program(&self, who: Who) -> bool {
            self.programs[who as usize].is_some()
        }

        fn start(&self, number: u32, wish: Wish) -> Box<dyn Live> {
            let program = self.programs[wish.who as usize].clone();
            let panel = self.panel.clone();
            let tell = move |told| {
                let panel = panel.upgrade();
                panel.is_some_and(|p| lock(&p).told(number, told))
            };
            cli::start(program.unwrap_or_default(), self.folder.clone(), wish, tell)
        }

        /// FinalTools' windows make room for what is under them, and come back with what was pointed at.
        fn point(&self, number: u32) -> Pointing {
            let pointing = Pointing::default();
            let stop = Arc::clone(&pointing.0);
            let (panel, folder) = (self.panel.clone(), self.folder.clone());
            std::thread::spawn(move || {
                let host = again::host();
                if let Some((process, _)) = &host {
                    screen_pick::uncover(*process);
                }
                let picked = screen_pick::pick(&stop);
                // A panel that is closed wants nothing, and is not to come back.
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(panel) = panel.upgrade() {
                    lock(&panel).pointed(number, picked);
                    if let Some((_, program)) = &host {
                        again::summon(program, &folder);
                    }
                }
            });
            pointing
        }

        fn copy(&self, text: &str) -> bool {
            win::copy(text)
        }

        fn browse(&self, url: &str) -> bool {
            win::browse(url)
        }

        fn now(&self) -> u64 {
            let since = SystemTime::now().duration_since(UNIX_EPOCH);
            since.map_or(0, |since| since.as_secs())
        }

        fn days(&self) -> [u64; 2] {
            win::days().unwrap_or_default()
        }
    }

    #[derive(Default)]
    pub struct Ask {
        open: Option<Arc<Mutex<Panel>>>,
        left: Option<Left>,
        /// What is behind the page of the settings while there is no panel: with one it is that.
        behind: Option<Arc<Mutex<Panel>>>,
        /// The person looks at that page.
        looks: bool,
        /// The last number of the ones that are gone: the host may still have a save of theirs to answer, and ends a
        /// plug-in that gives its number to another.
        after: u32,
    }

    impl Ask {
        /// Another panel, or what is behind the page. It goes on with what the one before it has: that is newer than the
        /// host's record may be.
        fn begin(
            &mut self,
            seen: bool,
            record: Option<RecordOutcome>,
            bytes: &[u8],
            host: &Host,
        ) -> Arc<Mutex<Panel>> {
            let before = self.behind.take().or_else(|| self.open.take());
            let (before, after) = before.map_or((None, self.after), |panel| lock(&panel).hand_on());
            let left = self.left.take();
            let looks = self.looks;
            Arc::new_cyclic(|panel| {
                let windows = Windows {
                    panel: panel.clone(),
                    folder: host.data_dir().into(),
                    programs: Who::ALL.map(cli::find),
                };
                let place = Place {
                    remote: host.remote(),
                    apart: host.takes_settings(),
                    seen,
                    after,
                    before,
                };
                let mut panel = Panel::new(place, Box::new(windows), record, bytes, left);
                panel.looked_at(looks);
                Mutex::new(panel)
            })
        }

        /// The panel, or what is behind the page without one.
        fn there(&self) -> Option<MutexGuard<'_, Panel>> {
            self.open.as_ref().or(self.behind.as_ref()).map(|p| lock(p))
        }
    }

    fn lock(panel: &Mutex<Panel>) -> MutexGuard<'_, Panel> {
        panel.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends it on a thread that stops when the panel is closed or wants it no more.
    fn work(panel: &Arc<Mutex<Panel>>, question: Question) {
        let panel = Arc::downgrade(panel);
        std::thread::spawn(move || {
            let step = |step| {
                let panel = panel.upgrade();
                panel.is_some_and(|p| lock(&p).step(question.number, step))
            };
            let done = match win::App::new() {
                Ok(mut app) => send(&mut app, &question.text, &question.model, step),
                Err(_) => Err(Why::NoPage),
            };
            if let Some(panel) = panel.upgrade() {
                lock(&panel).sent(question.number, done);
            }
        });
    }

    /// Asks after the plans of `whose`, one after another, on a thread that stops when the panel is closed.
    fn ask_plans(panel: &Arc<Mutex<Panel>>, whose: Vec<Who>, folder: PathBuf) {
        let panel = Arc::downgrade(panel);
        std::thread::spawn(move || {
            for who in whose {
                if panel.strong_count() == 0 {
                    return;
                }
                let plan = match who {
                    Who::Gemini => win::App::new().ok().and_then(|app| app.plan()),
                    _ => cli::find(who).and_then(|program| cli::plan(&program, &folder, who)),
                };
                if let Some(panel) = panel.upgrade() {
                    lock(&panel).learn(who, plan);
                }
            }
        });
    }

    impl Plugin for Ask {
        fn started(&mut self, host: &mut Host) {
            lang::told(&host.language());
        }

        fn language(&mut self, language: &str, _: &mut Host) {
            lang::told(language);
            if let Some(mut panel) = self.there() {
                panel.say_again();
            }
        }

        fn ask(&mut self, ask: u32, text: &str, from: AskFrom, host: &mut Host) {
            host.answer(ask, offer(text, from));
        }

        fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
            match (message, &self.open) {
                (ToPlugin::Open { record, answer, .. }, _) => {
                    let panel = self.begin(true, record, payload, host);
                    // Not before there is a panel for it to tell.
                    let whose = {
                        let mut panel = lock(&panel);
                        if answer.is_some() {
                            panel.translate();
                        }
                        panel.tend(Duration::ZERO);
                        panel.unsure()
                    };
                    ask_plans(&panel, whose, host.data_dir().into());
                    self.open = Some(panel);
                }
                (ToPlugin::Close, _) => {
                    // The host answers a save with a failure from here on (`session.rs`), and this process goes on.
                    self.left = self.open.as_ref().and_then(|open| lock(open).close());
                    if self.looks {
                        self.behind = Some(self.begin(false, None, &[], host));
                    }
                    if let Some(open) = self.open.take() {
                        self.after = lock(&open).hand_on().1;
                    }
                }
                (message, Some(open)) => {
                    let question = lock(open).hear(message, payload);
                    if let Some(question) = question {
                        work(open, question);
                    }
                }
                // Whether what was set in the page is kept.
                (message @ ToPlugin::Saved { .. }, None) => {
                    if let Some(behind) = &self.behind {
                        lock(behind).hear(message, payload);
                    }
                }
                _ => {}
            }
        }

        fn settings_open(&mut self, record: Option<RecordOutcome>, bytes: &[u8], host: &mut Host) {
            self.looks = true;
            match &self.open {
                Some(open) => lock(open).looked_at(true),
                None => self.behind = Some(self.begin(false, record, bytes, host)),
            }
        }

        fn settings(&mut self, _: &mut Host) -> Page {
            self.there().map_or_else(Page::new, |panel| panel.page())
        }

        fn changed(&mut self, id: &str, value: Value, _: &mut Host) -> Result<(), String> {
            self.there()
                .map_or(Ok(()), |mut panel| panel.set(id, &value))
        }

        fn settings_closed(&mut self, _: &mut Host) {
            self.looks = false;
            if let Some(behind) = self.behind.take() {
                self.after = lock(&behind).hand_on().1;
            }
            if let Some(open) = &self.open {
                lock(open).looked_at(false);
            }
        }
    }
}
