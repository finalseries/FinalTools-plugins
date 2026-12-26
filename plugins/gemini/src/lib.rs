//! 问 AI, a FinalTools plug-in: what is typed goes to a new chat of Gemini, Claude, ChatGPT or Grok, or to the API of one
//! with the person's own key, whose answer the panel shows. It began as 问 Gemini, and its id stays `gemini`: what a person
//! has installed and kept is found by that.
//!
//! The [`panel::Panel`] is all the plug-in knows and draws itself. A question for the Gemini app is sent by a thread of its
//! own ([`app::send`] over `win.rs`), since that takes a second or, when the app has to start, many; it ends with the panel.

#![deny(unsafe_code)]

mod answer;
mod api;
mod app;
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
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use ft_plugin_guest::core::protocol::ToPlugin;
    use ft_plugin_guest::{Host, Plugin};

    use crate::app::{send, Why};
    use crate::panel::{Desktop, Panel, Question};
    use crate::who::Who;
    use crate::win;

    struct Windows;

    impl Desktop for Windows {
        fn installed(&self, who: Who) -> bool {
            win::installed(who)
        }

        fn copy(&self, text: &str) -> bool {
            win::copy(text)
        }

        fn browse(&self, url: &str) -> bool {
            win::browse(url)
        }
    }

    #[derive(Default)]
    pub struct Ask {
        open: Option<Arc<Mutex<Panel>>>,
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
                Ok(mut app) => send(&mut app, &question.text, step),
                Err(_) => Err(Why::NoPage),
            };
            if let Some(panel) = panel.upgrade() {
                lock(&panel).sent(question.number, done);
            }
        });
    }

    impl Plugin for Ask {
        fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
            match (message, &self.open) {
                (ToPlugin::Open { record, .. }, _) => {
                    let panel = Panel::new(host.remote(), Box::new(Windows), record, payload);
                    self.open = Some(Arc::new(Mutex::new(panel)));
                }
                (ToPlugin::Close, _) => self.open = None,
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
