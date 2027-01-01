//! What this computer is made of: an overview, a page for each part, and the same as Markdown to hand to others.
mod events;
mod firmware;
mod hardware;
mod library;
#[cfg(feature = "trial")]
mod made;
mod markdown;
mod model;
mod monitors;
mod offline;
mod page;
mod personal;
mod picture;
mod programs;
mod registry;
mod running;
mod sensors;
mod share;
mod sheets;
mod software;
#[cfg(test)]
mod tests;
mod windows;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AppContext as _, Context, ScrollHandle, SharedString};

use super::saying::Saying;
use super::{Page, Shell};
use crate::metrics::outside::{Outside, LONG, SHORT};
use crate::metrics::sys::device::Power;
use crate::processes::{copy, field::Part, names, Snapshot};
use crate::source::Shown;
use crate::startup::item::Awake;
use crate::words;
use model::{Rows, Section, Sheet};
use sheets::{Home, Readings};

/// What is read once is read anew when somebody comes back after so long.
const STALE: Duration = Duration::from_secs(60);

/// What is read once, because it stays as it is or takes long.
#[derive(Default)]
struct Inventory {
    revision: Option<u32>,
    /// How it was started: by which kind of firmware.
    boot: Option<SharedString>,
    tpm: Option<SharedString>,
    is_secure: Option<bool>,
    has_battery: bool,
    system: Rows,
    secure: Rows,
    features: Rows,
    looks: Rows,
    power: Rows,
    board: Rows,
    slots: Rows,
    cpu: Rows,
    caches: Rows,
    isa: Vec<SharedString>,
    ram: firmware::Ram,
    memory: Rows,
    monitors: Vec<monitors::Monitor>,
    /// Of each card what its driver is.
    cards: Vec<(SharedString, Rows)>,
    /// How each card is connected, now and at most.
    links: Vec<(SharedString, SharedString, SharedString)>,
    adapters: Vec<hardware::Adapter>,
    unused_adapters: Vec<SharedString>,
    peripherals: Vec<(SharedString, Vec<SharedString>)>,
    software: Rows,
    tools: Rows,
    programs: Vec<Vec<SharedString>>,
    packages: Vec<Vec<SharedString>>,
    updates: Vec<SharedString>,
    drivers: Vec<Vec<SharedString>>,
    /// How many devices have a driver that came with Windows.
    of_windows: usize,
    problems: Vec<Vec<SharedString>>,
    codecs: Vec<(words::Word, Vec<SharedString>)>,
    sensors: Rows,
    /// Of Windows and its devices, and of programs.
    crashes: [Vec<Vec<SharedString>>; 2],
    services: Vec<Vec<SharedString>>,
    other_services: usize,
    startup: Vec<Vec<SharedString>>,
}

/// Which of its pages is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Place {
    #[default]
    Home,
    Of(Section),
    /// What is the person's own. It is read when this is opened, never kept, and never shared.
    Private,
}

pub(super) struct Overview {
    pub(super) word: Saying,
    hardware: Option<Hardware>,
    names: Option<copy::Names>,
    inventory: Option<Inventory>,
    read_at: Option<Instant>,
    reading: bool,
    saving: bool,
    at: Place,
    home: Option<Home>,
    sheet: Option<Sheet>,
    /// Of which values it is shown why there are none, by their group and place in it.
    explained: BTreeSet<(usize, usize)>,
    /// Long tables of which all is shown.
    whole: BTreeSet<usize>,
    /// What is shared, by [`Section::ALL`].
    wanted: [bool; Section::ALL.len()],
    /// What runs, read anew each time something is to be shared.
    programs: Shown<Arc<Snapshot>>,
    /// What would be shared now.
    text: Option<Arc<str>>,
    personal: Option<Rows>,
    request: u64,
    list: ScrollHandle,
}

impl Overview {
    pub(super) fn new() -> Self {
        Self {
            word: Saying::default(),
            hardware: None,
            names: None,
            inventory: None,
            read_at: None,
            reading: false,
            saving: false,
            at: Place::Home,
            home: None,
            sheet: None,
            explained: BTreeSet::new(),
            whole: BTreeSet::new(),
            wanted: [true; Section::ALL.len()],
            programs: Shown::Reading,
            text: None,
            personal: None,
            request: 0,
            list: ScrollHandle::new(),
        }
    }

