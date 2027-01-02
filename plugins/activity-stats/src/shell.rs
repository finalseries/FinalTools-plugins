//! The window: which page it shows, what is told at its top, and the one question it may be asking. How things are it only
//! shows: [`crate::resident`] decides, and is asked for everything that is pressed here.
//!
//! [`view`] draws it, and [`controls`] has what can be pressed.

mod aloud;
mod controls;
pub mod farewell;
pub mod icons;
mod pages;
mod saying;
mod view;

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    actions, px, Context, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, ScrollHandle, SharedString, Subscription, Window,
};

use crate::app::window::Leaving;
use crate::between::{Hello, ToResident, ToWindow, Way};
use crate::diagnostics::{self, note, Event, Summary};
use crate::frame::{Area as Place, Frame};
use crate::mail::Mail;
use crate::status::{Broken, Choice, Copied, Now, Problem, Span, State};
use crate::store::Failure;
use crate::system::{self, Look, News};
use crate::theme::{palette, Palette};
use crate::words::{self, Word};
use aloud::{Aloud, NEWS_STAY};
use controls::{Controls, Region};
use saying::Saying;

actions!(
    activity_stats,
    [Next, Previous, Dismiss, Down, Up, PageDown, PageUp, Home, End]
);

/// A question's answer does not count sooner than this after it came up, or came to the front again (AS-SAFE-03).
const READY: Duration = Duration::from_millis(500);

pub enum Letter {
    /// From the process that has the icon.
    Resident(Box<ToWindow>),
    News(News),
    /// How much there is in the log.
    Log(u64, Option<Summary>),
    /// Whether it was, and under which number that was asked for.
    LogCleared(u64, bool),
    /// The text for [`Question::CopyInfo`]. This and the one above have the number they were asked for under.
    Info(u64, String),
}

/// What the window is opened with.
pub struct Start {
    pub leaving: Arc<Leaving>,
    pub(crate) mail: Mail<Letter>,
    pub look: Look,
    pub build: u32,
    /// Nobody else of this computer may read what is in the folder of the data.
    pub private: bool,
    /// That folder, as people are told of it.
    pub shown_as: String,
    pub frame: Option<Frame>,
    /// To the process that has the icon, and what that said first.
    pub way: Way,
    pub hello: Hello,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Overview,
    Settings,
    Privacy,
    About,
}

/// Those that can be used, and no others: what is still to be made has none.
pub const PAGES: [Page; 4] = [Page::Overview, Page::Settings, Page::Privacy, Page::About];

impl Page {
    pub fn name(self) -> Word {
        match self {
            Page::Overview => words::OVERVIEW,
            Page::Settings => words::SETTINGS,
            Page::Privacy => words::PRIVACY,
            Page::About => words::ABOUT,
        }
    }

    /// Its name in the file and among the controls.
    fn key(self) -> &'static str {
        match self {
            Page::Overview => "page-overview",
            Page::Settings => "page-settings",
            Page::Privacy => "page-privacy",
            Page::About => "page-about",
        }
    }
}

/// What is asked before it is done.
#[derive(Clone, Debug, PartialEq)]
enum Question {
    ClearLog,
    /// With all of the text that will be in the clipboard.
    CopyInfo(SharedString),
    /// Which of these is to take the place of what cannot be used: that of the number, which is the newest at first.
    UseCopy(Vec<Copied>, u64),
    StartAnew,
    /// That would be lost when it ends now (AS-REQ-213).
    Leave(Span),
}

struct Asking {
    question: Question,
    /// An answer other than the one that changes nothing counts from then on. None until it has been drawn.
    ready: Option<Instant>,
    armed: Armed,
    /// The control that brought it up.
    back: Option<SharedString>,
}

/// A press of a button counts by when it began, and each way to press says that for itself: what else goes down or up
/// meanwhile makes no early press count.
#[derive(Default)]
struct Armed {
    pointer: bool,
    enter: bool,
    space: bool,
    /// Of the press that ends just now.
    counts: bool,
}

impl Armed {
    fn pointer_down(&mut self, event: &MouseDownEvent, is_ready: bool) {
        if event.button == MouseButton::Left {
            self.pointer = is_ready;
        }
    }

