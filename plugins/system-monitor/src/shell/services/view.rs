//! What is of the page of services alone among those that are a list, and the names of services beside those of processes.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    div, rems, AnyElement, ClickEvent, Context, Div, MouseButton, MouseDownEvent, Role,
    SharedString, Window,
};

use super::super::controls::{dot, together, Dot, Kind, Region};
use super::super::going::HasHost;
use super::super::icons;
use super::super::listed::{Beside, Column, Does, Fate, Item, List, Pane, Words};
use super::super::processes::Pause;
use super::super::values::whole_of;
use super::super::view::words_of;
use super::super::{Letter, Page, Shell, SERVICES_ORDER, SERVICES_SORT};
use super::{is_to_stop, lacking, OfServices};
use crate::processes::field::{Cell, Part, State as Lacking};
use crate::services::hub::Row;
use crate::services::table::{cell, has_trigger, name_of, state, Field, Only, Query, ALL, COLUMNS};
use crate::services::{Is, Service};
use crate::source::Shown;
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

    fn is_number(self) -> bool {
        self == Field::Pid
    }

    fn what(self) -> Option<Word> {
        match self {
            Field::Trigger => Some(words::TRIGGER_WHAT),
            _ => self.is_claim().then_some(words::CLAIMED),
        }
    }

    fn is_long(self) -> bool {
        matches!(self, Field::Command | Field::About)
    }
}

const ONLY: [(&str, Only, Word); 3] = [
    ("all", Only::All, words::SERVICES_ALL),
    ("running", Only::Running, words::SERVICES_ONLY_RUNNING),
    ("stopped", Only::Stopped, words::SERVICES_ONLY_STOPPED),
];

impl Pane for OfServices {
    type Field = Field;
    type Row = Row;