    pub(super) fn scroll(&self) -> &ScrollHandle {
        &self.list
    }

    fn forget_personal(&mut self) {
        self.personal = None;
        self.request += 1;
        if self.at == Place::Private {
            self.at = Place::Home;
        }
    }
}

#[derive(Default)]
struct Hardware {
    edition: Option<Outside>,
    version: Option<Outside>,
    board: Option<Outside>,
    bios: Option<Outside>,
}

fn product(name: &Outside, names: &copy::Names) -> SharedString {
    copy::cell(&vec![Part::Outside(name.clone())], names)
        .text
        .into()
}

fn public(name: &str, names: &copy::Names) -> SharedString {
    match name.is_empty() {
        true => SharedString::default(),
        false => product(&Outside::of(name, SHORT), names),
    }
}

/// Of four short numbers it would be taken for an address, and replaced. Only for what is known to be a version.
fn version(of: &str, names: &copy::Names) -> SharedString {
    // `94.03.58.40.ec` is one as well.
    let is_number = |part: &str| {
        part.len() < 12 && part.bytes().all(|b| b.is_ascii_hexdigit()) && !part.is_empty()
    };
    match of.len() < 40 && of.split('.').all(is_number) {
        true => of.to_owned().into(),
        false => public(of, names),
    }
}

/// A file on a drive. The version in the folder of an app package would be taken for an address as well, and is known to be
/// none there. Anywhere else it may be one.
fn file(of: &Outside, names: &copy::Names) -> SharedString {
    const DOT: &str = "\u{2024}";
    let text = of.shown();
    let version = package_version(&text).filter(|at| {
        let version = text[at.clone()].to_lowercase();
        let mut all = names.accounts.iter().chain(&names.computers);
        !text.contains(DOT) && !all.any(|name| version.contains(&name.to_lowercase()))
    });
    let Some(at) = version else {
        return product(of, names);
    };
    let kept = text[at.clone()].replace('.', DOT);
    let kept = [&text[..at.start], &kept, &text[at.end..]].concat();
    let clean = product(&Outside::of(&kept, LONG), names);
    clean.replace(DOT, ".").into()
}

/// Where it is in `C:\...\WindowsApps\Name_1.2.3.4_x64__maker\...`.
fn package_version(path: &str) -> Option<std::ops::Range<usize>> {
    const FOLDER: &str = r"\WindowsApps\";
    if path.as_bytes().get(1) != Some(&b':') {
        return None;
    }
    let at = path
        .to_ascii_lowercase()
        .find(&FOLDER.to_ascii_lowercase())?
        + FOLDER.len();
    let package = path[at..].split('\\').next()?;
    let (name, rest) = package.split_once('_')?;
    let (version, _) = rest.split_once('_')?;
    let numbers = version.split('.').filter(|n| n.parse::<u16>().is_ok());
    let is_version = version.matches('.').count() == 3 && numbers.count() == 4;
    let from = at + name.len() + 1;
    is_version.then(|| from..from + version.len())
}

/// `7-22-2026` and `07/22/2026` with the largest part first, as all others here.
fn day(of: &str) -> SharedString {
    let parts: Vec<u32> = of.split(['-', '/']).flat_map(str::parse).collect();
    match parts[..] {
        [month, day, year] if year > 1900 && is_day(month, day) => {
            format!("{year}-{month:02}-{day:02}").into()
        }
        _ => of.to_owned().into(),
    }
}