    fn pointer_up(&mut self, event: &MouseUpEvent) {
        if event.button == MouseButton::Left {
            self.counts = std::mem::take(&mut self.pointer);
        }
    }

    /// One that is held down says so again and again, and is not pressed anew.
    fn key_down(&mut self, event: &KeyDownEvent, is_ready: bool) {
        if event.is_held {
            return;
        }
        if let Some(key) = self.key(&event.keystroke) {
            *key = is_ready;
        }
    }

    fn key_up(&mut self, event: &KeyUpEvent) {
        if let Some(key) = self.key(&event.keystroke) {
            self.counts = std::mem::take(key);
        }
    }

    /// Both may be down at once.
    fn key(&mut self, keystroke: &Keystroke) -> Option<&mut bool> {
        match &*keystroke.key {
            "enter" => Some(&mut self.enter),
            "space" => Some(&mut self.space),
            _ => None,
        }
    }

    /// By a screen reader, which presses all at once.
    fn at_once(&mut self, is_ready: bool) {
        self.counts = is_ready;
    }

    fn take(&mut self) -> bool {
        std::mem::take(&mut self.counts)
    }
}

/// Whether a button is pressed with that key.
fn presses(keystroke: &Keystroke) -> bool {
    matches!(&*keystroke.key, "enter" | "space")
}

impl Asking {
    fn is_ready(&self) -> bool {
        self.ready.is_some_and(|at| Instant::now() >= at)
    }
}

/// Something told at the top of the window, on every page.
struct Notice {
    key: &'static str,
    title: SharedString,
    what: Option<SharedString>,
    /// It has the mark of what needs attention.
    is_problem: bool,
    does: &'static [Does],
}

impl Notice {
    fn whole(&self) -> SharedString {
        match &self.what {
            Some(what) => format!("{} {what}", self.title).into(),
            None => self.title.clone(),
        }
    }
}

/// What can be done about it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    Dismiss,
    Continue,
    KeepPaused,
    Allow,
    /// About what was recorded and cannot be used (AS-REQ-218).
    UseCopy,
    StartAnew,
    Later,
    Choose,
    ClockIsRight,
}

pub struct Shell {
    leaving: Arc<Leaving>,
    mail: Mail<Letter>,
    way: Way,
    now: Now,
    look: Look,
    build: u32,
    private: bool,
    shown_as: String,

    page: Page,
    /// What is chosen on the first page, and only said with the answer to that.
    with_host: bool,
    /// Pages that broke down, until the person has them tried again.
    broken: HashSet<Page>,
    asking: Option<Asking>,
    /// How many questions there have been.
    asked: u64,
    /// How often something was asked of the other threads, and under which number it is still waited for.
    sought: u64,
    log_by: Option<u64>,
    info_by: Option<u64>,
    clear_by: Option<u64>,
    /// None until it is known, and then whether it could be had.
    log: Option<Option<Summary>>,
    /// The word on what was just done.
    done: Option<Saying>,
    /// What is to become of what cannot be used the person decides another time.
    puts_off: bool,
    /// Notices the person has read.
    dismissed: HashSet<&'static str>,
    /// The notices that were read out.
    told: HashSet<SharedString>,
    /// What a screen reader reads out by itself.
    aloud: Aloud,
    /// A screen reader does not hear what is there from the first moment on.
    heard: bool,

    /// The window is so low, for the size of text there is, that all below the pages' names is scrolled as one.
    is_low: bool,
    controls: RefCell<Controls>,
    page_scroll: ScrollHandle,
    notices_scroll: ScrollHandle,
    /// They do not all fit in the last frame.
    notices_are_long: bool,
    question_scroll: ScrollHandle,
    dressed: Option<bool>,
    _subscriptions: Vec<Subscription>,
}