    const PAGE: Page = Page::Services;
    const KEY: &'static str = "services";
    const LIST: &'static str = "services";
    const SEARCH: &'static str = "services-search";
    const FIELDS: &'static str = "services-fields";
    const WORDS: Words = Words {
        title: words::SERVICES,
        short: words::SERVICES_SEARCH_SHORT,
        hint: words::SERVICES_SEARCH,
        count: words::SERVICES_COUNT,
        found: words::SERVICES_FOUND,
        none_found: words::SERVICES_NONE_FOUND,
        clear: words::SEARCH_AND_FILTER_CLEAR,
        gone: words::SERVICE_GONE,
        lost: words::SERVICE_LOST,
        not_chosen: words::SERVICE_NOT_CHOSEN,
        nothing_chosen: words::SERVICE_NOTHING_CHOSEN,
    };
    const COLUMNS: &'static [Field] = &COLUMNS;
    const SHOWN: &'static [Field] = &[
        Field::Display,
        Field::Process,
        Field::Pid,
        Field::Start,
        Field::State,
    ];
    const UNDER: Option<Field> = Some(Field::Name);
    const ROW: f32 = 3.;
    const ALL: &'static [Field] = &ALL;
    const LINES: [&'static [Field]; 2] = [
        &[Field::Display],
        &[
            Field::State,
            Field::Start,
            Field::Pid,
            Field::Process,
            Field::Name,
        ],
    ];
    const ROOM: f32 = 48.;
    const STAYS: bool = true;
    const RETURNS: bool = true;

    fn of(shell: &Shell) -> &List<OfServices> {
        &shell.services.page
    }

    fn of_mut(shell: &mut Shell) -> &mut List<OfServices> {
        &mut shell.services.page
    }

    fn name(row: &Row) -> String {
        name_of(&row.of).within()
    }

    fn cell(shell: &Shell, row: &Row, field: Field, fate: Fate) -> Cell {
        // Of one that is not in the list any more only its names are left (SM-EDGE-806).
        let is_name = matches!(field, Field::Display | Field::Name);
        match fate {
            Fate::Gone(_) if !is_name => vec![Part::State(Lacking::Removed)],
            Fate::Unknown(why) if !is_name => vec![Part::State(why)],
            _ => cell(row, field, Some(&shell.services.about)),
        }
    }

    fn beside(_: &Shell, row: &Row, field: Field, fate: Fate) -> Vec<Beside> {
        let is_marked = fate == Fate::Here && field == Field::Start && has_trigger(row);
        let mark = is_marked.then(|| Beside::Own(words::HAS_TRIGGER.text()));
        mark.into_iter().collect()
    }

    fn wide(of: Div, field: Field) -> Div {
        match field {
            Field::State => of.flex_none().w(rems(6.)),
            Field::Start => of.flex_none().w(rems(12.)),
            Field::Pid => of.flex_none().w(rems(6.)),
            Field::Process => of.flex_none().w(rems(10.)),
            _ => of.flex_1().min_w_0(),
        }
    }

    fn query(shell: &Shell, cx: &gpui::App) -> Option<Query> {
        let text = shell.services.page.search.read(cx).text();
        Query::new(text, shell.services.only)
    }

    fn filter(shell: &Shell) -> Option<String> {
        let mut all = ONLY[1..].iter();
        let (_, _, word) = all.find(|(_, only, _)| *only == shell.services.only)?;
        Some(word.text().to_string())
    }

    fn clear_filter(shell: &mut Shell) {
        shell.services.only = Only::All;
    }

    fn sort(shell: &mut Shell, by: Field, falling: bool, cx: &mut Context<Shell>) {
        let place = COLUMNS.iter().position(|field| *field == by);
        let order = (SERVICES_ORDER, usize::from(!falling));
        shell.show_by([order, (SERVICES_SORT, place.unwrap_or_default())], cx);
    }

    fn copy_row(shell: &mut Shell, row: &Row, _: &mut Context<Shell>) {
        shell.copy_cells::<OfServices>(row);
    }

    fn copy_cell(shell: &mut Shell, row: &Row, field: Field, fate: Fate, cx: &mut Context<Shell>) {
        match field.is_private() {
            true => {
                let word = words::NOT_COPIED_SERVICE.with(&[&field.name().text()]);
                shell.say(word, cx);
            }
            false => shell.copy_one::<OfServices>(row, field, fate),
        }
    }

    /// Not where it stands above the rest: there its state is among the values.
    /// Nor of one that is gone, or of which it is not known.
    fn mark(_: &Shell, row: &Row, field: Field, fate: Fate, colors: Palette) -> Option<AnyElement> {
        let of = match row.of.is {
            Is::Running => Dot::On,
            Is::Stopped => Dot::Off,
            _ => Dot::Between,
        };
        (field == Field::Display && fate == Fate::Here).then(|| dot(of, colors).into_any_element())
    }

    fn end_room(shell: &Shell) -> f32 {
        match shell.can_act() {
            true => 5.2,
            false => 0.,
        }
    }

    /// For the pointer alone. The keyboard and a screen reader have the same in the menu, and in the button above.
    fn end(
        shell: &Shell,
        row: &Row,
        colors: Palette,
        cx: &mut Context<Shell>,
    ) -> Option<AnyElement> {
        if !shell.can_act() {
            return None;
        }
        let why = shell.why_not_acted(row);
        let id = format!("services-end-{}", row.of.name.shown());
        let own = row.clone();
        let pressed = cx.listener(|_, _: &MouseDownEvent, _, cx| cx.stop_propagation());
        let does = cx.listener(move |this, _: &ClickEvent, window, cx| {
            if this.is_reached(Some(Region::Page)) {
                this.press_listed::<OfServices>(&own.of.key, cx);
                this.act_on_service(&own, window, cx);
            }
        });
        let is_off = why.is_some();
        let text = color(colors.text).opacity(if is_off { 0.45 } else { 1. });
        let face = div()
            .flex()
            .items_center()
            .gap(rems(0.25))
            .px(rems(0.55))
            .py(rems(0.2))
            .rounded_full()
            .text_xs()
            .text_color(text)
            .map(|d| match colors.contrast {
                true => d.border_1().border_color(color(colors.edge)),
                false => d.bg(color(colors.fill)),
            })
            .when(is_off && colors.contrast, |d| d.border_dashed())
            .child(icons::icon(icons::shield, 0.85, text))
            .child(act_word(row).text());
        let tip = why.map(|why| shell.tip(move || div().child(why.clone()).into_any_element()));
        let button = div()
            .id(SharedString::from(id))
            .when(!is_off, |d| d.cursor_pointer())
            .on_mouse_down(MouseButton::Left, pressed)
            .on_click(does)
            .when_some(tip, |d, tip| d.tooltip(tip))
            .child(face);
        Some(button.into_any_element())
    }

    fn headline(shell: &Shell) -> SharedString {
        let all = shell.services.page.table.all();
        if all.is_empty() {
            return Self::nothing(shell).text();
        }
        let count = all.iter().filter(|row| row.of.is == Is::Running).count();
        words::SERVICES_HEADLINE.with(&[&count.to_string()])
    }

    fn remark(shell: &Shell) -> SharedString {
        match shell.can_act() {
            true => words::SERVICES_ASKS.text(),
            false => words::SERVICES_REMARK.text(),
        }
    }

    fn tools(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        shell.service_buttons("services-", false, cx)
    }

    fn above(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        let only = ONLY.iter().map(|(key, only, word)| {
            let is = shell.services.only == *only;
            let does = move |this: &mut Shell, _: &mut Window, cx: &mut Context<Shell>| {
                this.only_services(*only, cx);
            };
            (*key, *word, is, Box::new(does) as Does)
        });
        let only = shell.only_view::<OfServices>(words::SERVICES_ONLY, only.collect(), cx);
        let mut all: Vec<AnyElement> = vec![only];
        all.push(shell.pause_button::<OfServices>(Shell::pause_services, cx));
        let paused = shell.paused_in::<OfServices>();
        all.extend(paused.map(|p| shell.band("services-paused", p).into_any_element()));
        all
    }

    fn below(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        let services = &shell.services;
        let mut lines: Vec<(&'static str, SharedString)> = Vec::new();
        let unavailable = |of: &Shown<()>| lacking(of).filter(|why| *why != Lacking::Reading);
        // What is written of them cannot be read without the list, and that was said then.
        if let Some(why) = unavailable(&services.states) {
            let word = words::SERVICES_LACK.with(&[&why.whole()]);
            lines.push(("services-lack", word));
        } else if let Some(why) = unavailable(&services.configs) {
            let word = words::SERVICE_CONFIGS_LACK.with(&[&why.whole()]);
            lines.push(("services-configs-lack", word));
        }
        lines.push(("services-what", words::SERVICES_WHAT.text()));
        let line = |(id, word)| div().min_w_0().child(words_of(id, word)).into_any_element();
        let refused = (services.refused > 0 && !shell.elevated).then(|| {
            let word = words::SERVICES_REFUSED.with(&[&services.refused.to_string()]);
            let why = shell.button(
                "services-refused-why",
                words::REFUSED_WHY.text(),
                Region::Page,
                cx,
                |this, window, cx| this.go(Page::About, window, cx),
            );
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .child(words_of("services-refused", word))
                .child(why)
                .into_any_element()
        });
        refused
            .into_iter()
            .chain(lines.into_iter().map(line))
            .collect()
    }

    fn nothing(shell: &Shell) -> Word {
        match shell.services.states {
            Shown::Reading => words::LOADING,
            // It is never said that there are none when that is not known (SM-EDGE-801).
            Shown::Unavailable(_) => words::SERVICES_NONE_READ,
            Shown::Value(()) => words::SERVICES_NONE,
        }
    }

    fn tags(_: &Shell, _: &Row) -> Vec<SharedString> {
        Vec::new()
    }

    fn notes(_: &Shell, row: &Row, fate: Fate) -> Vec<SharedString> {
        let why = match fate {
            Fate::Here => row.of.host.doubt(),
            Fate::Unknown(why) => Some(why.whole()),
            Fate::Gone(_) => None,
        };
        why.into_iter().collect()
    }

    fn buttons(shell: &Shell, prefix: &str, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        shell.service_buttons(prefix, true, cx)
    }

    fn menu(shell: &Shell, row: &Row) -> Vec<Item> {
        let own = row.clone();
        vec![
            (
                act_word(row).text(),
                shell.why_not_acted(row),
                Box::new(move |this, window, cx| this.act_on_service(&own, window, cx)),
            ),
            (
                words::GO_TO_PROCESS.text(),
                shell.why_no_way::<OfServices>(false),
                Box::new(|this, _, cx| this.go_to_process::<OfServices>(false, cx)),
            ),
            (
                words::OPEN_PLACE.text(),
                shell.file_of_service(false).err(),
                Box::new(|this, _, cx| this.open_place_of_service(false, cx)),
            ),
        ]
    }

    fn looked(shell: &Shell) {
        shell.mail.send(Letter::Services);
    }
}

