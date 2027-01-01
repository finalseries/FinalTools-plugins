//! 网络诊断, a FinalTools plug-in: how fast this computer downloads and uploads, how long an answer takes, and where on the
//! way to a server answers get lost.
//!
//! Nothing is sent before the person presses the button. Then one thread does the test ([`measure::run`]) with the first
//! server of [`server::servers`] that answers, or goes the way to a server ([`route::run`]), and the [`panel::Panel`] shows
//! how it goes. Another draws the [`dial`] or the [`line`] and sends it picture by picture, while something moves. Both end
//! with the panel.

#![cfg(windows)]
#![deny(unsafe_code)]

#[allow(unsafe_code)]
mod clipboard;
pub mod dial;
#[allow(unsafe_code)]
pub mod http;
pub mod kept;
pub mod line;
pub mod measure;
#[allow(unsafe_code)]
mod paint;
pub mod panel;
#[allow(unsafe_code)]
mod ping;
pub mod route;
pub mod server;

#[cfg(test)]
#[path = "../tests/server/mod.rs"]
mod tested;

use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use ft_plugin_guest::core::protocol::{RecordOutcome, SaveOutcome, ToPlugin};
use ft_plugin_guest::{Host, Plugin};

use kept::Kept;
use measure::Times;
use panel::{Panel, Stop, Wish};
use route::Goal;
use server::Server;

/// How long the panel waits for its dial, to be shown with it at once. Usually it takes less than a tenth of this.
pub const FIRST: Duration = Duration::from_millis(300);

struct Order {
    what: What,
    /// To end it.
    stop: Stop,
    /// Whose it is.
    panel: Weak<Mutex<Panel>>,
}

enum What {
    Test,
    Check(Goal),
}

pub struct Netspeed {
    panel: Option<Arc<Mutex<Panel>>>,
    /// To the thread that tests and checks. One after the other, of whichever panel: two at once would share the line.
    orders: Sender<Order>,
}

impl Default for Netspeed {
    fn default() -> Netspeed {
        Netspeed::with(server::servers(), Times::default())
    }
}

fn lock(panel: &Mutex<Panel>) -> MutexGuard<'_, Panel> {
    panel.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Netspeed {
    pub fn with(servers: Vec<Server>, times: Times) -> Netspeed {
        let (orders, taken) = channel::<Order>();
        std::thread::spawn(move || {
            for Order { what, stop, panel } in taken {
                let with = |then: &dyn Fn(&mut Panel)| {
                    if let Some(panel) = panel.upgrade() {
                        then(&mut lock(&panel));
                    }
                };
                match what {
                    What::Test => {
                        let tell = |report: &_| with(&|panel| panel.told(&stop, report));
                        let result = measure::run(&servers, times, &stop, tell);
                        with(&|panel| panel.ended(&stop, result.clone(), http::now()));
                    }
                    What::Check(goal) => {
                        let tell = |route: &_| with(&|panel| panel.found(&stop, route));
                        let result = route::run(&route::Real, &goal, route::PACE, &stop, tell);
                        with(&|panel| panel.checked(&stop, result.clone(), http::now()));
                    }
                }
            }
        });
        let panel = None;
        Netspeed { panel, orders }
    }

    fn open(&mut self, host: &Host, keeps: bool, kept: Kept) {
        let (dial, shown) = channel();
        let panel = Panel::new(host.remote(), keeps, kept, dial);
        panel.turn();
        let panel = Arc::new(Mutex::new(panel));
        let (drawn, first) = channel();
        let to = Arc::downgrade(&panel);
        // It ends by itself: with the panel, which it does not keep, or when that is closed.
        std::thread::spawn(move || {
            let _ = dial::work(&shown, |png| {
                let wanted = to.upgrade().is_some_and(|panel| lock(&panel).picture(png));
                let _ = drawn.send(());
                wanted
            });
        });
        let _ = first.recv_timeout(FIRST);
        lock(&panel).draw();
        self.panel = Some(panel);
    }

    fn close(&mut self) {
        if let Some(panel) = self.panel.take() {
            lock(&panel).close();
        }
    }
}

impl Plugin for Netspeed {
    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        match (message, &self.panel) {
            (ToPlugin::Open { record, .. }, _) => {
                self.close();
                let kept = match record {
                    Some(RecordOutcome::Data { .. }) => Kept::read(payload),
                    _ => Kept::default(),
                };
                // After `Failed` the host would refuse to save, so that what is there stays.
                let keeps = !matches!(record, None | Some(RecordOutcome::Failed));
                self.open(host, keeps, kept);
            }
            (ToPlugin::Saved { request, outcome }, Some(panel)) => {
                lock(panel).saved(request, outcome == SaveOutcome::Saved);
            }
            (ToPlugin::Close, _) => self.close(),
            (ToPlugin::Event { event }, Some(panel)) => {
                let wish = lock(panel).event(event);
                let order = |what, stop| {
                    let panel = Arc::downgrade(panel);
                    let _ = self.orders.send(Order { what, stop, panel });
                };
                match wish {
                    Some(Wish::Test(stop)) => order(What::Test, stop),
                    Some(Wish::Check(stop, goal)) => order(What::Check(goal), stop),
                    Some(Wish::Copy(what, text)) => {
                        let copied = clipboard::put(&text).is_ok();
                        lock(panel).copied(what, copied);
                    }
                    None => {}
                }
            }
            _ => {}
        }
    }

    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
    }

    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        if let Some(panel) = &self.panel {
            lock(panel).draw();
        }
    }

    fn quit(&mut self, _: &mut Host) {
        self.close();
    }
}
