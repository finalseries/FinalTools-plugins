//! 音量, a FinalTools plug-in: a slider and a 静音 button for the playback device and for each program that uses it, with its
//! picture.
//!
//! One thread owns every audio object and lives as long as the panel ([`mixer::work`] over [`core_audio`]). It does what
//! the person asked, and tells the [`panel::Panel`] what it found whenever Windows says that something changed; the panel
//! draws itself. While something plays it also asks Windows ten times a second how loud that is, which the panel shows on the
//! sliders; else nothing runs while nothing changes. The plug-in listens to no microphone and reads no sound, only how loud
//! it is and is set.

#![deny(unsafe_code)]

pub mod kept;
pub mod mixer;
pub mod panel;
pub mod typed;

#[cfg(windows)]
#[allow(unsafe_code)]
mod com;
#[cfg(windows)]
#[allow(unsafe_code)]
mod core_audio;
#[cfg(windows)]
#[allow(unsafe_code)]
mod icons;

#[cfg(windows)]
pub use plugin::Volume;

#[cfg(windows)]
mod plugin {
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::Duration;

    use ft_plugin_guest::core::protocol::ToPlugin;
    use ft_plugin_guest::{Host, Plugin};

    use crate::kept::Kept;
    use crate::mixer::Order;
    use crate::panel::Panel;
    use crate::{core_audio, icons};

    /// How long `Open` waits for the first look at the volumes, so that the first tree is the real one.
    const FIRST: Duration = Duration::from_millis(100);
    /// How long the end waits for what the person asked last; FinalTools gives two seconds.
    const LAST: Duration = Duration::from_secs(1);

    #[derive(Default)]
    pub struct Volume {
        open: Option<Open>,
        /// Closed when the last thread that was started has ended, and with it those before.
        last: Option<Receiver<()>>,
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

    /// Starts a thread for `work`, which begins when the one started `last` has ended, if it is `wanted` then.
    fn in_turn(
        last: &mut Option<Receiver<()>>,
        wanted: impl FnOnce() -> bool + Send + 'static,
        work: impl FnOnce() + Send + 'static,
    ) {
        let (alive, ended) = channel::<()>();
        let before = last.replace(ended);
        std::thread::spawn(move || {
            let _alive = alive;
            if let Some(before) = before {
                let _ = before.recv();
            }
            if wanted() {
                work();
            }
        });
    }

    impl Volume {
        fn open(&mut self, host: &Host, chosen: Option<String>) {
            self.close();
            let (orders, taken) = channel();
            let (ask, asked) = channel();
            let kept = Kept::read(host.data_dir());
            let mut panel = Panel::new(host.remote(), orders.clone(), ask, kept.pictures());
            panel.choose(chosen);
            let open = Open {
                panel: Arc::new(Mutex::new(panel)),
                orders: orders.clone(),
            };
            let (looked, first) = channel();
            let panel = open.panel.clone();
            let (shown, sounding) = (panel.clone(), panel.clone());
            // A panel that is closed before its first look showed nothing that could be set.
            let wanted = move || {
                let panel = shown.lock().unwrap_or_else(PoisonError::into_inner);
                !panel.is_closed()
            };
            // What was asked in the panel before comes first.
            in_turn(&mut self.last, wanted, move || {
                let tell = |found: Option<Vec<_>>, done: &_| {
                    let mut panel = panel.lock().unwrap_or_else(PoisonError::into_inner);
                    panel.found(found, done);
                    let _ = looked.send(());
                    panel.last()
                };
                let sound = |levels| {
                    let mut panel = sounding.lock().unwrap_or_else(PoisonError::into_inner);
                    panel.sounds(levels);
                };
                core_audio::work(&taken, orders, tell, sound);
            });
            // It ends by itself: with the panel, which it does not keep, or when that is closed.
            let shown = Arc::downgrade(&open.panel);
            std::thread::spawn(move || {
                icons::work(&asked, kept, |id, png| {
                    shown.upgrade().is_some_and(|panel| {
                        let mut panel = panel.lock().unwrap_or_else(PoisonError::into_inner);
                        panel.picture(id, png)
                    })
                });
            });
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
        }
    }

    impl Plugin for Volume {
        fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
            match (message, &self.open) {
                (ToPlugin::Open { .. }, _) => self.open(host, None),
                (ToPlugin::Close, _) => self.close(),
                (ToPlugin::Input { text }, Some(open)) => open.panel().typed(&text),
                (ToPlugin::Event { event }, Some(open)) => open.panel().event(event),
                _ => {}
            }
        }

        fn started(&mut self, host: &mut Host) {
            lang::told(&host.language());
        }

        /// The names of what Windows has none for are in the language too: everything is read again.
        fn language(&mut self, language: &str, host: &mut Host) {
            lang::told(language);
            let Some(before) = &self.open else {
                return;
            };
            let (typed, chosen) = {
                let panel = before.panel();
                (panel.text().to_string(), panel.chosen())
            };
            self.open(host, chosen);
            if let Some(open) = &self.open {
                open.panel().typed(&typed);
            }
        }

        fn quit(&mut self, _: &mut Host) {
            self.close();
            if let Some(last) = &self.last {
                let _ = last.recv_timeout(LAST);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::mpsc::RecvTimeoutError;

        /// Or a volume set in a closed panel would overwrite the one set in the next.
        #[test]
        fn each_thread_waits_for_the_one_before() {
            let (did, order) = channel();
            let (go, wait) = channel::<()>();
            let mut last = None;
            let first = did.clone();
            in_turn(
                &mut last,
                || true,
                move || {
                    wait.recv().unwrap();
                    first.send(1).unwrap();
                },
            );
            let second = did.clone();
            in_turn(&mut last, || true, move || second.send(2).unwrap());
            // One whose panel was closed while it waited does nothing, and the next still comes after those before.
            let (open, unwanted) = (Arc::new(AtomicBool::new(true)), did.clone());
            let wanted = open.clone();
            let wanted = move || wanted.load(Ordering::SeqCst);
            in_turn(&mut last, wanted, move || unwanted.send(0).unwrap());
            in_turn(&mut last, || true, move || did.send(3).unwrap());
            let soon = Duration::from_millis(50);
            assert!(order.recv_timeout(soon).is_err());
            assert!(
                last.as_ref().unwrap().recv_timeout(soon) != Err(RecvTimeoutError::Disconnected)
            );
            open.store(false, Ordering::SeqCst);
            go.send(()).unwrap();
            assert_eq!(order.iter().collect::<Vec<i32>>(), [1, 2, 3]);
            let ended = last.unwrap().recv_timeout(Duration::from_secs(5));
            assert_eq!(ended, Err(RecvTimeoutError::Disconnected));
        }
    }
}
