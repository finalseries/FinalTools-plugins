//! The panel: the pages with what is typed in them, and nothing else until it is asked for. Who opens a history wants one page
//! back, and most often one word brings it: the room is the list's. It comes right after the input box, so that one press of
//! Down is in it. Which browser and which time the pages are from is chosen under it, once the person wants to (筛选).

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Arc;

use ft_plugin_guest::core::protocol::{Level, PictureId};
use ft_plugin_guest::core::ui::{
    Action, Event, Kind, ListRow, Node, Picture, RowButton, TextStyle, Tree, MAX_SELECT,
};
use ft_plugin_guest::Remote;
use lang::{tr, trf, Text};
use shown_pictures::Pictures;

use crate::browsers::{Source, BROWSERS};
use crate::icons::{places, site, Icon, Look, Places, Wanted};
use crate::pages::{shown, Candidates, Hit, Pages};

/// Pages at once. Who does not find it among them types another word, as one more row says.
const MAX_ROWS: usize = 200;
/// Characters of a title or an address: more than a row has room for.
const MAX_TEXT: usize = 200;
/// Characters of an address in a notice, which is one line.
const MAX_SAID: usize = 60;
/// What was read longer ago than this, in seconds, is read again when the person types.
const OLD: i64 = 30;
const DAY: i64 = 86_400;
/// Pages have their times in parts of a second this small.
const MICROS: i64 = 1_000_000;

/// A moment where the person is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Local {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
}

impl Local {
    fn date(&self) -> (u16, u16, u16) {
        (self.year, self.month, self.day)
    }
}

/// What the panel needs of the computer. Times are in seconds since 1970.
pub trait Desktop: Send {
    /// Opens a page in the person's default browser.
    fn open(&self, url: &str) -> bool;
    fn copy(&self, text: &str) -> bool;
    fn now(&self) -> i64;
    fn local(&self, time: i64) -> Local;
}

pub struct Panel {
    remote: Remote,
    desktop: Box<dyn Desktop>,
    /// Asks for the histories to be read, for [`Panel::loaded`].
    ask: Sender<()>,
    /// Asks for the pictures of sites, for [`Panel::pictured`].
    look: Sender<Look>,
    /// Where they are in the histories as they were read last.
    places: Places,
    /// The ones that were told to who finds the pictures.
    told: Places,
    pages: Option<Pages>,
    /// When they were asked for last, until they come.
    asked: Option<i64>,
    read_at: i64,
    text: String,
    /// The ids of what is chosen.
    from: String,
    when: &'static str,
    /// The choices are shown.
    filter: bool,
    /// The last search in these pages, including the addresses for the row actions.
    results: Option<Results>,
    icons: Icons,
    pictures: Pictures,
    drawn: Option<Tree>,
    /// `Open` still waits for the first tree to be whole: nothing is shown yet.
    opening: bool,
    closed: bool,
}

/// The pictures of the pages that were on show, by their numbers. Pages with the same picture share it.
#[derive(Default)]
struct Icons {
    /// Those that were asked for, since the last reading or with success.
    asked: HashSet<Seen>,
    pages: HashMap<Seen, u32>,
    /// The last one of each site.
    sites: HashMap<Seen, u32>,
    numbers: HashMap<Icon, u32>,
}

/// An address, and the browser's database for the pictures it was seen with: another browser may have another one.
type Seen = (PathBuf, String);

/// The number of what a page has without a picture of its own.
const GLOBE: u32 = 0;

impl Icons {
    /// The page's, or until that is known, the one of its site.
    fn of(&self, page: &Seen) -> Picture {
        let site = || Some((page.0.clone(), site(&page.1)?.to_owned()));
        let known = self.pages.get(page);
        let known = known.or_else(|| self.sites.get(&site()?));
        let picture = PictureId(*known.unwrap_or(&GLOBE));
        Picture::Sent { picture }
    }
}

fn seen(places: &Places, row: &Row) -> Seen {
    (places[row.source].1.clone(), row.url.clone())
}

struct Results {
    text: String,
    from: String,
    since: i64,
    now: i64,
    candidates: Option<Candidates>,
    rows: Vec<Row>,
    /// How many more there are.
    more: usize,
}

/// A page that was found. What is said of it in the language in use comes as it is drawn.
struct Row {
    id: String,
    url: String,
    time: i64,
    source: usize,
    title: String,
    address: String,
}

impl Results {
    fn matches(&self, text: &str, from: &str, since: i64, now: i64) -> bool {
        // Only the ranking depends on now. Without words, pages are ordered by visit time alone.
        self.text == text
            && self.from == from
            && self.since == since
            && (self.now == now || self.rows.len() < 2 || text.trim().is_empty())
    }

    fn find(
        pages: &Pages,
        text: &str,
        from: &str,
        since: i64,
        now: i64,
        previous: Option<Self>,
    ) -> Self {
        let mut candidates = previous
            .filter(|r| r.from == from && r.since <= since)
            .and_then(|r| r.candidates);
        let counts = |s: &Source| from == ALL || from == browser(s) || from == profile(s);
        let (found, total) = pages.first(
            text,
            since.saturating_mul(MICROS),
            now.saturating_mul(MICROS),
            counts,
            MAX_ROWS,
            &mut candidates,
        );
        let row = |hit: &Hit| {
            let (title, address) = about(hit);
            Row {
                id: row_id(&hit.page.url),
                url: hit.page.url.clone(),
                time: hit.time.div_euclid(MICROS),
                source: hit.source,
                title,
                address,
            }
        };
        Self {
            text: text.into(),
            from: from.into(),
            since,
            now,
            candidates,
            rows: found.iter().map(row).collect(),
            more: total.saturating_sub(MAX_ROWS),
        }
    }
}

const ALL: &str = "all";
/// The times to choose from, with their ids.
const WHEN: [(&str, Text); 4] = [
    (ALL, Text::new("全部时间", "Any time")),
    ("today", Text::new("今天", "Today")),
    ("week", Text::new("7 天内", "Last 7 days")),
    ("month", Text::new("30 天内", "Last 30 days")),
];

impl Panel {
    pub fn new(
        remote: Remote,
        desktop: Box<dyn Desktop>,
        ask: Sender<()>,
        look: Sender<Look>,
    ) -> Panel {
        let mut pictures = Pictures::default();
        let globe = &include_bytes!("../globe.png")[..];
        pictures.put(&remote, PictureId(GLOBE), globe);
        let mut panel = Panel {
            remote,
            desktop,
            ask,
            look,
            places: Places::default(),
            told: Places::default(),
            pages: None,
            asked: None,
            read_at: 0,
            text: String::new(),
            from: ALL.into(),
            when: ALL,
            filter: false,
            results: None,
            icons: Icons::default(),
            pictures,
            drawn: None,
            opening: true,
            closed: false,
        };
        panel.read();
        panel
    }

    /// The first tree is shown now, whatever there is.
    pub fn opened(&mut self) {
        self.opening = false;
        self.draw();
    }

    /// The language is another: all of it is said again.
    pub fn language(&mut self) {
        self.draw();
    }

    /// Nothing is drawn from here on: the next tree would be the next panel's.
    pub fn close(&mut self) {
        self.closed = true;
    }

    fn read(&mut self) {
        if self.asked.is_none() {
            self.asked = Some(self.desktop.now());
            let _ = self.ask.send(());
        }
    }

    /// The histories as they were read. Whether pictures of sites were asked for.
    pub fn loaded(&mut self, pages: Pages) -> bool {
        self.read_at = self.asked.take().unwrap_or_default();
        self.from = still(&self.from, &pages);
        self.results = None;
        self.places = places(&pages.sources);
        // A site without a picture may have one by now.
        let Icons {
            asked,
            pages: known,
            ..
        } = &mut self.icons;
        asked.retain(|page| known.contains_key(page));
        self.pages = Some(pages);
        self.draw()
    }

