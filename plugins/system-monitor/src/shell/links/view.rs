//! What is of the page of connections alone among those that are a list.

use std::collections::HashSet;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{div, relative, rems, AnyElement, Context, Div, SharedString, Window};
use lang::Lang;

use super::super::controls::{dot, Dot, Region};
use super::super::going::HasHost;
use super::super::listed::{fate, Beside, Column, Does, Fate, Item, List, Pane, Words};
use super::super::services::{lacking, names_of};
use super::super::view::words_of;
use super::super::{Page, Shell, LINKS_ORDER, LINKS_SORT};
use super::OfLinks;
use crate::flows::groups::{total, Name};
use crate::hosts::Host;
use crate::links::table::{cell, name_of, Field, Only, Query, ALL, COLUMNS, ORDERS};
use crate::links::{By, Link, CONNECTED, LISTENS};
use crate::performance::units::bytes_a_second;
use crate::processes::copy;
use crate::processes::field::{Cell, Part, State as Lacking};
use crate::processes::Entry;
use crate::source::Shown;
use crate::theme::Palette;
use crate::words::{self, Word};

impl Column for Field {
    fn name(self) -> Word {
        self.name()
    }

    fn key(self) -> &'static str {
        self.key()
    }

    fn is_of_others(self) -> bool {
        matches!(self, Field::Process | Field::Services)
    }

    fn is_number(self) -> bool {
        matches!(self, Field::Pid | Field::Received | Field::Sent)
    }

    fn what(self) -> Option<Word> {
        match self {
            Field::Reach => Some(words::REACH_WHAT),
            Field::Owner => Some(words::OWNER_WHAT),
            _ => None,
        }
    }
}

/// One of the ways to choose: its name among the controls, what is shown then, and how it is called. What listens or is
/// connected is always of TCP, so that no two of them together would say more than one does.
const ONLY: [(&str, Only, Word); 5] = {
    const ALL: Only = Only {
        is_udp: None,
        state: None,
    };
    const fn udp(is_udp: bool) -> Only {
        Only {
            is_udp: Some(is_udp),
            state: None,
        }
    }
    const fn state(state: u32) -> Only {
        Only {
            is_udp: None,
            state: Some(state),
        }
    }
    [
        ("all", ALL, words::LINKS_ALL),
        ("tcp", udp(false), words::LINKS_ONLY_TCP),
        ("udp", udp(true), words::LINKS_ONLY_UDP),
        ("listening", state(LISTENS), words::LINKS_ONLY_LISTENING),
        ("connected", state(CONNECTED), words::LINKS_ONLY_CONNECTED),
    ]
};

impl Pane for OfLinks {
    type Field = Field;
    type Row = Arc<Link>;

