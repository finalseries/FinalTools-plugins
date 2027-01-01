//! The page of services (08): when they are read, and what is said of them there. The page of processes and that of
//! connections have the names of services beside those of processes, so they are read for these too, but not what is written
//! of each. One of them is started or stopped here, by [`crate::acts`] and after Windows has asked. [`view`] draws the page.

#[cfg(test)]
mod tests;
mod view;

pub use view::parts_of;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Context, SharedString, Task, Window};
use windows::core::HSTRING;

use super::acts::why_not_done;
use super::listed::{Fate, List};
use super::processes::Pause;
use super::{Letter, Page, Shell, SERVICES_ORDER, SERVICES_SORT};
use crate::acts::{self, Act, Outcome};
use crate::metrics::details::About;
use crate::metrics::outside::Outside;
use crate::metrics::sys::device::Power;
use crate::processes::field::State as Lacking;
use crate::services::hub::{Hub, Pace, Row, Snapshot};
#[cfg(test)]
use crate::services::table::ALL;
use crate::services::table::{name_of, Field, Only, COLUMNS};
use crate::services::{key, Hosted, Is, Service, Start};
use crate::settings::Settings;
use crate::source::Shown;
use crate::startup::item::Program;
use crate::theme::Palette;
use crate::words;

/// So many names are said of a process, which may have a hundred services. All are where it is looked at closer.
const SAID: usize = 8;

/// What is of this page alone among those that are a list.
pub struct OfServices;

pub struct Services {
    hub: Option<Hub>,
    timer: Option<Task<()>>,
    pub page: List<OfServices>,
    pub only: Only,
    /// Whether the list is there, and what is written of each in it.
    pub states: Shown<()>,
    configs: Shown<()>,
    /// Of how many an administrator would see more.
    refused: usize,
    /// What the file says of itself of the one that is looked at closer.
    about: Shown<Arc<About>>,
    /// Which run in which process now.
    pub hosted: Shown<Arc<Hosted>>,
    /// One is being started or stopped, or the person is being asked by Windows.
    acting: bool,
    /// Tests give the pages what they show, unless they want it read.
    #[cfg(test)]
    pub is_read: bool,
}

impl Services {
    pub fn new(
        order: (Field, bool),
        colors: &Rc<Cell<Palette>>,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Services {
        Services {
            hub: None,
            timer: None,
            page: List::new(order, colors, window, cx),
            only: Only::All,
            states: Shown::Reading,
            configs: Shown::Reading,
            refused: 0,
            about: Shown::Reading,
            hosted: Shown::Reading,
            acting: false,
            #[cfg(test)]
            is_read: false,
        }
    }
}

/// What became of one that was to be started or stopped.
pub struct Came {
    name: String,
    stops: bool,
    how: How,
}

enum How {
    Did(Outcome),
    /// Nothing was asked for: these need it, and they run.
    Needed(Vec<String>),
}

/// It is stopped unless it is stopped already.
pub(super) fn is_to_stop(row: &Row) -> bool {
    row.of.is != Is::Stopped
}

/// Those that run in one process, as they are said and as they are written where the keyboard is.
pub fn names_of(all: &[Arc<Service>]) -> String {
    let some = all.iter().take(SAID).map(|s| name_of(s).within());
    let names = some.collect::<Vec<_>>().join(&words::LIST.text());
    let names = match all.len().checked_sub(SAID).filter(|more| *more > 0) {
        Some(more) => words::SERVICES_OF_MORE.with(&[&names, &more.to_string()]),
        None => names.into(),
    };
    match all.len() {
        1 => words::SERVICES_OF_LIST.with(&[&names]).to_string(),
        count => {
            let count = words::SERVICES_OF.with(&[&count.to_string()]);
            words::IS.with(&[&count, &names]).to_string()
        }
    }
}

/// By what they are in order, and whether the largest is first.
pub fn order_of_services(settings: &Settings) -> (Field, bool) {
    let field = COLUMNS[settings.value(SERVICES_SORT)];
    (field, settings.value(SERVICES_ORDER) == 0)
}

/// Why something of them is not known.
pub fn lacking<T>(of: &Shown<T>) -> Option<Lacking> {
    match of {
        Shown::Reading => Some(Lacking::Reading),
        Shown::Unavailable(lack) => Some(Lacking::Unavailable(*lack)),
        Shown::Value(_) => None,
    }
}

impl Shell {
    fn is_at_services(&self) -> bool {
        self.page == Page::Services && !self.minimized
    }

    /// What of them somebody needs now (SM-REQ-832).
    fn pace_of_services(&self) -> Option<Pace> {
        let is_page = self.is_at_services() && self.services.page.pause != Pause::Yes;
        let is_needed = is_page || self.is_looking() || self.is_looking_at_links();
        is_needed.then(|| Pace {
            interval: self.interval(),
            with_configs: is_page,
        })
    }

