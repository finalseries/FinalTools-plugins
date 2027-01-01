//! What is of this page alone among those that are a list: its columns, its buttons and what is said below.

use gpui::prelude::*;
use gpui::{
    div, rems, AnyElement, ClickEvent, Context, Div, MouseButton, MouseDownEvent, SharedString,
    Window,
};

use super::super::controls::{switch, Region};
use super::super::icons::{self, icon};
use super::super::listed::{Beside, Column, Fate, Item, List, Pane, Words};
use super::super::view::words_of;
use super::super::{Page, Shell};
use super::{name, why_not_read, OfStartup};
use crate::processes::field::{Cell, Part, State as Lacking};
use crate::processes::search::Query;
use crate::startup::hub::{Row, Told};
use crate::startup::item::{Program, State};
use crate::startup::table::{
    beside_name, cell, notes, place_name, why_locked, Field, ALL, COLUMNS,
};
use crate::theme::{color, Palette};
use crate::words::{self, Word};

impl Column for Field {
    fn name(self) -> Word {
        self.name()
    }

    fn key(self) -> &'static str {
        self.key()
    }

    fn is_of_others(self) -> bool {
        self.is_of_others()
    }

    fn what(self) -> Option<Word> {
        self.is_claim().then_some(words::CLAIMED)
    }

    fn is_long(self) -> bool {
        self == Field::Command
    }
}

impl Pane for OfStartup {
    type Field = Field;
    type Row = Row;

    const PAGE: Page = Page::Startup;
    const KEY: &'static str = "startup";
    const LIST: &'static str = "startup";
    const SEARCH: &'static str = "startup-search";
    const FIELDS: &'static str = "startup-fields";
    const WORDS: Words = Words {
        title: words::STARTUP,
        short: words::STARTUP_SEARCH_SHORT,
        hint: words::STARTUP_SEARCH,
        count: words::STARTUP_COUNT,
        found: words::STARTUP_FOUND,
        none_found: words::STARTUP_NONE_FOUND,
        clear: words::SEARCH_CLEAR,
        gone: words::STARTUP_GONE,
        lost: words::STARTUP_LOST_GONE,
        not_chosen: words::STARTUP_NOT_CHOSEN,
        nothing_chosen: words::STARTUP_NOTHING_CHOSEN,
    };
    const COLUMNS: &'static [Field] = &COLUMNS;
    const SHOWN: &'static [Field] = &[Field::Name, Field::Source, Field::Scope, Field::State];
    const UNDER: Option<Field> = Some(Field::Path);
    const ROW: f32 = 3.25;
    const END: f32 = 3.6;
    const ALL: &'static [Field] = &ALL;
    const LINES: [&'static [Field]; 2] = [
        &[Field::Name],
        &[Field::State, Field::Scope, Field::Source, Field::Path],
    ];
    const ROOM: f32 = 40.;
    const STAYS: bool = false;
    const RETURNS: bool = false;

    fn of(shell: &Shell) -> &List<OfStartup> {
        &shell.startup.page
    }

    fn of_mut(shell: &mut Shell) -> &mut List<OfStartup> {
        &mut shell.startup.page
    }

    fn name(row: &Row) -> String {
        name(row)
    }

    fn cell(_: &Shell, row: &Row, field: Field, fate: Fate) -> Cell {
        match fate {
            Fate::Unknown(why) if field != Field::Name => vec![Part::State(why)],
            _ => cell(row, field),
        }
    }

    fn beside(_: &Shell, row: &Row, field: Field, _: Fate) -> Vec<Beside> {
        if field != Field::Name {
            return Vec::new();
        }
        let all = beside_name(row).into_iter();
        all.map(|word| Beside::Own(word.text())).collect()
    }

    fn wide(of: Div, field: Field) -> Div {
        match field {
            Field::State => of.flex_none().w(rems(6.5)),
            Field::Scope => of.flex_none().w(rems(6.)),
            Field::Source => of.flex_none().w(rems(9.)),
            _ => of.flex_1().min_w_0(),
        }
    }

    fn query(shell: &Shell, cx: &gpui::App) -> Option<Query> {
        Query::new(shell.startup.page.search.read(cx).text(), false)
    }

    fn sort(shell: &mut Shell, by: Field, falling: bool, _: &mut Context<Shell>) {
        let table = &mut shell.startup.page.table;
        table.sort(by, falling, std::time::Instant::now());
    }

    fn copy_row(shell: &mut Shell, row: &Row, _: &mut Context<Shell>) {
        shell.copy_cells::<OfStartup>(row);
    }

    fn copy_cell(shell: &mut Shell, row: &Row, field: Field, fate: Fate, cx: &mut Context<Shell>) {
        match field {
            Field::Command => shell.say(words::NOT_COPIED_STARTUP, cx),
            _ => shell.copy_one::<OfStartup>(row, field, fate),
        }
    }

    fn mark(
        shell: &Shell,
        row: &Row,
        field: Field,
        _: Fate,
        colors: Palette,
    ) -> Option<AnyElement> {
        (field == Field::Name).then(|| face(shell, row, 1.9, colors))
    }

