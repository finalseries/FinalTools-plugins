//! The service and the driver, as far as the window has to do with them: that the person is told once what they are for and
//! agrees or not, the rows in the settings by which they are put into place or taken away, and what became of that
//! (SPEC-ADAPTATIONS.md C19, C20).

use gpui::prelude::*;
use gpui::{div, rems, AnyElement, Context, FontWeight, Role, SharedString, Window};

use super::controls::{switch, Region};
use super::icons::{self, icon};
use super::saying::Saying;
use super::view::{badge_of, words_of};
use super::{Letter, Page, Question, Shell};
use crate::heat::ask::{self, Outcome, Verb};
use crate::heat::client::{self, Driver};
use crate::heat::setup;
use crate::performance::units::degrees;
use crate::processes::field::why;
use crate::settings::{ADMINISTRATOR, READER_ASKED};
use crate::source::{Lack, Shown};
use crate::system;
use crate::theme::color;
use crate::words::{self, Word};

#[derive(Default)]
pub(super) struct Heat {
    /// It is being done, or the person is being asked by Windows.
    working: Option<Verb>,
    /// That is so that the service comes, whatever else does.
    opens: bool,
}

/// Why it was not done, for the person, as a sentence without its stop. None when it was.
pub(super) fn why_not(of: Outcome) -> Option<SharedString> {
    let word = match of {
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
        Outcome::Unknown => return Some(words::sentence(&words::LACK_UNKNOWN.text()).into()),
    };
    Some(word.with(&[&setup::listed_as()]))
}

/// What comes after the person agrees.
pub(super) fn once(is_there: bool) -> Word {
    match is_there {
        true => words::READER_THERE,
        false => words::READER_ONCE,
    }
}

/// `opens`: it was so that the service comes.
fn said(verb: Verb, opens: bool, outcome: Outcome) -> Saying {
    Saying::of(move || text_of(verb, opens, outcome))
}

fn text_of(verb: Verb, opens: bool, outcome: Outcome) -> SharedString {
    let failed = match verb {
        _ if opens => words::READER_NOT,
        Verb::Install => words::HEAT_NOT_INSTALLED,
        Verb::Reader => words::READER_NOT,
        Verb::Remove => words::READER_NOT_REMOVED,
        Verb::RemoveDriver => words::HEAT_NOT_REMOVED,
    };
    match (why_not(outcome), verb) {
        (Some(why), _) => failed.with(&[&why]),
        (None, _) if outcome == Outcome::NeedsRestart => words::HEAT_RESTART.text(),
        (None, _) if opens => words::READER_INSTALLED.text(),
        (None, Verb::Install) => words::HEAT_INSTALLED.text(),
        (None, Verb::Reader) => words::READER_INSTALLED.text(),
        (None, Verb::Remove) => words::READER_REMOVED.text(),
        (None, Verb::RemoveDriver) => words::HEAT_REMOVED.text(),
    }
}

impl Shell {
    pub(super) fn is_reading_as_administrator(&self) -> bool {
        self.settings.value(ADMINISTRATOR) == 0
    }

    /// The same, and there is what does it. None as long as that is not known.
    pub(super) fn has_reader(&self) -> Option<bool> {
        match self.is_reading_as_administrator() {
            true => client::is_there(),
            false => Some(false),
        }
    }

    /// It listens as long as the window can be seen ([`Shell::heat_seen`]), and no longer than this process is there, which ends
    /// as the window is closed. What may stay in the background then is another one, which never listens (`src/resident.rs`).
    pub(super) fn heat_opened(&mut self) {
        // What the tests of the window find is not to depend on the computer they run on.
        if cfg!(test) {
            return;
        }
        self.sync_reader();
        let mail = self.mail.clone();
        client::start(move || mail.send(Letter::Heat));
    }

    /// Nobody sees it of a window that is minimized: then the service has nobody who listens, and ends.
    pub(super) fn heat_seen(&self) {
        client::listens(!self.minimized);
    }

    /// What is listened to is what the settings say.
    pub(super) fn sync_reader(&mut self) {
        if cfg!(test) {
            return;
        }
        let is_off = !self.is_reading_as_administrator();
        client::set_off(is_off);
        if is_off {
            self.links.speeds = Shown::Unavailable(Lack::Administrator);
        }
        self.begin_or_end_served();
    }

