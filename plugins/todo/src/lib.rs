//! 待办, a FinalTools plug-in: things to do, each put down in one line with the day and the time in it, and a card at the corner of the
//! screen when one is due. All of it stays on this computer.
//!
//! The [`desk::Desk`] is what the plug-in knows. Three ask of it: FinalTools ([`Todo`]), the clock ([`clock`]), and the person at the cards,
//! which are a process of their own ([`front`], [`window`]).

#![cfg(windows)]
#![deny(unsafe_code)]

pub mod day;
mod desk;
pub mod front;
pub mod scene;
pub mod tasks;
mod view;
pub mod when;
#[allow(unsafe_code)]
mod win;
pub mod window;

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ft_plugin_guest::core::process::AskFrom;
use ft_plugin_guest::core::protocol::{Level, RecordOutcome, ToPlugin};
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::{Host, Plugin, Remote};

use desk::Desk;
use front::Front;
use tasks::{Now, Store};

/// While something is to come, the clock is looked at this often: it can be set, and the computer can sleep.
const LOOK: Duration = Duration::from_secs(20);

struct Windows;

impl desk::Desktop for Windows {
    fn now(&self) -> Now {
        win::now()
    }

    fn number(&self) -> String {
        win::number()
    }
}

struct Shared {
    desk: Mutex<Desk>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with<R>(&self, act: impl FnOnce(&mut Desk) -> R) -> R {
        let mut desk = self.lock();
        let before = desk.changes;
        let done = act(&mut desk);
        if desk.changes != before {
            self.changed.notify_all();
        }
        done
    }
}

/// Shows the cards as things come to be due. While nothing is to come, it sleeps until something changes.
fn clock(shared: &Arc<Shared>, remote: &Remote) {
    let mut front = Front::default();
    loop {
        let (scene, next, seen) = {
            let desk = shared.lock();
            let (scene, next) = desk.cards();
            (scene, next, desk.changes)
        };
        let waits = !scene.cards.is_empty() || next.is_some();
        let hears = shared.clone();
        let shown = front.show(scene, move |act| {
            hears.with(|desk| match act {
                Some(act) => desk.act(act),
                None => desk.changes += 1,
            });
        });
        if !shown {
            remote.notify("有待办到时间了，请打开「待办」查看", Level::Warning);
        }
        let mut desk = shared.lock();
        while desk.changes == seen {
            if !waits && !desk.is_open() {
                let woken = shared.changed.wait(desk);
                desk = woken.unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            // To the minute, and no later than that.
            let rest = match next == Some(1) || desk.is_open() {
                true => win::to_next_minute().min(LOOK),
                false => LOOK,
            };
            let woken = shared.changed.wait_timeout(desk, rest);
            desk = woken.unwrap_or_else(PoisonError::into_inner).0;
            desk.tick();
            break;
        }
    }
}

/// What FinalTools talks to.
#[derive(Default)]
pub struct Todo {
    /// From the first message on: before it there is no way back.
    shared: Option<Arc<Shared>>,
}

impl Todo {
    fn with<R>(&mut self, host: &Host, act: impl FnOnce(&mut Desk) -> R) -> R {
        let shared = self.shared.get_or_insert_with(|| {
            let store = Store::new(host.data_dir());
            let desk = Desk::new(store, host.remote(), Box::new(Windows));
            let shared = Arc::new(Shared {
                desk: Mutex::new(desk),
                changed: Condvar::new(),
            });
            let (own, remote) = (shared.clone(), host.remote());
            std::thread::spawn(move || clock(&own, &remote));
            shared
        });
        shared.with(act)
    }
}

impl Plugin for Todo {
    fn started(&mut self, host: &mut Host) {
        self.with(host, |_| ());
    }

    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        self.with(host, |desk| desk.hear(message));
    }

    fn ask(&mut self, ask: u32, text: &str, from: AskFrom, host: &mut Host) {
        let answer = self.with(host, |desk| desk.answer(ask, text, from));
        host.answer(ask, answer);
    }

    fn theme(&mut self, _: bool, host: &mut Host) {
        self.with(host, |desk| desk.changes += 1);
    }

    fn settings_open(&mut self, _: Option<RecordOutcome>, _: &[u8], host: &mut Host) {
        self.with(host, |_| ());
    }

    fn settings(&mut self, host: &mut Host) -> Page {
        self.with(host, |desk| desk.settings())
    }

    fn changed(&mut self, id: &str, value: Value, host: &mut Host) -> Result<(), String> {
        self.with(host, |desk| desk.set(id, &value))
    }
}