impl HasHost for OfServices {
    fn host(row: &Row) -> &crate::hosts::Host {
        &row.of.host
    }

    fn host_now(row: &Row) -> crate::hosts::Host {
        crate::services::host_now(&row.of.key)
    }
}

impl Shell {
    fn service_buttons(
        &self,
        prefix: &str,
        is_closer: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let go = self.go_button::<OfServices>(prefix, is_closer, cx);
        let place = self.tool_or_why(
            format!("{prefix}place"),
            words::OPEN_PLACE.text(),
            icons::folder,
            self.file_of_service(is_closer).err(),
            cx,
            move |this, _, cx| this.open_place_of_service(is_closer, cx),
        );
        // Of one that is gone its name is all there is.
        let row = self.meant_in::<OfServices>(is_closer).cloned();
        let why = match &row {
            Ok(row) => self.why_not_acted(row),
            Err(why) => Some(why.clone()),
        };
        let label = row.as_ref().map_or(words::SERVICE_STOP, act_word).text();
        let does = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| match &row
        {
            Ok(row) => this.act_on_service(row, window, cx),
            Err(why) => this.say(why.clone(), cx),
        };
        let id = format!("{prefix}act");
        let act = self.button_or_why(id, label, why, Region::Page, cx, does);
        vec![go, place.into_any_element(), act.into_any_element()]
    }