    const PAGE: Page = Page::Links;
    const KEY: &'static str = "links";
    const LIST: &'static str = "links";
    const SEARCH: &'static str = "links-search";
    const FIELDS: &'static str = "links-fields";
    const WORDS: Words = Words {
        title: words::LINKS,
        short: words::LINKS_SEARCH_SHORT,
        hint: words::LINKS_SEARCH,
        count: words::LINKS_COUNT,
        found: words::LINKS_FOUND,
        none_found: words::LINKS_NONE_FOUND,
        clear: words::SEARCH_AND_FILTER_CLEAR,
        gone: words::LINK_GONE,
        lost: words::LINK_LOST,
        not_chosen: words::LINK_NOT_CHOSEN,
        nothing_chosen: words::LINK_NOTHING_CHOSEN,
    };
    const COLUMNS: &'static [Field] = &COLUMNS;
    const SHOWN: &'static [Field] = &[
        Field::Process,
        Field::Protocol,
        Field::Remote,
        Field::Received,
        Field::Sent,
        Field::State,
    ];
    const UNDER: Option<Field> = None;
    const ROW: f32 = 2.2;
    const HEAD: Field = Field::Process;
    const ALL: &'static [Field] = &ALL;
    const LINES: [&'static [Field]; 2] = [
        &[Field::Process],
        &[
            Field::Protocol,
            Field::State,
            Field::Received,
            Field::Sent,
            Field::Remote,
        ],
    ];
    const ROOM: f32 = 56.;
    const STAYS: bool = true;
    /// Who has the same number and the same ports later is another.
    const RETURNS: bool = false;

    fn shown(shell: &Shell) -> &'static [Field] {
        match shell.links.by {
            By::Program => Self::SHOWN,
            By::Address => &[
                Field::Remote,
                Field::Process,
                Field::Protocol,
                Field::Received,
                Field::Sent,
                Field::State,
            ],
        }
    }

    fn of(shell: &Shell) -> &List<OfLinks> {
        &shell.links.page
    }

    fn of_mut(shell: &mut Shell) -> &mut List<OfLinks> {
        &mut shell.links.page
    }

    fn name(row: &Arc<Link>) -> String {
        name_of(row)
    }

    fn cell(shell: &Shell, row: &Arc<Link>, field: Field, fate: Fate) -> Cell {
        let is_of_now = matches!(
            field,
            Field::State | Field::Pid | Field::Process | Field::Services | Field::Owner
        );
        match (fate, field) {
            (Fate::Unknown(why), _) if is_of_now => vec![Part::State(why)],
            (Fate::Gone(_), Field::Services) => match shell.links.services_before(row) {
                Some(all) => shell.services_cell(row, all),
                None => vec![Part::State(Lacking::Unsure)],
            },
            (_, Field::Services) => shell.services_now(row),
            _ => cell(row, field, true),
        }
    }

    fn beside(shell: &Shell, row: &Arc<Link>, field: Field, fate: Fate) -> Vec<Beside> {
        if field != Field::Process {
            return Vec::new();
        }
        let times = (row.times > 1).then(|| times(row));
        let services = shell.links.services_known(row, fate).cloned();
        let services = services.map(Beside::Services);
        services.into_iter().chain(times.map(Beside::Own)).collect()
    }

    fn wide(of: Div, field: Field) -> Div {
        match field {
            Field::Pid => of.flex_none().w(rems(5.)),
            Field::Protocol => of.flex_none().w(rems(6.5)),
            Field::Received | Field::Sent => of.flex_none().w(rems(6.)),
            Field::State => of.flex_none().w(rems(match lang::current() {
                Lang::Zh => 7.5,
                Lang::En => 10.,
            })),
            Field::Process => of.flex_basis(relative(0.4)).flex_grow(1.).min_w_0(),
            _ => of.flex_basis(relative(0.26)).flex_grow(1.).min_w_0(),
        }
    }

    fn query(shell: &Shell, cx: &gpui::App) -> Option<Query> {
        let text = shell.links.page.search.read(cx).text();
        Query::new(text, shell.links.only)
    }

    fn filter(shell: &Shell) -> Option<String> {
        let mut all = ONLY[1..].iter();
        let (_, _, word) = all.find(|(_, only, _)| *only == shell.links.only)?;
        Some(word.text().to_string())
    }

    fn clear_filter(shell: &mut Shell) {
        shell.links.only = Only::default();
    }

    fn sort(shell: &mut Shell, by: Field, falling: bool, cx: &mut Context<Shell>) {
        let place = ORDERS.iter().position(|field| *field == by);
        let order = (LINKS_ORDER, usize::from(!falling));
        shell.show_by([order, (LINKS_SORT, place.unwrap_or_default())], cx);
    }

    /// No address is in it, and how many were left out is said (SM-REQ-838).
    fn copy_row(shell: &mut Shell, row: &Arc<Link>, _: &mut Context<Shell>) {
        let titles: Vec<Word> = COLUMNS.iter().map(|field| field.name()).collect();
        let mut addresses = 0;
        let cells = COLUMNS.iter().map(|field| match field.end(row) {
            Some((_, Some(end))) => {
                addresses += 1;
                let text = end.without_address(&words::INSTEAD_ADDRESS.text());
                vec![Part::Own(text.into())]
            }
            _ => cell(row, *field, false),
        });
        let cells: Vec<Cell> = cells.collect();
        shell.copy(move |names| {
            let mut copied = copy::table(&titles, &cells, names);
            copied.replaced += addresses;
            copied
        });
    }

    fn copy_cell(
        shell: &mut Shell,
        row: &Arc<Link>,
        field: Field,
        fate: Fate,
        cx: &mut Context<Shell>,
    ) {
        let word = match field.end(row) {
            None => return shell.copy_one::<OfLinks>(row, field, fate),
            Some((false, _)) => words::NOT_COPIED_LOCAL,
            Some((true, None)) => words::NOT_COPIED_NO_REMOTE,
            Some((true, Some(_))) => words::NOT_COPIED_REMOTE,
        };
        shell.say(word, cx);
    }

    fn short(shell: &Shell, row: &Arc<Link>, field: Field, fate: Fate) -> Cell {
        match (field, fate) {
            // Its name in English is where it is looked at closer.
            (Field::State, Fate::Here) => cell(row, field, false),
            // Why there is none is said once above, and of each for the pointer.
            (Field::Received | Field::Sent, _) if !has_speed(row) => own("\u{2014}".into()),
            // What they have in common is before it.
            (Field::Remote, _) if row.by == By::Address => {
                own(row.remote().map_or_else(String::new, |end| end.text()))
            }
            (Field::Remote, _) if row.remote().is_none() => {
                let port = row.key.local.port.to_string();
                let word = match row.listens() {
                    true => words::LINK_WAITS,
                    false => words::LINK_AT_PORT,
                };
                vec![Part::Own(word.with(&[&port]))]
            }
            (Field::Protocol, _) if row.by == By::Address => {
                let port = row.remote().map_or(0, |end| end.port);
                let kind = if row.key.is_udp { "UDP" } else { "TCP" };
                own(format!("{kind} :{port}"))
            }
            _ => Self::cell(shell, row, field, fate),
        }
    }

    fn in_lines(shell: &Shell, row: &Arc<Link>, field: Field, fate: Fate) -> Cell {
        let arrow = match field {
            Field::Received => "\u{2193} ",
            Field::Sent => "\u{2191} ",
            _ => return Self::short(shell, row, field, fate),
        };
        let mut all = own(arrow.into());
        all.extend(Self::short(shell, row, field, fate));
        all
    }

    fn is_said(row: &Arc<Link>, field: Field) -> bool {
        !matches!(field, Field::Received | Field::Sent) || has_speed(row)
    }

    /// Most of them send and get nothing at any one time.
    fn is_faint(row: &Arc<Link>, field: Field) -> bool {
        let speed = row.speed.value();
        let of = match field {
            Field::Received => speed.map(|speed| speed.received),
            Field::Sent => speed.map(|speed| speed.sent),
            _ => None,
        };
        of.is_some_and(|of| of < 1.)
    }

    fn mark(
        shell: &Shell,
        row: &Arc<Link>,
        field: Field,
        fate: Fate,
        colors: Palette,
    ) -> Option<AnyElement> {
        match field {
            Field::Process => Some(face(shell, row, 1.5, colors)),
            Field::State if fate == Fate::Here => {
                let of = match row.state {
                    Some(CONNECTED) => Dot::On,
                    Some(LISTENS) | None => Dot::Off,
                    _ => Dot::Between,
                };
                Some(dot(of, colors).into_any_element())
            }
            _ => None,
        }
    }

    fn picture(shell: &Shell, row: &Arc<Link>, colors: Palette) -> Option<AnyElement> {
        Some(face(shell, row, 2.75, colors))
    }

    fn program<'a>(shell: &'a Shell, row: &Arc<Link>) -> Option<&'a Entry> {
        let id = row.host.id()?;
        let all = &shell.links.programs.as_ref()?.all;
        all.iter().find(|entry| entry.id() == id).map(|of| &**of)
    }

    fn is_joined(above: &Arc<Link>, row: &Arc<Link>) -> bool {
        match row.by {
            By::Address => {
                let address = |of: &Arc<Link>| of.remote().map(|end| (end.address, end.zone));
                address(above) == address(row)
            }
            // Most are of the very same process, and there may be very many.
            By::Program => {
                let is_same = above.host.id().is_some() && above.host.id() == row.host.id();
                is_same || Name::of(above) == Name::of(row)
            }
        }
    }

    fn joined(all: &[&Arc<Link>]) -> Option<SharedString> {
        let count = (all.len() > 1).then(|| all.len().to_string())?;
        let speed = total(all.iter().map(|link| &***link)).filter(|speed| speed.both() > 0.);
        Some(match speed {
            Some(speed) => {
                let [received, sent] = [speed.received, speed.sent].map(bytes_a_second);
                words::LINKS_JOINED_SPEED.with(&[&count, &received, &sent])
            }
            None => words::LINKS_JOINED.with(&[&count]),
        })
    }

    /// Several processes may be of one program.
    fn headline(shell: &Shell) -> SharedString {
        let all = shell.links.page.table.all();
        if all.is_empty() {
            return Self::nothing(shell).text();
        }
        if let Some(now) = shell.links.speeds.as_ref().value() {
            let speed = now.outside();
            let [received, sent] = [speed.received, speed.sent].map(bytes_a_second);
            return words::LINKS_SPEED.with(&[&received, &sent]);
        }
        let word = match shell.links.by {
            By::Program => words::LINKS_HEADLINE,
            By::Address => words::LINKS_ADDRESSES_HEADLINE,
        };
        word.with(&[&count_of(all)])
    }

    fn remark(shell: &Shell) -> SharedString {
        let remark = words::LINKS_REMARK.text();
        let all = shell.links.page.table.all();
        if all.is_empty() || !matches!(shell.links.speeds, Shown::Value(_)) {
            return remark;
        }
        let word = match shell.links.by {
            By::Program => words::LINKS_PROGRAMS,
            By::Address => words::LINKS_ADDRESSES,
        };
        format!("{}{}{remark}", word.with(&[&count_of(all)]), lang::gap()).into()
    }

    fn beside_headline(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        shell.reader_note(cx).into_iter().collect()
    }

    fn tools(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        vec![shell.go_button::<OfLinks>("links-", false, cx)]
    }

    fn above(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        let only = ONLY.iter().map(|(key, only, word)| {
            let is = shell.links.only == *only;
            let does = move |this: &mut Shell, _: &mut Window, cx: &mut Context<Shell>| {
                this.only_links(*only, cx);
            };
            (*key, *word, is, Box::new(does) as Does)
        });
        let only = shell.only_view::<OfLinks>(words::LINKS_ONLY, only.collect(), cx);
        let by = [
            ("program", words::LINKS_BY_PROGRAM, By::Program),
            ("address", words::LINKS_BY_ADDRESS, By::Address),
        ];
        let by = by.map(|(key, word, by)| {
            let does = move |this: &mut Shell, _: &mut Window, cx: &mut Context<Shell>| {
                this.links_by(by, cx);
            };
            (key, word, shell.links.by == by, Box::new(does) as Does)
        });
        let by = shell.one_of_view::<OfLinks>("by", words::LINKS_BY, by.into(), cx);
        let mut all: Vec<AnyElement> = vec![by, only];
        all.push(shell.pause_button::<OfLinks>(Shell::pause_links, cx));
        let paused = shell.paused_in::<OfLinks>();
        all.extend(paused.map(|p| shell.band("links-paused", p).into_any_element()));
        all
    }

    fn below(shell: &Shell, _: &mut Context<Shell>) -> Vec<AnyElement> {
        let mut lines: Vec<(String, SharedString)> = Vec::new();
        for (n, (kind, shown)) in shell.links.kinds.iter().enumerate() {
            if let Shown::Unavailable(lack) = shown {
                let why = Lacking::Unavailable(*lack).whole();
                let word = words::IS.with(&[kind.name(), &why]);
                lines.push((format!("links-lack-{n}"), word));
            }
        }
        let now = shell.links.speeds.as_ref().value();
        if now.is_some_and(|now| now.is_short) {
            lines.push(("links-short".into(), words::LINKS_SHORT.text()));
        }
        lines.extend(shell.why_no_services(&shell.links.hosted).map(|word| {
            // One for all of them, and not one for each.
            ("links-services-lack".into(), word)
        }));
        let at = shell.links.page.table.row_at();
        if let Some(all) = at.and_then(|at| shell.links.services_known(&at.row, fate(at))) {
            let mut word = names_of(all);
            if all.len() > 1 {
                word += &words::BESIDE.with(&[&words::LINK_OF_SEVERAL.text()]);
            }
            lines.push(("links-services".into(), word.into()));
        }
        lines.push(("links-what".into(), words::LINKS_WHAT.text()));
        let line = |(id, word)| div().min_w_0().child(words_of(id, word)).into_any_element();
        lines.into_iter().map(line).collect()
    }

    fn nothing(shell: &Shell) -> Word {
        let kinds = &shell.links.kinds;
        let is = |of: fn(&Shown<()>) -> bool| kinds.iter().any(|(_, shown)| of(shown));
        if kinds.is_empty() || is(|shown| matches!(shown, Shown::Reading)) {
            words::LOADING
        } else if is(|shown| matches!(shown, Shown::Unavailable(_))) {
            // It is never said that there are none when that is not known (SM-EDGE-801, 802).
            words::LINKS_NONE_READ
        } else {
            words::LINKS_NONE
        }
    }

    fn tags(_: &Shell, row: &Arc<Link>) -> Vec<SharedString> {
        (row.times > 1).then(|| times(row)).into_iter().collect()
    }

    fn notes(shell: &Shell, row: &Arc<Link>, fate: Fate) -> Vec<SharedString> {
        if let Fate::Unknown(why) = fate {
            return vec![why.whole()];
        }
        let services = shell.links.services_known(row, fate);
        let is_several = services.is_some_and(|all| all.len() > 1);
        let several = is_several.then(|| words::LINK_OF_SEVERAL.text());
        several.into_iter().collect()
    }

    fn buttons(shell: &Shell, prefix: &str, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        let remote = shell.button_or_why(
            format!("{prefix}remote"),
            words::COPY_REMOTE.text(),
            shell.remote_of_closer().err(),
            Region::Page,
            cx,
            |this, _, cx| this.copy_remote(cx),
        );
        vec![
            shell.go_button::<OfLinks>(prefix, true, cx),
            remote.into_any_element(),
        ]
    }

    /// What was known of the last one is not of this one, even if it has the same ports.
    fn opened_or_closed(shell: &mut Shell) {
        shell.links.before = None;
        shell.links.note_services();
    }

    fn menu(shell: &Shell, _: &Arc<Link>) -> Vec<Item> {
        vec![(
            words::GO_TO_PROCESS.text(),
            shell.why_no_way::<OfLinks>(false),
            Box::new(|this, _, cx| this.go_to_process::<OfLinks>(false, cx)),
        )]
    }
}

