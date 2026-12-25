//! LocalSend 互传, a FinalTools plug-in: files and text to and from the devices of the local network that speak the
//! LocalSend protocol, without a server in between.
//!
//! The process stays with FinalTools, since a file may come at any time. [`hub::Hub`] is all it knows and does; [`server`]
//! answers the other devices, [`client`] asks them, [`find`] hears which there are, and [`panel`] is what the person sees.

#![cfg(windows)]
#![deny(unsafe_code)]

pub mod client;
pub mod desktop;
pub mod find;
pub mod http;
pub mod hub;
pub mod names;
pub mod panel;
pub mod proto;
pub mod server;
pub mod settings;
#[doc(hidden)]
pub mod testing;
#[cfg(test)]
mod tests;
pub mod tls;
#[allow(unsafe_code)]
mod win;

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
        let desktop = Box::new(win::Windows);
        let store = Store::new(folder);
        let only_here = store.settings().is_some_and(|s| s.only_here);
        let listen = if only_here {
            Listen::HERE
        } else {
            Listen::default()
        };
        LocalSend(Hub::new(store, desktop, listen))
    }
}

impl Plugin for LocalSend {
    fn handle(&mut self, message: ToPlugin, _: &[u8], host: &mut Host) {
        match message {
            ToPlugin::Open { .. } => self.0.open(host.remote()),
            ToPlugin::Close => {
                self.0.rename();
                self.0.close();
            }
            ToPlugin::Input { text } => self.0.typed(text),
            ToPlugin::Event { event } => self.0.event(event),
            _ => {}
        }
    }

    fn quit(&mut self, _: &mut Host) {
        self.0.quit();
    }
}
