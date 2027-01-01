//! The window: which page it shows, what is told at its top, and the one question it may be asking.
//!
//! [`view`] draws it, and [`controls`] has what can be pressed.

mod acts;
mod aloud;
mod background;
mod controls;
pub mod farewell;
mod going;
mod heat;
mod history;
pub mod icons;
mod links;
mod listed;
mod overview;
mod pages;
mod performance;
mod processes;
mod reading;
mod saying;
mod served;
mod services;
mod startup;
mod steady;
#[cfg(feature = "trial")]
mod trial;
mod values;
mod view;

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    actions, px, Context, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, ScrollHandle, SharedString, Subscription, Window,
};

use crate::between::{Hello, ToWindow, Way};
use crate::diagnostics::{self, note, End as Ended, Event, Summary};
use crate::ending::Ending;
use crate::frame::{Area as Place, Frame};
use crate::keys::With;
use crate::mail::Mail;
use crate::metrics::identity::Identity;
use crate::running::Before;
use crate::settings::keeper::{Answer, Ask as Keep};
use crate::settings::store::{ChoiceFailure, Failure, NotCleared, Offer, Pick, State, Why};
use crate::settings::{
    Settings, Tell, APPEARANCE, HISTORY, ITEMS, KEEP, LINKS_ORDER, LINKS_SORT, SERVICES_ORDER,
    SERVICES_SORT, SHORTCUT,
};
use crate::source::{Lack, Shown};
use crate::stop::guard::Ours;
use crate::stop::{self, Stopper};
use crate::system::{self, Look, News};
use crate::theme::{palette, Palette};
use crate::words::{self, Word};
use aloud::{Aloud, NEWS_STAY};
use background::Background;
use controls::{Controls, Region};
use going::Going;
use heat::Heat;
use history::{Asked, History};
use links::{order_of_links, Links};
use performance::Performance;
use processes::{CommandLine, Copied, NotCopied, Processes};
use reading::Reader;
use saying::Saying;
use services::{order_of_services, Services};

actions!(
    system_monitor,
    [Next, Previous, Dismiss, Find, CopyThis, Down, Up, PageDown, PageUp, Home, End]
);

/// A question's answer does not count sooner than this after it came up, or came to the front again (SM-REQ-932).
const READY: Duration = Duration::from_millis(500);

pub enum Letter {
    Keeper(Answer),
    /// From the process that has the icon.
    Resident(ToWindow),
    /// Pressed in the field for a combination: which choosing that was for, the key, what was held with it, and whether that
    /// was the key of Windows, too.
    Pressed(u64, u16, With, bool),
    News(News),
    /// How much there is in the log.
    Log(Option<Summary>),
    LogCleared(Result<(), NotCleared>),
    /// The text for [`Question::CopyInfo`], what it is for, and the language it is in.
    Info(InfoFor, lang::Lang, String),
    /// Something may have come of what is read.
    Read,
    /// The same of what is started when the person signs in.
    Startup,
    /// The same of the services, and of the connections.
    Services,
    Links,
    /// Of the files of the history.
    /// With the number of the one that has read it.
    History(u64, crate::history::view::Got),
    /// Whether the process somebody wants to go to is still the one that was shown.
    Checked(u64, Result<Identity, Word>),
    RemoteCopied(bool),
    /// Which originals of its records there are, and whether they were removed.
    RecordsKept(u64, Option<Vec<String>>),
    RecordsCleared(Result<(), NotCleared>),
    /// From the page it was asked for on.
    Copied(Page, Result<Copied, NotCopied>),
    CommandCopied(bool),
    /// Whether the place of a file was shown.
    Place(Result<(), system::NoPlace>),
    /// Of the operation of that number.
    Ends(u64, stop::News),
    /// Whether all was kept, before the window closes.
    Kept(Result<(), Failure>),
    /// What gives the temperature of the processor was found to be there, or not.
    Heat,
    /// It was put into place or taken away, or not.
    HeatDone(crate::heat::ask::Verb, crate::heat::ask::Outcome),
    /// One that is started for every account was switched, or not: which, whether off, and what came of it.
    StartupDone(crate::startup::Key, bool, crate::acts::Outcome),
    /// A service was started or stopped, or not.
    ServiceDone(services::Came),
    #[cfg(feature = "trial")]
    Trial,
}

/// What the information for a report is put together for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InfoFor {
    /// The person wants it, for the so many-th time: the question comes up with it.
    Person(u64),
    /// The question of that number, which is there and has it in another language. Once that is answered it is for nobody.
    /// It was `wanted` for the so many-th time as well: of two that are put together, the later one counts.
    Question { asked: u64, wanted: u64 },
}