    fn picture(shell: &Shell, row: &Row, colors: Palette) -> Option<AnyElement> {
        Some(face(shell, row, 2.75, colors))
    }

    /// For the pointer alone. The keyboard and a screen reader have the same in the menu, and in the button above.
    fn end(
        shell: &Shell,
        row: &Row,
        colors: Palette,
        cx: &mut Context<Shell>,
    ) -> Option<AnyElement> {
        let key = row.item.key.name.iter().map(|u| format!("{u:x}"));
        let key = key.collect::<Vec<_>>().join("-");
        let id = format!("startup-end-{}-{key}", row.item.key.origin.key());
        if let Some(locked) = shell.locked(row) {
            let why = why_locked(locked);
            let tip = shell.tip(move || div().child(why.clone()).into_any_element());
            let lock = icon(icons::lock, 1., color(colors.faint));
            return Some(div().id(id).tooltip(tip).child(lock).into_any_element());
        }
        shell.offers(row);
        let label = switch_word(Some(row)).text();
        let tip = shell.tip(move || div().child(label.clone()).into_any_element());
        let own = row.clone();
        let pressed = cx.listener(|_, _: &MouseDownEvent, _, cx| cx.stop_propagation());
        let does = cx.listener(move |this, _: &ClickEvent, window, cx| {
            if this.is_reached(Some(Region::Page)) {
                this.press_listed::<OfStartup>(&own.item.key, cx);
                this.switch_startup(&own, window, cx);
            }
        });
        let of = match colors.text == colors.on_chosen && !colors.contrast {
            // On the row that is chosen the ground of the switch is its own.
            true => div().rounded_full().border_1().border_color(gpui::white()),
            false => div(),
        };
        Some(
            of.id(id)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, pressed)
                .on_click(does)
                .tooltip(tip)
                .child(switch(row.item.state == State::On, shell.colors()))
                .into_any_element(),
        )
    }

    /// Only those of which nothing says that they will not be.
    fn headline(shell: &Shell) -> SharedString {
        let all = shell.startup.page.table.all();
        let (reading, wrong) = shell.startup_places();
        if all.is_empty() {
            return Self::nothing(shell).text();
        }
        let is_on = |row: &&Row| row.item.state == State::On && !row.item.is_passed;
        let is_sure = |row: &&Row| row.item.bad.is_none() && !row.is_missing();
        let count = all.iter().filter(is_on).filter(is_sure).count();
        let is_open = |row: &Row| {
            let state = row.item.state;
            matches!(
                state,
                State::Managed | State::Unsure | State::Unavailable(_)
            )
        };
        let is_all = reading.is_empty() && wrong.is_empty() && !all.iter().any(is_open);
        let word = match is_all {
            true => words::STARTUP_HEADLINE,
            false => words::STARTUP_HEADLINE_LEAST,
        };
        word.with(&[&count.to_string()])
    }

    fn remark(shell: &Shell) -> SharedString {
        match shell.can_act() {
            true => words::STARTUP_REMARK_ALL.text(),
            false => words::STARTUP_REMARK.text(),
        }
    }

    fn beside_headline(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        let button = shell.startup_settings_button("startup-settings", cx);
        vec![button.into_any_element()]
    }

    fn above(_: &Shell, _: &mut Context<Shell>) -> Vec<AnyElement> {
        Vec::new()
    }

    fn tools(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        let place = shell.startup_place_button("startup-place", cx);
        let switch = shell.switch_button("startup-switch", cx);
        vec![place.into_any_element(), switch.into_any_element()]
    }

    fn below(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        let records = shell.records_view(cx).map(IntoElement::into_any_element);
        let (reading, wrong) = shell.startup_places();
        let mut lines: Vec<(String, SharedString)> = Vec::new();
        let chosen = shell.startup.page.table.chosen_row();
        if let Some(locked) = chosen.and_then(|row| shell.locked(row)) {
            lines.push(("startup-locked".into(), why_locked(locked)));
        }
        if !reading.is_empty() {
            let all = reading.join(&words::LIST.text());
            let word = words::STARTUP_STILL_READING.with(&[&all]);
            lines.push(("startup-reading".into(), word));
        }
        for (n, wrong) in wrong.into_iter().enumerate() {
            lines.push((format!("startup-wrong-{n}"), wrong));
        }
        lines.push(("startup-what".into(), words::STARTUP_WHAT.text()));
        let line = |(id, word)| div().min_w_0().child(words_of(id, word)).into_any_element();
        records
            .into_iter()
            .chain(lines.into_iter().map(line))
            .collect()
    }

    fn nothing(shell: &Shell) -> Word {
        let (reading, wrong) = shell.startup_places();
        if !reading.is_empty() || shell.startup.places.is_empty() {
            words::LOADING
        } else if !wrong.is_empty() {
            // It is never said that there are none when that is not known (SM-EDGE-710).
            words::STARTUP_NONE_READ
        } else {
            words::STARTUP_NONE
        }
    }

    fn tags(_: &Shell, row: &Row) -> Vec<SharedString> {
        row.by_us.iter().map(|_| words::BY_US.text()).collect()
    }

    fn notes(shell: &Shell, row: &Row, fate: Fate) -> Vec<SharedString> {
        if let Fate::Unknown(why) = fate {
            return vec![why.whole()];
        }
        let locked = shell.locked(row).map(why_locked);
        let locked = locked.or_else(|| {
            // What stands in the way for now, but not that another is being switched.
            (!shell.startup.is_busy()).then(|| shell.why_not_switched(row))?
        });
        notes(row)
            .into_iter()
            .map(Word::text)
            .chain(locked)
            .collect()
    }

    fn buttons(shell: &Shell, prefix: &str, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        shell.startup_buttons(prefix, cx)
    }

    fn menu(shell: &Shell, row: &Row) -> Vec<Item> {
        let own = row.clone();
        vec![
            (
                switch_word(Some(row)).text(),
                shell.why_not_switched(row),
                Box::new(move |this, window, cx| this.switch_startup(&own, window, cx)),
            ),
            (
                words::OPEN_PLACE.text(),
                shell.why_no_startup_place(),
                Box::new(|this, _, cx| this.open_startup_place(cx)),
            ),
            (
                words::STARTUP_SETTINGS.text(),
                None,
                Box::new(|this, _, cx| this.open_startup_settings(cx)),
            ),
        ]
    }
}