    /// Which of them are shown.
    pub(in super::super) fn only_view<P: Pane>(
        &self,
        name: Word,
        all: Vec<(&'static str, Word, bool, Does)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.one_of_view::<P>("only", name, all, cx)
    }

    /// One of several, of which there is always one.
    pub(in super::super) fn one_of_view<P: Pane>(
        &self,
        of: &str,
        name: Word,
        all: Vec<(&'static str, Word, bool, Does)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = all.len();
        let all = all.into_iter().enumerate();
        let all = all.map(|(n, (key, word, is, does))| {
            let id = format!("{}-{of}-{key}", P::KEY);
            let (kind, region) = (Kind::Choice(is), Some(Region::Page));
            self.control(id, word.text(), kind, region, cx, does)
                .aria_position_in_set(n)
        });
        together(self.colors())
            .id(SharedString::from(format!("{}-{of}", P::KEY)))
            .role(Role::RadioGroup)
            .aria_label(name.text())
            .aria_size_of_set(count)
            .children(all.collect::<Vec<_>>())
            .into_any_element()
    }

    /// Rests, or goes on.
    pub(in super::super) fn pause_button<P: Pane>(
        &self,
        does: fn(&mut Shell, &mut Window, &mut Context<Shell>),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let word = match P::of(self).pause == Pause::Yes {
            true => words::GO_ON,
            false => words::PAUSE,
        };
        let id = format!("{}-pause", P::KEY);
        let is_paused = P::of(self).pause == Pause::Yes;
        let picture = if is_paused { icons::play } else { icons::pause };
        self.tool(id, word.text(), picture, is_paused, cx, does)
            .into_any_element()
    }

    /// Which services run in the process beside it: the one there is, or how many, and all of them for the pointer (SM-REQ-810).
    pub(in super::super) fn services_tag(
        &self,
        id: String,
        all: &Arc<Vec<Arc<Service>>>,
        colors: Palette,
    ) -> AnyElement {
        let word = match &all[..] {
            [one] => self.in_line(&vec![Part::Outside(name_of(one).clone())], true, colors),
            many => {
                let count = words::SERVICES_OF.with(&[&many.len().to_string()]);
                vec![div().flex_none().child(count).into_any_element()]
            }
        };
        let (all, own) = (all.clone(), self.colors());
        div()
            .id(id)
            .min_w_0()
            .flex()
            // The name of the process says more, and gives way later.
            .flex_shrink(4.)
            .items_center()
            .overflow_hidden()
            .px(rems(0.4))
            .rounded_full()
            .map(|d| match colors.contrast {
                true => d.border_1().border_color(color(colors.edge)),
                false => d.bg(color(colors.fill)),
            })
            .text_color(color(colors.faint))
            .text_xs()
            .children(word)
            // There may be a hundred, so the pointer can go there and scroll them (SM-EDGE-811).
            .hoverable_tooltip(self.tip(move || {
                let lines = all.iter().map(|of| {
                    let parts = parts_of(of).into_iter().map(|part| match part {
                        Part::Outside(of) => whole_of(&of, own).into_any_element(),
                        Part::Own(text) => div().child(text).into_any_element(),
                        _ => div().into_any_element(),
                    });
                    div().flex().flex_wrap().children(parts.collect::<Vec<_>>())
                });
                div()
                    .id("services-tip")
                    .occlude()
                    .max_h(rems(18.))
                    .overflow_y_scroll()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(words::SERVICES_OF_PROCESS.text()),
                    )
                    .children(lines.collect::<Vec<_>>())
                    .into_any_element()
            }))
            .into_any_element()
    }
}

fn act_word(row: &Row) -> Word {
    match is_to_stop(row) {
        true => words::SERVICE_STOP,
        false => words::SERVICE_START_IT,
    }
}

/// One service of a process: how it is called, by which name Windows knows it, and its state (SM-REQ-811).
pub fn parts_of(of: &Service) -> Cell {
    let state = match state(of.is) {
        Ok(word) => word.text(),
        Err(_) => words::UNAVAILABLE.text(),
    };
    vec![
        Part::Outside(name_of(of).clone()),
        Part::Own(words::SERVICE_NAME_IS.text()),
        Part::Outside(of.name.as_ref().clone()),
        Part::Own(words::SERVICE_STATE_IS.with(&[&state])),
    ]
}