/// What the window is opened with.
pub struct Start {
    pub settings: Settings,
    pub ending: Arc<Ending>,
    pub(crate) mail: Mail<Letter>,
    pub before: Before,
    pub look: Look,
    pub elevated: bool,
    pub build: u32,
    /// The folder of the data, as people are told of it.
    pub shown_as: String,
    /// It was made sure that nobody else may read what is in it.
    pub private: bool,
    /// What is never ended because it is this program's own.
    pub ours: Arc<Ours>,
    pub frame: Option<Frame>,
    /// To the process that has the icon, and what that said first.
    pub way: Way,
    pub hello: Hello,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    #[cfg(feature = "trial")]
    Trial,
    /// Every value there is, as it was read.
    #[cfg(feature = "trial")]
    All,
    Processes,
    Performance,
    Overview,
    Startup,
    Services,
    Links,
    History,
    Settings,
    Privacy,
    About,
}

/// Those that can be used, and no others (SM-REQ-106).
pub const PAGES: &[Page] = &[
    #[cfg(feature = "trial")]
    Page::Trial,
    #[cfg(feature = "trial")]
    Page::All,
    Page::Overview,
    Page::Processes,
    Page::Performance,
    Page::History,
    Page::Startup,
    Page::Services,
    Page::Links,
    Page::Settings,
    Page::Privacy,
    Page::About,
];

impl Page {
    pub fn name(self) -> Word {
        match self {
            #[cfg(feature = "trial")]
            Page::Trial => words::trial::TRIAL,
            #[cfg(feature = "trial")]
            Page::All => words::trial::ALL_VALUES,
            Page::Processes => words::PROCESSES,
            Page::Overview => words::OVERVIEW,
            Page::Performance => words::PERFORMANCE,
            Page::Startup => words::STARTUP,
            Page::Services => words::SERVICES,
            Page::Links => words::LINKS,
            Page::History => words::HISTORY_PAGE,
            Page::Settings => words::SETTINGS,
            Page::Privacy => words::PRIVACY,
            Page::About => words::ABOUT,
        }
    }

    /// Its name in the file and among the controls.
    fn key(self) -> &'static str {
        match self {
            #[cfg(feature = "trial")]
            Page::Trial => "page-trial",
            #[cfg(feature = "trial")]
            Page::All => "page-all",
            Page::Processes => "page-processes",
            Page::Overview => "page-overview",
            Page::Performance => "page-performance",
            Page::Startup => "page-startup",
            Page::Services => "page-services",
            Page::Links => "page-links",
            Page::History => "page-history",
            Page::Settings => "page-settings",
            Page::Privacy => "page-privacy",
            Page::About => "page-about",
        }
    }
}

/// What is asked before it is done.
#[derive(Clone, Debug, PartialEq)]
enum Question {
    Reset,
    ClearLog,
    ClearKept,
    /// The originals of the records of what was switched off.
    ClearRecords,
    /// To switch on what is started when the person signs in, although it may be another by now.
    Enable(Box<startup::Enabling>),
    /// With all of the text that will be in the clipboard.
    CopyInfo(SharedString),
    /// With what was shown when it was asked (SM-EDGE-411).
    CopyCommand(CommandLine),
    /// What is deleted of the history, or of what was put aside of it.
    History(Asked),
    /// To end processes: which, [`processes`] has.
    End,
    /// To close with changes that cannot be kept (SM-REQ-210).
    Leave(Failure),
    /// To read as an administrator, and whether with the temperature of the processor, where there is any use in that. The only
    /// one that comes by itself, and once: also where another account has put the service there, as `is_there` says.
    Reader {
        heat: Option<bool>,
        is_there: bool,
    },
}

struct Asking {
    question: Question,
    /// An answer other than the one that changes nothing counts from then on. None until it has been drawn.
    ready: Option<Instant>,
    /// What it asks about is still to come in the language that is shown now. Until then only the other answer counts.
    waits: bool,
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
        !self.waits && self.ready.is_some_and(|ready| Instant::now() >= ready)
    }
}

/// Something told at the top. It takes nothing away from the person: all else can be used meanwhile.
struct Notice {
    key: &'static str,
    text: SharedString,
    does: Vec<Does>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Dismiss,
    Retry,
    Choose(Pick),
    /// Shows what became of each process.
    Each,
    /// Goes to where the rights are explained.
    About,
    /// Goes to the history.
    History,
}

pub struct Shell {
    settings: Settings,
    ending: Arc<Ending>,
    mail: Mail<Letter>,
    before: Before,
    look: Look,
    elevated: bool,
    /// As if the program were in its place that does what an administrator may.
    #[cfg(test)]
    has_acts: bool,
    build: u32,
    shown_as: String,
    private: bool,

