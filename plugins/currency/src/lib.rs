//! 汇率换算, a FinalTools plug-in: an amount and a currency are typed, and what that is in the person's own currency is there.
//!
//! [`typed`] reads what was typed, `book` has the rates of the day, the prices of the coins and the rates of the past, and
//! [`panel`] answers. All currencies are fetched at once when the ones that are kept are old, so an amount never leaves the
//! computer. A person who wants more room, and to have it stay, has [`window`] instead: the same in a process of its own. With
//! both closed nothing runs.

#![deny(unsafe_code)]

mod book;
mod chart;
mod exact;
mod flags;
mod history;
mod kept;
mod market;
pub mod money;
pub mod panel;
pub mod rates;
pub mod typed;

#[cfg(windows)]
#[allow(unsafe_code)]
pub mod beside;
#[cfg(windows)]
#[allow(unsafe_code)]
mod desktop;
#[cfg(windows)]
#[allow(unsafe_code)]
mod net;
#[cfg(windows)]
pub mod window;

#[cfg(windows)]
pub use plugin::Currency;

#[cfg(windows)]
mod plugin {
    use ft_plugin_guest::core::protocol::ToPlugin;
    use ft_plugin_guest::{Host, Plugin};

    use crate::desktop::Windows;
    use crate::kept::Folder;
    use crate::panel::Panel;

    #[derive(Default)]
    pub struct Currency {
        panel: Option<Panel>,
    }

    impl Plugin for Currency {
        fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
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
    }
}
