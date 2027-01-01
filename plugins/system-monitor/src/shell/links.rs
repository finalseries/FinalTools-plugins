//! The page of connections (08): when they are read, and what is said of them there. They are only shown: an address stays an
//! address, and none goes anywhere but the one the person copies by what is for that alone. [`view`] draws the page.

#[cfg(test)]
mod tests;
mod view;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Context, SharedString, Task, Window};

use super::listed::{Fate, List};
use super::processes::Pause;
use super::services::lacking;
use super::{Letter, Page, Shell, LINKS_ORDER, LINKS_SORT};
use crate::flows::client::Listening;
use crate::flows::groups::with_speeds;
use crate::flows::speed::Now;
use crate::links::hub::{Hub, Snapshot};
use crate::links::table::{Field, Only, ORDERS};
use crate::links::{By, Key, Kind, Link};
use crate::processes::field::{Part, State as Lacking};
use crate::processes::Snapshot as Programs;
use crate::services::{Hosted, Service};
use crate::settings::Settings;
use crate::source::{Lack, Shown};
use crate::theme::Palette;
use crate::words;

/// The services in one process. None when it is of none.
type Several = Option<Arc<Vec<Arc<Service>>>>;

/// What is of this page alone among those that are a list.
pub struct OfLinks;

pub struct Links {
    hub: Option<Hub>,
    timer: Option<Task<()>>,
    pub page: List<OfLinks>,
    pub only: Only,
    pub by: By,
    /// How fast all are, which only the service can say.
    pub speeds: Shown<Arc<Now>>,
    /// Only as long as somebody looks at the page: with nobody there the service hears nothing.
    listening: Option<Listening>,
    /// What was read last, for when it is put together in another way.
    last: Option<Snapshot>,
    kinds: Vec<(Kind, Shown<()>)>,
    /// The processes, for the names and the icons of their programs only: which one a connection is of is found elsewhere.
    pub programs: Option<Arc<Programs>>,
    /// Which services run in which process, as of what is shown.
    pub hosted: Shown<Arc<Hosted>>,
    /// Those of the one that is looked at closer, as they were when it was last there: afterwards there may be others in the
    /// same process.
    before: Option<(Key, Several)>,
    /// Tests give the pages what they show, unless they want it read.
    #[cfg(test)]
    pub is_read: bool,
}

impl Links {
    pub fn new(
        order: (Field, bool),
        colors: &Rc<Cell<Palette>>,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Links {
        Links {
            hub: None,
            timer: None,
            page: List::new(order, colors, window, cx),
            only: Only::default(),
            by: By::default(),
            speeds: Shown::Unavailable(Lack::Administrator),
            listening: None,
            last: None,
            kinds: Vec::new(),
            programs: None,
            hosted: Shown::Reading,
            before: None,
            #[cfg(test)]
            is_read: false,
        }
    }

    /// The services of its process, if it is certain which that is.
    fn services_of(&self, of: &Link) -> Option<&Arc<Vec<Arc<Service>>>> {
        self.hosted.as_ref().value()?.of(of.host.id()?)
    }

    /// Those of one that is over. None when they were never known, and none inside when there were none.
    fn services_before(&self, of: &Link) -> Option<&Several> {
        let before = self.before.as_ref().filter(|(key, _)| *key == of.key);
        before.map(|(_, all)| all)
    }

    /// Those it is certain of: of one that is over never those that run there now.
    fn services_known(&self, of: &Link, fate: Fate) -> Option<&Arc<Vec<Arc<Service>>>> {
        match fate {
            Fate::Here => self.services_of(of),
            Fate::Gone(_) => self.services_before(of)?.as_ref(),
            Fate::Unknown(_) => None,
        }
    }

    fn note_services(&mut self) {
        let closer = self.page.closer.as_ref();
        let Some(of) = closer.filter(|closer| closer.fate == Fate::Here) else {
            return;
        };
        if matches!(self.hosted, Shown::Value(_)) {
            let all = self.services_of(&of.row).cloned();
            self.before = Some((of.row.key.clone(), all));
        }
    }
}

/// By what they are in order, and whether the largest is first.
pub fn order_of_links(settings: &Settings) -> (Field, bool) {
    let field = ORDERS[settings.value(LINKS_SORT)];
    (field, settings.value(LINKS_ORDER) == 0)
}

impl Shell {
    fn is_at_links(&self) -> bool {
        self.page == Page::Links && !self.minimized
    }

    /// Whether anybody can see the page, and it is to go on.
    pub(super) fn is_looking_at_links(&self) -> bool {
        self.is_at_links() && self.links.page.pause != Pause::Yes
    }

    pub(super) fn begin_or_end_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.links.timer = None;
        if !self.is_at_links() {
            self.links.page.left();
        }
        if !self.is_looking_at_links() {
            self.links.listening = None;
            return;
        }
        #[cfg(test)]
        if !self.links.is_read {
            return;
        }
        #[cfg(feature = "trial")]
        if crate::trial::wants("quiet") {
            return;
        }
        let now = Instant::now();
        let mail = self.mail.clone();
        let hub = self.links.hub.get_or_insert_with(|| {
            let mail = mail.clone();
            Hub::new(move || mail.send(Letter::Links))
        });
        hub.begin_again(now);
        // What the tests find is not to depend on the computer, and the trial shows what was made up.
        if cfg!(not(any(test, feature = "trial"))) && self.links.listening.is_none() {
            let wake = move || mail.send(Letter::Links);
            self.links.listening = Some(Listening::begin(wake));
        }
        self.show_links(now, cx);
        self.read_links(window, cx);
    }

