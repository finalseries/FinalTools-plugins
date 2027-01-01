//! 发链接, the FinalTools plug-in: files become a link that anybody can download them by. They are sent with the person's
//! FinalTools account to yohaneowo.com, which FinalTools lends the plug-in a pass for (`"account": "send"` in the manifest);
//! the sign-in itself never comes here.
//!
//! [`hub`] is what there is and what happens to it, [`panel`] how it is shown, [`job`] what goes next of a send, [`site`] what
//! is asked of the site, [`net`] how, [`files`] what the person hands over, [`kept`] what is on the disk until a send is
//! through, [`desktop`] what Windows is asked for.
#![cfg(windows)]
#![deny(unsafe_code)]

mod desktop;
mod files;
mod hub;
mod job;
#[allow(unsafe_code)]
mod kept;
#[allow(unsafe_code)]
mod net;
mod panel;
mod site;

use std::path::PathBuf;
use std::sync::Arc;

use ft_plugin_guest::core::protocol::ToPlugin;
use ft_plugin_guest::core::ui::Event;
use ft_plugin_guest::{Host, Plugin};

use hub::{Hub, State};
use site::Site;

pub struct SendLink {
    hub: Arc<Hub>,
}

impl Default for SendLink {
    fn default() -> SendLink {
        SendLink::with(Site::at(home()), Arc::new(desktop::Windows))
    }
}

/// The site; in a debug build another one, such as the one its developers try things on.
fn home() -> String {
    let other = std::env::var("FT_SEND_SITE");
    let other = other.ok().filter(|_| cfg!(debug_assertions));
    other.unwrap_or_else(|| site::HOME.into())
}

impl SendLink {
    fn with(site: Site, desktop: Arc<dyn desktop::Desktop>) -> SendLink {
        let nowhere = Host::default().remote();
        SendLink {
            hub: Arc::new(Hub::new(site, desktop, nowhere)),
        }
    }

    fn event(&self, state: &mut State, event: Event) {
        let hub = &self.hub;
        match event {
            Event::Entered { text } if text.trim().is_empty() => hub.main(state),
            Event::Submitted { .. } => hub.main(state),
            Event::Dropped { files, .. } => {
                let paths: Vec<PathBuf> = files
                    .into_iter()
                    .filter_map(|f| f.path)
                    .map(PathBuf::from)
                    .collect();
                hub.take(paths);
            }
            Event::Clicked { id } => {
                let sure = id == "stop";
                match id.as_str() {
                    "main" => hub.main(state),
                    "choose" => hub.choose(state),
                    "call-off" => hub.call_off(state),
                    "another" => hub.another(state),
                    "next-off" => state.next.clear(),
                    "all" => state.all = true,
                    "back" => state.all = false,
                    _ => {}
                }
                (state.sure, state.deleting) = (sure, None);
            }
            Event::Changed { id, value } if id == "password" => {
                // As long as the site takes.
                state.password = value.chars().take(100).collect();
            }
            Event::Chosen { id, option } => {
                let Ok(n) = option.parse() else { return };
                match id.as_str() {
                    "days" => state.days = n,
                    "max" => state.max = (n > 0).then_some(n),
                    "done-days" => {
                        let Some(done) = &state.done else { return };
                        let id = done.id.clone();
                        hub.keep(state, id, n);
                    }
                    _ => {}
                }
                // What was chosen is on the panel only once it is so.
                state.redraw();
            }
            Event::RowButton { list, row, button } if list == "names" && button == "drop" => {
                if let Some(at) = row.parse().ok().filter(|i| *i < state.files.len()) {
                    state.files.remove(at);
                    (state.said, state.room) = (None, false);
                }
            }
            Event::RowClicked { list, row } if list == "kept" => {
                state.deleting = None;
                hub.copy(state, &row);
            }
            Event::RowButton { list, row, button } if list == "kept" => {
                state.deleting = None;
                match button.as_str() {
                    "copy" => hub.copy(state, &row),
                    "longer" => {
                        let days = state.limits().max_days;
                        hub.keep(state, row, days);
                    }
                    "ask" => state.deleting = Some(row),
                    "delete" => hub.remove(state, row),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

impl Plugin for SendLink {
    fn started(&mut self, host: &mut Host) {
        lang::told(&host.language());
        self.hub.started(host.remote(), host.data_dir().into());
    }

    fn handle(&mut self, message: ToPlugin, payload: &[u8], host: &mut Host) {
        let hub = &self.hub;
        match message {
            ToPlugin::Open { account, .. } => hub.opened(host.remote(), account),
            ToPlugin::Close => hub.closed(),
            ToPlugin::Event { event } => hub.change(|state| self.event(state, event)),
            ToPlugin::Account { account } => hub.change(|state| hub.account(state, Some(account))),
            ToPlugin::Pass { request, outcome } => {
                hub.change(|state| hub.passed(state, request, outcome, payload));
            }
            _ => {}
        }
    }

    /// What is open is drawn again, and the ring in the launcher with it.
    fn language(&mut self, language: &str, _: &mut Host) {
        lang::told(language);
        self.hub.change(|_| ());
    }

    fn quit(&mut self, _: &mut Host) {
        self.hub.quit();
    }
}

#[cfg(test)]
mod tests;