    pub(super) fn begin_or_end_services(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.services.timer = None;
        if !self.is_at_services() {
            self.services.page.left();
        }
        if self.pace_of_services().is_some() {
            #[cfg(test)]
            if !self.services.is_read {
                return;
            }
            #[cfg(feature = "trial")]
            if crate::trial::wants("quiet") {
                return;
            }
            let now = Instant::now();
            let mail = self.mail.clone();
            let power = self.reader.hub.as_ref().map(|hub| hub.power());
            let hub = self.services.hub.get_or_insert_with(|| {
                let awake: crate::startup::item::Awake = match power {
                    Some(power) => Arc::new(power),
                    None => Arc::new(|_| Power::Unknown),
                };
                Hub::new(awake, move || mail.send(Letter::Services))
            });
            hub.begin_again(now);
            self.show_services(now, cx);
        }
        self.read_services(window, cx);
    }

    /// Takes in what has come, and asks for more when that is due.
    pub(super) fn read_services(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.services.timer = None;
        let now = Instant::now();
        let pace = self.pace_of_services();
        let hub = self.services.hub.as_mut();
        if hub.zip(pace).is_some_and(|(hub, pace)| hub.tick(pace, now)) {
            self.show_services(now, cx);
            self.arrive(window, cx);
        }
        // After that: it may be of another file by now.
        self.look_at_file(now, cx);
        let (Some(hub), Some(_)) = (&self.services.hub, pace) else {
            return;
        };
        let rest = hub.due(now).saturating_duration_since(now);
        let rest = rest.max(Duration::from_millis(20));
        self.services.timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(rest).await;
            let _ = this.update_in(cx, |this, window, cx| this.read_services(window, cx));
        }));
    }

    /// Also while the page rests: what is shown of the services stays as it was then, and this is no part of that.
    fn look_at_file(&mut self, now: Instant, cx: &mut Context<Self>) {
        let is_there = self.is_at_services();
        let services = &mut self.services;
        let Some(hub) = &mut services.hub else { return };
        let closer = services
            .page
            .closer
            .as_ref()
            .filter(|closer| is_there && closer.fate == Fate::Here);
        let config = closer.and_then(|closer| closer.row.config.as_ref().value());
        let about = hub.look_at(config.and_then(|config| config.native()), now);
        if about != services.about {
            services.about = about;
            cx.notify();
        }
    }

    fn show_services(&mut self, now: Instant, cx: &mut Context<Self>) {
        let Some(hub) = &self.services.hub else {
            return;
        };
        let hosted = hub.states(now).map(|states| Arc::new(Hosted::new(states)));
        self.show_hosted(hosted, cx);
        // While it rests, what was read for another page is not shown there.
        if self.is_at_services() && self.services.page.pause != Pause::Yes {
            if let Some(hub) = &self.services.hub {
                let snapshot = hub.snapshot(now);
                self.show_services_as(snapshot, cx);
            }
        }
    }

    /// The names beside those of processes. A page that rests keeps those it has.
    pub(super) fn show_hosted(&mut self, hosted: Shown<Arc<Hosted>>, cx: &mut Context<Self>) {
        self.services.hosted = hosted.clone();
        if self.is_looking() {
            self.processes.hosted = hosted;
            cx.notify();
        } else if self.is_looking_at_links() {
            self.links.hosted = hosted;
            cx.notify();
        }
    }

    fn show_services_as(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        let services = &mut self.services;
        // It is still of the past until the first new ones come.
        let is_waiting = services.page.pause == Pause::Ending;
        if is_waiting && snapshot.states == Shown::Reading {
            return;
        }
        services.states = snapshot.states;
        services.configs = snapshot.configs;
        services.refused = snapshot.refused;
        let why = lacking(&snapshot.states);
        self.take_rows::<OfServices>(snapshot.rows, |_| why, snapshot.clock, cx);
    }

    fn pause_services(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pause_in::<OfServices>(cx);
        self.begin_or_end_services(window, cx);
    }

    /// Why this one cannot be started or stopped now.
    fn why_not_acted(&self, row: &Row) -> Option<SharedString> {
        let start = row.config.as_ref().value().map(|config| config.start);
        let word = match row.of.is {
            _ if !self.can_act() => words::ACT_NEEDS_READER,
            _ if self.services.acting => words::SWITCH_BUSY,
            _ if self.closing => words::END_CLOSING,
            _ if row.of.key == key(&HSTRING::from(crate::heat::SERVICE)) => words::SERVICE_OWN,
            Is::Starting | Is::Stopping | Is::Resuming | Is::Pausing => words::SERVICE_CHANGES,
            Is::Odd(_) => words::UNSURE,
            Is::Running | Is::Paused if !row.of.stops => words::SERVICE_STAYS,
            Is::Stopped if start == Some(Ok(Start::Disabled)) => words::SERVICE_DISABLED,
            Is::Running | Is::Paused | Is::Stopped => return None,
        };
        Some(word.text())
    }

    /// Starts or stops it, whichever it was drawn with. Windows asks the person.
    fn act_on_service(&mut self, row: &Row, window: &mut Window, cx: &mut Context<Self>) {
        let (name, stops) = (Self::service_name(row), is_to_stop(row));
        if let Some(why) = self.why_not_acted(row) {
            let word = match stops {
                true => words::SERVICE_NOT_STOPPED,
                false => words::SERVICE_NOT_STARTED,
            };
            return self.say(word.with(&[&name, &why]), cx);
        }
        self.services.acting = true;
        let owner = crate::system::handle(window).map(|own| own.0 as isize);
        let (mail, of) = (self.mail.clone(), row.of.name.kept().to_vec());
        let word = match stops {
            true => words::SERVICE_STOPS,
            false => words::SERVICE_STARTS,
        };
        self.say(word.with(&[&name]), cx);
        std::thread::spawn(move || {
            // Before Windows asks: the answer would be of no use.
            let needed = match stops {
                true => crate::services::needed_by(&of),
                false => Vec::new(),
            };
            let how = match (needed.is_empty(), stops) {
                (false, _) => How::Needed(needed.iter().map(Outside::within).collect()),
                (true, true) => How::Did(acts::have(&Act::StopService(of), owner)),
                (true, false) => How::Did(acts::have(&Act::StartService(of), owner)),
            };
            mail.send(Letter::ServiceDone(Came { name, stops, how }));
        });
    }

    fn service_name(row: &Row) -> String {
        name_of(&row.of).within()
    }

    pub(super) fn service_done(&mut self, came: Came, window: &mut Window, cx: &mut Context<Self>) {
        self.services.acting = false;
        let Came { name, stops, how } = came;
        let word = match how {
            How::Needed(all) => {
                let some = all.iter().take(SAID).cloned().collect::<Vec<_>>();
                let some = some.join(&words::LIST.text());
                let why = match all.len() > SAID {
                    true => words::SERVICE_NEEDED_BY_MORE.with(&[&some, &all.len().to_string()]),
                    false => words::SERVICE_NEEDED_BY.with(&[&some]),
                };
                words::SERVICE_NOT_STOPPED.with(&[&name, &why])
            }
            How::Did(outcome) => match (why_not_done(outcome), stops) {
                (None, _) if outcome == Outcome::Unsure => words::SERVICE_AT_IT.with(&[&name]),
                (None, _) if outcome == Outcome::Unknown => words::SERVICE_UNSAID.with(&[&name]),
                (Some(why), true) => words::SERVICE_NOT_STOPPED.with(&[&name, &why]),
                (Some(why), false) => words::SERVICE_NOT_STARTED.with(&[&name, &why]),
                (None, _) if outcome == Outcome::StillAtIt => words::SERVICE_AT_IT.with(&[&name]),
                (None, _) if outcome == Outcome::Ended => words::SERVICE_ENDED.with(&[&name]),
                (None, true) => words::SERVICE_IS_STOPPED.with(&[&name]),
                (None, false) => words::SERVICE_IS_STARTED.with(&[&name]),
            },
        };
        self.say_on(Page::Services, word, cx);
        if let Some(hub) = &mut self.services.hub {
            hub.hurry();
            self.read_services(window, cx);
        }
    }

    fn only_services(&mut self, only: Only, cx: &mut Context<Self>) {
        let services = &mut self.services;
        services.only = only;
        self.search_in::<OfServices>(cx);
    }

    /// Why the place of its file cannot be shown: only when it is certain which file it is (SM-REQ-806).
    fn file_of_service(&self, is_closer: bool) -> Result<Outside, SharedString> {
        let row = self.meant_in::<OfServices>(is_closer)?;
        let not = |why: SharedString| words::OPEN_PLACE_NOT.with(&[&why]);
        let config = match &row.config {
            Shown::Value(config) => config,
            other => {
                return Err(not(
                    lacking(other).map_or_else(Default::default, |l| l.whole())
                ))
            }
        };
        match &config.program {
            Ok(Program::Known { path, .. }) if !path.is_empty() => Ok(path.clone()),
            Ok(_) => Err(not(words::UNSURE.text())),
            Err(lack) => Err(not(Lacking::Unavailable(*lack).whole())),
        }
    }

    fn open_place_of_service(&mut self, is_closer: bool, cx: &mut Context<Self>) {
        match self.file_of_service(is_closer) {
            Ok(path) => self.open_place_of(&path, cx),
            Err(why) => self.say(why, cx),
        }
    }
}