    /// The pictures of the pages that were asked for, in their order. Nothing for one that has none.
    pub fn pictured(&mut self, look: Look, found: Vec<Option<Icon>>) {
        for (page, icon) in look.pages.into_iter().zip(found) {
            let Some(icon) = icon else { continue };
            let next = GLOBE + 1 + self.icons.numbers.len() as u32;
            let number = *self.icons.numbers.entry(icon.clone()).or_insert(next);
            if number == next {
                self.pictures.put(&self.remote, PictureId(number), icon);
            }
            let place = look.places[page.source].1.clone();
            if let Some(site) = site(&page.url) {
                let site = (place.clone(), site.into());
                self.icons.sites.insert(site, number);
            }
            self.icons.pages.insert((place, page.url), number);
        }
        self.draw();
    }

    pub fn typed(&mut self, text: &str) {
        self.text = text.into();
        if self.desktop.now() - self.read_at > OLD {
            self.read();
        }
        self.draw();
    }

    pub fn event(&mut self, event: Event) {
        match event {
            Event::Acted { action, .. } if action == "open" => {
                if let Some(row) = self.rows().first() {
                    self.open(&row.url);
                }
            }
            Event::Acted { action, .. } if action == "copy" => {
                if let Some(row) = self.rows().first() {
                    self.copy(&row.url);
                }
            }
            Event::Acted { action, .. } if action == "filter" => {
                if self.filter {
                    self.everything();
                } else {
                    self.filter = true;
                }
            }
            Event::Acted { action, .. } if action == "when" => {
                self.when = after(self.when).0;
                // Put away again once it leaves nothing out.
                self.filter = self.narrowed();
            }
            Event::Acted { action, .. } if action == "everything" => self.everything(),
            Event::Acted { action, .. } if action == "read" => self.read(),
            Event::RowClicked { row, .. } => {
                if let Some(url) = self.row(&row) {
                    self.open(url);
                }
            }
            Event::RowButton { row, .. } => {
                if let Some(url) = self.row(&row) {
                    self.copy(url);
                }
            }
            Event::Chosen { id, option } if id == "from" => self.from = option,
            Event::Chosen { id, option } if id == "when" => {
                let when = WHEN.iter().find(|(id, _)| *id == option);
                self.when = when.map_or(ALL, |(id, _)| id);
            }
            // `Entered` comes only as the panel opens with text after the keyword. The person has not seen yet what that
            // finds, so nothing is opened.
            _ => {}
        }
        self.draw();
    }

    fn rows(&self) -> &[Row] {
        self.results.as_ref().map_or(&[], |r| &r.rows)
    }

    fn row(&self, id: &str) -> Option<&str> {
        let row = self.rows().iter().find(|row| row.id == id)?;
        Some(&row.url)
    }

    /// Asks for the pictures of the pages on show that were not asked for yet. Whether there are any.
    fn look(&mut self) -> bool {
        let rows = self.results.iter().flat_map(|r| &r.rows);
        let mut pages = Vec::new();
        for row in rows {
            if self.icons.asked.insert(seen(&self.places, row)) {
                pages.push(Wanted {
                    url: row.url.clone(),
                    source: row.source,
                });
            }
        }
        let any = !pages.is_empty();
        // After each reading it is told of the places in any case: it lets go of its copies then.
        if !any && Arc::ptr_eq(&self.told, &self.places) {
            return false;
        }
        let places = self.places.clone();
        self.told = places.clone();
        self.look.send(Look { places, pages }).is_ok() && any
    }

    fn open(&self, url: &str) {
        if self.desktop.open(url) {
            // The input window would stay over the browser.
            self.remote.close();
        } else {
            self.remote.notify(
                tr!("没能打开默认浏览器", "Couldn’t open your default browser"),
                Level::Error,
            );
        }
    }

    fn copy(&self, url: &str) {
        if self.desktop.copy(url) {
            // Which one: the keys copy the first, wherever the person is in the list.
            let page: String = clean(&shown(url)).chars().take(MAX_SAID).collect();
            self.remote
                .notify(&trf!("已复制 {page}", "Copied {page}"), Level::Info);
        } else {
            self.remote.notify(
                tr!(
                    "没能复制链接，请再试一次",
                    "Couldn’t copy the link. Try again"
                ),
                Level::Error,
            );
        }
    }

    /// From every browser and of any time, with nothing left to choose.
    fn everything(&mut self) {
        (self.from, self.when, self.filter) = (ALL.into(), ALL, false);
    }

    fn narrowed(&self) -> bool {
        self.from != ALL || self.when != ALL
    }

    fn show(&mut self, tree: Tree) {
        if !self.opening && self.drawn.as_ref() != Some(&tree) {
            self.pictures.show(&self.remote, tree.clone());
            self.drawn = Some(tree);
        }
    }

    /// Whether pictures of sites were asked for.
    fn draw(&mut self) -> bool {
        if self.closed {
            return false;
        }
        let Some(pages) = &self.pages else {
            let bar = node("reading", Kind::Progress { value: None });
            let children = vec![
                bar,
                hint(
                    "state",
                    tr!("正在读取浏览器的历史记录…", "Loading browser history…"),
                ),
            ];
            self.show(Tree {
                root: node("all", Kind::Column { children }),
            });
            return false;
        };
        let now = self.desktop.now();
        let today = self.desktop.local(now);
        let midnight = midnight(&*self.desktop, now);
        let since = match self.when {
            "today" => midnight,
            "week" => now - 7 * DAY,
            "month" => now - 30 * DAY,
            _ => i64::MIN,
        };
        let yesterday = self.desktop.local(midnight - 1);
        let narrowed = self.narrowed();

        let cached = self
            .results
            .as_ref()
            .is_some_and(|r| r.matches(&self.text, &self.from, since, now));
        if !cached {
            let found = Results::find(
                pages,
                &self.text,
                &self.from,
                since,
                now,
                self.results.take(),
            );
            self.results = Some(found);
        }
        // The date or the time zone may have changed even when the same pages are shown, and pictures may have come.
        let row = |row: &Row| {
            let whose = whose(pages, &pages.sources[row.source], &self.from);
            ListRow {
                id: row.id.clone(),
                icon: Some(self.icons.of(&seen(&self.places, row))),
                title: row.title.clone(),
                subtitle: joined([whose, row.address.clone()]),
                right: when(&self.desktop.local(row.time), &today, &yesterday),
                buttons: vec![option("copy", tr!("复制", "Copy"))],
            }
        };
        let mut rows: Vec<ListRow> = self.rows().iter().map(row).collect();
        let more = self.results.as_ref().map_or(0, |r| r.more);
        if more > 0 {
            rows.push(ListRow {
                id: "more".into(),
                icon: None,
                title: trf!(zh: ("还有 {more} 个网页"), en: ("{} not shown", lang::count(more, "more page", "more pages"))),
                subtitle: tr!("再打一个词，范围就会缩小", "Type another word to narrow the results").into(),
                right: String::new(),
                buttons: Vec::new(),
            });
        }
        let mut lines = Vec::new();
        let any = !rows.is_empty();
        if any {
            lines.push(node("pages", Kind::List { rows }));
        } else {
            let state = if pages.sources.is_empty() {
                tr!("没有找到浏览器的历史记录", "No browser history found")
            } else if pages.failed.len() == pages.sources.len() {
                tr!(
                    "没能读取浏览器的历史记录，按 Ctrl+R 再试一次",
                    "Couldn’t read your browser history. Press Ctrl+R to try again"
                )
            } else if pages.count() == 0 {
                tr!("历史记录是空的", "Your history is empty")
            } else if narrowed {
                tr!(
                    "在筛选的范围里没有符合的网页",
                    "No matching pages with this filter"
                )
            } else {
                tr!("没有符合的网页", "No matching pages")
            };
            lines.push(hint("state", state));
        }
        if self.filter && !pages.sources.is_empty() {
            let options = choices(pages, &self.from);
            // All of them, and the only one there is.
            let one = options.len() < 3;
            let from = Kind::Select {
                label: String::new(),
                options,
                chosen: self.from.clone(),
                placeholder: String::new(),
                enabled: true,
            };
            let when = Kind::Choice {
                label: String::new(),
                options: WHEN.iter().map(|(id, label)| option(id, label)).collect(),
                chosen: self.when.into(),
                enabled: true,
                arrows: false,
            };
            let mut children = vec![node("from", from), node("when", when)];
            if one {
                children.remove(0);
            }
            lines.push(node("filter", Kind::Row { children }));
        }
        if !pages.failed.is_empty() {
            let mut message = String::from(tr!("读取不到：", "Couldn’t read: "));
            let mut room = ft_plugin_guest::core::ui::MAX_TEXT - message.chars().count();
            for (i, &source) in pages.failed.iter().enumerate() {
                let name = label(pages, &pages.sources[source]);
                let before = if i == 0 { "" } else { lang::comma() };
                let len = name.chars().count() + before.chars().count();
                if len > room || (len == room && i + 1 < pages.failed.len()) {
                    message.push('…');
                    break;
                }
                message.push_str(before);
                message.push_str(&name);
                room -= len;
            }
            lines.push(hint("failed", &message));
        }
        let action = |id: &str, label: &str, shortcut: &str, enabled| Action {
            id: id.into(),
            label: label.into(),
            shortcut: shortcut.into(),
            enabled,
            danger: false,
        };
        let mut actions = Vec::new();
        // What Enter does then: the page may be there after all.
        if !any && narrowed {
            actions.push(action(
                "everything",
                tr!("在全部记录里找", "Search All History"),
                "",
                true,
            ));
        }
        let reading = self.asked.is_some();
        let read = if reading {
            tr!("正在重新读取…", "Reloading…")
        } else {
            tr!("重新读取", "Reload")
        };
        let filter = if self.filter {
            tr!("取消筛选", "Clear Filter")
        } else {
            tr!("筛选浏览器和时间", "Filter by Browser and Time")
        };
        let some = pages.count() > 0;
        actions.extend([
            action("open", tr!("打开第一个", "Open First Page"), "", any),
            action(
                "copy",
                tr!("复制第一个的链接", "Copy First Link"),
                "ctrl+shift+c",
                any,
            ),
            action("filter", filter, "ctrl+f", some),
            action("when", after(self.when).1, "ctrl+t", some),
            action("read", read, "ctrl+r", !reading),
        ]);
        lines.push(node("actions", Kind::Actions { actions }));
        self.show(Tree {
            root: node("all", Kind::Column { children: lines }),
        });
        self.look()
    }
}

