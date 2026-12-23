//! 音量, a FinalTools plug-in: a slider and a 静音 button for the playback device and for each program that uses it.
//!
//! One thread owns every audio object and lives as long as the panel ([`mixer::work`] over [`core_audio`]). It does what
//! the person asked, and tells the [`panel::Panel`] what it found whenever Windows says that something changed; the panel
//! draws itself. Nothing runs while nothing changes. The plug-in listens to no microphone and reads no sound, only how loud
//! it is set.

#![deny(unsafe_code)]

pub mod mixer;
pub mod panel;

#[cfg(windows)]
#[allow(unsafe_code)]
mod core_audio;

#[cfg(windows)]
pub use plugin::Volume;

#[cfg(windows)]
mod plugin {
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::{Duration, Instant};

    use ft_plugin_guest::core::protocol::ToPlugin;
    use ft_plugin_guest::{Host, Plugin};

    use crate::core_audio;
    use crate::mixer::Order;
    use crate::panel::Panel;

    /// How long `Open` waits for the first look at the volumes, so that the first tree is the real one.
    const FIRST: Duration = Duration::from_millis(100);
    /// How long the end waits for what the person asked last; FinalTools gives two seconds.
    const LAST: Duration = Duration::from_secs(1);

    #[derive(Default)]
    pub struct Volume {
        open: Option<Open>,
        /// One for each thread that may be still at work: closed when it has ended.
        threads: Vec<Receiver<()>>,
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

    impl Volume {
        fn open(&mut self, host: &Host) {
            self.close();
            let (orders, taken) = channel();
            let panel = Panel::new(host.remote(), orders.clone());
            let open = Open {
                panel: Arc::new(Mutex::new(panel)),
                orders: orders.clone(),
            };
            let (looked, first) = channel();
            let (alive, ended) = channel::<()>();
            let panel = open.panel.clone();
            std::thread::spawn(move || {
                let _alive = alive;
                core_audio::work(&taken, orders, |found, through| {
                    let mut panel = panel.lock().unwrap_or_else(PoisonError::into_inner);
                    panel.found(found, through);
                    let _ = looked.send(());
                });
            });
            self.threads.push(ended);
            let _ = first.recv_timeout(FIRST);
            open.panel().draw();
            self.open = Some(open);
        }

        /// What was asked before is still done.
        fn close(&mut self) {
            if let Some(open) = self.open.take() {
                open.panel().close();
                let _ = open.orders.send(Order::Stop);
            }
            let over =
                |t: &Receiver<()>| t.try_recv() == Err(std::sync::mpsc::TryRecvError::Disconnected);
            self.threads.retain(|t| !over(t));
        }
    }

    impl Plugin for Volume {
        fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
            match (message, &self.open) {
                (ToPlugin::Open { .. }, _) => self.open(host),
                (ToPlugin::Close, _) => self.close(),
                (ToPlugin::Input { text }, Some(open)) => open.panel().filter(&text),
                (ToPlugin::Event { event }, Some(open)) => open.panel().event(event),
                _ => {}
            }
        }

        fn quit(&mut self, _: &mut Host) {
            self.close();
            let by = Instant::now() + LAST;
            for thread in &self.threads {
                let _ = thread.recv_timeout(by.saturating_duration_since(Instant::now()));
            }
        }
    }
}
