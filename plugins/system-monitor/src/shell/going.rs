//! From a service or a connection to its process, and from a process to one of its services (SM-REQ-811, 815). Whose process
//! it is may have changed since the row was drawn, so that is looked at anew first; and the page that is gone to may have
//! nothing to show yet, so what is to be chosen there waits for the next list.

use std::time::Instant;

use gpui::{Context, SharedString, Window};

use super::listed::Pane;
use super::processes::Pause;
use super::saying::Saying;
use super::services::{lacking, OfServices};
use super::{Letter, Page, Shell};
use crate::hosts::{Doubt, Host};
use crate::metrics::identity::Identity;
use crate::services::Key;
use crate::words::{self, Word};

#[derive(Default)]
pub struct Going {
    /// Which of the times it was asked for is being looked at.
    checking: Option<u64>,
    count: u64,
    /// To be chosen in the first list that is not older than this.
    process: Option<(Identity, Instant)>,
    service: Option<Key>,
}

#[cfg(test)]
impl Going {
    /// As if it was asked for just now. The number of that time.
    pub fn expects(&mut self) -> u64 {
        self.count += 1;
        self.checking = Some(self.count);
        self.count
    }
}

/// A page whose rows are each of a process.
pub trait HasHost: Pane<Row: Send> {
    fn host(row: &Self::Row) -> &Host;
    /// The same as it is now, which takes a moment.
    fn host_now(row: &Self::Row) -> Host;
}

/// Whether it is the process that was shown there.
pub(super) fn is_same(shown: &Identity, now: &Host) -> Result<(), Word> {
    match now {
        Host::Of(id, _) if id.is(shown) => Ok(()),
        Host::Of(..) | Host::NotRunning | Host::None => Err(words::PROCESS_NOT_ITS),
        Host::Unsure(_, Doubt::Gone | Doubt::Later | Doubt::Another) => {
            Err(words::PROCESS_NOT_SAME)
        }
        Host::Unsure(_, Doubt::Changing | Doubt::Unread) => Err(words::PROCESS_NOT_SURE),
    }
}

impl Shell {
    /// Whoever has gone somewhere else is not taken away from there.
    pub(super) fn went_elsewhere(&mut self) {
        if self.going.checking.take().is_some() {
            // Nothing is looked at any more, so the page that is left does not say so.
            for word in [&mut self.services.page.word, &mut self.links.page.word] {
                if word.text() == words::GOING_TO_PROCESS.text() {
                    *word = Saying::default();
                }
            }
        }
        self.going.process = None;
        self.going.service = None;
    }

    /// Why nobody can go to its process.
    pub(super) fn why_no_way<P: HasHost>(&self, is_closer: bool) -> Option<SharedString> {
        match self.meant_in::<P>(is_closer) {
            Ok(row) => {
                let why = P::host(row).why_not()?;
                Some(words::GO_TO_PROCESS_NOT.with(&[&why]))
            }
            Err(why) => Some(why),
        }
    }

    pub(super) fn go_button<P: HasHost>(
        &self,
        prefix: &str,
        is_closer: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        use gpui::IntoElement;
        self.tool_or_why(
            format!("{prefix}process"),
            words::GO_TO_PROCESS.text(),
            super::icons::go,
            self.why_no_way::<P>(is_closer),
            cx,
            move |this, _, cx| this.go_to_process::<P>(is_closer, cx),
        )
        .into_any_element()
    }

    pub(super) fn go_to_process<P: HasHost>(&mut self, is_closer: bool, cx: &mut Context<Self>) {
        if let Some(why) = self.why_no_way::<P>(is_closer) {
            return self.say(why, cx);
        }
        let Ok(row) = self.meant_in::<P>(is_closer).cloned() else {
            return;
        };
        let Some(id) = P::host(&row).id().copied() else {
            return;
        };
        self.going.count += 1;
        let number = self.going.count;
        self.going.checking = Some(number);
        P::of_mut(self).word = words::GOING_TO_PROCESS.into();
        let mail = self.mail.clone();
        std::thread::spawn(move || {
            #[cfg(feature = "trial")]
            crate::trial::links::before_going();
            let result = is_same(&id, &P::host_now(&row)).map(|()| id);
            mail.send(Letter::Checked(number, result));
        });
        cx.notify();
    }

    pub(super) fn checked(
        &mut self,
        number: u64,
        result: Result<Identity, Word>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.going.checking != Some(number) {
            return;
        }
        self.going.checking = None;
        let id = match result {
            Ok(id) => id,
            Err(word) => return self.say(word, cx),
        };
        self.say_nothing(cx);
        let since = Instant::now();
        self.go(Page::Processes, window, cx);
        self.forget_search(cx);
        if self.processes.pause == Pause::Yes {
            if !self.choose_process(&id, window, cx) {
                self.say(words::PROCESS_NOT_LISTED, cx);
            }
        } else {
            self.going.process = Some((id, since));
            self.arrive(window, cx);
        }
    }

    /// Goes to the page of services, where that one is chosen (SM-REQ-811).
    pub(super) fn go_to_service(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Page::Services, window, cx);
        if self.services.page.pause == Pause::Yes {
            if !self.choose_listed::<OfServices>(&key, window, cx) {
                self.say(words::SERVICE_NOT_LISTED, cx);
            }
        } else {
            self.going.service = Some(key);
            self.arrive(window, cx);
        }
    }

    /// Chooses what was gone to as soon as there is a list, or says why not.
    pub(super) fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, since)) = self.going.process {
            if let Some(why) = self.processes.why_none() {
                self.going.process = None;
                let word = move || words::GO_TO_PROCESS_NOT.with(&[&why.whole()]);
                self.say(Saying::of(word), cx);
            } else if self.processes.has_since(since) {
                self.going.process = None;
                if !self.choose_process(&id, window, cx) {
                    self.say(words::PROCESS_NOT_THERE, cx);
                }
            }
        }
        let is_there = lacking(&self.services.states);
        if is_there == Some(crate::processes::field::State::Reading) {
            return;
        }
        if let Some(key) = self.going.service.take() {
            let is_chosen = self.choose_listed::<OfServices>(&key, window, cx);
            match is_there {
                Some(why) => {
                    let word = move || words::GO_TO_SERVICE_NOT.with(&[&why.whole()]);
                    self.say(Saying::of(word), cx)
                }
                None if !is_chosen => self.say(words::SERVICE_NOT_THERE, cx),
                None => {}
            }
        }
    }

    /// What was waited for on this page has come, and is not said any more.
    fn say_nothing(&mut self, cx: &mut Context<Self>) {
        super::listed::on_pane!(self.page, P => P::of_mut(self).word = Saying::default(), _ => {});
        cx.notify();
    }
}