fn is_day(month: u32, day: u32) -> bool {
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

fn detail(first: &str, next: &str) -> SharedString {
    match (first.is_empty(), next.is_empty()) {
        (false, false) => words::OVERVIEW_DETAIL.with(&[first, next]),
        (true, _) => next.to_owned().into(),
        (_, true) => first.to_owned().into(),
    }
}

fn uptime(minutes: u64) -> SharedString {
    let [days, hours, rest] = [minutes / 1440, minutes / 60 % 24, minutes % 60];
    let text = |n: u64| n.to_string();
    match days {
        0 => words::OVERVIEW_UP_TODAY.with(&[&text(hours), &text(rest)]),
        days => words::OVERVIEW_UPTIME.with(&[&text(days), &text(hours)]),
    }
}

impl Shell {
    fn select_overview(&mut self, to: Place, cx: &mut Context<Self>) {
        let overview = &mut self.overview;
        overview.forget_personal();
        overview.at = to;
        overview.word = Saying::default();
        overview.explained.clear();
        overview.whole.clear();
        self.page_scroll.set_offset(gpui::Point::default());
        self.update_overview(cx);
        if to == Place::Private {
            self.read_personal(cx);
        }
    }

    fn read_personal(&mut self, cx: &mut Context<Self>) {
        let request = self.overview.request;
        let read = cx.background_spawn(async { personal::read() });
        cx.spawn(async move |this, cx| {
            let rows = read.await;
            let _ = this.update(cx, |this, cx| {
                let overview = &mut this.overview;
                if overview.request == request && overview.at == Place::Private {
                    overview.personal = Some(rows);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The page has come or gone.
    pub(super) fn begin_or_end_overview(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::Overview || self.minimized {
            return self.overview.forget_personal();
        }
        let is_old = |at: Instant| at.elapsed() >= STALE;
        if self.overview.read_at.is_none_or(is_old) {
            self.read_overview(cx);
        }
        self.update_overview(cx);
    }

    fn read_overview(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        if self.reader.is_given {
            return;
        }
        if std::mem::replace(&mut self.overview.reading, true) {
            return;
        }
        self.overview.word = Saying::default();
        cx.notify();
        let awake: Awake = match &self.reader.hub {
            Some(hub) => Arc::new(hub.power()),
            None => Arc::new(|_| Power::Unknown),
        };
        // All of it is in the one it is said to be in, whatever is chosen meanwhile.
        let language = lang::current();
        let read = cx.background_spawn(async {
            let names = names::read();
            #[cfg(feature = "trial")]
            let names = names.map(crate::trial::names);
            #[cfg(feature = "trial")]
            if crate::trial::fake::is_there() {
                return (made::hardware(), names);
            }
            (windows::read(), names)
        });
        cx.spawn(async move |this, cx| {
            let (hardware, names) = read.await;
            let pending = names.clone();
            let shown = this.update(cx, |this, cx| {
                this.overview.hardware = Some(hardware);
                this.overview.names = names;
                this.update_overview(cx);
            });
            let info = match pending {
                Some(names) if shown.is_ok() => {
                    let read = async move {
                        lang::with(language, || {
                            #[cfg(feature = "trial")]
                            if crate::trial::fake::is_there() {
                                return made::inventory();
                            }
                            windows::inventory(&names, &awake)
                        })
                    };
                    Some(cx.background_spawn(read).await)
                }
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                let overview = &mut this.overview;
                overview.reading = false;
                if language != lang::current() {
                    return this.begin_or_end_overview(cx);
                }
                // Without the names nothing can be shown, and it is tried again as soon as somebody comes back.
                overview.read_at = info.is_some().then(Instant::now);
                overview.inventory = info.or(overview.inventory.take());
                this.update_overview(cx);
                this.make_shared(cx);
            });
        })
        .detach();
    }

    /// What was read once holds texts, so it is read again. What is shown of it until then would be in two languages.
    pub(super) fn overview_in_another_language(&mut self, cx: &mut Context<Self>) {
        let overview = &mut self.overview;
        overview.word.in_another_language();
        overview.inventory = None;
        overview.read_at = None;
        overview.text = None;
        if overview.personal.take().is_some() {
            overview.request += 1;
            self.read_personal(cx);
        }
        self.begin_or_end_overview(cx);
    }

    fn overview_readings(&self) -> Option<Readings<'_>> {
        Some(Readings {
            hub: self.reader.hub.as_ref()?,
            hardware: self.overview.hardware.as_ref()?,
            names: self.overview.names.as_ref()?,
            inventory: self.overview.inventory.as_ref(),
            // What was read for an earlier time is old.
            programs: self
                .is_sharing()
                .then(|| self.overview.programs.as_ref().map(|all| &**all)),
            build: self.build,
            now: Instant::now(),
        })
    }

    pub(super) fn update_overview(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::Overview || self.minimized {
            return;
        }
        let readings = self.overview_readings();
        let (home, sheet) = match (readings, self.overview.at) {
            (Some(of), Place::Home) => (Some(of.home()), None),
            (Some(of), Place::Of(section)) => (None, Some(of.sheet(section))),
            _ => (None, None),
        };
        self.overview.home = home;
        self.overview.sheet = sheet;
        cx.notify();
    }
}
