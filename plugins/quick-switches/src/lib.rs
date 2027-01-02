//! 快捷开关, a FinalTools plug-in: keep the PC awake, for a while or until it is turned off; light and dark; and the microphones.
//!
//! One thread does it all ([`hub`]) and lives as long as the process, which stays with FinalTools: the PC is kept awake by it,
//! and it ends that in time. It waits for the next thing to do; only while the panel is open it looks once a second whether
//! anything was changed elsewhere. No sound is ever read, only whether a microphone is muted.

#![deny(unsafe_code)]

pub mod hub;
pub mod kept;
pub mod page;
pub mod panel;
pub mod typed;
pub mod words;

#[cfg(windows)]
#[allow(unsafe_code)]
mod win;

#[cfg(windows)]
pub use plugin::QuickSwitches;

/// What can be turned on and off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Awake,
    Dark,
    Mic,
}

impl Switch {
    pub const ALL: [Switch; 3] = [Switch::Awake, Switch::Dark, Switch::Mic];

    pub fn id(self) -> &'static str {
        match self {
            Switch::Awake => "awake",
            Switch::Dark => "dark",
            Switch::Mic => "mic",
        }
    }

    pub fn of(id: &str) -> Option<Switch> {
        Switch::ALL.into_iter().find(|s| s.id() == id)
    }
}

#[cfg(windows)]
mod plugin {
    use std::sync::mpsc::{channel, Sender};
    use std::time::Duration;

    use ft_plugin_guest::core::protocol::ToPlugin;
    use ft_plugin_guest::core::settings::{Page, Value};
    use ft_plugin_guest::{Host, Plugin};
    use lang::tr;

    use crate::hub::{Claim, Hub, Order};
    use crate::win::Windows;

    /// Nothing the thread does takes as long.
    const LAST: Duration = Duration::from_secs(2);

    pub struct QuickSwitches {
        orders: Sender<Order>,
    }

    impl Default for QuickSwitches {
        /// What was on goes on from here. FinalTools starts the program in the folder for its data.
        fn default() -> QuickSwitches {
            let (orders, taken) = channel();
            let to = orders.clone();
            std::thread::spawn(move || {
                let folder = std::env::current_dir().unwrap_or_default();
                Hub::new(Windows::new(to), folder).work(&taken);
            });
            QuickSwitches { orders }
        }
    }

    impl QuickSwitches {
        fn say(&self, order: Order) {
            let _ = self.orders.send(order);
        }

        /// What `order` is answered with, but not waited for for good.
        fn hear<T>(&self, order: impl FnOnce(Sender<T>) -> Order) -> Option<T> {
            let (answer, answered) = channel();
            self.say(order(answer));
            answered.recv_timeout(LAST).ok()
        }
    }

    impl Plugin for QuickSwitches {
        fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
            match message {
                // The first tree is there when this returns, or an empty panel would be seen for a moment.
                ToPlugin::Open { .. } => {
                    self.hear(|done| Order::Open(host.remote(), done));
                }
                ToPlugin::Input { text } => self.say(Order::Input(text)),
                ToPlugin::Event { event } => self.say(Order::Event(event)),
                ToPlugin::Close => self.say(Order::Close),
                _ => {}
            }
        }

        fn started(&mut self, host: &mut Host) {
            lang::told(&host.language());
            self.say(Order::Start(host.remote()));
        }

        fn language(&mut self, language: &str, host: &mut Host) {
            lang::told(language);
            self.say(Order::Look);
            let page = self.settings(host);
            host.settings(page);
        }

        fn theme(&mut self, _: bool, _: &mut Host) {
            self.say(Order::Look);
        }

        fn settings(&mut self, _: &mut Host) -> Page {
            self.hear(Order::Page).unwrap_or_default()
        }

        fn changed(&mut self, id: &str, value: Value, _: &mut Host) -> Result<(), String> {
            let (answer, answered) = channel();
            let claim = Claim::default();
            self.say(Order::Set(id.into(), value, claim.clone(), answer));
            let mut done = answered.recv_timeout(LAST).ok();
            // What is begun by now is waited for, and the rest is never begun: what is said here is what is so.
            if done.is_none() && !claim.take() {
                done = answered.recv().ok();
            }
            if done == Some(true) {
                return Ok(());
            }
            Err(tr!("没有保存，请再试一次", "Couldn’t save this. Try again.").into())
        }

        fn quit(&mut self, _: &mut Host) {
            self.hear(Order::End);
        }
    }
}
