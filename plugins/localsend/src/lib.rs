//! LocalSend 互传, a FinalTools plug-in: files and text to and from the devices of the local network that speak the
//! LocalSend protocol, without a server in between.
//!
//! The process stays with FinalTools, since a file may come at any time. [`hub::Hub`] is all it knows and does; [`server`]
//! answers the other devices, [`client`] asks them, and [`find`] hears which there are. Things are sent from a window
//! ([`window`]) that stands in FinalTools' panel, which [`app`] has in this process from when it is opened. The cards at the
//! corner of the screen are a process of their own that [`front`] starts when there is something to be seen and ends when
//! there is not: what draws them is many times larger than all of this. So is the window for a FinalTools that has no place
//! for it in its panel. [`desk`] is what they show and do. The settings are a page of FinalTools' own ([`page`]), where it has
//! one for them.

#![cfg(windows)]
#![deny(unsafe_code)]

pub mod app;
pub mod both;
pub mod client;
pub mod desk;
pub mod desktop;
pub mod find;
pub mod front;
pub mod http;
pub mod hub;
pub mod names;
mod page;
pub mod proto;
pub mod scene;
pub mod server;
pub mod settings;
#[doc(hidden)]
pub mod testing;
#[cfg(test)]
mod tests;
pub mod tls;
#[allow(unsafe_code)]
mod win;
pub mod window;

use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::Duration;

use ft_plugin_guest::core::protocol::{RecordOutcome, ToPlugin};
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::{Host, Plugin};

use app::Ask;
use hub::{Hub, Listen};
use settings::Store;

/// How long what draws the panel has to let go when the process ends. FinalTools waits a little longer.
const DRAWN: Duration = Duration::from_millis(1200);

pub struct LocalSend(Arc<Hub>);

impl Default for LocalSend {
    /// Made once, when the process starts, which is with FinalTools: files are taken from here on. FinalTools has it work in
    /// the plug-in's own folder.
    fn default() -> LocalSend {
        let folder = std::env::current_dir().unwrap_or_default();
        let desktop = Box::new(front::Front::default());
        let store = Store::new(folder);
        let only_here = store.settings().and_then(|s| s.only_here);
        let listen = match only_here {
            Some(port) => Listen {
                port,
                ..Listen::HERE
            },
            None => Listen::default(),
        };
        LocalSend(Hub::new(store, desktop, listen))
    }
}

impl Plugin for LocalSend {
    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
    }

    /// All that is open is shown anew, since [`desk::scene`] says which language it is in.
    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        self.0.change(|_| ());
    }

    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        match message {
            ToPlugin::Open { .. } if host.is_hosted() => {
                self.0.open(host.remote(), true);
                app::ask(Ask::Open(self.0.clone(), host.remote()));
            }
            // What it is for is known where the page is.
            ToPlugin::Input { text } if host.is_hosted() => app::ask(Ask::Typed(text)),
            ToPlugin::Event {
                event: event @ Event::Key { .. },
            } => app::ask(Ask::Key(event)),
            // It goes on with what is on its way.
            ToPlugin::Close if host.is_hosted() => {
                app::ask(Ask::Leave(None));
                self.0.close();
            }
            // With a window of its own a `Close` comes before another `Open`: the window stays.
            ToPlugin::Open { .. } => self.0.open(host.remote(), false),
            ToPlugin::Input { text } => self.0.typed(text),
            _ => {}
        }
    }

    fn settings_open(&mut self, _: Option<RecordOutcome>, _: &[u8], host: &mut Host) {
        self.0.change(|state| state.sheet = Some(host.remote()));
    }

    fn settings(&mut self, _: &mut Host) -> Page {
        page::page(&self.0.state())
    }

    fn changed(&mut self, id: &str, value: Value, _: &mut Host) -> Result<(), String> {
        self.0.set(id, &value)
    }

    fn settings_closed(&mut self, _: &mut Host) {
        self.0.change(|state| state.sheet = None);
    }

    fn theme(&mut self, dark: bool, _: &mut Host) {
        self.0.change(|state| state.dark = Some(dark));
    }

    fn quit(&mut self, _: &mut Host) {
        // With the panel's window the end may never come: see [`app`].
        let (done, bare) = channel();
        self.0.quit();
        app::ask(Ask::End(done));
        let _ = bare.recv_timeout(DRAWN);
    }
}