impl HasHost for OfLinks {
    fn host(row: &Arc<Link>) -> &Host {
        &row.host
    }

    fn host_now(row: &Arc<Link>) -> Host {
        match row.host.id() {
            Some(id) => crate::links::host_now(&row.key, id),
            None => row.host.clone(),
        }
    }
}

/// The icon of its program.
fn face(shell: &Shell, row: &Arc<Link>, size: f32, colors: Palette) -> AnyElement {
    match OfLinks::program(shell, row) {
        Some(of) => shell.face(of, size, colors),
        None => shell.face_of(None, size, colors),
    }
}

fn own(text: String) -> Cell {
    vec![Part::Own(text.into())]
}

fn has_speed(of: &Link) -> bool {
    matches!(of.speed, Shown::Value(_))
}

/// How many programs or addresses they are of.
fn count_of(all: &[Arc<Link>]) -> String {
    let all: HashSet<Name> = all.iter().map(|link| Name::of(link)).collect();
    let all = all.iter().filter(|name| **name != Name::Nobody);
    all.count().to_string()
}

fn times(of: &Link) -> SharedString {
    words::LINK_TIMES.with(&[&of.times.to_string()])
}

impl Shell {
    /// Why no service is named beside the processes, so that nobody takes it for there being none (SM-REQ-812).
    pub(in super::super) fn why_no_services<T>(&self, of: &Shown<T>) -> Option<SharedString> {
        let why = lacking(of).filter(|why| *why != Lacking::Reading)?;
        Some(words::SERVICES_OF_LACK.with(&[&why.whole()]))
    }
}
