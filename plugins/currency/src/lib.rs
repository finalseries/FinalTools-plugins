//! 汇率换算, a FinalTools plug-in: an amount and a currency are typed, and what that is in the person's own currency is there.
//!
//! [`typed`] reads what was typed, [`rates`] has the rates of the day, and [`panel`] answers. The rates of all currencies are
//! fetched at once through FinalTools when the ones that are kept are some hours old, so an amount never leaves the computer.
//! Nothing runs while the panel is closed.

#![deny(unsafe_code)]

mod chart;
mod exact;
mod flags;
mod history;
pub mod money;
pub mod panel;
pub mod rates;
pub mod typed;

#[cfg(windows)]
#[allow(unsafe_code)]
mod desktop;

#[cfg(windows)]
pub use plugin::Currency;

#[cfg(windows)]
mod plugin {
    use ft_plugin_guest::core::protocol::{RecordOutcome, ToPlugin};
    use ft_plugin_guest::{Host, Plugin};

    use crate::desktop::Windows;
    use crate::panel::Panel;

    #[derive(Default)]
    pub struct Currency {
        panel: Option<Panel>,
    }

    impl Plugin for Currency {
        fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
            let new = || Panel::new(host.remote(), Box::new(Windows));
            let panel = self.panel.get_or_insert_with(new);
            match message {
                ToPlugin::Open { record, .. } => {
                    let kept = matches!(record, Some(RecordOutcome::Data { .. }));
                    // After `Failed` the host would refuse to save, so that what is there stays.
                    let keeps = !matches!(record, None | Some(RecordOutcome::Failed));
                    panel.open(kept.then_some(payload), keeps);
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
