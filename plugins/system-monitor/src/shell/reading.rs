//! When what is read. There is one hub for all pages: the computer as a whole is read as long as the window is open, for the
//! curves, and the processes only while somebody looks at them (SM-REQ-618).

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Context, Task, Window};

use super::processes::Pause;
use super::{Letter, Page, Shell};
use crate::metrics::hub::{Hub, News, Pace};
use crate::processes::Snapshot;
use crate::settings::{INTERVAL, SECONDS};
use crate::source::Shown;

/// What comes within this time is shown together.
const GATHER: Duration = Duration::from_millis(300);
/// How often the computer is read while nobody looks at it (SM-REQ-618).
const UNSEEN: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Reader {
    /// It stays whatever page there is: a source that hangs would do so for good, and a new one beside it.
    pub hub: Option<Hub>,
    timer: Option<Task<()>>,
    /// Since when there is something that is not shown yet.
    new: Option<Instant>,
    news: News,
    /// Tests give the pages what they show.
    #[cfg(test)]
    pub is_given: bool,
}

impl Reader {
    /// What was there to be shown is of no use any more.
    pub fn forget_processes(&mut self) {
        self.news.processes = false;
    }
}

impl Shell {
    pub(super) fn interval(&self) -> Duration {
        Duration::from_secs(SECONDS[self.settings.value(INTERVAL)])
    }

    /// Whether anybody can see the page of processes, and it is to go on.
    pub(super) fn is_looking(&self) -> bool {
        self.page == Page::Processes && !self.minimized && self.processes.pause != Pause::Yes
    }

    pub(super) fn is_looking_at_computer(&self) -> bool {
        self.page == Page::Performance && !self.minimized
    }

    pub(super) fn is_looking_at_programs(&self) -> bool {
        self.is_looking_at_computer() && self.performance.has_programs()
    }

    fn pace(&self) -> Pace {
        let interval = self.interval();
        #[cfg(feature = "trial")]
        if self.page == Page::All && !self.minimized {
            return Pace::all(interval);
        }
        Pace {
            // Above the processes is what the computer does.
            computer: Some(
                match self.is_looking_at_computer()
                    || self.is_looking()
                    || (self.page == Page::Overview && !self.minimized)
                {
                    true => interval,
                    false => UNSEEN,
                },
            ),
            // And beside the computer, which programs do the most.
            processes: if self.is_looking() || self.is_looking_at_programs() || self.is_sharing() {
                Some(interval)
            } else {
                // The connections have the icons of their programs, and those change seldom.
                self.is_looking_at_links().then_some(interval.max(UNSEEN))
            },
        }
    }

    /// Takes in what has come and asks for more when that is due.
    pub(super) fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reader.timer = None;
        self.begin_or_end_served();
        #[cfg(test)]
        if self.reader.is_given || !matches!(self.page, Page::Processes | Page::Performance) {
            return;
        }
        #[cfg(feature = "trial")]
        if crate::trial::wants("quiet") {
            return;
        }
        #[cfg(feature = "trial")]
        if crate::trial::wants("paused") {
            // It goes on when that is taken back.
            self.read_after(Duration::from_millis(500), window, cx);
            return;
        }
        let now = Instant::now();
        let pace = self.pace();
        let mail = self.mail.clone();
        let reader = &mut self.reader;
        let hub = reader
            .hub
            .get_or_insert_with(|| Hub::new(UNSEEN, move || mail.send(Letter::Read)));
        hub.set_pace(pace, now);
        hub.set_counted(self.served.speeds().and_then(Shown::value));
        hub.tick(now);
        self.performance.model.note(hub, now);
        let news = hub.take_news();
        reader.news.computer |= news.computer;
        reader.news.processes |= news.processes;
        if reader.news != News::default() {
            reader.new.get_or_insert(now);
        }
        let is_all = !hub.is_waiting();
        let is_time = reader
            .new
            .take_if(|new| is_all || now >= *new + GATHER)
            .is_some();
        let due = hub.due(now);
        let due = reader.new.map_or(due, |new| due.min(new + GATHER));
        // Never without a rest, whatever is due.
        let rest = due.saturating_duration_since(now);
        let rest = rest.max(Duration::from_millis(20));
        self.read_after(rest, window, cx);
        if is_time {
            let news = std::mem::take(&mut self.reader.news);
            self.show(news, now, cx);
            self.arrive(window, cx);
        }
    }

    fn read_after(&mut self, rest: Duration, window: &mut Window, cx: &mut Context<Self>) {
        self.reader.timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(rest).await;
            let _ = this.update_in(cx, |this, window, cx| this.read(window, cx));
        }));
    }

    /// Only what somebody looks at is drawn anew.
    fn show(&mut self, news: News, now: Instant, cx: &mut Context<Self>) {
        if news.processes && self.is_looking() {
            self.show_new_processes(now, cx);
        } else if news.computer && self.is_looking() {
            self.make_tiles(now);
            cx.notify();
        }
        if news.processes && self.is_looking_at_programs() {
            self.show_programs(now);
        }
        if news.processes && self.is_looking_at_links() {
            let hub = self.reader.hub.as_ref();
            let read = hub.and_then(|hub| Snapshot::read(hub, now).value());
            self.links.programs = read.map(Arc::new).or(self.links.programs.take());
            cx.notify();
        }
        if news != News::default() && self.is_looking_at_computer() {
            self.show_computer(now, cx);
        }
        if news.computer && self.page == Page::Overview {
            self.update_overview(cx);
        }
        if news.processes {
            self.share_programs(now, cx);
        }
        #[cfg(feature = "trial")]
        if self.page == Page::All && !self.minimized {
            super::trial::all::chosen(self, now);
            cx.notify();
        }
    }
}
