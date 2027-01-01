//! The temperature of the processor, as far as the window has to do with it: that it is offered once, the row in the
//! settings by which it is put into place or taken away, and what became of that (SPEC-ADAPTATIONS.md C19).

use gpui::prelude::*;
use gpui::{AnyElement, Context, Window};

use super::controls::Region;
use super::view::words_of;
use super::{Letter, Question, Shell};
use crate::heat::ask::{self, Outcome, Verb};
use crate::heat::client;
use crate::performance::units::degrees;
use crate::processes::field::why;
use crate::settings::HEAT_ASKED;
use crate::source::Shown;
use crate::system;
use crate::words::{self, Word};

#[derive(Default)]
pub(super) struct Heat {
    /// It is being done, or the person is being asked by Windows.
    working: Option<Verb>,
}

/// Why it was not done, for the person. None when it was.
pub(super) fn why_not(of: Outcome) -> Option<Word> {
    Some(match of {
        Outcome::Done | Outcome::NeedsRestart => return None,
        Outcome::Refused => words::HEAT_REFUSED,
        Outcome::NotAdministrator => words::HEAT_NOT_ADMINISTRATOR,
        Outcome::Files => words::HEAT_FILES,
        Outcome::Driver => words::HEAT_DRIVER,
        Outcome::Service => words::HEAT_SERVICE,
        Outcome::Busy => words::HEAT_BUSY,
        Outcome::KeptDriver => words::HEAT_KEPT_DRIVER,
        Outcome::Unsure => words::HEAT_UNSURE,
        Outcome::NotRestored => words::HEAT_NOT_RESTORED,
        Outcome::NotRestoredRestart => words::HEAT_NOT_RESTORED_RESTART,
        Outcome::BackAtRestart => words::HEAT_BACK_AT_RESTART,
        Outcome::Unknown => words::LACK_UNKNOWN,
    })
}

fn said(verb: Verb, outcome: Outcome) -> gpui::SharedString {
    let failed = match verb {
        Verb::Install => words::HEAT_NOT_INSTALLED,
        Verb::Remove => words::HEAT_NOT_REMOVED,
    };
    match (why_not(outcome), verb) {
        (Some(why), _) => failed.with(&[&why.text()]),
        (None, _) if outcome == Outcome::NeedsRestart => words::HEAT_RESTART.text(),
        (None, Verb::Install) => words::HEAT_INSTALLED.text(),
        (None, Verb::Remove) => words::HEAT_REMOVED.text(),
    }
}

impl Shell {
    /// It listens as long as the window can be seen ([`Shell::heat_seen`]), and no longer than this process is there, which ends
    /// as the window is closed. What may stay in the background then is another one, which never listens (`src/resident.rs`).
    pub(super) fn heat_opened(&self) {
        // What the tests of the window find is not to depend on the computer they run on.
        if cfg!(test) {
            return;
        }
        let mail = self.mail.clone();
        client::start(move || mail.send(Letter::Heat));
    }

    /// Nobody sees it of a window that is minimized: then the service has nobody who listens, and ends.
    pub(super) fn heat_seen(&self) {
        client::listens(!self.minimized);
    }

    /// Once, when it is of use here and is not there, and only to somebody who can see it. Whoever has answered is not
    /// asked again: it is in the settings.
    pub(super) fn offer_heat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = !self.settings.is_locked() && self.settings.value(HEAT_ASKED) == 0;
        let is_free = self.asking.is_none() && !self.closing && !self.minimized;
        let is_wanted = is_open && is_free && self.heat.working.is_none();
        // The tests are not to be stopped by it.
        #[cfg(feature = "trial")]
        let is_wanted = is_wanted && crate::trial::wants("heat-offer");
        if is_wanted && client::is_there() == Some(false) && client::is_possible() {
            self.ask(Question::Heat, window, cx);
        }
    }

    /// Whatever the answer was.
    pub(super) fn heat_answered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change(HEAT_ASKED, 1, window, cx);
    }

    pub(super) fn have_heat(&mut self, verb: Verb, window: &mut Window, cx: &mut Context<Self>) {
        if self.heat.working.is_some() || self.closing {
            return;
        }
        self.heat.working = Some(verb);
        let owner = system::handle(window).map(|own| own.0 as isize);
        let mail = self.mail.clone();
        std::thread::spawn(move || {
            // The service has to end for both, and this window is not to begin it again meanwhile.
            client::pause();
            let outcome = ask::have(verb, owner);
            client::look_again();
            mail.send(Letter::HeatDone(verb, outcome));
        });
        cx.notify();
    }

    pub(super) fn heat_done(&mut self, verb: Verb, outcome: Outcome) {
        self.heat.working = None;
        self.is_done(said(verb, outcome));
    }

    pub(super) fn heat_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let is = client::is_there();
        let can = client::is_possible();
        let now = match (self.heat.working, is) {
            (Some(Verb::Install), _) => words::HEAT_INSTALLING.text(),
            (Some(Verb::Remove), _) => words::HEAT_REMOVING.text(),
            (None, None) => words::LOADING.text(),
            (None, Some(false)) if !can => words::HEAT_IMPOSSIBLE.text(),
            (None, Some(false)) => words::HEAT_MISSING.text(),
            (None, Some(true)) => match client::now() {
                Shown::Value(now) => words::HEAT_IS.with(&[&degrees(now)]),
                Shown::Reading => words::HEAT_IS_THERE.text(),
                Shown::Unavailable(lack) => words::HEAT_SILENT.with(&[&why(lack).text()]),
            },
        };
        // What is there can be taken away, also where it is of no use.
        let verb = match is {
            _ if self.heat.working.is_some() => None,
            Some(true) => Some((Verb::Remove, words::HEAT_REMOVE)),
            Some(false) if can => Some((Verb::Install, words::HEAT_INSTALL)),
            _ => None,
        };
        let button = verb.map(|(verb, word)| {
            let does = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                this.have_heat(verb, window, cx)
            };
            self.button("heat", word.text(), Region::Page, cx, does)
                .into_any_element()
        });
        self.row_of(
            "heat-title",
            words::HEAT,
            words::HEAT_WHAT.text(),
            vec![words_of("heat-now", now)],
            button,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Outcome; 14] = [
        Outcome::Done,
        Outcome::NeedsRestart,
        Outcome::Refused,
        Outcome::NotAdministrator,
        Outcome::Files,
        Outcome::Driver,
        Outcome::Service,
        Outcome::Busy,
        Outcome::KeptDriver,
        Outcome::Unsure,
        Outcome::NotRestored,
        Outcome::NotRestoredRestart,
        Outcome::BackAtRestart,
        Outcome::Unknown,
    ];

    #[test]
    fn only_what_was_done_is_said_to_be() {
        for verb in [Verb::Install, Verb::Remove] {
            let good = [
                words::HEAT_INSTALLED,
                words::HEAT_REMOVED,
                words::HEAT_RESTART,
            ];
            for outcome in ALL {
                let said = said(verb, outcome);
                let is_good = good.iter().any(|w| w.text() == said);
                assert_eq!(is_good, outcome.is_good(), "{outcome:?}: {said}");
            }
        }
    }
}
