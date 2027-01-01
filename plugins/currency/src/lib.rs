//! 汇率换算, a FinalTools plug-in: an amount and a currency are typed, and what that is in the person's own currency is there.
//!
//! [`typed`] reads what was typed, `book` has the rates of the day, the prices of the coins and the rates of the past, and
//! the window that stands in FinalTools' panel (`window`) answers; [`panel`] does in a FinalTools from before it had a place for
//! one. All currencies are fetched at once when the ones that are kept are old, so an amount never leaves the computer. With
//! the panel closed nothing runs.

#![deny(unsafe_code)]

#[cfg(windows)]
mod app;
mod book;
mod chart;
mod exact;
mod flags;
mod history;
mod kept;
#[cfg(windows)]
#[path = "../../../shared/mail.rs"]
mod mail;
mod market;
pub mod money;
pub mod panel;
pub mod rates;
pub mod typed;
#[cfg(windows)]
mod window;

#[cfg(windows)]
#[allow(unsafe_code)]
mod desktop;

#[cfg(windows)]
pub use app::run;
#[cfg(windows)]
pub use plugin::Currency;

#[cfg(windows)]
mod plugin {
    use ft_plugin_guest::core::protocol::ToPlugin;
    use ft_plugin_guest::{Host, Plugin};

    use crate::app::{self, Ask};
    use crate::desktop::Windows;
    use crate::kept::Folder;
    use crate::panel::Panel;

    #[derive(Default)]
    pub struct Currency {
        /// Without a place for a window.
        panel: Option<Panel>,
    }

    impl Plugin for Currency {
        fn started(&mut self, host: &mut Host) {
            lang::told(&host.language());
        }

        fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
            if host.is_hosted() {
                return app::ask(match message {
                    ToPlugin::Open { record, .. } => {
                        Ask::Show(host.remote(), record.map(|_| payload.to_vec()))
                    }
                    ToPlugin::Input { text } => Ask::Typed(text),
                    ToPlugin::Event { event } => Ask::Event(event),
                    ToPlugin::Http { request, outcome } => {
                        Ask::Answered(request, outcome, payload.to_vec())
                    }
                    ToPlugin::Close => Ask::Leave,
                    _ => return,
                });
            }
            let new = || {
                let folder = Folder::new(host.data_dir());
                Panel::new(host.remote(), Box::new(Windows), folder)
            };
            let panel = self.panel.get_or_insert_with(new);
            match message {
                ToPlugin::Open { record, .. } => {
                    // Without one the host is told nothing about records.
                    panel.open(record.map(|_| payload));
                }
                ToPlugin::Input { text } => panel.typed(&text),
                ToPlugin::Event { event } => panel.event(event),
                ToPlugin::Http { request, outcome } => panel.answered(request, &outcome, payload),
                ToPlugin::Close => panel.close(),
                _ => {}
            }
        }

        fn theme(&mut self, dark: bool, _: &mut Host) {
            app::ask(Ask::Theme(dark));
        }

        fn language(&mut self, language: &str, host: &mut Host) {
            lang::told(language);
            if host.is_hosted() {
                app::ask(Ask::Language);
            } else if let Some(panel) = &mut self.panel {
                panel.language();
            }
        }

        fn quit(&mut self, host: &mut Host) {
            if host.is_hosted() {
                app::end();
            }
        }
    }
}
