//! The part of the settings about what the program does without its window (09): whether it stays, that it does not start
//! with Windows by itself, and the keys that bring it up. The other process has all of it ([`crate::resident`]), and what
//! is shown here is what that says, not what was chosen last (SM-REQ-902).

#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{div, AnyElement, Context, Role, SharedString, Window};

use super::controls::{switch, Kind, Region};
use super::saying::Saying;
use super::view::words_of;
use super::{Page, Question, Shell};
use crate::between::{KeysNow, Now, ToResident, ToWindow, Tray, Way};
use crate::keys::{self, layouts, Keys, No, NotKeys, With};
use crate::settings::SHORTCUT;
use crate::system;
use crate::theme::color;
use crate::words::{self, Word};

/// The names of controls.
pub const SWITCH: &str = "background-switch";
const KEYS_SWITCH: &str = "shortcut-switch";
const FIELD: &str = "shortcut-field";
/// While the keyboard is in the field, what is pressed there is for it and nothing else.
pub const CHOOSING: &str = "Choosing Typing";

const WITHS: [Word; 3] = [
    Word::of_keys("Ctrl"),
    Word::of_keys("Alt"),
    Word::of_keys("Shift"),
];

pub struct Background {
    pub(super) way: Way,
    now: Now,
    /// The combination is being chosen, and how often that was begun.
    is_choosing: bool,
    choosings: u64,
    /// Of the list.
    with: With,
    /// What was asked of the other process, by its number, and what is to be asked when that is answered: one after the
    /// other, so that the settings follow each.
    asked: Option<(u64, Asked)>,
    next: Option<Asked>,
    count: u64,
    /// How often it was asked whether it is to stay, and what for last.
    stays_asked: (u64, bool),
    /// The word on what was done last with the keys, and with the background.
    of_keys: Saying,
    of_stay: Saying,
    /// The settings were begun anew, and FinalTools has not said yet that nothing stays.
    is_reset: bool,
    /// The keyboard is in the field, and which choosing it is for.
    pub listens: Rc<Cell<Option<u64>>>,
    /// The combination in the settings as they are kept, which the other process was told of last.
    kept: Option<Keys>,
    /// All of the program is to end, and not only the window.
    ends_all: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Asked {
    /// To be the one from now on, if it can be had.
    Chosen(Option<Keys>),
    /// Once more what was chosen earlier.
    Again(Keys),
    /// What the settings have, by nobody's doing here.
    Kept(Option<Keys>),
    /// It was taken back, or the settings were begun anew since. Whatever comes of it, they count.
    Void,
}

impl Background {
    pub fn new(way: Way, now: Now) -> Background {
        Background {
            way,
            now,
            is_choosing: false,
            choosings: 0,
            with: [false; 3],
            asked: None,
            next: None,
            count: 0,
            stays_asked: (now.heard, false),
            of_keys: Saying::default(),
            of_stay: Saying::default(),
            is_reset: false,
            listens: Rc::default(),
            // It goes by the one that is kept while there is no window.
            kept: now.keys.wanted,
            ends_all: false,
        }
    }

    /// Whether the program is to stay, as far as anybody has said.
    fn stays(&self) -> bool {
        self.now.asked.or(self.now.stays) == Some(true)
    }

    /// Whether what was pressed during that choosing is still for it. It may have been given up since, or done.
    pub fn chooses(&self, number: u64) -> bool {
        self.is_choosing && self.choosings == number
    }

    fn ask(&mut self, asked: Asked) {
        let (keys, anyway) = match asked {
            Asked::Chosen(keys) => (keys, false),
            Asked::Again(keys) => (Some(keys), true),
            Asked::Kept(keys) => (keys, true),
            Asked::Void => return,
        };
        if self.asked.is_some() {
            self.next = Some(asked);
            return;
        }
        self.count += 1;
        let number = self.count;
        self.asked = Some((number, asked));
        self.way.say(ToResident::Keys {
            number,
            keys,
            anyway,
        });
    }