    /// Takes in what has come, and asks for more when that is due.
    pub(super) fn read_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.links.timer = None;
        let interval = self.interval();
        let is_looking = self.is_looking_at_links();
        let Some(hub) = self.links.hub.as_mut().filter(|_| is_looking) else {
            return;
        };
        let now = Instant::now();
        let is_new = hub.tick(interval, now);
        let rest = hub.due(now).saturating_duration_since(now);
        let rest = rest.max(Duration::from_millis(20));
        self.links.timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(rest).await;
            let _ = this.update_in(cx, |this, window, cx| this.read_links(window, cx));
        }));
        // That they came, or come no more, is not to wait for the connections to be read again.
        let speeds = self.links.listening.as_ref().map(Listening::now);
        let is_other = speeds.is_some_and(|speeds| {
            std::mem::discriminant(&speeds) != std::mem::discriminant(&self.links.speeds)
        });
        if is_new || is_other {
            self.show_links(now, cx);
        }
    }

    fn show_links(&mut self, now: Instant, cx: &mut Context<Self>) {
        #[cfg(feature = "trial")]
        {
            let speeds = crate::trial::links::speeds().ok_or(Lack::Administrator);
            self.links.speeds = speeds.map(Arc::new).into();
        }
        if let Some(listening) = &self.links.listening {
            self.links.speeds = listening.now();
        }
        if let Some(hub) = &self.links.hub {
            let snapshot = hub.snapshot(now);
            self.show_links_as(snapshot, cx);
        }
    }

    fn show_links_as(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        let links = &mut self.links;
        let is_reading = snapshot.kinds.iter().all(|(_, of)| *of == Shown::Reading);
        // It is still of the past until the first new ones come.
        if links.page.pause == Pause::Ending && is_reading {
            return;
        }
        let rows = with_speeds(&snapshot.rows, links.by, &links.speeds);
        let clock = snapshot.clock;
        links.kinds.clone_from(&snapshot.kinds);
        links.last = Some(snapshot);
        let kinds = links.kinds.clone();
        let why = |kind: Kind| {
            let shown = kinds.iter().find(|(of, _)| *of == kind);
            lacking(&shown?.1)
        };
        // As they are shown now, should it be over already. Later ones are of it only once it is known to be still there.
        let closer = self.links.page.closer.as_ref();
        if closer.is_some_and(|closer| self.links.services_before(&closer.row).is_none()) {
            self.links.note_services();
        }
        self.take_rows::<OfLinks>(rows, |key| why(Kind::of(key)), clock, cx);
        self.links.note_services();
    }

    fn pause_links(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pause_in::<OfLinks>(cx);
        self.begin_or_end_links(window, cx);
        self.begin_or_end_services(window, cx);
    }

    /// Puts them together by something else, the fastest first. Many of them are others then, and nothing is said to be gone.
    fn links_by(&mut self, by: By, cx: &mut Context<Self>) {
        if self.links.by == by {
            return;
        }
        self.links.by = by;
        self.links.page.table.choose_none();
        self.links.page.still = None;
        self.links.page.closer = None;
        self.links.before = None;
        let speed = ORDERS.len() - 1;
        self.show_by([(LINKS_ORDER, 0), (LINKS_SORT, speed)], cx);
        if let Some(last) = self.links.last.take() {
            let is_paused = self.links.page.pause;
            self.show_links_as(last, cx);
            self.links.page.pause = is_paused;
        }
        cx.notify();
    }

    fn only_links(&mut self, only: Only, cx: &mut Context<Self>) {
        self.links.only = only;
        self.search_in::<OfLinks>(cx);
    }

    /// The address of the other end of the one that is looked at closer, or why it has none (SM-REQ-839).
    fn remote_of_closer(&self) -> Result<String, SharedString> {
        let closer = self.links.page.closer.as_ref();
        let remote = closer.and_then(|closer| closer.row.remote());
        remote.map(|end| end.text()).ok_or_else(|| {
            let why = Lacking::NotApplicable.whole();
            words::COPY_REMOTE_NOT.with(&[&why])
        })
    }

    /// Nothing but this address, and it is kept from the history and from other devices.
    fn copy_remote(&mut self, cx: &mut Context<Self>) {
        match self.remote_of_closer() {
            Ok(address) => {
                let text = address.encode_utf16().collect();
                self.copy_private(text, Letter::RemoteCopied);
            }
            Err(why) => self.say(why, cx),
        }
    }

    pub(super) fn remote_copied(&mut self, done: bool, cx: &mut Context<Self>) {
        let word = match done {
            true => words::COPIED_REMOTE,
            false => words::NOT_COPIED,
        };
        self.say_on(Page::Links, word.text(), cx);
    }

    /// Those of the process of the one that is looked at closer, one after the other.
    fn services_now(&self, of: &Link) -> Vec<Part> {
        match lacking(&self.links.hosted).filter(|_| of.host.id().is_some()) {
            Some(why) => vec![Part::State(why)],
            None => self.services_cell(of, &self.links.services_of(of).cloned()),
        }
    }

    fn services_cell(&self, of: &Link, all: &Several) -> Vec<Part> {
        if of.host.id().is_none() {
            return of.host.name_cell();
        }
        let Some(all) = all else {
            return vec![Part::Own(words::NO_SERVICES.text())];
        };
        let mut parts = Vec::with_capacity(all.len() * 2);
        for (n, of) in all.iter().enumerate() {
            if n > 0 {
                parts.push(Part::Own(words::LIST.text()));
            }
            let name = crate::services::table::name_of(of);
            parts.push(Part::Outside(name.clone()));
        }
        parts
    }
}
