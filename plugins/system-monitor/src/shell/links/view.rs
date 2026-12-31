//! What is of the page of connections alone among those that are a list.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{div, relative, rems, AnyElement, Context, Div, SharedString, Window};

use super::super::controls::{Kind as Of, Region};
use super::super::going::HasHost;
use super::super::listed::{fate, Beside, Column, Fate, Item, List, Pane, Words};
use super::super::services::{lacking, names_of};
use super::super::view::words_of;
use super::super::{Page, Shell, LINKS_ORDER, LINKS_SORT};
use super::OfLinks;
use crate::hosts::Host;
use crate::links::table::{cell, name_of, Field, Only, Query, ALL, COLUMNS};
use crate::links::{Link, CONNECTED, LISTENS};
use crate::processes::copy;
use crate::processes::field::{Cell, Part, State as Lacking};
use crate::source::Shown;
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
        self == Field::Pid
    }

    fn what(self) -> Option<Word> {
        match self {
            Field::Reach => Some(words::REACH_WHAT),
            Field::Owner => Some(words::OWNER_WHAT),
            _ => None,
        }
    }
}

/// One condition: its name among the controls, what it is with the others that stay, and how it is called.
type Condition = (&'static str, fn(Only) -> Only, fn(Only) -> bool, Word);

const TCP: Option<bool> = Some(false);
const UDP: Option<bool> = Some(true);

fn either<T: PartialEq>(now: Option<T>, of: Option<T>) -> Option<T> {
    match now == of {
        true => None,
        false => of,
    }
}

/// Of the first two only one can be so, and of the last two.
const ONLY: [Condition; 4] = [
    (
        "tcp",
        |only| Only {
            is_udp: either(only.is_udp, TCP),
            ..only
        },
        |only| only.is_udp == TCP,
        words::LINKS_ONLY_TCP,
    ),
    (
        "udp",
        |only| Only {
            is_udp: either(only.is_udp, UDP),
            ..only
        },
        |only| only.is_udp == UDP,
        words::LINKS_ONLY_UDP,
    ),
    (
        "listening",
        |only| Only {
            state: either(only.state, Some(LISTENS)),
            ..only
        },
        |only| only.state == Some(LISTENS),
        words::LINKS_ONLY_LISTENING,
    ),
    (
        "connected",
        |only| Only {
            state: either(only.state, Some(CONNECTED)),
            ..only
        },
        |only| only.state == Some(CONNECTED),
        words::LINKS_ONLY_CONNECTED,
    ),
];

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
    const ALL: &'static [Field] = &ALL;
    const LINES: [&'static [Field]; 2] = [
        &[Field::Process],
        &[
            Field::Pid,
            Field::Protocol,
            Field::State,
            Field::Local,
            Field::Remote,
        ],
    ];
    const ROOM: f32 = 60.;
    const STAYS: bool = true;
    /// Who has the same number and the same ports later is another.
    const RETURNS: bool = false;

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
            Field::Pid => of.flex_none().w(rems(6.5)),
            Field::Protocol => of.flex_none().w(rems(5.5)),
            Field::State => of.flex_none().w(rems(11.)),
            Field::Process => of.flex_basis(relative(0.36)).flex_grow(1.).min_w_0(),
            _ => of.flex_basis(relative(0.28)).flex_grow(1.).min_w_0(),
        }
    }

    fn query(shell: &Shell, cx: &gpui::App) -> Option<Query> {
        let text = shell.links.page.search.read(cx).text();
        Query::new(text, shell.links.only)
    }

    fn filter(shell: &Shell) -> Option<String> {
        let all = ONLY.iter().filter(|(_, _, is, _)| is(shell.links.only));
        let all: Vec<_> = all.map(|(.., word)| word.text().to_string()).collect();
        (!all.is_empty()).then(|| all.join(&words::LIST.text()))
    }

    fn clear_filter(shell: &mut Shell) {
        shell.links.only = Only::default();
    }

    fn sort(shell: &mut Shell, by: Field, falling: bool, cx: &mut Context<Shell>) {
        let place = COLUMNS.iter().position(|field| *field == by);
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
        shell.say(word.text(), cx);
    }

    fn above(shell: &Shell, cx: &mut Context<Shell>) -> Vec<AnyElement> {
        let mut all: Vec<AnyElement> = Vec::new();
        for (key, to, is, word) in ONLY {
            let only = shell.links.only;
            let kind = Of::Check(is(only));
            let does = move |this: &mut Shell, _: &mut Window, cx: &mut Context<Shell>| {
                let only = to(this.links.only);
                this.only_links(only, cx);
            };
            let id = format!("links-only-{key}");
            let region = Some(Region::Page);
            let check = shell.control(id, word.text(), kind, region, cx, does);
            all.push(check.into_any_element());
        }
        all.push(shell.go_button::<OfLinks>("links-", false, cx));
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