    /// The person does not want what was chosen last after all, and there is no answer yet.
    fn takes_back(&mut self) {
        let is_chosen = |asked: &Asked| matches!(asked, Asked::Chosen(Some(_)));
        self.next.take_if(|next| is_chosen(next));
        if let Some((_, asked)) = self.asked.as_mut().filter(|(_, asked)| is_chosen(asked)) {
            *asked = Asked::Void;
        }
    }

    fn ask_to_stay(&mut self, on: bool) {
        self.stays_asked = (self.stays_asked.0 + 1, on);
        // Until the other process has said so itself.
        self.now.asked = Some(on);
        self.way.say(ToResident::Stay(self.stays_asked.0, on));
    }
}

impl Shell {
    pub(super) fn heard_resident(
        &mut self,
        what: ToWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match what {
            ToWindow::Show {
                number,
                to_background,
            } => {
                self.comes_forward(window);
                if to_background {
                    self.go_to_background(window, cx);
                }
                self.background.way.say(ToResident::Shown(number));
            }
            ToWindow::Now(now) => self.is_now(now),
            ToWindow::Keys(number, done) => self.keys_asked(number, done, window, cx),
            ToWindow::History(told) => self.heard_history(told, window, cx),
            ToWindow::Language(language) => {
                lang::told(&language);
                self.is_in_another_language(window, cx);
            }
            ToWindow::End => self.end_all(window, cx),
            // Both come to nobody here.
            ToWindow::Hello(_) | ToWindow::Quit => {}
        }
    }

    /// What is put together as it is drawn, or each time something is read, follows by itself. Here is what would not.
    pub(super) fn is_in_another_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.set_window_title(&super::title(self.elevated));
        for word in [
            self.done.as_mut(),
            Some(&mut self.background.of_keys),
            Some(&mut self.background.of_stay),
            Some(&mut self.performance.word),
        ] {
            word.into_iter().for_each(Saying::in_another_language);
        }
        self.history.in_another_language();
        self.processes_in_another_language(cx);
        self.overview_in_another_language(cx);
        self.info_in_another_language();
        if self.heard {
            // The same news in other words are none.
            self.told = self.notices().into_iter().map(|n| n.text).collect();
        }
        cx.notify();
    }

    pub(super) fn comes_forward(&mut self, window: &Window) {
        self.wait_again();
        if let Some(own) = system::handle(window) {
            system::bring_forward(own);
        }
    }