/// The time to choose after this one, and what choosing it does.
fn after(when: &str) -> (&'static str, &'static str) {
    match when {
        ALL => ("today", tr!("只看今天", "Show Today Only")),
        "today" => ("week", tr!("只看 7 天内", "Show Last 7 Days")),
        "week" => ("month", tr!("只看 30 天内", "Show Last 30 Days")),
        _ => (ALL, tr!("看全部时间", "Show All History")),
    }
}

/// The browser and the profile that the page was visited in last, as far as they do not go without saying.
fn whose(pages: &Pages, source: &Source, from: &str) -> String {
    let others = pages.sources.iter().any(|s| s.browser != source.browser);
    let browser = (from == ALL && others).then_some(source.browser.name.s());
    let told = !several(pages, source) || from == profile(source);
    let profile = (!told).then(|| clean(&source.profile));
    let profile = profile.as_deref().filter(|name| !name.is_empty());
    let parts = browser.into_iter().chain(profile);
    parts.collect::<Vec<_>>().join(" · ")
}

/// What a row says of the page: its title and its address, or only that.
fn about(hit: &Hit) -> (String, String) {
    let address = clean(&shown(&hit.page.url));
    let title = clean(hit.title);
    if title.is_empty() {
        (address, String::new())
    } else {
        (title, address)
    }
}

/// Those that say something, side by side.
fn joined(parts: [String; 2]) -> String {
    let parts = parts.into_iter().filter(|p| !p.is_empty());
    parts.collect::<Vec<_>>().join(" · ")
}

/// When that was, as people remember it, and as short as it can be. Never how long ago: the panel may stay for hours, and
/// that would be wrong by then.
fn when(at: &Local, today: &Local, yesterday: &Local) -> String {
    let clock = format!("{:02}:{:02}", at.hour, at.minute);
    if at.date() == today.date() {
        trf!("今天 {clock}", "Today {clock}")
    } else if at.date() == yesterday.date() {
        trf!("昨天 {clock}", "Yesterday {clock}")
    } else if (1..7).contains(&(day(today) - day(at))) {
        format!("{} {clock}", weekday(at))
    } else if at.year == today.year {
        trf!(zh: ("{}月{}日", at.month, at.day), en: ("{} {}", month(at), at.day))
    } else {
        trf!(
            zh: ("{}年{}月{}日", at.year, at.month, at.day),
            en: ("{} {}, {}", month(at), at.day, at.year)
        )
    }
}

/// The number of a day, one more for each. Not how many times 24 hours: the clocks change.
fn day(at: &Local) -> i64 {
    // A year that begins in March has the day that may be there at its end.
    let year = i64::from(at.year) - i64::from(at.month < 3);
    let month = (i64::from(at.month) + 9) % 12;
    let leaps = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    365 * year + leaps + (153 * month + 2) / 5 + i64::from(at.day)
}

fn weekday(at: &Local) -> &'static str {
    const DAYS: [Text; 7] = [
        Text::new("周二", "Tue"),
        Text::new("周三", "Wed"),
        Text::new("周四", "Thu"),
        Text::new("周五", "Fri"),
        Text::new("周六", "Sat"),
        Text::new("周日", "Sun"),
        Text::new("周一", "Mon"),
    ];
    DAYS[day(at).rem_euclid(7) as usize].s()
}

/// As it is written in English.
fn month(at: &Local) -> &'static str {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    MONTHS[usize::from(at.month.clamp(1, 12)) - 1]
}

/// When the person's day began that `now` is in. It is looked for by the date: when the clocks change, the time of day is not
/// how long ago that was.
fn midnight(desktop: &dyn Desktop, now: i64) -> i64 {
    let today = desktop.local(now).date();
    // No day is longer than 25 hours.
    let (mut before, mut within) = (now - 26 * 3600, now);
    while within - before > 1 {
        let middle = before + (within - before) / 2;
        if desktop.local(middle).date() == today {
            within = middle;
        } else {
            before = middle;
        }
    }
    within
}

/// What was chosen, as long as it is there. The last profile of a browser is not among the choices: it is the browser then.
fn still(from: &str, pages: &Pages) -> String {
    if pages.sources.iter().any(|s| browser(s) == from) {
        return from.into();
    }
    match pages.sources.iter().find(|s| profile(s) == from) {
        Some(s) if several(pages, s) => from.into(),
        Some(s) => browser(s),
        None => ALL.into(),
    }
}

/// Whether the browser has more than this profile.
fn several(pages: &Pages, source: &Source) -> bool {
    let own = pages.sources.iter().filter(|s| s.browser == source.browser);
    own.count() > 1
}

/// All browsers, each of them, and each profile of one that has several. With more than there is room for, `chosen` is still
/// one of them.
fn choices(pages: &Pages, chosen: &str) -> Vec<RowButton> {
    let mut choices = vec![option(ALL, tr!("全部浏览器", "All Browsers"))];
    for source in &pages.sources {
        let id = browser(source);
        if choices.iter().any(|c| c.id == id) {
            continue;
        }
        choices.push(option(&id, &source.browser.name));
        if several(pages, source) {
            let own = pages.sources.iter().filter(|s| s.browser == source.browser);
            choices.extend(own.map(|s| option(&profile(s), &label(pages, s))));
        }
    }
    let place = choices.iter().position(|c| c.id == chosen);
    if let Some(at) = place.filter(|at| *at >= MAX_SELECT) {
        choices.swap(MAX_SELECT - 1, at);
    }
    choices.truncate(MAX_SELECT);
    choices
}

