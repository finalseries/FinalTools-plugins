//! 显示器亮度, a FinalTools plug-in: a slider for each monitor's own brightness, buttons that move all of them, and a
//! page for each with what it is, its name, its refresh rate and HDR.
//!
//! One thread talks with the monitors and lives as long as the panel ([`desk::work`] over [`ddc`], [`own`] and [`config`]), since one word to a
//! monitor takes some 50 ms. It does what the person asked last and tells the [`panel::Panel`] what it read; the panel
//! draws itself. While FinalTools' window is hidden no monitor is asked anything. The names the person gives the monitors
//! ([`names`]) are the record the host keeps.

#![deny(unsafe_code)]

pub mod desk;
pub mod edid;
pub mod maker;
pub mod names;
pub mod panel;
pub mod place;
pub mod typed;

#[cfg(windows)]
#[allow(unsafe_code)]
mod config;
#[cfg(windows)]
#[allow(unsafe_code)]
mod ddc;
#[cfg(windows)]
#[allow(unsafe_code)]
mod own;

#[cfg(windows)]
pub use plugin::Display;

#[cfg(windows)]
mod plugin {
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use ft_plugin_guest::core::protocol::{RecordOutcome, SaveOutcome, ToPlugin};
    use ft_plugin_guest::{Host, Plugin};

    use crate::ddc::Monitors;
    use crate::desk::{self, Order};
    use crate::names::Names;
    use crate::panel::Panel;

    /// How long `Open` waits for the monitors, so that the first tree is the real one.
    const FIRST: Duration = Duration::from_millis(200);
    /// How long the end waits for what the person asked last; FinalTools gives two seconds.
    const LAST: Duration = Duration::from_millis(1500);

    #[derive(Default)]
    pub struct Display {
        open: Option<Open>,
        /// The last thread, which may be still at work, and what is closed when it has ended.
        thread: Option<(JoinHandle<()>, Receiver<()>)>,
    }

    struct Open {
        panel: Arc<Mutex<Panel>>,
        orders: Sender<Order>,
    }

    impl Open {
        fn panel(&self) -> MutexGuard<'_, Panel> {
            self.panel.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    impl Display {
        fn open(&mut self, names: Option<Names>, host: &Host) {
            self.close();
            let (orders, taken) = channel();
            let mut panel = Panel::new(host.remote(), orders.clone(), names);
            panel.wait_for_off();
            let open = Open {
                panel: Arc::new(Mutex::new(panel)),
                orders,
            };
            let (told, news) = channel();
            let (alive, ended) = channel::<()>();
            let panel = open.panel.clone();
            let before = self.thread.take();
            let thread = std::thread::spawn(move || {
                let _alive = alive;
                // What was asked of the panel before is done first, or it would undo what is asked of this one.
                if let Some((before, _)) = before {
                    let _ = before.join();
                }
                let mut monitors = Monitors::new();
                let off = panel.clone();
                monitors.off_ready = Box::new(move |ready| {
                    let mut panel = off.lock().unwrap_or_else(PoisonError::into_inner);
                    panel.off_ready(ready);
                });
                desk::work(&mut monitors, &taken, |news| {
                    let mut panel = panel.lock().unwrap_or_else(PoisonError::into_inner);
                    panel.news(news);
                    let _ = told.send(());
                });
            });
            self.thread = Some((thread, ended));
            let by = Instant::now() + FIRST;
            while !open.panel().settled() {
                let left = by.saturating_duration_since(Instant::now());
                if news.recv_timeout(left).is_err() {
                    break;
                }
            }
            open.panel().begin();
            self.open = Some(open);
        }

        /// What was asked before is still done.
        fn close(&mut self) {
            if let Some(open) = self.open.take() {
                open.panel().close();
                let _ = open.orders.send(Order::Stop);
            }
        }
    }

    impl Plugin for Display {
        fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
            match (message, &self.open) {
                (ToPlugin::Open { record, .. }, _) => {
                    let names = match record {
                        // The host keeps none, or not until the next time.
                        None | Some(RecordOutcome::Failed) => None,
                        Some(RecordOutcome::Data { .. }) => Some(Names::read(payload)),
                        Some(RecordOutcome::Empty | RecordOutcome::Unreadable) => {
                            Some(Names::default())
                        }
                    };
                    self.open(names, host);
                }
                (ToPlugin::Close, _) => self.close(),
                (ToPlugin::Input { text }, Some(open)) => open.panel().typed(&text),
                (ToPlugin::Event { event }, Some(open)) => open.panel().event(event),
                (ToPlugin::Saved { outcome, .. }, Some(open)) if outcome != SaveOutcome::Saved => {
                    open.panel().not_saved();
                }
                _ => {}
            }
        }

        fn started(&mut self, host: &mut Host) {
            lang::told(&host.language());
        }

        fn language(&mut self, language: &str, _: &mut Host) {
            lang::told(language);
            if let Some(open) = &self.open {
                open.panel().language();
            }
        }

        fn theme(&mut self, _: bool, _: &mut Host) {
            if let Some(open) = &self.open {
                open.panel().theme();
            }
        }

        fn quit(&mut self, _: &mut Host) {
            self.close();
            if let Some((_, ended)) = &self.thread {
                let _ = ended.recv_timeout(LAST);
            }
        }
    }
}