    /// A question that is asked stays, and so does the page behind it (SM-REQ-910).
    pub(super) fn go_to_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking.is_some() {
            return;
        }
        self.close_popup(window, cx);
        self.go(Page::Settings, window, cx);
        let controls = self.controls.get_mut();
        controls.brings();
        let at = controls.handle(SWITCH, cx);
        window.focus(&at, cx);
    }

    fn is_now(&mut self, mut now: Now) {
        let (number, on) = self.background.stays_asked;
        if now.stays.is_some() && now.heard < number {
            // What was pressed last is still on its way there.
            now.asked = Some(on);
        }
        let before = std::mem::replace(&mut self.background.now, now);
        if before.tray != now.tray {
            // It is something new when it comes again.
            self.dismissed.remove("tray");
        }
        if now.asked.is_none() && std::mem::take(&mut self.background.is_reset) {
            let word = match now.stays {
                Some(true) => words::RESET_BUT_BACKGROUND,
                _ => words::RESET_DONE,
            };
            self.is_done(word);
        }
        let was_asked = before.asked.filter(|_| now.asked.is_none());
        if was_asked.is_some_and(|on| now.stays != Some(on)) {
            self.background.of_stay = words::BACKGROUND_NOT_DONE.into();
            self.read_news(&words::BACKGROUND_NOT_DONE.text());
        } else if now.asked.is_some() || before.stays != now.stays {
            self.background.of_stay = Saying::default();
        }
    }

    /// The other process goes by the settings as they are here, whoever changed them: read later than it had them, put back,
    /// or begun anew.
    pub(super) fn sync_keys(&mut self) {
        let background = &mut self.background;
        if let Some(kept) = self.settings.on_disk(SHORTCUT).map(Keys::of_choice) {
            if std::mem::replace(&mut background.kept, kept) != kept {
                background.way.say(ToResident::Kept(kept));
            }
        }
        // What cannot be read now is not that there is none.
        if self.settings.is_locked() || background.asked.is_some() {
            return;
        }
        let kept = Keys::of_choice(self.settings.value(SHORTCUT));
        if kept != background.now.keys.wanted {
            background.ask(Asked::Kept(kept));
        }
    }

    fn keys_asked(
        &mut self,
        number: u64,
        done: Result<(), NotKeys>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let asked = self.background.asked.filter(|(n, _)| *n == number);
        let Some((_, asked)) = asked else { return };
        self.background.asked = None;
        if let Some(word) = self.keys_answered(asked, done, window, cx) {
            self.say_of_keys(word);
        }
        let KeysNow { wanted, why } = self.background.now.keys;
        // To be tried again is only what is still chosen, and cannot be used yet.
        let counts = |next: &Asked| match next {
            Asked::Again(keys) => wanted == Some(*keys) && why.is_some(),
            _ => true,
        };
        match self.background.next.take().filter(counts) {
            Some(next) => self.background.ask(next),
            None => self.sync_keys(),
        }
    }

    fn keys_answered(
        &mut self,
        asked: Asked,
        done: Result<(), NotKeys>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Saying> {
        Some(match (asked, done) {
            (Asked::Chosen(keys), Ok(())) => {
                self.background.now.keys = KeysNow {
                    wanted: keys,
                    why: None,
                };
                self.change(SHORTCUT, keys.map_or(0, Keys::choice), window, cx);
                match keys {
                    Some(keys) => {
                        self.background.is_choosing = false;
                        Saying::of(move || words::SHORTCUT_DONE.with(&[&keys.word().text()]))
                    }
                    // Whoever chooses now began after that.
                    None => words::SHORTCUT_OFF.into(),
                }
            }
            (Asked::Again(keys), Ok(())) => {
                Saying::of(move || words::SHORTCUT_USABLE.with(&[&keys.word().text()]))
            }
            (Asked::Chosen(Some(keys)), Err(why)) => {
                Saying::of(move || words::KEYS_NOT.with(&[&keys.word().text(), &why.why()]))
            }
            (Asked::Again(keys), Err(why)) => Saying::of(move || {
                words::SHORTCUT_UNUSABLE.with(&[&keys.word().text(), &why.why()])
            }),
            (Asked::Kept(keys), done) => {
                self.background.now.keys = KeysNow {
                    wanted: keys,
                    why: done.err(),
                };
                return None;
            }
            (Asked::Void, _) => {
                let kept = Keys::of_choice(self.settings.value(SHORTCUT));
                // Unless something was chosen after that.
                self.background.next.get_or_insert(Asked::Kept(kept));
                return None;
            }
            (Asked::Chosen(None), Err(_)) => return None,
        })
    }

    fn say_of_keys(&mut self, word: Saying) {
        self.read_news(&word.text());
        self.background.of_keys = word;
    }

    /// Somebody pressed it in the field, or chose it from the list.
    pub(super) fn try_keys(
        &mut self,
        with: With,
        key: u16,
        with_windows: bool,
        cx: &mut Context<Self>,
    ) {
        if self.closing || self.settings.is_locked() {
            return;
        }
        let keys = match with_windows {
            true => Err(No::Windows),
            false => Keys::of(with, key),
        };
        match keys {
            Err(no) => self.say_of_keys(Saying::of(move || {
                words::KEYS_NOT_THESE.with(&[&no.word().text()])
            })),
            Ok(keys) => {
                let why = match layouts::writes(keys) {
                    Ok(None) => None,
                    Ok(Some(what)) => Some(NotKeys::Writes(what)),
                    Err(why) => Some(why),
                };
                match why {
                    None => self.background.ask(Asked::Chosen(Some(keys))),
                    Some(why) => self.say_of_keys(Saying::of(move || {
                        words::KEYS_NOT.with(&[&keys.word().text(), &why.why()])
                    })),
                }
            }
        }
        cx.notify();
    }

    fn switch_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        self.background.of_keys = Saying::default();
        if self.background.now.keys.wanted.is_some() {
            // Nor is another one chosen any more.
            self.choose_keys(false, window, cx);
            self.background.ask(Asked::Chosen(None));
        } else {
            self.choose_keys(!self.background.is_choosing, window, cx);
        }
        cx.notify();
    }

    fn choose_keys(&mut self, is: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !is {
            self.background.takes_back();
        }
        self.background.is_choosing = is;
        self.background.choosings += u64::from(is);
        // Nothing is filled in beforehand (SM-REQ-927).
        self.background.with = [false; 3];
        self.background.of_keys = Saying::default();
        if is {
            let controls = self.controls.get_mut();
            controls.brings();
            let field = controls.handle(FIELD, cx);
            window.focus(&field, cx);
        }
        cx.notify();
    }

    fn switch_background(&mut self, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        let on = !self.background.stays();
        if std::mem::take(&mut self.background.is_reset) {
            // Whatever becomes of it now is what was pressed since.
            self.is_done(words::RESET_DONE);
        }
        self.background.of_stay = Saying::default();
        self.background.ask_to_stay(on);
        cx.notify();
    }

    /// The settings are begun anew, and were kept so. The keys are one of them. Whether that is all: if not, it is told once
    /// FinalTools has answered.
    pub(super) fn reset_background(&mut self) -> bool {
        self.background.is_choosing = false;
        self.background.of_keys = Saying::default();
        // What was chosen before is not to come back with its answer.
        self.background.next = None;
        if let Some((_, asked)) = &mut self.background.asked {
            *asked = Asked::Void;
        }
        // Turned off a moment ago it is not off before FinalTools has said so.
        let now = &self.background.now;
        self.background.is_reset = now.asked.is_some() || now.stays == Some(true);
        if self.background.stays() {
            self.background.ask_to_stay(false);
        }
        !self.background.is_reset
    }

    /// As if the window was closed, but that nothing stays (SM-REQ-911).
    fn end_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.background.ends_all = true;
        if self.asks_to_leave() {
            // It is asked already.
            return self.asks_before_the_end(window);
        }
        if self.may_close(window, cx) {
            self.close(window);
        }
    }

    pub(super) fn asks_to_leave(&self) -> bool {
        let asking = self.asking.as_ref();
        asking.is_some_and(|a| matches!(a.question, Question::Leave(_)))
    }

    /// The person is asked about what cannot be kept: nobody ends the program meanwhile.
    pub(super) fn asks_before_the_end(&mut self, window: &Window) {
        if self.background.ends_all {
            self.background.way.say(ToResident::Asks);
            self.comes_forward(window);
        }
    }

    /// They have answered.
    pub(super) fn answered_before_the_end(&mut self, goes: bool) {
        if self.background.ends_all {
            self.background.ends_all = goes;
            self.background.way.say(match goes {
                true => ToResident::Goes,
                false => ToResident::Declined,
            });
        }
    }

    pub(super) fn notice_of_background(&self) -> Option<SharedString> {
        let failed = self.background.now.tray == Tray::Failed;
        failed.then(|| words::BACKGROUND_NOTICE.text())
    }

    /// Beside the mark of an administrator (SM-REQ-924).
    pub(super) fn ends_although(&self) -> bool {
        self.elevated && self.background.stays()
    }

    /// Whether it is on, for the diagnostic information: which keys they are is not in there (SM-REQ-939).
    pub(super) fn info_of_background(&self) -> [(Word, Word); 2] {
        let on = |is| if is { words::ON } else { words::OFF };
        [
            (
                words::BACKGROUND,
                on(self.background.now.stays == Some(true)),
            ),
            (
                words::SHORTCUT,
                on(self.background.now.keys.wanted.is_some()),
            ),
        ]
    }

    /// The field hears what is pressed as long as this is so.
    pub(super) fn hears_keys(&self, window: &Window) {
        let at = self.controls.borrow().focused(window);
        let hears = self.asking.is_none() && at.is_some_and(|a| a == FIELD);
        let number = self.background.choosings;
        self.background.listens.set(hears.then_some(number));
    }

    pub(super) fn background_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = vec![
            self.stay_part(cx).into_any_element(),
            self.shortcut_part(cx).into_any_element(),
            self.autostart_part().into_any_element(),
        ];
        self.group_of("background-title", words::THREE.text(), rows)
    }

    fn stay_part(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let now = self.background.now;
        let is_on = now.stays == Some(true);
        let state = match (now.stays, now.asked, now.tray) {
            (None, ..) => words::BACKGROUND_NONE,
            (_, Some(_), _) => words::BACKGROUND_ASKED,
            (Some(false), ..) => words::OFF,
            _ if self.elevated => words::BACKGROUND_ADMINISTRATOR,
            (.., Tray::Failed) => words::BACKGROUND_FAILED,
            (.., Tray::Coming | Tray::Off) => words::BACKGROUND_COMING,
            (.., Tray::There) => words::ON,
        };
        let switch = now.stays.map(|_| {
            let is = now.asked.unwrap_or(is_on);
            self.switch(
                SWITCH,
                words::BACKGROUND,
                is,
                state.text(),
                cx,
                |this, _, cx| this.switch_background(cx),
            )
        });
        let (title, what) = (words::BACKGROUND, words::BACKGROUND_WHAT);
        self.three("background", title, what, switch)
            .child(div().text_xs().child(words_of(
                "background-now",
                words::NOW_IS.with(&[&state.text()]),
            )))
            .children(self.word_on("background-said", &self.background.of_stay))
    }

    fn autostart_part(&self) -> impl IntoElement {
        let state = words::AUTOSTART_NONE.text();
        self.three("autostart", words::AUTOSTART, words::AUTOSTART_WHAT, None)
            .child(
                div()
                    .text_xs()
                    .child(words_of("autostart-now", words::NOW_IS.with(&[&state]))),
            )
    }

    fn shortcut_part(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let KeysNow { wanted, why } = self.background.now.keys;
        let state = match (wanted, why) {
            (None, _) => words::OFF.text(),
            (Some(keys), None) => keys.word().text(),
            (Some(keys), Some(why)) => {
                words::SHORTCUT_UNUSABLE.with(&[&keys.word().text(), &why.why()])
            }
        };
        let unsaved = self.settings.is_unsaved(SHORTCUT);
        // To be read and not to be changed, as all the others are then.
        let is_locked = self.settings.is_locked();
        let switch = (!is_locked).then(|| {
            self.switch(
                KEYS_SWITCH,
                words::SHORTCUT,
                wanted.is_some(),
                state.clone(),
                cx,
                |this, window, cx| this.switch_keys(window, cx),
            )
        });
        let part = self
            .three("shortcut", words::SHORTCUT, words::SHORTCUT_WHAT, switch)
            .when(unsaved, |d| {
                let word = div().text_color(color(self.colors().danger));
                d.child(word.child(words_of("shortcut-unsaved", words::UNSAVED.text())))
            })
            .child(
                div()
                    .text_xs()
                    .child(words_of("shortcut-now", words::NOW_IS.with(&[&state]))),
            )
            .children(self.word_on("shortcut-said", &self.background.of_keys));
        if is_locked {
            return part;
        }
        let is_on = wanted.is_some() && why.is_none();
        let is_choosing = self.background.is_choosing;
        let again = wanted.filter(|_| !is_on).map(|keys| {
            self.button(
                "shortcut-retry",
                words::RETRY.text(),
                Region::Page,
                cx,
                move |this, _, cx| {
                    this.background.of_keys = Saying::default();
                    this.background.ask(Asked::Again(keys));
                    cx.notify();
                },
            )
        });
        let change = wanted.map(|_| {
            let label = match is_choosing {
                true => words::CANCEL,
                false => words::SHORTCUT_CHANGE,
            };
            self.button(
                "shortcut-change",
                label.text(),
                Region::Page,
                cx,
                move |this, window, cx| this.choose_keys(!is_choosing, window, cx),
            )
        });
        let buttons = div().flex().flex_wrap().gap_1();
        part.child(buttons.children(again).children(change))
            .when(is_choosing, |d| d.child(self.keys_part(cx)))
    }

    /// The field and the list (SM-REQ-927). Both try what is chosen at once.
    fn keys_part(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let field = self
            .pressable(
                FIELD.into(),
                Role::Button,
                words::SHORTCUT_FIELD.text(),
                Some(Region::Page),
                cx,
                |this, window, cx| {
                    let field = this.controls.get_mut().handle(FIELD, cx);
                    window.focus(&field, cx);
                },
            )
            .key_context(CHOOSING)
            .aria_description(words::SHORTCUT_FIELD_WHAT.text())
            .child(
                div()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(color(self.colors().edge))
                    .bg(color(self.colors().paper))
                    .child(words::SHORTCUT_FIELD.text()),
            );
        let withs = WITHS.iter().enumerate().map(|(n, word)| {
            let is = self.background.with[n];
            let name = format!("shortcut-with-{n}");
            self.control(
                name,
                word.text(),
                Kind::Check(is),
                Some(Region::Page),
                cx,
                move |this, _, cx| {
                    this.background.with[n] ^= true;
                    cx.notify();
                },
            )
        });
        let withs: Vec<_> = withs.collect();
        let all = keys::NAMES.iter().enumerate().map(|(n, name)| {
            let label = Word::of_keys(name).text();
            let press = move |this: &mut Shell, _: &mut Window, cx: &mut Context<Shell>| {
                this.try_keys(this.background.with, keys::key(n), false, cx)
            };
            self.button(format!("shortcut-key-{n}"), label, Region::Page, cx, press)
        });
        let all: Vec<_> = all.collect();
        let group = |name: &'static str, word: Word, of: Vec<gpui::Stateful<gpui::Div>>| {
            div()
                .id(name)
                .role(Role::Group)
                .aria_label(word.text())
                .flex()
                .flex_col()
                .gap_1()
                .child(div().child(word.text()))
                .child(div().flex().flex_wrap().gap_1().children(of))
        };
        div()
            .id("shortcut-choosing")
            .role(Role::Group)
            .aria_label(words::SHORTCUT_ANOTHER.text())
            .flex()
            .flex_col()
            .gap_2()
            .child(self.faint("shortcut-how", words::SHORTCUT_HOW.text()))
            .child(div().flex().child(field))
            .child(self.faint("shortcut-field-what", words::SHORTCUT_FIELD_WHAT.text()))
            .child(words_of("shortcut-list", words::SHORTCUT_LIST.text()))
            .child(group("shortcut-withs", words::SHORTCUT_WITH, withs))
            .child(group("shortcut-keys", words::SHORTCUT_KEY, all))
    }

    fn switch(
        &self,
        name: &'static str,
        label: Word,
        is: bool,
        state: SharedString,
        cx: &mut Context<Self>,
        does: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> AnyElement {
        let region = Some(Region::Page);
        self.pressable(name.into(), Role::CheckBox, label.text(), region, cx, does)
            .aria_toggled(is.into())
            .aria_description(words::NOW_IS.with(&[&state]))
            .child(switch(is, self.colors()))
            .into_any_element()
    }

    fn three(
        &self,
        name: &'static str,
        title: Word,
        what: Word,
        control: Option<AnyElement>,
    ) -> gpui::Stateful<gpui::Div> {
        let title = title.text();
        let about = div().child(title.clone());
        div()
            .id(name)
            .role(Role::Group)
            .aria_label(title)
            .aria_description(what.text())
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .child(self.sides(about, what.text(), control))
    }

    fn word_on(&self, name: &'static str, said: &Saying) -> Option<AnyElement> {
        let is = !said.is_empty();
        is.then(|| div().child(words_of(name, said.text())).into_any_element())
    }
}