/// `12.3 MB`, and the like.
fn length(bytes: u64) -> String {
    match bytes {
        0..1000 => format!("{bytes} B"),
        1000..1_000_000 => format!("{:.1} KB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

/// `12,345`.
fn grouped(many: u64) -> String {
    let digits = many.to_string();
    let mut text = String::new();
    for (n, digit) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// So many parts of which `whole` are one, with a place after the point where there is something: what is too little for that
/// is not nothing.
fn parts(many: u64, whole: u64) -> String {
    let tenths = (u128::from(many) * 10 / u128::from(whole)) as u64;
    match (many, tenths % 10) {
        (0, _) => "0".into(),
        _ if tenths == 0 => "<0.1".into(),
        (_, 0) => grouped(tenths / 10),
        (_, rest) => format!("{}.{rest}", grouped(tenths / 10)),
    }
}

/// How far it is, of thousandths of a millimetre.
fn distance(of: u64) -> SharedString {
    const METRE: u64 = 1_000_000;
    match of / METRE {
        0..1000 => words::METRES.with(&[&parts(of, METRE)]),
        _ => words::KILOMETRES.with(&[&parts(of, 1000 * METRE)]),
    }
}

/// Moves what is scrolled there by so much, given its height.
fn scroll_by(handle: &ScrollHandle, by: impl Fn(Pixels) -> Pixels) {
    let mut offset = handle.offset();
    offset.y = (offset.y + by(handle.bounds().size.height)).clamp(-handle.max_offset().y, px(0.));
    handle.set_offset(offset);
}

/// When it was, for the person: to the minute.
fn when(milliseconds: i64) -> String {
    let mut text = crate::time::text(system::local(milliseconds));
    text.truncate(text.len() - ":00".len());
    text
}

/// Why something could not be saved.
fn why(of: Failure) -> SharedString {
    match of {
        Failure::Full => words::WHY_FULL.text(),
        Failure::Denied => words::WHY_DENIED.text(),
        Failure::Busy => words::WHY_BUSY.text(),
        Failure::Other(code) => words::WHY_OTHER.with(&[&code.to_string()]),
    }
}

/// How the program ended the last time.
fn told_of(broken: Broken) -> SharedString {
    let to = when(broken.to);
    match broken.from {
        _ if !broken.recorded => words::ENDED_BADLY_IDLE.text(),
        Some(from) => words::ENDED_BADLY.with(&[&when(from), &to]),
        None => words::ENDED_BADLY_UNKNOWN.with(&[&to]),
    }
}

impl Shell {
    pub fn new(start: Start, window: &mut Window, cx: &mut Context<Self>) -> Shell {
        let mail = start.mail;
        if let Some(own) = system::handle(window) {
            let to = mail.clone();
            let leaving = start.leaving.clone();
            system::listen(own, move |news| match news {
                // Now: the process may be ended as soon as this returns.
                News::SessionEnds => leaving.finish(),
                News::Look => to.send(Letter::News(news)),
            });
        }
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, _| this.may_close(window))
                .unwrap_or(true)
        });
        let letters = mail.clone();
        cx.spawn_in(window, async move |this, cx| loop {
            let letter = letters.next().await;
            let taken = this.update_in(cx, |this, window, cx| this.take(letter, window, cx));
            if taken.is_err() {
                return;
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.heard = true;
                this.read_out(cx);
            });
        })
        .detach();
        let subscriptions = vec![
            cx.observe_window_bounds(window, |this, window, _| this.placed(window)),
            cx.observe_window_activation(window, |this, window, _| {
                if window.is_window_active() {
                    this.wait_again();
                }
            }),
        ];
        let before = start.frame.as_ref().map(|f| f.page.as_str());
        let page = PAGES.into_iter().find(|p| Some(p.key()) == before);
        let now = start.hello.now;
        // What is asked first is there first.
        let page = page.filter(|_| !now.welcome).unwrap_or(Page::Overview);
        let mut shell = Shell {
            leaving: start.leaving,
            mail,
            way: start.way,
            with_host: now.settings.with_host,
            now,
            look: start.look,
            build: start.build,
            private: start.private,
            shown_as: start.shown_as,
            page,
            broken: HashSet::new(),
            asking: None,
            asked: 0,
            sought: 0,
            log_by: None,
            info_by: None,
            clear_by: None,
            log: None,
            done: None,
            puts_off: false,
            dismissed: HashSet::new(),
            told: HashSet::new(),
            aloud: Aloud::default(),
            heard: false,
            is_low: false,
            controls: RefCell::default(),
            page_scroll: ScrollHandle::new(),
            notices_scroll: ScrollHandle::new(),
            notices_are_long: false,
            question_scroll: ScrollHandle::new(),
            dressed: None,
            _subscriptions: subscriptions,
        };
        shell.dress(window);
        shell.read_log();
        shell.placed(window);
        let first = shell.controls.get_mut().handle(shell.page.key(), cx);
        window.focus(&first, cx);
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |this, _, _| {
                this.say(ToResident::Seen);
                #[cfg(feature = "trial")]
                crate::trial::say("ready.txt", &crate::trial::now().to_string());
            });
            cx.notify();
        });
        shell.asks_to_leave(window, cx);
        shell
    }

    fn colors(&self) -> Palette {
        palette(self.now.settings.appearance as usize, &self.look)
    }

    /// The size of text and the title bar, as Windows and the settings want them now.
    fn dress(&mut self, window: &mut Window) {
        window.set_rem_size(px(16. * self.look.text));
        let dark = self.colors().dark;
        if self.dressed.replace(dark) != Some(dark) {
            own_window::dress(window, dark, include_bytes!("window.png"));
        }
    }

    /// Notes where the window is, for the next start.
    fn placed(&self, window: &Window) {
        let bounds = window.window_bounds();
        let maximized = !matches!(bounds, gpui::WindowBounds::Windowed(_));
        let bounds = bounds.get_bounds();
        let scale = window.scale_factor();
        let area = Place {
            x: f32::from(bounds.origin.x) * scale,
            y: f32::from(bounds.origin.y) * scale,
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
        };
        self.leaving.is_at(Frame {
            area,
            maximized,
            page: self.page.key().to_owned(),
        });
    }

    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != page {
            self.page = page;
            self.page_scroll.set_offset(gpui::Point::default());
            self.done = None;
            (self.info_by, self.clear_by) = (None, None);
            self.read_out(cx);
            self.placed(window);
            if page == Page::Settings {
                self.read_log();
            }
        }
        cx.notify();
    }

    fn say(&self, what: ToResident) {
        self.way.say(what);
    }

    fn seeks(&mut self) -> u64 {
        self.sought += 1;
        self.sought
    }

    fn read_log(&mut self) {
        let (number, mail) = (self.seeks(), self.mail.clone());
        self.log_by = Some(number);
        std::thread::spawn(move || mail.send(Letter::Log(number, diagnostics::summary())));
    }

    fn hear(&mut self, what: ToWindow, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            ToWindow::Show(number) => {
                if let Some(own) = system::handle(window) {
                    system::bring_forward(own);
                }
                self.wait_again();
                // Whoever calls it is to come to what has to be answered first.
                if self.now.welcome {
                    self.go(Page::Overview, window, cx);
                }
                self.say(ToResident::Shown(number));
            }
            ToWindow::Now(now) => self.is_now(now, window, cx),
            ToWindow::Language(language) => {
                lang::told(&language);
                self.in_another_language(window, cx);
            }
            // These two are heard before they come here.
            ToWindow::Hello(_) | ToWindow::Quit => {}
        }
    }

    pub(crate) fn take(&mut self, letter: Letter, window: &mut Window, cx: &mut Context<Self>) {
        match letter {
            Letter::Resident(what) => self.hear(*what, window, cx),
            Letter::News(_) => {
                self.look = Look::now();
                self.dress(window);
            }
            // How it was before it was asked for again is not how it is.
            Letter::Log(number, log) if self.log_by == Some(number) => self.log = Some(log),
            Letter::Log(..) => {}
            Letter::LogCleared(number, is_done) => {
                // On another page nobody is told of what was done on this one.
                if self.clear_by == Some(number) {
                    self.is_done(match is_done {
                        true => words::LOG_CLEARED,
                        false => words::LOG_NOT_CLEARED,
                    });
                }
                self.read_log();
            }
            Letter::Info(number, text) if self.info_by == Some(number) => {
                self.ask(Question::CopyInfo(text.into()), window, cx);
            }
            // The person has gone on to something else since.
            Letter::Info(..) => {}
        }
        self.read_out(cx);
        cx.notify();
    }

    /// The process is in another language by now.
    fn in_another_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Some of it may be in the one that was there before.
        if self.info_by.is_some() {
            self.collect_info();
        }
        // What it has to copy is in the other one.
        if matches!(self.question(), Some(Question::CopyInfo(_))) {
            self.settle(window, cx);
        }
        if let Some(done) = &mut self.done {
            done.in_another_language();
        }
        window.set_window_title(&words::NAME.text());
    }

    fn question(&self) -> Option<&Question> {
        self.asking.as_ref().map(|a| &a.question)
    }

    /// The person wants to end it, and something would be lost by that.
    fn asks_to_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asks = match self.question() {
            Some(Question::Leave(of)) => Some(*of),
            _ => None,
        };
        match self.now.leaves {
            Some(of) if asks != Some(of) => self.ask(Question::Leave(of), window, cx),
            None if asks.is_some() => drop(self.settle(window, cx)),
            _ => {}
        }
    }

    fn is_now(&mut self, now: Now, window: &mut Window, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.now, now);
        // The same is something new when it comes again.
        for problem in Problem::ALL {
            if !self.now.problems.contains(&problem) {
                self.dismissed.remove(key_of(problem));
            }
        }
        if self.now.stays != before.stays {
            self.dismissed.remove("stays");
        }
        if self.now.stats.choice != before.stats.choice {
            // What was to be chosen from is not there any more.
            if matches!(
                self.question(),
                Some(Question::UseCopy(..) | Question::StartAnew)
            ) {
                self.settle(window, cx);
            }
            self.puts_off &= self.now.stats.choice.is_some();
        }
        self.asks_to_leave(window, cx);
        if self.now.state != before.state {
            let state = words::of_state(self.now.state).text();
            self.aloud.news(&words::STATE_IS.with(&[&state]));
            self.done = None;
        }
        if self.now.settings.appearance != before.settings.appearance {
            self.dress(window);
        }
    }

    /// It is told of though the last one was called the same.
    fn is_done(&mut self, word: Word) {
        if let Some(before) = self.done.replace(word.into()) {
            self.told.remove(&before.text());
        }
    }

    /// What is to be told, the most pressing first.
    fn notices(&self) -> Vec<Notice> {
        let mut all: Vec<_> = self
            .now
            .problems
            .iter()
            .filter(|p| !self.dismissed.contains(key_of(**p)))
            .map(|problem| {
                let (what, does) = self.about(*problem);
                Notice {
                    key: key_of(*problem),
                    title: words::of(*problem)[0].text(),
                    what: Some(what),
                    is_problem: true,
                    does,
                }
            })
            .collect();
        let of = |key, title, does| Notice {
            key,
            title,
            what: None,
            is_problem: false,
            does,
        };
        if let Some(broken) = self.now.broken {
            all.push(of("broken", told_of(broken), &[Does::Dismiss]));
        }
        if let Some((from, to)) = self.now.lost {
            let lost = words::LOST.with(&[&when(from), &when(to)]);
            all.push(of("lost", lost, &[Does::Dismiss]));
        }
        if let Some(name) = &self.now.stats.kept {
            let place = format!("{}\\{name}", self.shown_as);
            let kept = words::KEPT_AS.with(&[&place]);
            all.push(of("kept", kept, &[Does::Dismiss]));
        }
        let hangs_on_window = self.now.state != State::NotStarted && !self.now.asks;
        match self.now.stays {
            _ if !hangs_on_window || self.dismissed.contains("stays") => {}
            Some(true) => {}
            Some(false) => all.push(of(
                "stays",
                words::WILL_STOP.text(),
                &[Does::Allow, Does::Dismiss],
            )),
            None => all.push(of("stays", words::CANNOT_STAY.text(), &[Does::Dismiss])),
        }
        if let Some(done) = &self.done {
            all.push(of("done", done.text(), &[Does::Dismiss]));
        }
        all
    }

    /// What a problem means, and what can be done about it.
    fn about(&self, problem: Problem) -> (SharedString, &'static [Does]) {
        let what = words::of(problem)[1];
        let stats = &self.now.stats;
        match problem {
            Problem::StateUnread => (what.text(), &[Does::Continue, Does::KeepPaused]),
            // Nothing is the matter any more once it is read.
            Problem::SettingsUnread => (what.text(), &[Does::Dismiss]),
            Problem::ClockDoubt => (what.text(), &[Does::ClockIsRight]),
            Problem::StatsNotSaved => {
                let why = stats.why.map(why).unwrap_or_default();
                let since = stats.unsaved.map(when).unwrap_or_default();
                (what.with(&[&why, &since]), &[])
            }
            Problem::StatsDamaged | Problem::StatsMissing | Problem::StatsChanged => {
                let Some(choice) = &stats.choice else {
                    return (what.text(), &[]);
                };
                self.about_choice(what, choice)
            }
            _ => (what.text(), &[]),
        }
    }

    fn about_choice(&self, what: Word, choice: &Choice) -> (SharedString, &'static [Does]) {
        let has_copies = !choice.copies.is_empty();
        let can = match has_copies {
            true => words::CHOOSE_WHAT,
            false => words::CHOOSE_NONE,
        };
        let failed = choice.failed.then(|| words::CHOOSE_FAILED.text());
        let all = [Some(what.text()), failed, Some(can.text())];
        // There is a space after a sentence in English, and none in Chinese.
        let between = match lang::current() {
            lang::Lang::Zh => "",
            lang::Lang::En => " ",
        };
        let all: Vec<_> = all.iter().flatten().map(|t| t.as_str()).collect();
        let does: &[Does] = match (self.puts_off, has_copies) {
            (true, _) => &[Does::Choose],
            (false, true) => &[Does::UseCopy, Does::StartAnew, Does::Later],
            (false, false) => &[Does::StartAnew, Does::Later],
        };
        (all.join(between).into(), does)
    }

    /// Has a screen reader read out what is new at the top, wherever it is.
    fn read_out(&mut self, cx: &mut Context<Self>) {
        if !self.heard {
            return;
        }
        let now: Vec<_> = self.notices().iter().map(Notice::whole).collect();
        let new = now.iter().filter(|t| !self.told.contains(*t));
        let new: Vec<_> = new.map(|t| t.as_str()).collect();
        if !new.is_empty() {
            self.aloud.news(&new.join(" "));
            cx.notify();
        }
        // Nobody who looks there later is to find what is over.
        if self.told.iter().any(|t| !now.contains(t)) {
            self.aloud.clears();
            cx.notify();
        }
        self.told = now.into_iter().collect();
    }

    /// What is to be read out is drawn now.
    fn said_is_drawn(&mut self, cx: &mut Context<Self>) {
        if !self.aloud.is_drawn() {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NEWS_STAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.aloud.goes_on() {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn does(&mut self, does: Does, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        match does {
            Does::Dismiss => match key {
                "done" => self.done = None,
                "broken" => self.say(ToResident::Read),
                "lost" => self.say(ToResident::ReadLost),
                "kept" => self.say(ToResident::ReadKept),
                _ => drop(self.dismissed.insert(key)),
            },
            Does::Continue => self.say(ToResident::Continue),
            Does::KeepPaused => self.say(ToResident::Pause),
            Does::Allow => self.say(ToResident::Stay),
            Does::UseCopy => {
                let copies = self.now.stats.choice.iter().flat_map(|c| &c.copies);
                let copies: Vec<_> = copies.copied().collect();
                if let Some(newest) = copies.first().map(|c| c.number) {
                    self.ask(Question::UseCopy(copies, newest), window, cx);
                }
            }
            Does::StartAnew => self.ask(Question::StartAnew, window, cx),
            Does::Later => self.puts_off = true,
            Does::Choose => self.puts_off = false,
            Does::ClockIsRight => self.say(ToResident::ClockIsRight),
        }
        // The same is something new when it comes again.
        self.read_out(cx);
        cx.notify();
    }

    /// The one button for recording.
    fn switch(&mut self) {
        self.say(match self.now.state {
            State::NotStarted | State::Paused => ToResident::Continue,
            State::Recording | State::Unable => ToResident::Pause,
        });
    }

    fn ask(&mut self, question: Question, window: &mut Window, cx: &mut Context<Self>) {
        self.settle(window, cx);
        let controls = self.controls.get_mut();
        let back = controls.focused(window);
        let first = controls.handle(controls::CANCEL, cx);
        self.asked += 1;
        self.info_by = None;
        let number = self.asked;
        self.asking = Some(Asking {
            question,
            ready: None,
            armed: Armed::default(),
            back,
        });
        self.question_scroll.set_offset(gpui::Point::default());
        window.focus(&first, cx);
        // It counts from when it can be seen, however long that takes: the second frame begins when the first is there.
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |this, _, _| this.is_drawn(number));
            cx.notify();
        });
        cx.notify();
    }

    /// The question of that number can be seen. Another may have come instead of it.
    fn is_drawn(&mut self, number: u64) {
        let asking = self.asking.as_mut().filter(|_| self.asked == number);
        if let Some(asking) = asking {
            asking.ready.get_or_insert_with(|| Instant::now() + READY);
        }
    }

    /// The question is as if it had just come up. One that has not been drawn waits for that all the same.
    fn wait_again(&mut self) {
        if let Some(asking) = &mut self.asking {
            asking.ready = asking.ready.map(|_| Instant::now() + READY);
            asking.armed = Armed::default();
        }
    }

    /// The question goes, and the keyboard is where it was before it.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Question> {
        let asking = self.asking.take()?;
        let back = asking.back.unwrap_or_else(|| self.page.key().into());
        let back = self.controls.get_mut().handle(back, cx);
        window.focus(&back, cx);
        cx.notify();
        Some(asking.question)
    }

    /// The person wants nothing of it.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Question::Leave(_)) = self.settle(window, cx) {
            self.now.leaves = None;
            self.say(ToResident::Return);
        }
    }

    /// Another copy is the one that is to be used, if that is confirmed.
    fn choose_copy(&mut self, number: u64, cx: &mut Context<Self>) {
        if let Some(Question::UseCopy(_, chosen)) = self.asking.as_mut().map(|a| &mut a.question) {
            *chosen = number;
            cx.notify();
        }
    }

    /// The button that does it is pressed, or let go.
    fn arm(&mut self, with: impl FnOnce(&mut Armed, bool)) {
        if let Some(asking) = &mut self.asking {
            let is_ready = asking.is_ready();
            with(&mut asking.armed, is_ready);
        }
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asking = self.asking.as_mut();
        if !asking.is_some_and(|a| a.armed.take() && a.is_ready()) {
            return;
        }
        match self.settle(window, cx) {
            Some(Question::ClearLog) => {
                let (number, mail) = (self.seeks(), self.mail.clone());
                self.clear_by = Some(number);
                std::thread::spawn(move || {
                    mail.send(Letter::LogCleared(number, diagnostics::clear()));
                });
            }
            Some(Question::CopyInfo(text)) => {
                self.is_done(match copy(&text) {
                    true => words::INFO_COPIED,
                    false => words::INFO_NOT_COPIED,
                });
                self.read_out(cx);
            }
            Some(Question::UseCopy(_, number)) => self.say(ToResident::Choose(Some(number))),
            Some(Question::StartAnew) => self.say(ToResident::Choose(None)),
            Some(Question::Leave(_)) => {
                self.now.leaves = None;
                self.say(ToResident::Abandon);
            }
            None => {}
        }
    }

    /// Puts together what a report needs. It comes back with the question that shows it. No name of the computer, of the
    /// account or of a file is in it (AS-REQ-125, 126).
    fn collect_info(&mut self) {
        let (now, build, mail) = (self.now.clone(), self.build.to_string(), self.mail.clone());
        let number = self.seeks();
        self.info_by = Some(number);
        std::thread::spawn(move || {
            let on = |is| if is { words::ON } else { words::OFF };
            let line = |what: Word, is: SharedString| {
                words::INFO_LINE.with(&[&what.text(), &is]).to_string()
            };
            let codes: Vec<_> = now.problems.iter().map(|p| p.code().to_string()).collect();
            let codes = match codes.is_empty() {
                true => words::INFO_NONE.text(),
                false => codes.join(" ").into(),
            };
            let stays = now.stays.map_or(words::UNAVAILABLE, on);
            let mut lines = vec![
                words::INFO_PROGRAM
                    .with(&[env!("CARGO_PKG_VERSION"), &build])
                    .to_string(),
                line(words::INFO_STATE, words::of_state(now.state).text()),
                line(words::INFO_PROBLEMS, codes),
                line(words::WITH_HOST, on(now.settings.with_host).text()),
                line(words::BACKGROUND, stays.text()),
            ];
            match diagnostics::summary().zip(diagnostics::last()) {
                Some((log, last)) => {
                    let of = [log.files.to_string(), length(log.bytes)];
                    lines.push(words::INFO_LOG.with(&[&of[0], &of[1]]).to_string());
                    lines.push(last);
                }
                None => lines.push(words::INFO_NO_LOG.text().to_string()),
            }
            mail.send(Letter::Info(number, lines.join("\n")));
        });
    }

    /// Whether the window may close now. Where there is no icon in the taskbar it stays there itself, as long as anything is
    /// recorded: nobody would know of it otherwise (AS-EDGE-107).
    fn may_close(&mut self, #[cfg_attr(test, expect(unused))] window: &mut Window) -> bool {
        if self.now.problems.contains(&Problem::NoIcon) && self.now.outlives_window() {
            // The windows of GPUI's tests cannot: there it is only looked at that it stays.
            #[cfg(not(test))]
            window.minimize_window();
            return false;
        }
        self.say(ToResident::Closes);
        self.leaving.finish();
        true
    }

    /// A page broke down while it was drawn.
    fn broke(&mut self, page: Page) {
        note(Event::PageFailed(page as u32));
        self.broken.insert(page);
        let text = words::PAGE_FAILED.with(&[&page.name().text()]);
        let what = words::PAGE_FAILED_WHAT.text();
        self.aloud.news(&format!("{text} {what}"));
    }

    fn retry_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.broken.remove(&page);
        self.aloud.clears();
        cx.notify();
    }

    /// Moves what is shown by so much, given its height: the question if there is one, what is told at the top if the
    /// keyboard is there and not all of it fits, or else the page.
    fn scroll(&self, by: impl Fn(Pixels) -> Pixels, window: &Window, cx: &mut Context<Self>) {
        let is_at_notices = self.controls.borrow().region(window) == Some(Region::Notices);
        let handle = match self.asking {
            Some(_) => &self.question_scroll,
            None if is_at_notices && self.notices_are_long => &self.notices_scroll,
            None => &self.page_scroll,
        };
        scroll_by(handle, by);
        cx.notify();
    }

    /// What is scrolled there, with the controls in it.
    fn scrolled(&self, region: Region) -> Option<&ScrollHandle> {
        match region {
            Region::Notices => Some(&self.notices_scroll),
            Region::Page => Some(&self.page_scroll),
            Region::Choices => Some(&self.question_scroll),
            // Only the text is; the answers stay below it.
            Region::Question => None,
        }
    }
}

fn key_of(problem: Problem) -> &'static str {
    match problem {
        Problem::StatsLater => "stats-later",
        Problem::StatsDamaged => "stats-damaged",
        Problem::StatsMissing => "stats-missing",
        Problem::StatsNotConverted => "stats-not-converted",
        Problem::StatsBusy => "stats-busy",
        Problem::StatsChanged => "stats-changed",
        Problem::StatsNotSaved => "stats-not-saved",
        Problem::ClockDoubt => "clock-doubt",
        Problem::NoCopies => "no-copies",
        Problem::StateUnread => "state-unread",
        Problem::NoKeyboard => "no-keyboard",
        Problem::NoMouse => "no-mouse",
        Problem::StateNotSaved => "state-not-saved",
        Problem::NotSaved => "not-saved",
        Problem::SettingsUnread => "settings-unread",
        Problem::SettingsNotSaved => "settings-not-saved",
        Problem::NoIcon => "no-icon",
    }
}

fn copy(text: &str) -> bool {
    #[cfg(feature = "trial")]
    if crate::trial::wants("clipboard") {
        crate::trial::say("copied.txt", text);
        return true;
    }
    crate::clipboard::copy(text).is_ok()
}

#[cfg(test)]
mod tests;
