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
mod panel;
mod route;
mod who;

#[cfg(windows)]
#[allow(unsafe_code)]
mod win;

#[cfg(windows)]
pub use plugin::Ask;

#[cfg(windows)]
mod plugin {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use ft_plugin_guest::core::protocol::ToPlugin;
    use ft_plugin_guest::{Host, Plugin};

    use crate::app::{send, Why};
    use crate::cli::{self, Live, Wish};
    use crate::panel::{Desktop, Left, Panel, Question};
    use crate::who::Who;
    use crate::win;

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
        fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
            match (message, &self.open) {
                (ToPlugin::Open { record, .. }, _) => {
                    let left = self.left.take();
                    let panel = Arc::new_cyclic(|panel| {
                        let windows = Windows {
                            panel: panel.clone(),
                            folder: host.data_dir().into(),
                            programs: Who::ALL.map(cli::find),
                        };
                        let windows = Box::new(windows);
                        Mutex::new(Panel::new(host.remote(), windows, record, payload, left))
                    });
                    // Not before there is a panel for it to tell.
                    let whose = {
                        let mut panel = lock(&panel);
                        panel.tend(Duration::ZERO);
                        panel.unsure()
                    };
                    ask_plans(&panel, whose, host.data_dir().into());
                    self.open = Some(panel);
                }
                (ToPlugin::Close, _) => {
                    // The host answers a save with a failure from here on (`session.rs`), and this process goes on.
                    self.left = self.open.take().and_then(|open| lock(&open).close());
                }
                (message, Some(open)) => {
                    let question = lock(open).hear(message, payload);
                    if let Some(question) = question {
                        work(open, question);
                    }
                }
                _ => {}
            }
        }
    }
}
