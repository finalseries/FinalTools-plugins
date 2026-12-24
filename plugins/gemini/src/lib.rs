//! 问 Gemini, a FinalTools plug-in: what is typed goes to a new chat of the Gemini app, or to Google's API with the
//! person's own key, whose answer the panel shows.
//!
//! The [`panel::Panel`] is all the plug-in knows and draws itself. A question for the app is sent by a thread of its own
//! ([`app::send`] over `win.rs`), since that takes a second or, when the app has to start, many; it ends with the panel.

#![deny(unsafe_code)]

mod answer;
mod api;
mod app;
mod panel;

#[cfg(windows)]
#[allow(unsafe_code)]
mod win;

#[cfg(windows)]
pub use plugin::Gemini;

#[cfg(windows)]
mod plugin {
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use ft_plugin_guest::core::protocol::ToPlugin;
    use ft_plugin_guest::{Host, Plugin};

    use crate::app::{send, Why};
    use crate::panel::{Desktop, Panel, Question};
    use crate::win;

    struct Windows;

    impl Desktop for Windows {
        fn installed(&self) -> bool {
            win::installed()
        }

        fn copy(&self, text: &str) -> bool {
            win::copy(text)
        }

        fn browse(&self, url: &str) {
            win::browse(url);
        }
    }

    #[derive(Default)]
    pub struct Gemini {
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

    impl Plugin for Gemini {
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