impl Shell {
    fn startup_buttons(&self, prefix: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            self.switch_button(format!("{prefix}switch"), cx)
                .into_any_element(),
            self.startup_place_button(format!("{prefix}place"), cx)
                .into_any_element(),
        ]
    }

    /// The one button that changes anything here. It says what it does, or why it does nothing.
    fn switch_button(
        &self,
        id: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let row = self.chosen_in::<OfStartup>().cloned();
        let label = switch_word(row.as_ref().ok());
        let why = match &row {
            Ok(row) => {
                self.offers(row);
                self.why_not_switched(row)
            }
            Err(why) => Some(why.clone()),
        };
        let does = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| match &row
        {
            Ok(row) => this.switch_startup(row, window, cx),
            Err(why) => this.say(why.clone(), cx),
        };
        self.button_or_why(id, label.text(), why, Region::Page, cx, does)
    }

    fn startup_place_button(
        &self,
        id: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let why = self.why_no_startup_place();
        self.tool_or_why(
            id,
            words::OPEN_PLACE.text(),
            icons::folder,
            why,
            cx,
            |this, _, cx| this.open_startup_place(cx),
        )
    }

    fn startup_settings_button(
        &self,
        id: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        self.button(
            id,
            words::STARTUP_SETTINGS.text(),
            Region::Page,
            cx,
            |this, _, cx| this.open_startup_settings(cx),
        )
    }

    /// Which places are still to come, and what is wrong with the others.
    fn startup_places(&self) -> (Vec<String>, Vec<SharedString>) {
        let (mut reading, mut wrong) = (Vec::new(), Vec::new());
        for (of, shown) in &self.startup.places {
            let place = place_name(*of);
            match why_not_read(shown) {
                None => {}
                Some(Lacking::Reading) => reading.push(place),
                Some(why) => wrong.push(words::IS.with(&[&place, &why.whole()])),
            }
        }
        (reading, wrong)
    }

    /// What is wrong with the records, and what the person can do about that (SM-REQ-736, SM-EDGE-714).
    fn records_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (word, begins) = match self.startup.records.as_ref()? {
            Told::Known { has_unknown: false } => return None,
            Told::Known { has_unknown: true } => (words::RECORDS_UNKNOWN.text(), false),
            Told::Busy => (words::RECORDS_BUSY.text(), false),
            Told::Broken(will_drop) => {
                let mut text = words::RECORDS_BROKEN.text().to_string();
                if let Some(name) = will_drop {
                    text += lang::gap();
                    text += &words::WILL_DROP.with(&[name]);
                }
                (text.into(), true)
            }
        };
        let colors = self.colors();
        let begin = begins.then(|| {
            let button = self.button(
                "startup-begin",
                words::RECORDS_BEGIN.text(),
                Region::Page,
                cx,
                |this, _, cx| this.begin_records_anew(cx),
            );
            div().flex().child(button)
        });
        Some(
            div()
                .p(rems(0.6))
                .rounded(rems(0.6))
                .when(colors.contrast, |d| {
                    d.border_1().border_color(color(colors.edge))
                })
                .bg(color(colors.notice))
                .text_color(color(colors.text))
                .child(words_of("startup-records", word))
                .children(begin),
        )
    }
}

/// The icon of what it starts.
fn face(shell: &Shell, row: &Row, size: f32, colors: Palette) -> AnyElement {
    let program = match &row.item.program {
        Program::Known {
            native: Some(native),
            ..
        } => Some(native.as_slice().into()),
        _ => None,
    };
    let of = program.as_ref().map(|program| (program, &row.about));
    shell.face_of(of, size, colors)
}

/// What can be done to it. Of one whose state is not known, what would be done if it was on.
fn switch_word(row: Option<&Row>) -> Word {
    match row.map(|row| row.item.state) {
        Some(State::Off) => words::SWITCH_ON,
        _ => words::SWITCH_OFF,
    }
}