    page: Page,
    /// The window is only in the task bar.
    minimized: bool,
    reader: Reader,
    processes: Processes,
    performance: Performance,
    overview: overview::Overview,
    startup: startup::Startup,
    services: Services,
    links: Links,
    history: History,
    going: Going,
    background: Background,
    heat: Heat,
    served: served::Served,
    /// Pages that broke down, until the person has them tried again.
    broken: HashSet<Page>,
    asking: Option<Asking>,
    /// How many questions there have been.
    asked: u64,
    /// How often the information for a report was wanted, by the person or for a question that is there.
    info_wanted: u64,
    log: Shown<Summary>,
    /// The word on what was just done.
    done: Option<Saying>,
    /// Notices the person has read.
    dismissed: HashSet<&'static str>,
    /// The notices that were read out.
    told: HashSet<SharedString>,
    /// What a screen reader reads out by itself.
    aloud: Aloud,
    /// A screen reader does not hear what is there from the first moment on.
    heard: bool,
    /// It is waited for the settings to be kept, and then the window closes. They cannot be changed meanwhile.
    closing: bool,

    controls: RefCell<Controls>,
    page_scroll: ScrollHandle,
    notices_scroll: ScrollHandle,
    /// They do not all fit in the last frame.
    notices_are_long: bool,
    question_scroll: ScrollHandle,
    dressed: Option<bool>,
    #[cfg(feature = "trial")]
    trial: trial::Page,
    _subscriptions: Vec<Subscription>,
}

pub fn title(elevated: bool) -> SharedString {
    match elevated {
        true => words::TITLE_ADMINISTRATOR.text(),
        false => words::NAME.text(),
    }
}