    /// Once for each person, and only to somebody who can see it: where there is no service, or an older one, it is to be put
    /// there; where another account has done that, this one is told all the same. Whoever has answered is not asked again: it
    /// is in the settings.
    pub(super) fn offer_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = !self.settings.is_locked() && self.settings.value(READER_ASKED) == 0;
        let is_free = self.asking.is_none() && !self.closing && !self.minimized;
        let is_wanted = is_open && is_free && self.heat.working.is_none();
        // The tests are not to be stopped by it.
        #[cfg(feature = "trial")]
        let is_wanted = is_wanted && crate::trial::wants("heat-offer");
        if !is_wanted || !self.is_reading_as_administrator() {
            return;
        }
        if let Some(is_there) = self.has_reader() {
            self.ask_for_reader(is_there, window, cx);
        }
    }

    fn ask_for_reader(&mut self, is_there: bool, window: &mut Window, cx: &mut Context<Self>) {
        let heat = (!is_there && client::is_possible()).then_some(true);
        self.ask(Question::Reader { heat, is_there }, window, cx);
    }

    /// Whoever does not want it, here or when Windows asks, goes on without (C20).
    pub(super) fn reader_refused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change(READER_ASKED, 1, window, cx);
        self.change(ADMINISTRATOR, 1, window, cx);
        self.is_done(words::READER_LATER_SAID);
    }

    pub(super) fn reader_agreed(
        &mut self,
        with_heat: bool,
        is_there: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_of_now = client::is_of_now();
        // It has gone meanwhile. What was agreed to was that Windows asks nothing, so that is asked first.
        if is_there && !is_of_now {
            return self.ask_for_reader(false, window, cx);
        }
        self.change(READER_ASKED, 1, window, cx);
        // Nothing is to be put there, and Windows has nothing to ask.
        if is_of_now {
            return self.is_done(words::READER_INSTALLED);
        }
        let verb = match with_heat {
            true => Verb::Install,
            false => Verb::Reader,
        };
        self.open_reader(verb, window, cx);
    }

    fn open_reader(&mut self, verb: Verb, window: &mut Window, cx: &mut Context<Self>) {
        self.have_heat(verb, window, cx);
        self.heat.opens = self.heat.working.is_some();
    }

    fn switch_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.heat.working.is_some() {
            return;
        }
        let is_on = self.is_reading_as_administrator();
        // Without the service it says that it is on, and is not.
        if self.has_reader() == Some(false) {
            if !is_on {
                self.change(ADMINISTRATOR, 0, window, cx);
            }
            if client::is_of_now() {
                return self.is_done(words::READER_INSTALLED);
            }
            return self.open_reader(Verb::Reader, window, cx);
        }
        self.change(ADMINISTRATOR, 1, window, cx);
        self.is_done(words::READER_OFF_SAID);
    }

    fn have_heat(&mut self, verb: Verb, window: &mut Window, cx: &mut Context<Self>) {
        if self.heat.working.is_some() || self.closing {
            return;
        }
        self.heat.working = Some(verb);
        let owner = system::handle(window).map(|own| own.0 as isize);
        let mail = self.mail.clone();
        std::thread::spawn(move || {
            // The service has to end for all of them, and this window is not to begin it again meanwhile.
            client::pause();
            let outcome = ask::have(verb, owner);
            client::look_again();
            mail.send(Letter::HeatDone(verb, outcome));
        });
        cx.notify();
    }

    pub(super) fn heat_done(
        &mut self,
        verb: Verb,
        outcome: Outcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.heat.working = None;
        let opens = std::mem::take(&mut self.heat.opens);
        if opens && !outcome.is_good() || verb == Verb::Remove && outcome.is_good() {
            self.change(ADMINISTRATOR, 1, window, cx);
        }
        self.is_done(said(verb, opens, outcome));
    }

    pub(super) fn reader_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_on = self.is_reading_as_administrator();
        // With nobody listening it is not known from that.
        let is_there = match is_on {
            true => client::is_there(),
            false => (!cfg!(test)).then(client::is_in_place),
        };
        // It does nothing for this window, and can be taken away all the same.
        let is_older = !cfg!(test) && is_there == Some(false) && client::is_in_place();
        let now = match (self.heat.working, is_on, is_there) {
            (Some(Verb::Reader), ..) => words::READER_INSTALLING,
            (Some(Verb::Install), ..) if self.heat.opens => words::READER_INSTALLING,
            (Some(Verb::Remove), ..) => words::READER_REMOVING,
            (_, true, None) => words::LOADING,
            (_, true, Some(true)) => words::READER_IS_ON,
            (_, true, Some(false)) if is_older => words::READER_OLDER,
            (_, true, Some(false)) => words::READER_MISSING,
            (_, false, Some(true)) => words::READER_IS_OFF_THERE,
            (_, false, _) => words::READER_IS_OFF,
        };
        let is_free = self.heat.working.is_none() && !self.settings.is_locked();
        let is_used = is_on && is_there != Some(false);
        let control = is_free.then(|| {
            let remove = (is_there == Some(true) || is_older).then(|| {
                let does = |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                    this.have_heat(Verb::Remove, window, cx)
                };
                let label = words::READER_REMOVE.text();
                self.button("reader-remove", label, Region::Page, cx, does)
            });
            let does = |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                this.switch_reader(window, cx)
            };
            let (region, name) = (Some(Region::Page), words::READER.text());
            let switch = self
                .pressable("reader".into(), Role::CheckBox, name, region, cx, does)
                .aria_toggled(is_used.into())
                .aria_description(words::NOW_IS.with(&[&now.text()]))
                .child(switch(is_used, self.colors()));
            let both = div().flex().flex_wrap().items_center().gap_2();
            both.children(remove).child(switch).into_any_element()
        });
        self.row_of(
            "reader-title",
            words::READER,
            words::READER_WHAT.text(),
            vec![words_of("reader-now", now.text())],
            control,
        )
    }

    pub(super) fn heat_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let has_reader = self.has_reader();
        let can = client::is_possible();
        let driver = client::driver();
        let now = match (self.heat.working, has_reader) {
            (Some(Verb::Install), _) => words::HEAT_INSTALLING.text(),
            (Some(Verb::RemoveDriver), _) => words::HEAT_REMOVING.text(),
            _ if !can && driver != Some(Driver::Own) => words::HEAT_IMPOSSIBLE.text(),
            (_, None) => words::LOADING.text(),
            (_, Some(false)) => words::HEAT_NEEDS_READER.text(),
            (_, Some(true)) if driver == Some(Driver::Missing) => words::HEAT_MISSING.text(),
            (_, Some(true)) => match client::now() {
                Shown::Value(now) => words::HEAT_IS.with(&[&degrees(now)]),
                Shown::Reading => words::HEAT_IS_THERE.text(),
                Shown::Unavailable(lack) => words::HEAT_SILENT.with(&[&why(lack).text()]),
            },
        };
        // What is there can be taken away, also where it is of no use.
        let verb = match (driver, has_reader) {
            _ if self.heat.working.is_some() => None,
            (Some(Driver::Own), _) => Some((Verb::RemoveDriver, words::HEAT_REMOVE)),
            (Some(Driver::Missing), Some(true)) if can => {
                Some((Verb::Install, words::HEAT_INSTALL))
            }
            _ => None,
        };
        let button = verb.map(|(verb, word)| {
            let does = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                this.have_heat(verb, window, cx)
            };
            self.button("heat", word.text(), Region::Page, cx, does)
                .into_any_element()
        });
        let of_others = (driver == Some(Driver::OfOthers)).then_some(words::HEAT_OF_OTHERS);
        let of_others = of_others.map(|word| words_of("heat-of-others", word.text()));
        self.row_of(
            "heat-title",
            words::HEAT,
            words::HEAT_WHAT.text(),
            [words_of("heat-now", now)]
                .into_iter()
                .chain(of_others)
                .collect(),
            button,
        )
    }

    /// What the service is for, one below the other. The last can be left out.
    pub(super) fn reader_lines(
        &self,
        with_heat: Option<bool>,
        is_there: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let faint = color(self.colors().faint);
        let line = |badge: gpui::Div, name: Word, what: Word| {
            let what = div().text_xs().text_color(faint).child(what.text());
            let of = div().font_weight(FontWeight::SEMIBOLD).child(name.text());
            let words = div().flex_1().min_w_0().child(of).child(what);
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(badge)
                .child(words)
        };
        let lock = badge_of(icons::shield, (0xa9adb8, 0x6b707d), 2.);
        let mut all = vec![
            line(
                super::view::tile(Page::Processes, 2.),
                words::READER_ALL,
                words::READER_ALL_WHAT,
            ),
            line(
                super::view::tile(Page::Links, 2.),
                words::READER_LINKS,
                words::READER_LINKS_WHAT,
            ),
            line(lock, words::READER_ONLY, words::READER_ONLY_WHAT),
        ];
        all.extend(with_heat.map(|is| {
            let does = |this: &mut Shell, _: &mut Window, cx: &mut Context<Shell>| {
                if let Some(asking) = &mut this.asking {
                    if let Question::Reader { heat: Some(is), .. } = &mut asking.question {
                        *is = !*is;
                    }
                }
                cx.notify();
            };
            let (region, name) = (Some(Region::Question), words::HEAT.text());
            let switch = self
                .pressable("reader-heat".into(), Role::CheckBox, name, region, cx, does)
                .aria_toggled(is.into())
                .aria_description(words::READER_HEAT_WHAT.text())
                .child(switch(is, self.colors()));
            let badge = super::view::tile(Page::Performance, 2.);
            line(badge, words::HEAT, words::READER_HEAT_WHAT).child(switch)
        }));
        let once = div()
            .text_xs()
            .text_color(faint)
            .child(words_of("reader-once", once(is_there).text()));
        div()
            .pt_2()
            .flex()
            .flex_col()
            .gap_3()
            .children(all)
            .child(once)
            .into_any_element()
    }

    /// At the name of the window, as long as it is so.
    pub(super) fn reader_badge(&self) -> Option<AnyElement> {
        let colors = self.colors();
        (self.has_reader() == Some(true)).then(|| {
            div()
                .id("reader-badge")
                .role(Role::Label)
                .aria_label(words::READER_BADGE.text())
                .aria_description(words::READER_BADGE_WHAT.text())
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .px(rems(0.45))
                .py(rems(0.1))
                .rounded_full()
                .bg(color(colors.fill))
                .when(colors.contrast, |d| {
                    d.border_1().border_color(color(colors.edge))
                })
                .text_xs()
                .text_color(color(colors.faint))
                .child(icon(icons::shield, 0.8, color(colors.faint)))
                .child(words::READER_BADGE.text())
                .into_any_element()
        })
    }

    /// On the page of connections, where the most is missing without it.
    pub(super) fn reader_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let is_shown = self.has_reader() == Some(false)
            && self.heat.working.is_none()
            && !self.settings.is_locked();
        is_shown.then(|| {
            let does = |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                this.switch_reader(window, cx)
            };
            let label = words::READER_TURN_ON.text();
            let open = self.button("reader-open", label, Region::Page, cx, does);
            let colors = self.colors();
            self.ground()
                .pl(rems(0.9))
                .pr(rems(0.4))
                .py(rems(0.35))
                .flex()
                .items_center()
                .gap_2()
                .child(icon(icons::shield, 1.1, color(colors.faint)).flex_none())
                .child(words_of("reader-note", words::READER_NOTE.text()))
                .child(open)
                .into_any_element()
        })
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
        let good = [
            words::HEAT_INSTALLED,
            words::HEAT_REMOVED,
            words::HEAT_RESTART,
            words::READER_INSTALLED,
            words::READER_REMOVED,
        ];
        let all = [
            (Verb::Install, false),
            (Verb::Install, true),
            (Verb::Reader, true),
            (Verb::Remove, false),
            (Verb::RemoveDriver, false),
        ];
        for (verb, opens) in all {
            for outcome in ALL {
                let said = text_of(verb, opens, outcome);
                let is_good = good.iter().any(|w| w.text() == said);
                assert_eq!(is_good, outcome.is_good(), "{outcome:?}: {said}");
            }
        }
    }
}
