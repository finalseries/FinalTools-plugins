//! LocalSend 互传, a FinalTools plug-in: files and text to and from the devices of the local network that speak the
//! LocalSend protocol, without a server in between.
//!
//! The process stays with FinalTools, since a file may come at any time. [`hub::Hub`] is all it knows and does; [`server`]
//! answers the other devices, [`client`] asks them, and [`find`] hears which there are. In FinalTools the person sees
//! [`panel`]. All else is in windows ([`window`]), which are a process of their own that [`front`] starts when there is
//! something to be seen and ends when there is not: what draws them is many times larger than all of this. [`desk`] is what
//! they show and do.

#![cfg(windows)]
#![deny(unsafe_code)]

pub mod client;
pub mod desk;
pub mod desktop;
pub mod find;
pub mod front;
pub mod http;
pub mod hub;
pub mod names;
pub mod panel;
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

use std::sync::Arc;

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::{Host, Plugin};

use hub::{Hub, Listen};
use settings::Store;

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
    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        match message {
            ToPlugin::Open { .. } => {
                let dark = host.dark();
                self.0.change(|state| state.dark = Some(dark));
                self.0.open(host.remote());
            }
            ToPlugin::Close => self.0.close(),
            ToPlugin::Input { text } => self.0.typed(text),
            ToPlugin::Event { event } => self.0.event(event),
            _ => {}
        }
    }

    fn theme(&mut self, dark: bool, _: &mut Host) {
        self.0.change(|state| state.dark = Some(dark));
    }

    fn quit(&mut self, _: &mut Host) {
        self.0.quit();
    }
}