/// With the profile's name when the browser has several.
fn label(pages: &Pages, source: &Source) -> String {
    match clean(&source.profile) {
        name if several(pages, source) && !name.is_empty() => {
            format!("{} · {name}", source.browser.name)
        }
        _ => source.browser.name.into(),
    }
}

fn place(source: &Source) -> usize {
    let place = BROWSERS.iter().position(|b| b == source.browser);
    place.unwrap_or_default()
}

fn browser(source: &Source) -> String {
    format!("browser.{}", place(source))
}

fn profile(source: &Source) -> String {
    format!("profile.{:016x}", hash(&source.file))
}

/// The same for a page however the list changes, so that the row the person is on stays theirs.
fn row_id(url: &str) -> String {
    format!("page.{:016x}", hash(url))
}

fn hash(of: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

/// In one line and of a length FinalTools takes, whatever a page calls itself.
fn clean(text: &str) -> String {
    let space = |c: char| c.is_whitespace() || c.is_control();
    let words = text.split(space).filter(|w| !w.is_empty());
    let line = words.collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(MAX_TEXT) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

fn option(id: &str, label: &str) -> RowButton {
    RowButton {
        id: id.into(),
        label: label.into(),
    }
}

fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

fn hint(id: &str, text: &str) -> Node {
    let (text, style) = (text.into(), TextStyle::Hint);
    node(id, Kind::Text { text, style })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_guest::core::protocol::FromPlugin;
    use std::cell::RefCell;
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::Mutex;

    use crate::pages::tests::source;
    use crate::read::Visit;
    use ft_plugin_guest::{sent, Host};

    fn visit(url: &str, title: &str, second: i64) -> Visit {
        crate::pages::tests::visit(url, title, second * MICROS)
    }

    /// Noon of the 100th day, in a year of days alone.
    const NOW: i64 = 100 * DAY + DAY / 2;

    #[derive(Clone, Default)]
    struct Fake {
        did: Arc<Mutex<Vec<String>>>,
        broken: bool,
        later: Arc<Mutex<i64>>,
        /// How far the clocks were put on, in the second hour of the 100th day.
        clocks: i64,
    }

    impl Fake {
        fn note(&self, what: String) -> bool {
            self.did.lock().unwrap().push(what);
            !self.broken
        }

        fn did(&self) -> Vec<String> {
            std::mem::take(&mut self.did.lock().unwrap())
        }
    }

    impl Desktop for Fake {
        fn open(&self, url: &str) -> bool {
            self.note(format!("open {url}"))
        }

        fn copy(&self, text: &str) -> bool {
            self.note(format!("copy {text}"))
        }

        fn now(&self) -> i64 {
            NOW + *self.later.lock().unwrap()
        }

        fn local(&self, time: i64) -> Local {
            let changed = time >= 100 * DAY + 2 * 3600;
            let time = time + if changed { self.clocks } else { 0 };
            Local {
                year: 2026,
                month: 1,
                day: time.div_euclid(DAY) as u16,
                hour: (time.rem_euclid(DAY) / 3600) as u16,
                minute: (time.rem_euclid(3600) / 60) as u16,
            }
        }
    }

    fn pages() -> Pages {
        Pages::new(vec![
            (
                source("Chrome", "工作"),
                Some(vec![
                    visit("https://a.b/new", "New\nline\u{7}", NOW - 60),
                    visit("https://a.b/yesterday", "", NOW - DAY),
                    visit("https://a.b/old", "Old", NOW - 40 * DAY),
                ]),
            ),
            (
                source("Chrome", "家"),
                Some(vec![visit("https://home/", "Home", NOW - 3 * DAY)]),
            ),
            (source("Edge", "x"), None),
        ])
    }

    fn panel(fake: &Fake) -> (Panel, Receiver<()>) {
        let (panel, asked, _) = looking(fake);
        (panel, asked)
    }

    fn looking(fake: &Fake) -> (Panel, Receiver<()>, Receiver<Look>) {
        let ((ask, asked), (look, looks)) = (channel(), channel());
        let remote = Host::default().remote();
        let mut panel = Panel::new(remote, Box::new(fake.clone()), ask, look);
        panel.opened();
        (panel, asked, looks)
    }

    fn open() -> (Panel, Receiver<()>, Fake) {
        let fake = Fake::default();
        let (mut panel, asked) = panel(&fake);
        asked.try_recv().unwrap();
        panel.loaded(pages());
        (panel, asked, fake)
    }

    fn tree() -> Tree {
        let mut trees = sent().into_iter().filter_map(|(message, _)| match message {
            FromPlugin::Ui { tree } => Some(tree),
            _ => None,
        });
        let tree = trees.next_back().expect("a tree");
        tree.check().unwrap();
        tree
    }

    fn rows(tree: &Tree) -> Vec<ListRow> {
        match tree.find("pages").map(|n| &n.kind) {
            Some(Kind::List { rows }) => rows.clone(),
            _ => Vec::new(),
        }
    }

    fn titles(tree: &Tree) -> Vec<String> {
        rows(tree).into_iter().map(|r| r.title).collect()
    }

    fn says(tree: &Tree, id: &str) -> String {
        match tree.find(id).map(|n| &n.kind) {
            Some(Kind::Text { text, .. }) => text.clone(),
            _ => String::new(),
        }
    }

    fn chosen(id: &str, option: &str) -> Event {
        Event::Chosen {
            id: id.into(),
            option: option.into(),
        }
    }

    fn acted(action: &str) -> Event {
        Event::Acted {
            id: "actions".into(),
            action: action.into(),
        }
    }

    #[test]
    fn all_of_it_is_in_english_too() {
        let fake = Fake::default();
        let (mut panel, _asked) = panel(&fake);
        let quark = source("夸克", "Default");
        let many = (0..=MAX_ROWS).map(|n| visit(&format!("https://old/{n}"), "Old", NOW - 9 * DAY));
        let mut visits = vec![
            visit("https://a.b/new", "New", NOW - 60),
            visit("https://a.b/yesterday", "Yesterday’s", NOW - DAY),
            visit("https://a.b/week", "Week’s", NOW - 3 * DAY),
        ];
        visits.extend(many);
        let read = || {
            Pages::new(vec![
                (quark.clone(), Some(visits.clone())),
                (source("Edge", "a"), None),
                (source("Edge", "b"), None),
            ])
        };
        panel.loaded(read());
        assert_eq!(rows(&tree())[0].subtitle, "夸克 · a.b/new");
        lang::with(lang::Lang::En, || {
            let seen = || {
                let tree = tree();
                assert!(!lang::has_chinese(&format!("{tree:?}")), "{tree:?}");
                tree
            };
            // What was found before is said again, and not looked for again.
            let found = panel.results.as_ref().unwrap().rows.as_ptr();
            panel.language();
            assert_eq!(panel.results.as_ref().unwrap().rows.as_ptr(), found);
            let all = seen();
            let shown = rows(&all);
            assert_eq!(shown[0].subtitle, "Quark · a.b/new");
            let right: Vec<&str> = shown.iter().take(4).map(|r| r.right.as_str()).collect();
            assert_eq!(
                right,
                ["Today 11:59", "Yesterday 12:00", "Tue 12:00", "Jan 91"]
            );
            assert_eq!(shown[MAX_ROWS].title, "4 more pages not shown");
            assert_eq!(says(&all, "failed"), "Couldn’t read: Edge · a, Edge · b");
            panel.event(acted("filter"));
            seen();
            for _ in 0..WHEN.len() {
                panel.event(acted("when"));
                seen();
            }
            panel.typed("nothing");
            assert_eq!(says(&seen(), "state"), "No matching pages");
            panel.loaded(Pages::new(Vec::new()));
            assert_eq!(says(&seen(), "state"), "No browser history found");
            let last = Local {
                year: 2025,
                month: 12,
                day: 3,
                ..Local::default()
            };
            let today = fake.local(NOW);
            assert_eq!(when(&last, &today, &today), "Dec 3, 2025");
        });
    }

    #[test]
    fn the_same_pages_are_dated_again_but_a_new_cutoff_changes_the_list() {
        let (mut panel, _asked, fake) = open();
        sent();
        panel.desktop = Box::new(Fake {
            clocks: 3600,
            ..fake.clone()
        });
        panel.draw();
        assert_eq!(rows(&tree())[0].right, "今天 12:59");
        *fake.later.lock().unwrap() = DAY;
        panel.event(acted("filter"));
        assert_eq!(rows(&tree())[0].right, "昨天 12:59");
        assert_eq!(panel.results.as_ref().unwrap().now, NOW);

        *fake.later.lock().unwrap() = 4 * DAY;
        panel.event(chosen("when", "week"));
        assert_eq!(titles(&tree()), ["New line", "a.b/yesterday", "Home"]);
        *fake.later.lock().unwrap() += 1;
        panel.draw();
        assert_eq!(titles(&tree()), ["New line", "a.b/yesterday"]);
    }

    #[test]
    fn a_moving_week_regroups_aliases_and_restores_expired_hits_on_clock_rollback() {
        let fake = Fake::default();
        let (mut panel, _asked) = panel(&fake);
        let cutoff = NOW - 7 * DAY;
        // The older alias puts a before b in a tie. Once it expires, b was seen first.
        let mut visits = vec![
            visit("https://a/?utm_source=old", "Rust", cutoff),
            visit("https://b/", "Rust", NOW),
            visit("https://a/", "Rust", NOW),
        ];
        visits.extend((2..MAX_ROWS).map(|i| visit(&format!("https://other/{i}"), "Rust", NOW)));
        let mut last = visit("https://last/", "Rust", cutoff);
        last.time += MICROS - 1;
        visits.push(last);
        panel.loaded(Pages::new(vec![(source("Chrome", ""), Some(visits))]));
        panel.event(chosen("when", "week"));
        panel.typed("rust");
        for (second, first, more) in [
            (0, "https://a/", 1),
            (1, "https://b/", 0),
            (0, "https://a/", 1),
        ] {
            *fake.later.lock().unwrap() = second;
            panel.draw();
            assert_eq!(panel.rows().len(), MAX_ROWS);
            assert_eq!(panel.rows()[0].url, first);
            assert_eq!(panel.results.as_ref().unwrap().more, more);
        }
    }

    #[test]
    fn refining_and_backspacing_recheck_the_moving_cutoff() {
        let fake = Fake::default();
        let (mut panel, _asked) = panel(&fake);
        let cutoff = NOW - 30 * DAY;
        let visits = vec![
            visit("https://a/", "Rust book", cutoff),
            visit("https://b/", "Rust book", cutoff + 1),
            visit("https://c/", "Rust blog", cutoff + 2),
        ];
        panel.loaded(Pages::new(vec![(source("Chrome", ""), Some(visits))]));
        panel.event(chosen("when", "month"));
        panel.typed("rust");
        *fake.later.lock().unwrap() = 1;
        panel.typed("rust book");
        assert_eq!(panel.rows().len(), 1);
        assert_eq!(panel.rows()[0].url, "https://b/");
        *fake.later.lock().unwrap() = 2;
        panel.typed("rust");
        assert_eq!(panel.rows().len(), 1);
        assert_eq!(panel.rows()[0].url, "https://c/");
    }

    #[test]
    fn words_can_change_the_order_one_second_later() {
        let fake = Fake::default();
        let (mut panel, _asked) = panel(&fake);
        // A title prefix scores 3, a word elsewhere 2.5. The older page catches up after half a second.
        let mut older = visit("https://a/", "Rust book", NOW - 34_560);
        older.time -= MICROS / 10;
        let newer = visit("https://b/", "Learn Rust", NOW);
        panel.loaded(Pages::new(vec![(
            source("Chrome", ""),
            Some(vec![older, newer]),
        )]));
        panel.typed("rust");
        let first = tree();
        assert_eq!(titles(&first), ["Learn Rust", "Rust book"]);
        let id = rows(&first)[0].id.clone();
        *fake.later.lock().unwrap() = 1;
        panel.draw();
        assert_eq!(titles(&tree()), ["Rust book", "Learn Rust"]);
        panel.event(acted("copy"));
        panel.event(Event::RowButton {
            list: "pages".into(),
            row: id,
            button: "copy".into(),
        });
        assert_eq!(fake.did(), ["copy https://a/", "copy https://b/"]);
    }

    #[test]
    fn a_page_below_the_limit_can_catch_up_one_second_later() {
        let fake = Fake::default();
        let (mut panel, _asked) = panel(&fake);
        let mut visits = Vec::new();
        for i in 0..MAX_ROWS - 1 {
            visits.push(visit(&format!("https://top/{i}"), "Rust", NOW));
        }
        let mut older = visit("https://a/", "Rust book", NOW - 34_560);
        older.time -= MICROS / 10;
        visits.extend([older, visit("https://b/", "Learn Rust", NOW)]);
        panel.loaded(Pages::new(vec![(source("Chrome", ""), Some(visits))]));
        panel.typed("rust");
        for (second, last) in [(0, "Learn Rust"), (1, "Rust book")] {
            *fake.later.lock().unwrap() = second;
            panel.draw();
            for (i, row) in panel.rows()[..MAX_ROWS - 1].iter().enumerate() {
                assert_eq!(row.url, format!("https://top/{i}"));
            }
            assert_eq!(panel.rows()[MAX_ROWS - 1].title, last);
            assert_eq!(panel.results.as_ref().unwrap().more, 1);
        }
    }

    #[test]
    fn typing_can_find_an_address_hidden_by_a_later_visit() {
        let (mut panel, _asked) = panel(&Fake::default());
        let old = "https://a/?utm_source=你好";
        let visits = vec![
            visit(old, "Rust", NOW - DAY),
            visit("https://a/", "Rust", NOW),
        ];
        panel.loaded(Pages::new(vec![(source("Chrome", ""), Some(visits))]));
        panel.typed("ru");
        assert_eq!(panel.rows()[0].url, "https://a/");
        panel.typed("RUST %E4%BD%A0");
        assert_eq!(panel.rows()[0].url, old);
        panel.typed("rust 你好嗎");
        assert!(panel.rows().is_empty());
        panel.typed("rust 你好");
        assert_eq!(panel.rows()[0].url, old);
        panel.typed("rust");
        assert_eq!(panel.rows()[0].url, "https://a/");
    }

    #[test]
    fn backspacing_rechecks_the_first_word_in_the_current_history() {
        let (mut panel, _asked) = panel(&Fake::default());
        let visits = vec![
            visit("https://a/", "Rust Book", NOW),
            visit("https://b/", "Rust Blog", NOW),
            visit("https://c/", "Ruby Blog", NOW),
        ];
        panel.loaded(Pages::new(vec![(source("Chrome", ""), Some(visits))]));
        panel.typed("rust");
        panel.typed("rust book");
        assert_eq!(panel.rows().len(), 1);
        panel.typed("RUST b");
        assert_eq!(panel.rows().len(), 2);
        panel.typed("rust missing");
        assert!(panel.rows().is_empty());
        panel.typed("rust");
        assert_eq!(panel.rows().len(), 2);
        panel.typed("rust blog");
        panel.typed("ru blog");
        assert_eq!(panel.rows().len(), 2);
        panel.typed("ru");
        assert_eq!(panel.rows().len(), 3);
        panel.typed("ru book");
        let fresh = vec![visit("https://new/", "Ruby", NOW)];
        panel.loaded(Pages::new(vec![(source("Chrome", ""), Some(fresh))]));
        panel.typed("ru");
        assert_eq!(panel.rows()[0].url, "https://new/");
    }

    #[test]
    fn changing_profiles_and_dates_rechecks_even_a_miss() {
        let (mut panel, _asked) = panel(&Fake::default());
        let work = source("Chrome", "work");
        let home = source("Chrome", "home");
        let (a, b) = (profile(&work), profile(&home));
        panel.loaded(Pages::new(vec![
            (work, Some(vec![visit("https://a/", "Report", NOW)])),
            (
                home,
                Some(vec![visit("https://a/", "Private", NOW - 10 * DAY)]),
            ),
        ]));
        panel.event(chosen("from", &a));
        panel.typed("priv");
        assert!(panel.rows().is_empty());
        panel.event(chosen("from", &b));
        assert_eq!(panel.rows()[0].title, "Private");
        panel.event(chosen("when", "week"));
        assert!(panel.rows().is_empty());
        panel.event(chosen("when", ALL));
        assert_eq!(panel.rows()[0].source, 1);
        panel.event(chosen("from", &a));
        assert!(panel.rows().is_empty());
    }

    #[test]
    fn reading_again_replaces_the_rows_even_for_the_same_search() {
        let (mut panel, _asked, fake) = open();
        panel.typed("home");
        let old = rows(&tree())[0].id.clone();
        panel.event(acted("read"));
        assert!(!actions(&tree()).last().unwrap().enabled);
        let visits = vec![visit("https://new/", "Home again", NOW)];
        panel.loaded(Pages::new(vec![(source("Chrome", "家"), Some(visits))]));
        assert_eq!(titles(&tree()), ["Home again"]);
        panel.event(Event::RowClicked {
            list: "pages".into(),
            row: old,
        });
        panel.event(acted("copy"));
        assert_eq!(fake.did(), ["copy https://new/"]);
        sent();
        panel.close();
        panel.loaded(pages());
        assert!(sent().is_empty());
    }

    #[test]
    fn the_last_visited_come_first_with_when_that_was() {
        let (_panel, _asked, _) = open();
        let tree = tree();
        assert_eq!(titles(&tree), ["New line", "a.b/yesterday", "Home", "Old"]);
        let right: Vec<String> = rows(&tree).into_iter().map(|r| r.right).collect();
        // The 97th day of a January that began on a Thursday.
        assert_eq!(right, ["今天 11:59", "昨天 12:00", "周二 12:00", "1月60日"]);
        let below: Vec<String> = rows(&tree).into_iter().map(|r| r.subtitle).collect();
        assert_eq!(
            below,
            [
                "Chrome · 工作 · a.b/new",
                "Chrome · 工作",
                "Chrome · 家 · home",
                "Chrome · 工作 · a.b/old"
            ]
        );
        assert_eq!(says(&tree, "failed"), "读取不到：Edge");
        let mut long_ago = Local {
            year: 2025,
            month: 2,
            day: 3,
            ..Local::default()
        };
        let none = Local::default();
        assert_eq!(when(&long_ago, &none, &none), "2025年2月3日");
        long_ago.year = 0;
        assert_eq!(when(&long_ago, &none, &none), "2月3日");
        for (year, month, day, name) in [
            (2026, 12, 25, "周五"),
            (2024, 2, 29, "周四"),
            (2027, 1, 3, "周日"),
        ] {
            let at = Local {
                year,
                month,
                day,
                ..Local::default()
            };
            assert_eq!(weekday(&at), name);
        }
    }

    #[test]
    fn a_page_of_the_last_seven_days_has_its_weekday() {
        let at = |month, day, hour| Local {
            year: 2026,
            month,
            day,
            hour,
            minute: 30,
        };
        // In New York the clocks change on the first of November.
        let (today, yesterday) = (at(11, 4, 12), at(11, 3, 0));
        let said = |time: Local| when(&time, &today, &yesterday);
        assert_eq!(said(at(11, 2, 9)), "周一 09:30");
        assert_eq!(said(at(10, 29, 0)), "周四 00:30");
        assert_eq!(said(at(10, 28, 23)), "10月28日");
        assert_eq!(said(at(11, 5, 0)), "11月5日", "a clock that was wrong");
    }

    #[test]
    fn today_begins_at_midnight_when_the_clocks_change_too() {
        for clocks in [3600, 0, -3600] {
            let fake = Fake {
                clocks,
                ..Fake::default()
            };
            let (mut panel, _asked) = panel(&fake);
            let day = 100 * DAY;
            let visits = vec![
                visit("https://a/", "first", day),
                visit("https://b/", "last", day - 1),
            ];
            panel.loaded(Pages::new(vec![(source("Chrome", ""), Some(visits))]));
            let all = rows(&tree()).into_iter().map(|r| r.right);
            assert_eq!(all.collect::<Vec<_>>(), ["今天 00:00", "昨天 23:59"]);
            panel.event(chosen("when", "today"));
            assert_eq!(titles(&tree()), ["first"], "{clocks}");
        }
    }

    #[test]
    fn a_time_and_a_profile_are_chosen() {
        let (mut panel, _asked, _) = open();
        panel.event(chosen("when", "today"));
        assert_eq!(titles(&tree()), ["New line"]);
        panel.event(chosen("when", "week"));
        assert_eq!(titles(&tree()).len(), 3);
        let now = tree_options(&mut panel);
        assert_eq!(
            now,
            [
                "全部浏览器",
                "Chrome",
                "Chrome · 工作",
                "Chrome · 家",
                "Edge"
            ]
        );
        panel.event(chosen("from", &profile(&source("Chrome", "家"))));
        assert_eq!(titles(&tree()), ["Home"]);
        panel.event(chosen("from", &browser(&source("Edge", "x"))));
        let shown = tree();
        assert_eq!(
            (titles(&shown).len(), says(&shown, "state").as_str()),
            (0, "在筛选的范围里没有符合的网页")
        );
        // Read again without that browser, there is nothing to choose any more.
        panel.loaded(Pages::new(vec![(
            source("Chrome", "工作"),
            Some(vec![visit("https://a/", "A", NOW)]),
        )]));
        assert_eq!(titles(&tree()), ["A"]);
    }

    #[test]
    fn the_profile_chosen_stays_while_it_is_there() {
        let of = |profiles: &[String]| {
            let one = |name: &String| {
                let visits = vec![visit(&format!("https://{name}/"), name, NOW)];
                (source("Chrome", name), Some(visits))
            };
            let edge = (
                source("Edge", ""),
                Some(vec![visit("https://e/", "E", NOW)]),
            );
            Pages::new(profiles.iter().map(one).chain([edge]).collect())
        };
        let (mut panel, _asked, _) = open();
        panel.event(acted("filter"));
        let names: Vec<String> = (0..MAX_SELECT + 5).map(|n| format!("p{n}")).collect();
        let last = names.last().unwrap();
        panel.loaded(of(&names[MAX_SELECT..]));
        panel.event(chosen("from", &profile(&source("Chrome", last))));
        assert_eq!(titles(&tree()), [last.as_str()]);
        // More profiles than there is room for: it is one of those shown. `tree` checks that what is chosen can be.
        panel.loaded(of(&names));
        assert_eq!(titles(&tree()), [last.as_str()]);
        assert_eq!(tree_options(&mut panel).len(), MAX_SELECT);
        // The only one left: the browser stands for it, and not every browser.
        panel.loaded(of(std::slice::from_ref(last)));
        assert_eq!(titles(&tree()), [last.as_str()]);
        assert_eq!(panel.from, browser(&source("Chrome", "")));
        // None left.
        panel.loaded(of(&[]));
        assert_eq!(
            (titles(&tree()), panel.from.as_str()),
            (vec!["E".into()], ALL)
        );
    }

    fn tree_options(panel: &mut Panel) -> Vec<String> {
        panel.filter = true;
        panel.draw();
        match panel.drawn.as_ref().unwrap().find("from").map(|n| &n.kind) {
            Some(Kind::Select { options, .. }) => options.iter().map(|o| o.label.clone()).collect(),
            _ => Vec::new(),
        }
    }

    fn actions(tree: &Tree) -> Vec<Action> {
        let (_, actions) = tree.actions().expect("actions");
        actions.to_vec()
    }

    #[test]
    fn the_choices_are_there_when_they_are_asked_for() {
        let (mut panel, _asked, _) = open();
        assert!(tree().find("filter").is_none());
        panel.event(acted("filter"));
        let shown = tree();
        assert!(shown.find("from").is_some() && shown.find("when").is_some());
        panel.event(chosen("when", "today"));
        assert_eq!(titles(&tree()), ["New line"]);
        // Put away, they are not at work unseen.
        panel.event(acted("filter"));
        let shown = tree();
        assert!(shown.find("filter").is_none());
        assert_eq!(titles(&shown).len(), 4);
        // By its keys alone, and seen then.
        let mut found = Vec::new();
        for _ in 0..4 {
            panel.event(acted("when"));
            let shown = tree();
            assert_eq!(shown.find("filter").is_some(), panel.when != ALL);
            found.push((panel.when, titles(&shown).len()));
        }
        assert_eq!(found, [("today", 1), ("week", 3), ("month", 3), (ALL, 4)]);
        // With one browser there is only the time to choose.
        panel.event(acted("filter"));
        let visits = vec![visit("https://a/", "A", NOW)];
        panel.loaded(Pages::new(vec![(source("Chrome", "x"), Some(visits))]));
        let shown = tree();
        assert!(shown.find("from").is_none() && shown.find("when").is_some());
        assert_eq!(
            rows(&shown)[0].subtitle,
            "a",
            "whose it is goes without saying"
        );
    }

    #[test]
    fn nothing_found_in_a_part_is_looked_for_in_all() {
        let (mut panel, _asked, fake) = open();
        panel.event(acted("when"));
        panel.typed("home");
        let shown = tree();
        assert_eq!(says(&shown, "state"), "在筛选的范围里没有符合的网页");
        assert_eq!(actions(&shown)[0].id, "everything", "what Enter does");
        panel.event(acted("everything"));
        let shown = tree();
        assert_eq!(titles(&shown), ["Home"]);
        assert!(shown.find("filter").is_none());
        assert_eq!(actions(&shown)[0].id, "open");
        panel.typed("nowhere");
        let shown = tree();
        assert_eq!(says(&shown, "state"), "没有符合的网页");
        assert!(!actions(&shown)[0].enabled);
        panel.event(acted("open"));
        panel.event(acted("copy"));
        assert!(fake.did().is_empty());
    }

    #[test]
    fn the_first_page_is_copied_without_going_to_it() {
        let (mut panel, _asked, fake) = open();
        panel.event(acted("copy"));
        assert_eq!(fake.did(), ["copy https://a.b/new"]);
        let said = sent().pop().unwrap().0;
        assert!(
            matches!(&said, FromPlugin::Notify { text, .. } if text == "已复制 a.b/new"),
            "{said:?}"
        );
    }

    #[test]
    fn a_page_opens_and_the_panel_closes() {
        let (mut panel, _asked, fake) = open();
        let tree = tree();
        panel.event(acted("open"));
        assert_eq!(fake.did(), ["open https://a.b/new"]);
        assert!(sent().contains(&(FromPlugin::Close, vec![])));
        let (list, row) = ("pages".to_string(), rows(&tree)[2].id.clone());
        panel.event(Event::RowClicked {
            list: list.clone(),
            row: row.clone(),
        });
        assert_eq!(fake.did(), ["open https://home/"]);
        sent();
        panel.event(Event::RowButton {
            list,
            row,
            button: "copy".into(),
        });
        assert_eq!(fake.did(), ["copy https://home/"]);
        assert!(!sent().contains(&(FromPlugin::Close, vec![])));
    }

    #[test]
    fn a_browser_that_does_not_start_is_said_and_the_panel_stays() {
        let fake = Fake {
            broken: true,
            ..Fake::default()
        };
        let (mut panel, _asked) = panel(&fake);
        panel.loaded(pages());
        sent();
        panel.event(acted("open"));
        assert!(matches!(
            &sent()[..],
            [(
                FromPlugin::Notify {
                    level: Level::Error,
                    ..
                },
                _
            )]
        ));
    }

    #[test]
    fn the_enter_that_opened_the_panel_opens_no_page() {
        let (mut panel, _asked, fake) = open();
        panel.typed("home");
        panel.event(Event::Entered {
            text: "home".into(),
        });
        assert_eq!(titles(&tree()), ["Home"]);
        assert!(fake.did().is_empty());
    }

    #[test]
    fn what_was_typed_before_the_pages_came_is_looked_for_then() {
        let fake = Fake::default();
        let (mut panel, asked) = panel(&fake);
        panel.typed("home");
        assert!(says(&tree(), "state").starts_with("正在读取"));
        panel.event(acted("open"));
        assert!(fake.did().is_empty());
        panel.loaded(pages());
        assert_eq!(titles(&tree()), ["Home"]);
        assert_eq!(asked.try_iter().count(), 1, "they are asked for once");
    }

    #[test]
    fn what_is_old_is_read_again_when_the_person_types() {
        let (mut panel, asked, fake) = open();
        panel.typed("a");
        assert_eq!(asked.try_iter().count(), 0);
        *fake.later.lock().unwrap() = OLD + 1;
        panel.typed("ab");
        panel.typed("abc");
        assert_eq!(asked.try_iter().count(), 1);
        panel.loaded(pages());
        panel.typed("ab");
        assert_eq!(asked.try_iter().count(), 0);
        sent();
        panel.event(acted("read"));
        assert_eq!(asked.try_iter().count(), 1);
        let read = actions(&tree()).pop().unwrap();
        assert_eq!((&*read.label, read.enabled), ("正在重新读取…", false));
        panel.loaded(pages());
        assert!(actions(&tree()).pop().unwrap().enabled);
    }

    /// Which of these pictures each row shows: 0 is the globe.
    fn shown_icons(tree: &Tree) -> Vec<u32> {
        let number = |row: ListRow| match row.icon {
            Some(Picture::Sent { picture }) => picture.0,
            other => panic!("{other:?}"),
        };
        rows(tree).into_iter().map(number).collect()
    }

    #[test]
    fn each_page_is_asked_for_its_picture_once_and_has_a_globe_until_then() {
        let fake = Fake::default();
        let (mut panel, _asked, looks) = looking(&fake);
        let last = RefCell::new(None);
        let asked = || -> Vec<(String, usize)> {
            let Some(look) = looks.try_iter().last() else {
                return Vec::new();
            };
            *last.borrow_mut() = Some(look.clone());
            let pages = look.pages.into_iter();
            pages.map(|page| (page.url, page.source)).collect()
        };
        sent();
        assert!(panel.loaded(pages()));
        let all = [
            ("https://a.b/new", 0),
            ("https://a.b/yesterday", 0),
            ("https://home/", 1),
            ("https://a.b/old", 0),
        ];
        assert_eq!(asked(), all.map(|(url, source)| (url.into(), source)));
        let mut screen = shown_pictures::Screen::default();
        let first = sent();
        screen.take(&first);
        assert!(screen.blank().is_empty());
        let Some((FromPlugin::Ui { tree: first }, _)) = first.last() else {
            panic!("{first:?}");
        };
        assert_eq!(shown_icons(first), [GLOBE; 4]);

        // Two pages have one picture, which is sent once. The third takes the one of its site.
        let icon = |bytes: &[u8]| Some(Icon::from(bytes));
        let mut look = last.borrow_mut().take().unwrap();
        // Not a word of this one yet.
        look.pages.remove(1);
        panel.pictured(look, vec![icon(b"one"), None, icon(b"one")]);
        let next = sent();
        let pictures = next.iter().filter(|(_, bytes)| !bytes.is_empty());
        assert_eq!(
            pictures.map(|(_, bytes)| &bytes[..]).collect::<Vec<_>>(),
            [b"one"]
        );
        screen.take(&next);
        assert!(screen.blank().is_empty());
        panel.typed("a.b");
        assert_eq!(shown_icons(&tree()), [1, 1, 1]);
        panel.typed("");
        assert_eq!(shown_icons(&tree()), [1, 1, GLOBE, 1]);
        assert!(asked().is_empty());

        // FinalTools lets go of them once no page is shown.
        for (text, some) in [("nothing has this", false), ("", true)] {
            panel.typed(text);
            screen.take(&sent());
            assert!(screen.blank().is_empty());
            assert_eq!(screen.pictures().count() > 0, some);
        }

        // Read again, one that had none may have one.
        panel.loaded(pages());
        let again = ["https://a.b/yesterday", "https://home/"].map(String::from);
        assert_eq!(
            asked().into_iter().map(|(url, _)| url).collect::<Vec<_>>(),
            again
        );
        panel.close();
        sent();
        let look = last.borrow_mut().take().unwrap();
        panel.pictured(look, vec![None, icon(b"two")]);
        assert!(!sent()
            .iter()
            .any(|(m, _)| matches!(m, FromPlugin::Ui { .. })));
    }

    #[test]
    fn nothing_is_shown_before_the_panel_is_open() {
        let ((ask, _asked), (look, looks)) = (channel(), channel());
        let remote = Host::default().remote();
        let mut panel = Panel::new(remote, Box::new(Fake::default()), ask, look);
        sent();
        assert!(panel.loaded(pages()));
        let mut look = looks.try_recv().unwrap();
        look.pages.retain(|page| page.url == "https://home/");
        panel.pictured(look, vec![Some(Icon::from(&b"one"[..]))]);
        assert!(sent().is_empty());
        panel.opened();
        assert_eq!(shown_icons(&tree()), [GLOBE, GLOBE, 1, GLOBE]);
        assert_eq!(looks.try_iter().count(), 0, "once");
    }

    #[test]
    fn two_browsers_may_have_two_pictures_of_one_address() {
        let (mut panel, _asked, looks) = looking(&Fake::default());
        let two = || {
            Pages::new(vec![
                (
                    source("Chrome", ""),
                    Some(vec![visit("https://a.b/one", "One", NOW)]),
                ),
                (
                    source("Firefox", ""),
                    Some(vec![visit("https://a.b/two", "Two", NOW - 60)]),
                ),
            ])
        };
        panel.loaded(two());
        let look = looks.try_recv().unwrap();
        assert_eq!(look.pages.len(), 2);
        // Neither has one but for its site.
        let icon = |bytes: &[u8]| Some(Icon::from(bytes));
        sent();
        panel.pictured(look.clone(), vec![icon(b"one"), None]);
        assert_eq!(shown_icons(&tree()), [1, GLOBE]);
        panel.pictured(look, vec![None, icon(b"two")]);
        assert_eq!(shown_icons(&tree()), [1, 2]);
        // Read again all of them are known, and who finds them hears of the reading all the same.
        panel.loaded(two());
        assert!(looks.try_recv().unwrap().pages.is_empty());
        panel.typed("one");
        assert!(looks.try_recv().is_err(), "once");
    }

    #[test]
    fn a_full_list_is_one_that_finaltools_takes() {
        let fake = Fake::default();
        let (mut panel, _asked) = panel(&fake);
        let long = "长\u{202e}\"".repeat(3000);
        let many = (0..1000)
            .map(|n| visit(&format!("https://a/{n}?{long}"), &long, n))
            .collect();
        panel.loaded(Pages::new(vec![(source("Chrome", ""), Some(many))]));
        let items = rows(&tree());
        assert_eq!(items.len(), MAX_ROWS + 1);
        assert_eq!(items[MAX_ROWS].title, "还有 800 个网页");
        panel.event(acted("filter"));
        assert_eq!(rows(&tree()), items);
        assert_eq!(panel.rows().len(), MAX_ROWS);
        let (list, row) = ("pages".into(), "more".into());
        panel.event(Event::RowClicked { list, row });
        assert!(sent().is_empty(), "it is no page");
    }

    #[test]
    fn without_a_browser_or_a_page_it_says_so() {
        let fake = Fake::default();
        let (mut panel, _asked) = panel(&fake);
        panel.loaded(Pages::default());
        assert_eq!(says(&tree(), "state"), "没有找到浏览器的历史记录");
        panel.loaded(Pages::new(vec![(source("Chrome", ""), Some(Vec::new()))]));
        assert_eq!(says(&tree(), "state"), "历史记录是空的");
        panel.loaded(Pages::new(vec![(source("Chrome", ""), None)]));
        assert!(says(&tree(), "state").starts_with("没能读取"));
        let profiles =
            (0..25).map(|i| (source("Chrome", &format!("{}{i}", "名".repeat(200))), None));
        panel.loaded(Pages::new(profiles.collect()));
        let tree = tree();
        assert!(says(&tree, "state").starts_with("没能读取"));
        assert!(says(&tree, "failed").ends_with('…'));
    }

    /// The days of the store's pictures: the 100th day of [`Fake`] is one in December.
    struct December;

    impl Desktop for December {
        fn open(&self, _: &str) -> bool {
            true
        }

        fn copy(&self, _: &str) -> bool {
            true
        }

        fn now(&self) -> i64 {
            NOW
        }

        fn local(&self, time: i64) -> Local {
            let of = Fake::default().local(time);
            Local {
                month: 12,
                day: of.day - 80,
                ..of
            }
        }
    }

    #[test]
    #[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
    fn store_shots() {
        use ft_plugin_run::shots::{sample, Shots};
        let Some(mut shots) = Shots::of("history") else {
            return;
        };
        let ((ask, _asked), (look, looks)) = (channel(), channel());
        let mut panel = Panel::new(Host::default().remote(), Box::new(December), ask, look);
        panel.opened();
        let page = |address: &str, title: &str, minutes: i64| {
            visit(&format!("https://{address}"), title, NOW - minutes * 60)
        };
        let first = vec![
            page(
                "trails.example/beginner",
                lang::tr!(
                    "三条适合新手的徒步路线",
                    "Three Hiking Trails for Beginners"
                ),
                4,
            ),
            page(
                "kitchen.example/tomato-eggs",
                lang::tr!(
                    "番茄炒蛋：先炒蛋还是先炒番茄",
                    "Scrambled Eggs with Tomatoes: Which Goes First?"
                ),
                52,
            ),
            page(
                "weather.example/weekend",
                lang::tr!(
                    "周末天气：周六晴，周日有小雨",
                    "Weekend Weather: Sunny Saturday, Light Rain on Sunday"
                ),
                1300,
            ),
            page(
                "trails.example/shoes",
                lang::tr!(
                    "徒步鞋怎么选：尺码、鞋底和防水",
                    "Choosing Hiking Shoes: Size, Soles, and Waterproofing"
                ),
                1420,
            ),
            page(
                "library.example/new",
                lang::tr!("市图书馆本月新书", "New at the City Library This Month"),
                3 * 1440,
            ),
        ];
        let second = vec![
            page(
                "notes.example/packing",
                lang::tr!("一日徒步要带什么：清单", "What to Pack for a Day of Hiking"),
                21,
            ),
            page(
                "trains.example/timetable",
                lang::tr!("山线列车时刻表", "Mountain Line Timetable"),
                95,
            ),
            page(
                "photos.example/ridge",
                lang::tr!("在山脊上拍日出", "Photographing Sunrise from the Ridge"),
                2 * 1440 + 300,
            ),
        ];
        panel.loaded(Pages::new(vec![
            (source("Chrome", ""), Some(first)),
            (source("Firefox", ""), Some(second)),
        ]));
        let samples = [
            ("trails.example", "app-compass.png"),
            ("weather.example", "app-web.png"),
            ("trains.example", "app-game.png"),
            ("notes.example", "app-talk.png"),
        ];
        let icon = |url: &str| {
            let of = samples.iter().find(|(site, _)| url.contains(site))?;
            Some(Icon::from(sample(of.1)))
        };
        for look in looks.try_iter() {
            let found = look.pages.iter().map(|page| icon(&page.url)).collect();
            panel.pictured(look, found);
        }
        shots.take(sent());
        shots.save("recent", "");
        panel.typed(lang::tr!("徒步", "hiking"));
        shots.take(sent());
        shots.save("search", lang::tr!("徒步", "hiking"));
        panel.typed("");
        panel.event(acted("when"));
        shots.take(sent());
        shots.save("filter", "");
    }
}
