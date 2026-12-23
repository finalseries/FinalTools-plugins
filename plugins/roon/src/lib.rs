//! Roon 控制, a FinalTools plug-in: what a Roon Server on the local network is playing, its transport, zones and
//! volumes, without Roon's own program open.
//!
//! One thread speaks with the server as long as the panel is open ([`link::Link`]) and tells the [`panel::Panel`] what it
//! heard; the panel draws itself and hands back what the person wants. It speaks with nothing but Roon Servers: the ones
//! that answer on the local network ([`sood`]) or the one at the address the person typed.

#![forbid(unsafe_code)]

// The server of the tests is shared with `tests/host.rs`, which knows this crate by its name.
#[cfg(test)]
extern crate self as roon;
#[cfg(test)]
#[path = "../tests/core/mod.rs"]
mod core;

pub mod browse;
pub mod kept;
pub mod link;
pub mod moo;
pub mod panel;
pub mod queue;
pub mod socket;
pub mod sood;
mod thumbs;
pub mod zones;

use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ft_plugin_guest::core::protocol::{RecordOutcome, RequestId, ToPlugin};
use ft_plugin_guest::{Host, Plugin, Remote};

use kept::Kept;
use link::{Input, Link, News, Order, Patience, Way};
use panel::Panel;
use sood::Server;

/// How long `Open` waits for the server used last, so that the first tree is mostly the real one.
const FIRST: Duration = Duration::from_millis(150);
/// How long the end waits for what the person pressed last; FinalTools gives two seconds.
const LAST: Duration = Duration::from_millis(500);
/// How long servers have to answer: the one used last, and any.
const FOR_ONE: Duration = Duration::from_millis(1500);
const FOR_ALL: Duration = Duration::from_millis(800);

/// Another number each time. Good for telling questions apart and for a WebSocket's masks, not for a secret.
pub(crate) fn random() -> u128 {
    let half = || u128::from(RandomState::new().build_hasher().finish());
    half() << 64 | half()
}

#[derive(Default)]
pub struct Roon {
    open: Option<Open>,
}

struct Open {
    panel: Arc<Mutex<Panel>>,
    orders: Sender<Input>,
    /// Closed when the thread has ended.
    over: Receiver<()>,
}

impl Open {
    fn panel(&self) -> MutexGuard<'_, Panel> {
        lock(&self.panel)
    }
}

fn lock(panel: &Mutex<Panel>) -> MutexGuard<'_, Panel> {
    panel.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The thread's way out.
struct Out {
    panel: Arc<Mutex<Panel>>,
    remote: Remote,
    /// Whether the host keeps records.
    keeps: bool,
    saved: u32,
    /// Told when there is more to show than that it looks.
    first: Sender<()>,
}

impl Way for Out {
    fn tell(&mut self, news: News) {
        let first = news != News::Looking;
        lock(&self.panel).news(news);
        if first {
            let _ = self.first.send(());
        }
    }

    fn save(&mut self, record: Vec<u8>) {
        if self.keeps {
            self.saved += 1;
            self.remote.save(RequestId(self.saved), &record);
        }
    }

    fn find(&mut self, wanted: Option<&str>) -> Vec<Server> {
        let mut found: Vec<Server> = Vec::new();
        let wait = if wanted.is_some() { FOR_ONE } else { FOR_ALL };
        sood::look(wait, |server| {
            let enough = wanted == Some(&server.id);
            if !found.iter().any(|f| f.id == server.id) {
                found.push(server);
            }
            enough
        });
        found
    }
}

impl Roon {
    fn open(&mut self, record: Option<RecordOutcome>, payload: &[u8], host: &Host) {
        self.close();
        let kept = match record {
            Some(RecordOutcome::Data { .. }) => Kept::read(payload),
            _ => Kept::default(),
        };
        let output = kept.output.clone();
        let (first, shown) = channel();
        let (alive, over) = channel::<()>();
        let (orders, inputs) = channel();
        let panel = Panel::new(host.remote(), orders.clone(), output);
        let panel = Arc::new(Mutex::new(panel));
        let out = Out {
            panel: panel.clone(),
            remote: host.remote(),
            keeps: record.is_some(),
            saved: 0,
            first,
        };
        let link = Link::new(out, Patience::default(), kept, orders.clone(), inputs);
        std::thread::spawn(move || {
            let _alive = alive;
            link.work();
        });
        let _ = shown.recv_timeout(FIRST);
        lock(&panel).draw();
        self.open = Some(Open {
            panel,
            orders,
            over,
        });
    }

    fn close(&mut self) -> Option<Receiver<()>> {
        let open = self.open.take()?;
        open.panel().close();
        let _ = open.orders.send(Input::Order(Order::Stop));
        Some(open.over)
    }
}

impl Plugin for Roon {
    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        match (message, &self.open) {
            (ToPlugin::Open { record, .. }, _) => self.open(record, payload, host),
            (ToPlugin::Close, _) => {
                if let Some(over) = self.close() {
                    let _ = over.recv_timeout(LAST);
                }
            }
            (ToPlugin::Event { event }, Some(open)) => open.panel().event(event),
            (ToPlugin::Input { text }, Some(open)) => open.panel().input(&text),
            _ => {}
        }
    }

    fn quit(&mut self, _: &mut Host) {
        if let Some(over) = self.close() {
            let _ = over.recv_timeout(LAST);
        }
    }
}
