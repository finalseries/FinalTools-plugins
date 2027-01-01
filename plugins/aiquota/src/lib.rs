//! AI 额度, a FinalTools plug-in: how much is left of the person's plans with Claude, ChatGPT, Grok, Gemini,
//! Antigravity and OpenCode, as rings at the end of the input row.
//!
//! A person may have several accounts with one service, and a reset card, which can be used from the panel.
//!
//! It asks the services' own command-line programs, which the person has and is signed in to ([`ask`]), and never looks at
//! what they keep. OpenCode and Gemini's app have none that tells: they are asked themselves ([`net`]), with a key the
//! person typed, and as who signed in to Google's own page in the panel ([`google`]). [`hub::Hub`] knows what they said last
//! and when to ask again: when the input window comes up and what is known is old, so nothing runs while nobody looks. [`draw`] makes the rings and the panel of it,
//! and [`settings`] its page in FinalTools, where there is one: an older FinalTools has the settings in the panel.

#![cfg(windows)]
#![deny(unsafe_code)]

pub mod ask;
pub mod draw;
#[allow(unsafe_code)]
mod google;
pub mod hub;
pub mod kept;
#[allow(unsafe_code)]
mod net;
pub mod service;
mod settings;
#[doc(hidden)]
pub mod testing;
mod urge;
#[allow(unsafe_code)]
mod win;

use std::sync::Arc;

use ft_plugin_guest::core::protocol::{RecordOutcome, ToPlugin};
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::{Host, Plugin};

use hub::Hub;
use kept::Store;

#[derive(Default)]
pub struct Quota(Option<Arc<Hub>>);

impl Plugin for Quota {
    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
        let folder = host.data_dir().to_path_buf();
        let store = Store::new(folder);
        let programs = Box::new(ask::Programs::new(store.clone()));
        self.0 = Some(Hub::new(store, programs, host.remote()));
    }

    /// The rings, the panel and the settings say what they say again.
    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        if let Some(hub) = &self.0 {
            hub.language();
        }
    }

    fn shown(&mut self, _: &mut Host) {
        if let Some(hub) = &self.0 {
            hub.look(false);
        }
    }

    fn theme(&mut self, _: bool, _: &mut Host) {
        if let Some(hub) = &self.0 {
            hub.theme();
        }
    }

    fn handle(&mut self, message: ToPlugin, _: &[u8], _: &mut Host) {
        let Some(hub) = &self.0 else { return };
        match message {
            ToPlugin::Open { .. } => hub.open(),
            ToPlugin::Close => hub.close(),
            ToPlugin::Input { text } => hub.input(&text),
            ToPlugin::Event { event } => hub.event(&event),
            _ => {}
        }
    }

    fn settings_open(&mut self, _: Option<RecordOutcome>, _: &[u8], _: &mut Host) {
        if let Some(hub) = &self.0 {
            hub.settings_open();
        }
    }

    fn settings(&mut self, _: &mut Host) -> Page {
        self.0.as_ref().map_or_else(Page::new, |hub| hub.settings())
    }

    fn changed(&mut self, id: &str, value: Value, _: &mut Host) -> Result<(), String> {
        self.0.as_ref().map_or(Ok(()), |hub| hub.set(id, &value))
    }

    fn settings_closed(&mut self, _: &mut Host) {
        if let Some(hub) = &self.0 {
            hub.settings_closed();
        }
    }
}