/// `12.3 MB`, and the like.
fn length(bytes: u64) -> String {
    match bytes {
        0..1000 => format!("{bytes} B"),
        1000..1_000_000 => format!("{:.1} KB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

/// Moves what is scrolled there by so much, given its height.
fn scroll_by(handle: &ScrollHandle, by: impl Fn(Pixels) -> Pixels) {
    let mut offset = handle.offset();
    offset.y = (offset.y + by(handle.bounds().size.height)).clamp(-handle.max_offset().y, px(0.));
    handle.set_offset(offset);
}

impl Shell {
    pub fn new(start: Start, window: &mut Window, cx: &mut Context<Self>) -> Shell {
        let mail = start.mail;
        let background = Background::new(start.way, start.hello.now);
        if let Some(own) = system::handle(window) {
            let to = mail.clone();
            system::listen_to_keys(
                own,
                background.listens.clone(),
                move |number, key, with, windows| {
                    to.send(Letter::Pressed(number, key, with, windows));
                },
            );
            let to = mail.clone();
            let ending = start.ending.clone();
            let was_minimized = std::cell::Cell::new(false);
            system::listen(own, move |news| match news {
                // Now: the process may be ended as soon as this returns.
                News::SessionEnds => ending.finish(Ended::Session),
                News::SessionStays => ending.stay(),
                News::Minimized(is) if was_minimized.replace(is) == is => {}
                News::Look | News::Minimized(_) => to.send(Letter::News(news)),
            });
        }
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.may_close(window, cx))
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
        let widths = start.frame.as_ref().map(|f| f.columns.clone());
        let colors = palette(start.settings.value(APPEARANCE), &start.look);
        let stopper = Stopper::new(start.ours, start.ending.brake.clone());
        let processes = Processes::new(&start.settings, widths, colors, stopper, window, cx);

        let startup = startup::Startup::new(&processes.colors, window, cx);
        let order = order_of_services(&start.settings);
        let services = Services::new(order, &processes.colors, window, cx);
        let order = order_of_links(&start.settings);
        let links = Links::new(order, &processes.colors, window, cx);

        let before = start.frame.as_ref().map(|f| f.page.as_str());
        let page = PAGES.iter().copied().find(|p| Some(p.key()) == before);
        #[cfg(feature = "trial")]
        let page = page.or(Some(Page::Trial));
        let mut shell = Shell {
            settings: start.settings,
            ending: start.ending,
            mail,
            before: start.before,
            look: start.look,
            elevated: start.elevated,
            #[cfg(test)]
            has_acts: false,
            build: start.build,
            shown_as: start.shown_as,
            private: start.private,
            page: page.unwrap_or(Page::Processes),
            minimized: false,
            reader: Reader::default(),
            processes,
            performance: Performance::default(),
            overview: overview::Overview::new(),
            startup,
            services,
            links,
            history: History::default(),
            going: Going::default(),
            background,
            heat: Heat::default(),
            served: served::Served::default(),
            broken: HashSet::new(),
            asking: None,
            asked: 0,
            info_wanted: 0,
            log: Shown::Reading,
            done: None,
            dismissed: HashSet::new(),
            told: HashSet::new(),
            aloud: Aloud::default(),
            heard: false,
            closing: false,
            controls: RefCell::default(),
            page_scroll: ScrollHandle::new(),
            notices_scroll: ScrollHandle::new(),
            notices_are_long: false,
            question_scroll: ScrollHandle::new(),
            dressed: None,
            #[cfg(feature = "trial")]
            trial: trial::Page::default(),
            _subscriptions: subscriptions,
        };
        shell.dress(window);
        shell.read_log();
        shell.read_startup_kept();
        shell.placed(window);
        let first = shell.controls.get_mut().handle(shell.page.key(), cx);
        window.focus(&first, cx);
        shell.processes_opened(window, cx);
        shell.sync_keys();
        shell.tells_plan();
        // Only as long as the window can be seen: one that begins minimized does not listen, and each change of that is told,
        // too. The process that stays in the background is another one and never listens.
        shell.heat_seen();
        shell.heat_opened();
        if start.hello.to_background {
            shell.go_to_background(window, cx);
        }
        #[cfg(feature = "trial")]
        trial::opened(&mut shell, window, cx);
        shell
    }

    fn colors(&self) -> Palette {
        palette(self.settings.value(APPEARANCE), &self.look)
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
        self.ending.is_at(Frame {
            area,
            maximized,
            page: self.page.key().to_owned(),
            columns: self.processes.widths.clone(),
        });
    }

    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != page {
            self.page = page;
            self.went_elsewhere();
            self.page_scroll.set_offset(gpui::Point::default());
            self.done = None;
            self.performance.word = Saying::default();
            self.overview.word = Saying::default();
            self.placed(window);
            if page == Page::Settings {
                self.read_log();
                self.read_startup_kept();
            }
            self.begin_or_end_looking(window, cx);
            #[cfg(feature = "trial")]
            trial::went(window, page.key());
        }
        cx.notify();
    }

    fn read_log(&self) {
        let mail = self.mail.clone();
        std::thread::spawn(move || {
            mail.send(Letter::Log(diagnostics::summary()));
        });
    }

    pub(crate) fn take(&mut self, letter: Letter, window: &mut Window, cx: &mut Context<Self>) {
        match letter {
            Letter::Keeper(answer) => {
                let tell = self.settings.answer(answer);
                match tell {
                    Tell::Firm(result) => self.range_kept(result, cx),
                    tell => self.tell(tell),
                }
                self.tells_plan();
                self.dress(window);
                self.list_as_set(cx);
                self.sync_keys();
                self.sync_reader();
                self.offer_reader(window, cx);
                if self.leaves_after_all(window) {
                    return;
                }
            }
            Letter::Resident(what) => self.heard_resident(what, window, cx),
            Letter::Pressed(number, key, with, windows) => {
                if self.background.chooses(number) {
                    self.try_keys(with, key, windows, cx);
                }
            }
            // Many a second, and most of them show nothing new.
            Letter::Read => return self.read(window, cx),
            Letter::Startup => return self.read_startup(window, cx),
            Letter::Services => return self.read_services(window, cx),
            Letter::Links => return self.read_links(window, cx),
            Letter::History(of, got) => return self.history_got(of, got, cx),
            Letter::Checked(number, result) => self.checked(number, result, window, cx),
            Letter::RemoteCopied(done) => self.remote_copied(done, cx),
            Letter::RecordsKept(number, kept) => self.startup_kept_read(number, kept),
            Letter::RecordsCleared(result) => self.startup_kept_cleared(result),
            Letter::Copied(page, result) => self.copied(page, result, cx),
            Letter::CommandCopied(done) => self.command_copied(done, cx),
            Letter::Place(result) => self.place_shown(result, cx),
            Letter::Ends(number, news) => self.ends_news(number, news, window, cx),
            Letter::News(News::Minimized(is)) => {
                self.minimized = is;
                self.heat_seen();
                self.begin_or_end_looking(window, cx);
                self.offer_reader(window, cx);
            }
            Letter::News(_) => {
                self.look = Look::now();
                self.dress(window);
                // Windows says it before all of it is changed.
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(400))
                        .await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.look = Look::now();
                        this.dress(window);
                        cx.notify();
                    });
                })
                .detach();
            }
            Letter::Log(summary) => {
                self.log = summary.ok_or(Lack::Unknown).into();
            }
            Letter::LogCleared(result) => {
                self.done = Some(Saying::of(move || match &result {
                    Ok(()) => words::LOG_CLEARED.text(),
                    Err((Some(left), e)) => words::LOG_LEFT.with(&[&left.to_string(), &e.why()]),
                    Err((None, e)) => words::LOG_NOT_CLEARED.with(&[&e.why()]),
                }));
                self.read_log();
            }
            Letter::Info(of, language, text) => self.info_came(of, language, text, window, cx),
            Letter::Kept(result) => self.kept(result, window, cx),
            Letter::Heat => self.offer_reader(window, cx),
            Letter::HeatDone(verb, outcome) => self.heat_done(verb, outcome, window, cx),
            Letter::StartupDone(key, to_off, came) => {
                self.startup_acted(&key, to_off, came, window, cx)
            }
            Letter::ServiceDone(came) => self.service_done(came, window, cx),
            #[cfg(feature = "trial")]
            // Twenty a second: without them the window is to be drawn as seldom as in what is shipped.
            Letter::Trial => return trial::look(self, cx),
        }
        self.read_out(cx);
        cx.notify();
    }

    fn is_done(&mut self, word: impl Into<Saying>) {
        self.done = Some(word.into());
        self.dismissed.remove("done");
    }

    /// The word on what the person had done to the settings.
    fn tell(&mut self, tell: Tell) {
        match tell {
            Tell::Nothing | Tell::NotSaved | Tell::Firm(_) => return,
            Tell::Reset(Ok(())) if !self.reset_background() => return,
            _ => {}
        }
        let shown_as = self.shown_as.clone();
        self.is_done(Saying::of(move || match &tell {
            Tell::Nothing | Tell::NotSaved | Tell::Firm(_) => SharedString::default(),
            Tell::Saved => words::SAVED.text(),
            Tell::Back => words::SETTINGS_BACK.text(),
            Tell::Chosen(Ok(None)) => words::CHOICE_DONE.text(),
            Tell::Chosen(Ok(Some(kept))) => {
                words::CHOICE_DONE_KEPT.with(&[&format!(r"{shown_as}\{kept}")])
            }
            Tell::Chosen(Err(ChoiceFailure::NotKept(e))) => {
                words::CHOICE_NOT_KEPT.with(&[&e.why()])
            }
            Tell::Chosen(Err(ChoiceFailure::NotSaved(e))) => {
                words::CHOICE_NOT_SAVED.with(&[&e.why()])
            }
            Tell::Reset(Ok(())) => words::RESET_DONE.text(),
            Tell::Reset(Err(e)) => words::RESET_FAILED.with(&[&e.why()]),
            Tell::KeptCleared(Ok(())) => words::KEPT_CLEARED.text(),
            Tell::KeptCleared(Err((Some(left), e))) => {
                words::KEPT_LEFT.with(&[&left.to_string(), &e.why()])
            }
            Tell::KeptCleared(Err((None, e))) => words::KEPT_NOT_CLEARED.with(&[&e.why()]),
        }));
    }

    /// What there is to be told now, the most pressing first.
    fn notices(&self) -> Vec<Notice> {
        let mut all = Vec::new();
        let mut add = |key, text, does: &[Does]| {
            if !self.dismissed.contains(key) {
                let does = does.to_vec();
                all.push(Notice { key, text, does });
            }
        };
        let names = |items: &mut dyn Iterator<Item = Word>| {
            let names: Vec<_> = items.map(|w| w.text().to_string()).collect();
            names.join(&words::LIST.text())
        };
        match &self.settings.state {
            State::Busy => add("busy", words::SETTINGS_BUSY.text(), &[]),
            State::Broken(broken) => {
                let what = match broken.why {
                    Why::Unreadable => words::SETTINGS_BROKEN,
                    Why::Newer => words::SETTINGS_NEWER,
                    Why::Gone => words::SETTINGS_GONE,
                };
                let mut text = what.text().to_string();
                if broken.previous == Offer::Busy {
                    text += lang::gap();
                    text += &words::PREVIOUS_BUSY.text();
                }
                if let Some(name) = &broken.will_drop {
                    text += lang::gap();
                    text += &words::WILL_DROP.with(&[name]);
                }
                let both = [Does::Choose(Pick::Previous), Does::Choose(Pick::Defaults)];
                let from = usize::from(!matches!(broken.previous, Offer::From(_)));
                add("broken", text.into(), &both[from..]);
            }
            State::Ready(ready) => {
                if !ready.invalid.is_empty() {
                    let items = self.settings.names(ready.invalid.iter());
                    let names = names(&mut items.into_iter());
                    add("invalid", words::INVALID.with(&[&names]), &[]);
                }
                if ready.lost {
                    add("lost", words::SETTINGS_LOST.text(), &[Does::Dismiss]);
                }
                if ready.previous_broken {
                    add("previous", words::PREVIOUS_BROKEN.text(), &[Does::Dismiss]);
                }
            }
        }
        if let Some(failure) = self.settings.failure {
            let names = names(&mut self.settings.unsaved().into_iter());
            let text = words::NOT_SAVED.with(&[&failure.why(), &names]);
            add("unsaved", text, &[Does::Retry]);
        }
        if let Some(notice) = self.notice_of_history() {
            add(notice.key, notice.text, &notice.does);
        }
        if let Some(text) = self.notice_of_background() {
            add("tray", text, &[Does::Dismiss]);
        }
        match self.before {
            Before::Well => {}
            Before::Badly => add("ended", words::ENDED_BADLY.text(), &[Does::Dismiss]),
            Before::BadlyWithHost => {
                add("ended", words::ENDED_BADLY_HOST.text(), &[Does::Dismiss]);
            }
        }
        if let Some(done) = &self.done {
            add("done", done.text(), &[Does::Dismiss]);
        }
        for (key, text, does) in self.processes.ends.notices() {
            add(key, text, &does);
        }
        all
    }

    /// Has a screen reader read out what is new at the top, wherever it is.
    fn read_out(&mut self, cx: &mut Context<Self>) {
        if !self.heard {
            return;
        }
        let now: Vec<_> = self.notices().into_iter().map(|n| n.text).collect();
        let new: Vec<_> = now
            .iter()
            .filter(|t| !self.told.contains(*t))
            .map(|t| t.as_str())
            .collect();
        if !new.is_empty() {
            self.read_news(&new.join(" "));
            cx.notify();
        }
        self.told = now.into_iter().collect();
    }

    /// Has a screen reader read out what happened.
    fn read_news(&mut self, words: &str) {
        self.aloud.news(words);
    }

    /// Has a screen reader read out where the person is now.
    fn read_aloud(&mut self, words: &str) {
        self.aloud.now(words);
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
            Does::Dismiss => {
                if key == "done" {
                    self.done = None;
                } else if !self.processes.ends.dismiss(key) {
                    self.dismissed.insert(key);
                }
                // The same is something new when it comes again.
                self.read_out(cx);
            }
            Does::Each => self.show_each(window, cx),
            Does::About => self.go(Page::About, window, cx),
            Does::History => self.go(Page::History, window, cx),
            Does::Retry | Does::Choose(_) if self.closing => {}
            Does::Retry => {
                let ask = self.settings.save();
                self.keep(ask);
            }
            Does::Choose(pick) => {
                self.keep(Some(Keep::Choose(pick)));
            }
        }
        cx.notify();
    }

    fn keep(&self, ask: Option<Keep>) {
        if let Some(ask) = ask {
            self.ending.keeper.ask(ask);
        }
    }

    fn change(&mut self, item: usize, choice: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        match item {
            HISTORY => {
                self.switch_history(choice);
                return cx.notify();
            }
            KEEP => return self.choose_range(choice, cx),
            _ => {}
        }
        let ask = self.settings.change(item, choice);
        self.keep(ask);
        self.dress(window);
        self.list_as_set(cx);
        self.sync_reader();
        cx.notify();
    }

    fn ask(&mut self, question: Question, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popup(window, cx);
        let controls = self.controls.get_mut();
        let back = controls.focused(window);
        // Nothing is lost by this one, and Windows asks again.
        let first = match question {
            Question::Reader { .. } => controls::CONFIRM,
            _ => controls::CANCEL,
        };
        let first = controls.handle(first, cx);
        self.asked += 1;
        let number = self.asked;
        self.asking = Some(Asking {
            question,
            ready: None,
            waits: false,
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

    /// The question goes, and the keyboard is where it was before it (SM-REQ-138).
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Question> {
        let question = self.answered(window, cx);
        if let Some(Question::History(asked)) = &question {
            self.history_not_confirmed(asked);
        }
        if matches!(question, Some(Question::Reader { .. })) {
            self.reader_refused(window, cx);
        }
        question
    }

    /// The same, when what was asked is to be done.
    fn answered(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Question> {
        let asking = self.asking.take()?;
        if asking.question == Question::End {
            self.processes.ends.cancel();
        }
        let back = asking.back.unwrap_or_else(|| self.page.key().into());
        let back = self.controls.get_mut().handle(back, cx);
        window.focus(&back, cx);
        cx.notify();
        Some(asking.question)
    }

    /// The button that does it is pressed, or let go.
    fn arm(&mut self, with: impl FnOnce(&mut Armed, bool)) {
        if let Some(asking) = &mut self.asking {
            let is_ready = asking.is_ready();
            with(&mut asking.armed, is_ready);
        }
    }

    /// `is_other`: by the other button of a question that has two that do something.
    fn confirm(&mut self, is_other: bool, window: &mut Window, cx: &mut Context<Self>) {
        let asking = self.asking.as_mut();
        if !asking.is_some_and(|a| a.armed.take() && a.is_ready()) {
            return;
        }
        if self.asks_to_end() {
            return self.end_confirmed(window, cx);
        }
        match self.answered(window, cx) {
            Some(Question::Reset) if self.closing => {}
            Some(Question::Reset) => self.keep(Some(Keep::Reset)),
            Some(Question::ClearLog) => {
                let mail = self.mail.clone();
                std::thread::spawn(move || mail.send(Letter::LogCleared(diagnostics::clear())));
            }
            Some(Question::ClearKept) => self.keep(Some(Keep::ClearKept)),
            Some(Question::ClearRecords) => self.clear_startup_kept(),
            Some(Question::Enable(of)) => self.enable_startup(*of, cx),
            Some(Question::History(asked)) => self.history_confirmed(asked, cx),
            Some(Question::CopyInfo(text)) => {
                let word = match crate::clipboard::copy(&text.encode_utf16().collect::<Vec<_>>()) {
                    Ok(()) => words::INFO_COPIED,
                    Err(_) => words::INFO_NOT_COPIED,
                };
                self.done = Some(word.into());
                self.read_out(cx);
            }
            Some(Question::CopyCommand(of)) => self.copy_command_line(of.units(is_other)),
            Some(Question::End) => {}
            Some(Question::Reader { heat, is_there }) => {
                self.reader_agreed(heat == Some(true), is_there, window, cx);
            }
            Some(Question::Leave(_)) => {
                self.answered_before_the_end(true);
                let ask = self.settings.drop_changes();
                self.keep(Some(ask));
                self.close(window);
            }
            None => {}
        }
    }

    /// The person wants to copy what a report needs.
    fn wants_info(&mut self) {
        self.info_wanted += 1;
        self.collect_info(InfoFor::Person(self.info_wanted));
    }

    /// What is asked about is put together again in the language that is shown now.
    fn info_in_another_language(&mut self) {
        let asking = self.asking.as_mut();
        if let Some(asking) = asking.filter(|a| matches!(a.question, Question::CopyInfo(_))) {
            asking.waits = true;
            self.info_wanted += 1;
            self.collect_info(InfoFor::Question {
                asked: self.asked,
                wanted: self.info_wanted,
            });
        }
    }

    fn info_came(
        &mut self,
        of: InfoFor,
        language: lang::Lang,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let last = (self.asked, self.info_wanted);
        let asking = self.asking.as_mut().map(|a| &mut a.question);
        let shown = match (of, asking) {
            (InfoFor::Person(number), None) if number == self.info_wanted => None,
            (InfoFor::Question { asked, wanted }, Some(Question::CopyInfo(shown)))
                if (asked, wanted) == last =>
            {
                Some(shown)
            }
            // It was answered meanwhile, there is another question, or it is put together once more.
            _ => return,
        };
        match shown {
            // Another language was chosen while it was put together. For a question that is done again already.
            Some(_) if language != lang::current() => {}
            None if language != lang::current() => self.wants_info(),
            Some(shown) => {
                *shown = text.into();
                if let Some(asking) = &mut self.asking {
                    asking.waits = false;
                }
                self.wait_again();
            }
            None => self.ask(Question::CopyInfo(text.into()), window, cx),
        }
    }

    /// Everything a report of a mistake needs, and nothing that is of the person or this computer (SM-REQ-127).
    fn collect_info(&self, of: InfoFor) {
        let rights = match self.elevated {
            true => words::ADMINISTRATOR,
            false => words::RIGHTS_NORMAL,
        };
        let build = self.build.to_string();
        let version = env!("CARGO_PKG_VERSION");
        let mut lines = vec![words::INFO_PROGRAM.with(&[version, &build, &rights.text()])];
        for (n, item) in ITEMS.iter().enumerate().take(SHORTCUT) {
            let choice = item.choices[self.settings.value(n)].name.text();
            lines.push(words::INFO_SETTING.with(&[&item.name.text(), &choice]));
        }
        for (name, is) in self.info_of_background() {
            lines.push(words::INFO_SETTING.with(&[&name.text(), &is.text()]));
        }
        for item in [HISTORY, KEEP] {
            let of = &ITEMS[item];
            let choice = of.choices[self.settings.value(item)].name.text();
            lines.push(words::INFO_SETTING.with(&[&of.name.text(), &choice]));
        }
        lines.extend(self.info_of_history());
        let columns = self.settings.columns();
        let columns: Vec<_> = columns
            .iter()
            .map(|c| c.name().text().to_string())
            .collect();
        let columns = columns.join(&words::LIST.text());
        lines.push(words::INFO_SETTING.with(&[&words::COLUMNS.text(), &columns]));
        if self.settings.is_locked() {
            lines.push(words::INFO_LOCKED.text());
        }
        if self.settings.failure.is_some() {
            let count = self.settings.unsaved().len().to_string();
            lines.push(words::INFO_UNSAVED.with(&[&count]));
        }
        let (language, mail) = (lang::current(), self.mail.clone());
        std::thread::spawn(move || {
            // All of it is in the one it is said to be in, whatever is chosen meanwhile.
            lang::with(language, || {
                match diagnostics::summary().zip(diagnostics::last()) {
                    Some((log, last)) => {
                        let (files, bytes) = (log.files.to_string(), length(log.bytes));
                        lines.push(words::INFO_LOG.with(&[&files, &bytes]));
                        lines.push(last.into());
                    }
                    None => lines.push(words::INFO_NO_LOG.text()),
                }
            });
            mail.send(Letter::Info(of, language, lines.join("\n")));
        });
    }

    fn open_log(&mut self, cx: &mut Context<Self>) {
        let place = format!(r"{}\{}", self.shown_as, diagnostics::FOLDER);
        // What is opened by an administrator's program would be one too (SM-REQ-120).
        let word = if self.elevated {
            Some(words::OPEN_FOLDER_ADMINISTRATOR)
        } else {
            let folder = self.ending.folder.path().join(diagnostics::FOLDER);
            let opened = system::show_folder(&folder);
            opened.err().map(|_| words::OPEN_FOLDER_FAILED)
        };
        self.done = word.map(|word| Saying::of(move || word.with(&[&place])));
        self.read_out(cx);
        cx.notify();
    }

    /// Whether the window may close at once. If something is not kept yet it closes later, or asks (SM-REQ-208, 210).
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Whatever is being ended is not gone on with, even if the window stays after all (SM-EDGE-506).
        self.ending.brake.pull();
        if !self.settings.has_changes() {
            self.ending.finish(Ended::Window);
            return true;
        }
        if self.asks_to_leave() {
            return false;
        }
        if !std::mem::replace(&mut self.closing, true) {
            // Another question gives way to this one, and is as if it was cancelled.
            self.settle(window, cx);
            let (ending, mail) = (self.ending.clone(), self.mail.clone());
            std::thread::spawn(move || {
                let kept = ending.keeper.finish(Duration::from_secs(2));
                mail.send(Letter::Kept(kept));
            });
        }
        false
    }

    fn kept(&mut self, result: Result<(), Failure>, window: &mut Window, cx: &mut Context<Self>) {
        self.closing = false;
        match result {
            // By the answer that came before this one.
            _ if !self.settings.has_changes() => self.close(window),
            // It was not the last of them.
            Ok(()) => drop(self.may_close(window, cx)),
            Err(failure) => {
                self.settings.failure = Some(failure);
                self.settle(window, cx);
                self.ask(Question::Leave(failure), window, cx);
                self.asks_before_the_end(window);
            }
        }
    }

    /// The disk was late, and answers while the person is asked whether to give the changes up. Once they are kept there
    /// is nothing to ask any more, and the window closes. Whether it does.
    fn leaves_after_all(&mut self, window: &mut Window) -> bool {
        let Some(Asking {
            question: Question::Leave(why),
            ..
        }) = &mut self.asking
        else {
            return false;
        };
        if !self.settings.has_changes() {
            self.close(window);
            return true;
        }
        if let Some(now) = self.settings.failure.filter(|f| f != why) {
            *why = now;
            self.wait_again();
        }
        false
    }

    fn close(&mut self, window: &mut Window) {
        self.ending.finish(Ended::Window);
        window.remove_window();
    }

    /// A page broke down while it was drawn.
    fn broke(&mut self, page: Page) {
        note(Event::PageFailed(page as u32));
        self.broken.insert(page);
        let text = words::PAGE_FAILED.with(&[&page.name().text()]);
        let why = words::PAGE_FAILED_WHY.text();
        self.read_news(&format!("{text}{}{why}", words::BECAUSE.text()));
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
        if self.asks_to_end() {
            return;
        }
        let handle = match self.asking {
            Some(_) => &self.question_scroll,
            None if self.has_popup() => &self.processes.popup_scroll,
            None if is_at_notices && self.notices_are_long => &self.notices_scroll,
            None => &self.page_scroll,
        };
        scroll_by(handle, by);
        cx.notify();
    }

    /// The answer that changes nothing.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Question::Leave(_)) = self.settle(window, cx) {
            self.answered_before_the_end(false);
        }
    }

    /// What is over all else goes first.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asking.is_some() {
            self.cancel(window, cx);
        } else if !self.close_popup(window, cx) {
            self.dismiss_in_page(window, cx);
        }
    }

    /// What is scrolled there, with the controls in it.
    fn scrolled(&self, region: Region) -> Option<&ScrollHandle> {
        match region {
            Region::Notices => Some(&self.notices_scroll),
            Region::Page => Some(&self.page_scroll),
            Region::Items if self.page == Page::Overview => Some(self.overview.scroll()),
            Region::Items => Some(self.items_scroll()),
            Region::Popup => Some(&self.processes.popup_scroll),
            // Only the text is; the answers stay below it.
            Region::Question => None,
        }
    }
}

#[cfg(test)]
pub mod tests;
