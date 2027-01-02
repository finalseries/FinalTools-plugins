//! What the host keeps for a plug-in that is a process, and what it does with each message of it: no process and no time
//! here, so all of it is tested in memory. Nothing is refused for want of a permission: there are none. What is bounded is
//! what a plug-in can make the *host* hold, and what it can throw at the person.
//!
//! **The panel.** It is open to the plug-in from the moment `Open` is handed to it until the panel closes, whichever side
//! closes it. Outside of that a tree or a picture is dropped and a request is answered at once with the outcome that says
//! nothing came of it. The process may go on, and be opened again: file numbers are never used twice in its life.
//!
//! **The settings.** They open and close beside the panel, on the same terms, and neither knows of the other: closing one takes
//! nothing from the other. A `Save` counts as asked for by whichever of the two is open.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ft_plugin_core::manifest;
use ft_plugin_core::process::{AskFrom, MAX_ASK};
use ft_plugin_core::protocol::{self, AccountState, AppState, FileId, FileOutcome, FromPlugin, HttpOutcome, PassOutcome, PictureId, RecordOutcome, RequestId, SaveOutcome, ToPlugin, ToolOutcome, WriteOutcome};
use ft_plugin_core::settings::{Page, Value};
use ft_plugin_core::strip::Act;
use ft_plugin_core::ui::{DroppedFile, Event, Kind, Tree};
use ft_plugin_core::{wire, API};

use super::{Fault, MAX_EVENTS, MAX_REQUESTS};
use crate::{Action, Dropped, GaugePictures, Limits, Record};

/// Pictures a panel may have at once (their bytes together are bounded by [`Limits::picture_bytes`]).
pub const MAX_PICTURES: usize = 64;
/// Files a plug-in wrote that it may still name in a `Reveal`: the newest ones, however long it runs.
pub const MAX_WRITTEN: usize = 4096;

/// Something to hand the plug-in once it is done with what it has.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Outgoing {
    Message(ToPlugin, Vec<u8>),
    /// An answer of this module's own; so many may wait.
    Own(ToPlugin),
    Theme(bool),
    Language(&'static str),
    Shown,
    Strip(Act),
    /// A file by its path in UTF-16, and its number; none: nothing is to be seen any more.
    Preview(Option<(u32, bool, Vec<u16>)>),
    Stays(bool),
    Ask { ask: u32, text: String, from: AskFrom },
    Removing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    Read,
    Write,
    Http,
    Save,
    Tool,
    Pass,
}

/// Where the person typed a text, or set a number.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Typed {
    Input,
    /// In the panel's text field or text area with this id.
    Field(String),
    /// The panel's slider with this id.
    Slider(String),
}

impl Typed {
    fn of(message: &ToPlugin) -> Option<Typed> {
        match message {
            ToPlugin::Input { .. } => Some(Typed::Input),
            ToPlugin::Event { event: Event::Changed { id, .. } | Event::Submitted { id, .. } } => Some(Typed::Field(id.clone())),
            ToPlugin::Event { event: Event::Slid { id, .. } } => Some(Typed::Slider(id.clone())),
            _ => None,
        }
    }
}

impl Pending {
    /// The answer when nothing came of it.
    fn failed(self, request: RequestId) -> ToPlugin {
        match self {
            Pending::Read => ToPlugin::File { request, outcome: FileOutcome::Missing },
            Pending::Write => ToPlugin::Written { request, outcome: WriteOutcome::Failed },
            Pending::Http => ToPlugin::Http { request, outcome: HttpOutcome::Unreachable },
            Pending::Save => ToPlugin::Saved { request, outcome: SaveOutcome::Failed },
            Pending::Tool => ToPlugin::Tool { request, outcome: ToolOutcome::Unreachable },
            Pending::Pass => ToPlugin::Pass { request, outcome: PassOutcome::Unreachable },
        }
    }
}

/// The plug-in's settings while the person looks at them.
struct Settings {
    session: u32,
    /// As with the panel's: it has taken up the `SettingsOpen`.
    told: bool,
    opening: bool,
    saves: bool,
    /// The page it sent last, with its pictures.
    page: Option<(Arc<Page>, Arc<[u8]>)>,
}

pub(crate) struct Session {
    limits: Limits,
    /// The program opened the panel and neither side has closed it.
    open: bool,
    /// The plug-in has taken up the `Open`: what it sends is for this panel.
    told: bool,
    /// What it was handed last is this panel's `Open`, and it has not taken it up.
    opening: bool,
    /// It has taken up what it was handed last: what it sends is sent with that known.
    taken: bool,
    tree: Option<Tree>,
    /// The files dropped on this panel, the only ones a `Read` or a `Write`'s `beside` may name.
    files: BTreeMap<FileId, Dropped>,
    /// The last [`MAX_WRITTEN`] files this process wrote, the only ones a `Reveal` opens. Numbered in the same series as
    /// `files`.
    written: BTreeMap<FileId, PathBuf>,
    /// The last one written that is not among them any more.
    forgotten: Option<FileId>,
    next_file: u32,
    /// The requests the program is at work on, by a number of the host's own: an answer that comes after the panel closed
    /// cannot be taken for one to a newer request that the plug-in gave the same number.
    requests: HashMap<RequestId, (RequestId, Pending)>,
    next_request: u32,
    pictures: HashMap<PictureId, Vec<u8>>,
    picture_bytes: usize,
    /// Whether a `Save` goes to the program; otherwise it is answered with `Failed`.
    saves: bool,
    settings: Option<Settings>,
    /// How the plug-in's service stands; none for a plug-in that is no app, whose tools are refused.
    app: Option<AppState>,
    /// How the person's account stands for the plug-in; none for one that does not use it, whose passes are refused.
    account: Option<AccountState>,
    /// The plug-in is handling an event and has not opened a window for it, with `Reveal`, `Connect` or `SignIn`, nor gone back to
    /// the one before with `Paste`, nor had the person asked, with `Pass`.
    may_show: bool,
    /// The request the plug-in was handed the answer to last, if the last thing it was handed is one.
    answered: Option<RequestId>,
    /// Where a text was longer than a frame holds: until the plug-in has the next one from each, what the person does is
    /// not told, for it would be done with a text the person no longer sees.
    unheard: Vec<Typed>,
    /// The person is yet to be told that something was not.
    untold: bool,
    /// The number of the newest question, until it is answered.
    asked: Option<u32>,
    /// That of the last one the plug-in has taken up, 0 for none, and of the one it was handed last and has not.
    heard: u32,
    asking: Option<u32>,
    next_ask: u32,
    /// It was asked about its removal, and has not answered.
    removing: bool,
    /// The number of the file wanted beside the results.
    preview: Option<u32>,
    /// It was told at its start whether it is kept running. Only then may it ask for that, or open a window of its own accord.
    pub(crate) may_stay: bool,
    /// It has a window up that the program did not open.
    own_window: bool,
    queue: VecDeque<Outgoing>,
}

impl Session {
    pub(crate) fn new(limits: Limits) -> Session {
        Session {
            limits,
            open: false,
            told: false,
            opening: false,
            taken: false,
            tree: None,
            files: BTreeMap::new(),
            written: BTreeMap::new(),
            forgotten: None,
            next_file: 1,
            requests: HashMap::new(),
            next_request: 1,
            pictures: HashMap::new(),
            picture_bytes: 0,
            saves: false,
            settings: None,
            app: None,
            account: None,
            may_show: false,
            answered: None,
            unheard: Vec::new(),
            untold: false,
            asked: None,
            heard: 0,
            asking: None,
            next_ask: 1,
            removing: false,
            preview: None,
            may_stay: false,
            own_window: false,
            queue: VecDeque::new(),
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }

    pub(crate) fn picture(&self, id: PictureId) -> Option<&[u8]> {
        self.pictures.get(&id).map(Vec::as_slice)
    }

    pub(crate) fn picture_bytes(&self) -> usize {
        self.picture_bytes
    }

    pub(crate) fn file(&self, id: FileId) -> Option<&Dropped> {
        self.files.get(&id)
    }

    /// Whether something waits to be handed over, or the program still owes an answer.
    pub(crate) fn has_work(&self) -> bool {
        !self.queue.is_empty() || !self.requests.is_empty()
    }

    /// The next thing to hand the plug-in, which is handed over with this. What the plug-in sends counts as sent without it
    /// until [`Session::take_up`].
    pub(crate) fn hand_over(&mut self) -> Option<Outgoing> {
        let next = loop {
            let mut next = self.queue.pop_front()?;
            let Outgoing::Message(message, _) = &mut next else { break next };
            if let Some(typed) = Typed::of(message) {
                self.unheard.retain(|u| *u != typed);
            }
            if self.unheard.is_empty() {
                break next;
            }
            match message {
                // The text gets there, and nothing is done with it yet.
                ToPlugin::Event { event: Event::Submitted { id, value } } => {
                    let event = Event::Changed { id: std::mem::take(id), value: std::mem::take(value) };
                    *message = ToPlugin::Event { event };
                    break next;
                }
                ToPlugin::Event { event } if !matches!(event, Event::Changed { .. } | Event::Slid { .. }) => self.forget_files(&next),
                _ => break next,
            }
        };
        self.may_show = matches!(next, Outgoing::Message(ToPlugin::Event { .. }, _));
        self.answered = if let Outgoing::Message(message, _) | Outgoing::Own(message) = &next { answers(message) } else { None };
        self.opening = matches!(next, Outgoing::Message(ToPlugin::Open { .. }, _));
        if let Some(s) = &mut self.settings {
            s.opening = matches!(next, Outgoing::Message(ToPlugin::SettingsOpen { .. }, _));
        }
        self.asking = if let Outgoing::Ask { ask, .. } = &next { Some(*ask) } else { None };
        self.taken = false;
        Some(next)
    }

    /// The plug-in takes up what it was handed last. False when it had already.
    pub(crate) fn take_up(&mut self) -> bool {
        self.told |= std::mem::take(&mut self.opening);
        if let Some(s) = &mut self.settings {
            s.told |= std::mem::take(&mut s.opening);
        }
        self.heard = self.asking.take().unwrap_or(self.heard);
        !std::mem::replace(&mut self.taken, true)
    }

    pub(crate) fn is_taken_up(&self) -> bool {
        self.taken
    }

    /// The plug-in handled what it was handed last.
    pub(crate) fn done(&mut self) {
        self.may_show = false;
    }

    fn send(&mut self, message: ToPlugin, payload: Vec<u8>) {
        self.queue.push_back(Outgoing::Message(message, payload));
    }

    /// Whether an answer with so many bytes may wait with the others: together they are no more than one alone may be.
    fn has_room(&self, bytes: usize) -> bool {
        let waiting: usize = self.queue.iter().map(|o| if let Outgoing::Message(_, payload) = o { payload.len() } else { 0 }).sum();
        waiting + bytes <= self.payload_limit()
    }

    /// The panel opens, from the answer of this number if from one. Without a record the program keeps none. Nothing when it is
    /// open.
    pub(crate) fn open(&mut self, answer: Option<u32>, record: Option<Record>) {
        if self.open {
            return;
        }
        self.open = true;
        let (record, bytes, saves) = self.told_record(record);
        self.saves = saves;
        self.send(ToPlugin::Open { api: API, record, app: self.app, account: self.account, answer }, bytes);
    }

    /// What the plug-in is told of its record, with the payload, and whether what it saves then is kept.
    fn told_record(&self, record: Option<Record>) -> (Option<RecordOutcome>, Vec<u8>, bool) {
        // Nor is one that is longer than what this host hands over.
        let record = record.map(|r| if matches!(&r, Record::Data(bytes) if bytes.len() > self.payload_limit()) { Record::Failed } else { r });
        // A record that could not be read just now is not written over: the plug-in never saw what is in it. One that
        // can never be opened again (`Unreadable`) is: the next save replaces it, as `RecordOutcome` says.
        let saves = !matches!(record, None | Some(Record::Failed));
        let (record, bytes) = match record {
            Some(Record::Data(bytes)) => (Some(RecordOutcome::Data { size: bytes.len() as u64 }), bytes),
            Some(Record::Empty) => (Some(RecordOutcome::Empty), Vec::new()),
            Some(Record::Unreadable) => (Some(RecordOutcome::Unreadable), Vec::new()),
            Some(Record::Failed) => (Some(RecordOutcome::Failed), Vec::new()),
            None => (None, Vec::new()),
        };
        (record, bytes, saves)
    }

    /// The person looks at the plug-in's settings. `session` is another each time. In place of those that are open.
    pub(crate) fn open_settings(&mut self, session: u32, record: Option<Record>) {
        self.close_settings();
        let (record, bytes, saves) = self.told_record(record);
        self.settings = Some(Settings { session, told: false, opening: false, saves, page: None });
        self.send(ToPlugin::SettingsOpen { session, record }, bytes);
    }

    /// They look at them no more. What waited for them is not handed over, an open that waits still is taken back.
    pub(crate) fn close_settings(&mut self) {
        let Some(Settings { session, .. }) = self.settings.take() else { return };
        let waiting = self.queue.iter().any(|o| matches!(o, Outgoing::Message(ToPlugin::SettingsOpen { .. }, _)));
        self.queue.retain(|o| !matches!(o, Outgoing::Message(ToPlugin::SettingsOpen { .. } | ToPlugin::Set { .. }, _)));
        if !waiting {
            self.send(ToPlugin::SettingsClose { session }, Vec::new());
        }
    }

    pub(crate) fn has_settings_open(&self) -> bool {
        self.settings.is_some()
    }

    /// The person set row `id`. When the page has no such row any more, or does not take that, or too much waits already, the
    /// page as it is comes back at once: what is shown is to be what holds.
    pub(crate) fn set(&mut self, id: &str, value: Value) -> Option<Action> {
        let room = self.queue.iter().filter(|o| matches!(o, Outgoing::Message(ToPlugin::Set { .. }, _))).count() < MAX_EVENTS;
        let s = self.settings.as_ref()?;
        let (page, pictures) = s.page.as_ref()?;
        if room && page.takes(id, &value) {
            let session = s.session;
            self.send(ToPlugin::Set { session, id: id.to_string(), value }, Vec::new());
            return None;
        }
        Some(Action::Settings { session: s.session, page: page.clone(), pictures: pictures.clone() })
    }

    /// Whether what the plug-in saves is kept: it saw what was there before.
    fn may_save(&self) -> bool {
        self.told && self.saves || self.settings.as_ref().is_some_and(|s| s.told && s.saves)
    }

    /// How the plug-in's service stands, told with the next `Open` and, when it is another while the panel is open, at
    /// once. The program says it before the first `Open`, or never.
    pub(crate) fn app(&mut self, app: AppState) {
        if self.app.replace(app) == Some(app) || !self.open {
            return;
        }
        self.queue.retain(|o| !matches!(o, Outgoing::Message(ToPlugin::App { .. }, _)));
        self.send(ToPlugin::App { app }, Vec::new());
    }

    /// How the person's account stands for the plug-in, as [`Session::app`].
    pub(crate) fn account(&mut self, account: AccountState) {
        if self.account.replace(account) == Some(account) || !self.open {
            return;
        }
        self.queue.retain(|o| !matches!(o, Outgoing::Message(ToPlugin::Account { .. }, _)));
        self.send(ToPlugin::Account { account }, Vec::new());
    }

    /// The panel closes. What waited for it is not handed over any more; an `Open` still waiting is taken back.
    pub(crate) fn close(&mut self) {
        if !self.open {
            return;
        }
        let waiting = self.queue.iter().any(|o| matches!(o, Outgoing::Message(ToPlugin::Open { .. }, _)));
        self.shut(!waiting);
    }

    /// This was longer than a frame may be: a response is told as too large, and anything else is passed over, which the
    /// person is told of when it was theirs.
    pub(crate) fn too_long(&mut self, message: ToPlugin) {
        self.may_show = false;
        let answer = match message {
            ToPlugin::Http { request, .. } => Some(ToPlugin::Http { request, outcome: HttpOutcome::TooLarge }),
            ToPlugin::Tool { request, .. } => Some(ToPlugin::Tool { request, outcome: ToolOutcome::TooLarge }),
            _ => None,
        };
        if let Some(answer) = answer {
            self.queue.push_front(Outgoing::Message(answer, Vec::new()));
            return;
        }
        let typed = Typed::of(&message);
        if typed.as_ref().is_some_and(|t| !self.shows(t)) {
            // Its field went meanwhile, and the text with it: there is nothing left to mend.
            return;
        }
        self.untold |= matches!(message, ToPlugin::Input { .. } | ToPlugin::Event { .. } | ToPlugin::Set { .. });
        self.unheard.extend(typed);
        self.forget_files(&Outgoing::Message(message, Vec::new()));
    }

    /// Whether something the person did was passed over as too long, since this was asked last.
    pub(crate) fn take_untold(&mut self) -> bool {
        std::mem::take(&mut self.untold)
    }

    /// The plug-in was not told of these: it cannot name them.
    fn forget_files(&mut self, dropped: &Outgoing) {
        if let Outgoing::Message(ToPlugin::Event { event: Event::Dropped { files, .. } }, _) = dropped {
            for f in files {
                self.files.remove(&f.file);
            }
        }
    }

    /// The plug-in ends: nothing more is handed to it, and it waits for nothing.
    pub(crate) fn drop_waiting(&mut self) {
        self.untold = false;
        self.asked = None;
        self.queue.clear();
        self.requests.clear();
    }

    fn shut(&mut self, tell: bool) {
        (self.open, self.told, self.opening, self.may_show) = (false, false, false, false);
        self.unheard.clear();
        self.untold = false;
        self.tree = None;
        self.files.clear();
        self.pictures.clear();
        self.picture_bytes = 0;
        self.queue.retain(|o| !matches!(o, Outgoing::Message(ToPlugin::Open { .. } | ToPlugin::App { .. } | ToPlugin::Account { .. } | ToPlugin::Input { .. } | ToPlugin::Event { .. }, _)));
        if tell {
            self.send(ToPlugin::Close, Vec::new());
        }
        // The plug-in still waits for these. In the order they were made.
        let saving = self.settings.is_some();
        let mut left: Vec<_> = self.requests.extract_if(|_, (_, pending)| !(saving && *pending == Pending::Save)).collect();
        left.sort_unstable_by_key(|(own, _)| *own);
        for (_, (request, pending)) in left {
            self.send(pending.failed(request), Vec::new());
        }
    }

    pub(crate) fn theme(&mut self, dark: bool) {
        self.queue.retain(|o| !matches!(o, Outgoing::Theme(_)));
        self.queue.push_back(Outgoing::Theme(dark));
    }

    pub(crate) fn language(&mut self, language: &'static str) {
        self.queue.retain(|o| !matches!(o, Outgoing::Language(_)));
        self.queue.push_back(Outgoing::Language(language));
    }

    pub(crate) fn shown(&mut self) {
        if !self.queue.contains(&Outgoing::Shown) {
            self.queue.push_back(Outgoing::Shown);
        }
    }

    pub(crate) fn strip(&mut self, act: Act) {
        self.queue.retain(|o| !matches!(o, Outgoing::Strip(was) if was.gives_way(&act)));
        self.queue.push_back(Outgoing::Strip(act));
    }

    /// The one wanted last is all that counts: what waits before it is not told.
    pub(crate) fn preview(&mut self, file: Option<(u32, bool, Vec<u16>)>) {
        self.queue.retain(|o| !matches!(o, Outgoing::Preview(_)));
        self.preview = file.as_ref().map(|(number, ..)| *number);
        self.queue.push_back(Outgoing::Preview(file));
    }

    pub(crate) fn stays(&mut self, on: bool) {
        self.queue.retain(|o| !matches!(o, Outgoing::Stays(_)));
        self.queue.push_back(Outgoing::Stays(on));
    }

    /// The question's number, when it is one to ask. In place of one that waits still.
    pub(crate) fn ask(&mut self, text: &str, from: AskFrom) -> Option<u32> {
        let text = text.trim();
        if text.is_empty() || text.chars().nth(MAX_ASK).is_some() {
            return None;
        }
        let ask = self.next_ask;
        self.next_ask += 1;
        self.asked = Some(ask);
        self.queue.retain(|o| !matches!(o, Outgoing::Ask { .. }));
        self.queue.push_back(Outgoing::Ask { ask, text: text.to_string(), from });
        Some(ask)
    }

    pub(crate) fn removing(&mut self) {
        if !std::mem::replace(&mut self.removing, true) {
            self.queue.push_back(Outgoing::Removing);
        }
    }

    pub(crate) fn input(&mut self, text: &str) {
        if self.open {
            self.text(Typed::Input, ToPlugin::Input { text: text.to_string() });
        }
    }

    /// What is typed while a text from there still waits takes its place: the plug-in is told the whole of it each time.
    /// One with something done after it stays, for that was done with that text.
    ///
    /// Beyond [`MAX_EVENTS`] too, or what is done next would be done with a text the person no longer sees: by one at most
    /// for each place there is to type in, since nothing but texts comes then, and the ones of a field that went go with it
    /// ([`Session::forget_texts`]).
    fn text(&mut self, from: Typed, message: ToPlugin) {
        let same = self.last_texts().enumerate().find_map(|(n, (at, typed))| (typed == from).then_some((n, at)));
        match same {
            Some((0, at)) => self.queue[at] = Outgoing::Message(message, Vec::new()),
            // Texts from elsewhere came between: this is the newest now.
            Some((_, at)) => {
                self.queue.remove(at);
                self.send(message, Vec::new());
            }
            None if self.has_room_for_an_event() || self.shows(&from) => self.send(message, Vec::new()),
            None => {}
        }
    }

    /// The texts that wait with nothing done after them, the newest first: where in the queue, and from where.
    fn last_texts(&self) -> impl Iterator<Item = (usize, Typed)> + '_ {
        let waiting = self.queue.iter().enumerate().rev().filter_map(|(at, o)| match o {
            Outgoing::Message(m @ (ToPlugin::Input { .. } | ToPlugin::Event { .. }), _) => Some((at, m)),
            _ => None,
        });
        waiting.map_while(|(at, m)| if matches!(m, ToPlugin::Event { event: Event::Submitted { .. } }) { None } else { Some((at, Typed::of(m)?)) })
    }

    /// Whether there is such a place to type in now.
    fn shows(&self, typed: &Typed) -> bool {
        match typed {
            Typed::Input => true,
            Typed::Field(id) => self.tree.as_ref().is_some_and(|t| t.takes_text(id)),
            Typed::Slider(id) => self.tree.as_ref().and_then(|t| t.find(id)).is_some_and(|n| matches!(n.kind, Kind::Slider { enabled: true, .. })),
        }
    }

    /// The tree is another: the texts of fields it does not have are nobody's any more, unless something was done with
    /// them, and neither are the numbers its sliders do not take.
    fn forget_texts(&mut self) {
        let tree = self.tree.as_ref();
        self.queue.retain(|o| match o {
            Outgoing::Message(ToPlugin::Event { event: Event::Slid { id, value, .. } }, _) => tree.is_some_and(|t| t.slides_to(id, *value)),
            Outgoing::Message(ToPlugin::Event { event }, _) => !too_many_lines(tree, event),
            _ => true,
        });
        let gone: Vec<usize> = self.last_texts().filter(|(_, typed)| !matches!(typed, Typed::Slider(_)) && !self.shows(typed)).map(|(at, _)| at).collect();
        // From the back, so that the places before stay.
        for at in gone {
            self.queue.remove(at);
        }
        let unheard = std::mem::take(&mut self.unheard);
        self.unheard = unheard.into_iter().filter(|typed| self.shows(typed)).collect();
    }

    /// Files dropped go through [`Session::drop_files`], which numbers them. Passed over when [`MAX_EVENTS`] wait, but for
    /// a field's text and a slider's number.
    pub(crate) fn event(&mut self, event: Event) {
        // Lines typed in the tree before come to nobody either, as in `forget_texts`.
        if !self.open || matches!(event, Event::Dropped { .. }) || too_many_lines(self.tree.as_ref(), &event) {
            return;
        }
        if let Event::Changed { id, .. } = &event {
            self.text(Typed::Field(id.clone()), ToPlugin::Event { event });
        } else if let Event::Slid { id, value, .. } = &event {
            // One that was set in the tree before, as this one no longer takes it, is nobody's: see `forget_texts`.
            if self.tree.as_ref().is_some_and(|t| t.slides_to(id, *value)) {
                self.text(Typed::Slider(id.clone()), ToPlugin::Event { event });
            }
        } else if self.has_room_for_an_event() {
            self.send(ToPlugin::Event { event }, Vec::new());
        }
    }

    fn has_room_for_an_event(&self) -> bool {
        self.queue.iter().filter(|o| matches!(o, Outgoing::Message(ToPlugin::Input { .. } | ToPlugin::Event { .. }, _))).count() < MAX_EVENTS
    }

    /// Files dropped on the drop zone `zone`: the ones its `accept` takes (and only the first unless `multiple`) are
    /// numbered and told to the plug-in, with their paths. Nothing when the zone is not in the tree or takes none, or
    /// when [`MAX_EVENTS`] wait.
    pub(crate) fn drop_files(&mut self, zone: &str, files: Vec<Dropped>) {
        if !self.has_room_for_an_event() {
            return;
        }
        let Some(Kind::DropZone { accept, multiple, .. }) = self.tree.as_ref().and_then(|t| t.find(zone)).map(|n| &n.kind) else {
            return;
        };
        let taken = files.into_iter().filter(|f| accept.is_empty() || accept.iter().any(|e| has_extension(&f.name, e))).take(if *multiple { usize::MAX } else { 1 });
        let mut told = Vec::new();
        for f in taken {
            let id = FileId(self.next_file);
            self.next_file += 1;
            told.push(DroppedFile { file: id, name: f.name.clone(), size: f.size, path: f.path.to_str().map(str::to_string) });
            self.files.insert(id, f);
        }
        if !told.is_empty() {
            self.send(ToPlugin::Event { event: Event::Dropped { id: zone.to_string(), files: told } }, Vec::new());
        }
    }

    /// The plug-in's own number of the request the program answers, which is closed with this. None when it is not open.
    fn answered(&mut self, request: RequestId, kind: Pending) -> Option<RequestId> {
        let (theirs, _) = *self.requests.get(&request).filter(|(_, k)| *k == kind)?;
        self.requests.remove(&request);
        Some(theirs)
    }

    fn payload_limit(&self) -> usize {
        self.limits.frame_bytes.saturating_sub(wire::HEADER + wire::MAX_JSON).min(wire::MAX_PAYLOAD)
    }

    pub(crate) fn file_read(&mut self, request: RequestId, outcome: FileOutcome, bytes: Vec<u8>) {
        let Some(request) = self.answered(request, Pending::Read) else { return };
        let (outcome, bytes) = match outcome {
            FileOutcome::Data { size } if bytes.len() > self.payload_limit() => (FileOutcome::TooLarge { size }, Vec::new()),
            FileOutcome::Data { .. } if !self.has_room(bytes.len()) => (FileOutcome::Failed, Vec::new()),
            FileOutcome::Data { .. } => (FileOutcome::Data { size: bytes.len() as u64 }, bytes),
            other => (other, Vec::new()),
        };
        self.send(ToPlugin::File { request, outcome }, bytes);
    }

    /// `Ok(path)` with the file as written, or the outcome that says why not (an `Err` of `Written` is told as `Failed`:
    /// only this module gives a written file its number).
    pub(crate) fn written(&mut self, request: RequestId, outcome: Result<PathBuf, WriteOutcome>) {
        let Some(request) = self.answered(request, Pending::Write) else { return };
        let outcome = match outcome {
            Ok(path) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let file = FileId(self.next_file);
                self.next_file += 1;
                self.written.insert(file, path);
                if self.written.len() > MAX_WRITTEN {
                    self.forgotten = self.written.pop_first().map(|(oldest, _)| oldest);
                }
                WriteOutcome::Written { file, name }
            }
            Err(WriteOutcome::Written { .. }) => WriteOutcome::Failed,
            Err(other) => other,
        };
        self.send(ToPlugin::Written { request, outcome }, Vec::new());
    }

    pub(crate) fn http(&mut self, request: RequestId, outcome: HttpOutcome, body: Vec<u8>) {
        let Some(request) = self.answered(request, Pending::Http) else { return };
        let (outcome, body) = match outcome {
            HttpOutcome::Response { .. } if body.len() > self.payload_limit() || !self.has_room(body.len()) => (HttpOutcome::TooLarge, Vec::new()),
            HttpOutcome::Response { status, headers } => (HttpOutcome::Response { status, headers }, body),
            other => (other, Vec::new()),
        };
        self.send(ToPlugin::Http { request, outcome }, body);
    }

    pub(crate) fn saved(&mut self, request: RequestId, outcome: SaveOutcome) {
        let Some(request) = self.answered(request, Pending::Save) else { return };
        self.send(ToPlugin::Saved { request, outcome }, Vec::new());
    }

    /// `result` is what the tool gave, with `Done`.
    pub(crate) fn tool_done(&mut self, request: RequestId, outcome: ToolOutcome, result: Vec<u8>) {
        let Some(request) = self.answered(request, Pending::Tool) else { return };
        let (outcome, result) = match outcome {
            ToolOutcome::Done if result.len() > self.payload_limit() || !self.has_room(result.len()) => (ToolOutcome::TooLarge, Vec::new()),
            ToolOutcome::Done => (ToolOutcome::Done, result),
            other => (other, Vec::new()),
        };
        self.send(ToPlugin::Tool { request, outcome }, result);
    }

    /// `pass` is the pass, with `Granted`.
    pub(crate) fn passed(&mut self, request: RequestId, outcome: PassOutcome, pass: Vec<u8>) {
        let Some(request) = self.answered(request, Pending::Pass) else { return };
        let pass = if matches!(outcome, PassOutcome::Granted { .. }) { pass } else { Vec::new() };
        self.send(ToPlugin::Pass { request, outcome }, pass);
    }

    /// An answer of this module's own. So many may wait: a plug-in that asks without looking at the answers is stopped.
    fn answer(&mut self, message: ToPlugin) -> Result<Option<Action>, Fault> {
        if self.queue.iter().filter(|o| matches!(o, Outgoing::Own(_))).count() >= self.limits.replies_per_message {
            return Err(Fault::Replies);
        }
        self.queue.push_back(Outgoing::Own(message));
        Ok(None)
    }

    /// The plug-in's request as the program's work: the number the program is to answer. An answer the plug-in has not been
    /// handed counts as open, or one that asks and never gets done could have any number of them kept.
    fn begin(&mut self, theirs: RequestId, pending: Pending) -> Result<RequestId, Fault> {
        let waiting = self.queue.iter().filter(|o| matches!(o, Outgoing::Message(m, _) if answers(m).is_some())).count();
        if self.requests.len() + waiting >= MAX_REQUESTS {
            return Err(Fault::Requests);
        }
        let own = RequestId(self.next_request);
        self.next_request = self.next_request.wrapping_add(1);
        self.requests.insert(own, (theirs, pending));
        Ok(own)
    }

    /// Whether the plug-in still waited for the answer to a request it gave this number when it sent another: one it had
    /// not taken up then is as good as open. That is the last thing it was handed at most, for it was done with
    /// everything before that, and said so after what it had sent till then.
    fn is_asked(&self, theirs: RequestId) -> bool {
        (!self.taken && self.answered == Some(theirs))
            || self.requests.values().any(|(open, _)| *open == theirs)
            || self.queue.iter().any(|o| matches!(o, Outgoing::Message(m, _) | Outgoing::Own(m) if answers(m) == Some(theirs)))
    }

    /// One message of the plug-in's, asked for or not: what the program is to do about it, if anything.
    pub(crate) fn receive(&mut self, message: FromPlugin, payload: &[u8]) -> Result<Option<Action>, Fault> {
        message.check(payload.len()).map_err(Fault::Message)?;
        if let Some(request) = asks(&message).filter(|r| self.is_asked(*r)) {
            return Err(Fault::Request(request));
        }
        if let FromPlugin::Gauges { gauges } = message {
            // `check` saw that they are the payload.
            let mut rest = payload;
            let mut next = |len: u32| {
                let (part, after) = rest.split_at_checked(len as usize)?;
                rest = after;
                Some(part.to_vec())
            };
            let taken = gauges.into_iter().filter_map(|g| {
                let (light, dark) = g.moving.map_or((0, 0), |m| (m.light, m.dark));
                let pictures = GaugePictures { icon: next(g.icon)?, light: next(light)?, dark: next(dark)? };
                Some((g, pictures))
            });
            return Ok(Some(Action::Gauges(taken.collect())));
        }
        if let FromPlugin::Strip { strip } = message {
            return Ok(Some(Action::Strip(strip.map(|s| (s, payload.to_vec())))));
        }
        if let FromPlugin::Preview { number, window, trouble } = message {
            // Nor before the plug-in has the file: a number may be guessed.
            let has = !self.queue.iter().any(|o| matches!(o, Outgoing::Preview(_)));
            return Ok((has && self.preview == Some(number)).then_some(Action::Preview { number, window, trouble }));
        }
        if let FromPlugin::Settings { session, page } = message {
            let Some(s) = self.settings.as_mut().filter(|s| s.told && s.session == session) else { return Ok(None) };
            let (page, pictures) = (Arc::from(page), Arc::from(payload));
            s.page = Some((Arc::clone(&page), Arc::clone(&pictures)));
            return Ok(Some(Action::Settings { session, page, pictures }));
        }
        if let FromPlugin::Removal { go } = message {
            // No answer to a question that is still on its way.
            let asked = self.removing && !self.queue.contains(&Outgoing::Removing);
            self.removing &= !asked;
            return Ok(asked.then_some(Action::Removal { go }));
        }
        if let FromPlugin::Answer { ask, answer } = message {
            // To the newest question, once, and not before the plug-in has it: a number may be guessed.
            let counts = self.heard == ask && self.asked.take_if(|asked| *asked == ask).is_some();
            return Ok(counts.then_some(Action::Answer { ask, answer }));
        }
        if let FromPlugin::Stay { on } = message {
            return Ok(self.may_stay.then_some(Action::Stay { on }));
        }
        if message == FromPlugin::Opened {
            self.own_window = self.may_stay;
            return Ok(self.may_stay.then_some(Action::Opened));
        }
        if message == FromPlugin::Close && std::mem::take(&mut self.own_window) && !self.told {
            return Ok(Some(Action::Close));
        }
        if let FromPlugin::Pass { request } = message {
            // With a panel or not: a plug-in that goes on without one may be sending a file still.
            if self.account.is_none() {
                return self.answer(ToPlugin::Pass { request, outcome: PassOutcome::Refused });
            }
            // Only where the person would be asked: with their leave given, what they did may open a window yet.
            let ask = self.told && self.taken && self.account == Some(AccountState::Ask) && std::mem::take(&mut self.may_show);
            return Ok(Some(Action::Pass { request: self.begin(request, Pending::Pass)?, ask }));
        }
        if let FromPlugin::Save { request } = message {
            return if !self.may_save() {
                self.answer(Pending::Save.failed(request))
            } else if payload.len() > protocol::MAX_RECORD {
                self.answer(ToPlugin::Saved { request, outcome: SaveOutcome::TooLarge })
            } else {
                Ok(Some(Action::Save { request: self.begin(request, Pending::Save)?, bytes: payload.to_vec() }))
            };
        }
        if !self.told {
            return match message {
                FromPlugin::Notify { text, level } => Ok(Some(Action::Notify { text, level })),
                FromPlugin::Read { request, .. } => self.answer(Pending::Read.failed(request)),
                FromPlugin::Write { request, .. } => self.answer(Pending::Write.failed(request)),
                FromPlugin::Http { request, .. } => self.answer(Pending::Http.failed(request)),
                FromPlugin::Tool { request, .. } => self.answer(Pending::Tool.failed(request)),
                FromPlugin::Ui { .. } | FromPlugin::Picture { .. } | FromPlugin::Reveal { .. } | FromPlugin::Paste | FromPlugin::Answer { .. } | FromPlugin::Connect | FromPlugin::Pass { .. } | FromPlugin::SignIn | FromPlugin::Gauges { .. } | FromPlugin::Strip { .. } | FromPlugin::Preview { .. } | FromPlugin::Settings { .. } | FromPlugin::Save { .. } | FromPlugin::Front | FromPlugin::Removal { .. } | FromPlugin::Stay { .. } | FromPlugin::Opened | FromPlugin::Close => Ok(None),
            };
        }
        let action = match message {
            FromPlugin::Ui { tree } => {
                self.tree = Some(tree.clone());
                self.forget_texts();
                Action::Ui(tree)
            }
            FromPlugin::Read { request, file } => {
                let Some(path) = self.files.get(&file).map(|d| d.path.clone()) else {
                    return self.answer(Pending::Read.failed(request));
                };
                Action::Read { request: self.begin(request, Pending::Read)?, file, path }
            }
            FromPlugin::Write { request, name, beside } => {
                let beside = beside.and_then(|f| self.files.get(&f)).map(|d| d.path.clone());
                Action::Write { request: self.begin(request, Pending::Write)?, name, bytes: payload.to_vec(), beside }
            }
            FromPlugin::Http { request, method, url, headers, wait, after } => {
                // `check` read the address with the same parser.
                let Some(target) = manifest::plugin_url(&url) else { return Err(Fault::Message(protocol::Fault::Url)) };
                let wait = Duration::from_secs(u64::from(wait.unwrap_or(protocol::DEFAULT_WAIT)));
                let after = Duration::from_secs(u64::from(after.unwrap_or(0)));
                Action::Http { request: self.begin(request, Pending::Http)?, method, url, target, headers, body: payload.to_vec(), wait, after }
            }
            FromPlugin::Picture { picture } => {
                let before = self.pictures.get(&picture).map_or(0, Vec::len);
                let after = self.picture_bytes - before + payload.len();
                if (!self.pictures.contains_key(&picture) && self.pictures.len() >= MAX_PICTURES) || after > self.limits.picture_bytes {
                    return Err(Fault::Pictures);
                }
                self.picture_bytes = after;
                self.pictures.insert(picture, payload.to_vec());
                Action::Picture(picture)
            }
            // A `Reveal` opens a window on the person's screen: once for something the person did, and not later.
            FromPlugin::Reveal { file } => {
                if !self.taken || !std::mem::take(&mut self.may_show) {
                    return Ok(None);
                }
                match self.written.get(&file) {
                    Some(path) => Action::Reveal { path: path.clone() },
                    // From before the ones that are kept, as far as can be told: a file dropped on this panel is none.
                    None if self.forgotten.is_some_and(|last| file <= last) && !self.files.contains_key(&file) => return Ok(None),
                    None => return Err(Fault::Reveal(file)),
                }
            }
            FromPlugin::Paste => {
                // The clipboard's text ends at a NUL: what is behind one would be lost.
                let Some(text) = std::str::from_utf8(payload).ok().filter(|t| !t.contains('\0')) else { return Err(Fault::Message(protocol::Fault::Paste)) };
                if !self.taken || !std::mem::take(&mut self.may_show) {
                    return Ok(None);
                }
                Action::Paste { text: text.to_string() }
            }
            FromPlugin::Tool { request, .. } if self.app.is_none() => return self.answer(ToPlugin::Tool { request, outcome: ToolOutcome::Refused }),
            FromPlugin::Tool { request, .. } if payload.len() > protocol::MAX_ARGUMENTS => {
                return self.answer(ToPlugin::Tool { request, outcome: ToolOutcome::TooLarge });
            }
            FromPlugin::Tool { request, tool } => {
                let Some(arguments) = protocol::object(payload) else { return Err(Fault::Message(protocol::Fault::Payload)) };
                Action::Tool { request: self.begin(request, Pending::Tool)?, tool, arguments: arguments.to_string() }
            }
            FromPlugin::Connect if self.app.is_none() || !self.taken || !std::mem::take(&mut self.may_show) => return Ok(None),
            FromPlugin::Connect => Action::Connect,
            FromPlugin::SignIn if self.account.is_none() || !self.taken || !std::mem::take(&mut self.may_show) => return Ok(None),
            FromPlugin::SignIn => Action::SignIn,
            FromPlugin::Notify { text, level } => Action::Notify { text, level },
            FromPlugin::Pass { .. } | FromPlugin::Gauges { .. } | FromPlugin::Strip { .. } | FromPlugin::Preview { .. } | FromPlugin::Settings { .. } | FromPlugin::Save { .. } => return Ok(None),
            FromPlugin::Front if self.tree.as_ref().is_some_and(Tree::is_window) => Action::Front,
            FromPlugin::Front | FromPlugin::Answer { .. } | FromPlugin::Removal { .. } | FromPlugin::Stay { .. } | FromPlugin::Opened => return Ok(None),
            FromPlugin::Close => {
                self.shut(false);
                Action::Close
            }
        };
        Ok(Some(action))
    }
}

/// Whether `name` ends in `.` and `extension`, letter case aside, with something before it.
fn has_extension(name: &str, extension: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, e)| !stem.is_empty() && e.eq_ignore_ascii_case(extension))
}

/// The number of the request this is.
fn asks(message: &FromPlugin) -> Option<RequestId> {
    match message {
        FromPlugin::Read { request, .. } | FromPlugin::Write { request, .. } | FromPlugin::Http { request, .. } | FromPlugin::Save { request } | FromPlugin::Tool { request, .. } | FromPlugin::Pass { request } => Some(*request),
        FromPlugin::Ui { .. } | FromPlugin::Picture { .. } | FromPlugin::Reveal { .. } | FromPlugin::Paste | FromPlugin::Answer { .. } | FromPlugin::Connect | FromPlugin::SignIn | FromPlugin::Gauges { .. } | FromPlugin::Strip { .. } | FromPlugin::Preview { .. } | FromPlugin::Settings { .. } | FromPlugin::Front | FromPlugin::Removal { .. } | FromPlugin::Stay { .. } | FromPlugin::Opened | FromPlugin::Notify { .. } | FromPlugin::Close => None,
    }
}

/// The number of the request this answers.
fn answers(message: &ToPlugin) -> Option<RequestId> {
    match message {
        ToPlugin::File { request, .. } | ToPlugin::Written { request, .. } | ToPlugin::Http { request, .. } | ToPlugin::Saved { request, .. } | ToPlugin::Tool { request, .. } | ToPlugin::Pass { request, .. } => Some(*request),
        ToPlugin::Open { .. } | ToPlugin::App { .. } | ToPlugin::Account { .. } | ToPlugin::Input { .. } | ToPlugin::Event { .. } | ToPlugin::SettingsOpen { .. } | ToPlugin::Set { .. } | ToPlugin::SettingsClose { .. } | ToPlugin::Close => None,
    }
}

/// Whether it is a text of many lines for what is a field of one now: it goes, whatever was done with it.
fn too_many_lines(tree: Option<&Tree>, event: &Event) -> bool {
    let (Event::Changed { id, value } | Event::Submitted { id, value }) = event else { return false };
    value.contains('\n') && tree.is_some_and(|t| matches!(t.find(id).map(|n| &n.kind), Some(Kind::TextField { .. })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_core::protocol::{Answer, Level, Method};
    use ft_plugin_core::ui::Node;

    fn tree() -> Tree {
        Tree { root: Node { id: "drop".into(), kind: Kind::DropZone { label: "drop".into(), accept: vec!["png".into()], multiple: true, slim: false } } }
    }

    /// Handed over, and not taken up.
    fn on_its_way(s: &mut Session) -> ToPlugin {
        match s.hand_over() {
            Some(Outgoing::Message(m, _) | Outgoing::Own(m)) => m,
            other => panic!("{other:?}"),
        }
    }

    /// Handed over and taken up.
    fn handed(s: &mut Session) -> ToPlugin {
        let message = on_its_way(s);
        assert!(s.take_up());
        message
    }

    fn ask(s: &mut Session, message: FromPlugin) -> Option<Action> {
        s.receive(message, &[]).unwrap()
    }

    /// Opened, with its tree, and nothing waiting.
    fn opened() -> Session {
        let mut s = Session::new(Limits::default());
        s.open(None, Some(Record::Empty));
        assert_eq!(handed(&mut s), ToPlugin::Open { api: API, record: Some(RecordOutcome::Empty), app: None, account: None, answer: None });
        assert_eq!(ask(&mut s, FromPlugin::Ui { tree: tree() }), Some(Action::Ui(tree())));
        s.done();
        s
    }

    fn settings(s: &mut Session, session: u32, on: bool) -> Option<Action> {
        let page = Page::new().group(ft_plugin_core::settings::Group::new().toggle("a", "A", on));
        s.receive(FromPlugin::Settings { session, page: Box::new(page) }, &[]).unwrap()
    }

    fn save(s: &mut Session, request: u32) -> Option<Action> {
        s.receive(FromPlugin::Save { request: RequestId(request) }, b"x").unwrap()
    }

    #[test]
    fn the_settings_open_without_a_panel_and_what_they_save_is_kept() {
        let mut s = Session::new(Limits::default());
        s.open_settings(3, Some(Record::Data(b"kept".to_vec())));
        assert_eq!(settings(&mut s, 3, true), None, "sent before it knew of them");
        assert_eq!(s.hand_over(), Some(Outgoing::Message(ToPlugin::SettingsOpen { session: 3, record: Some(RecordOutcome::Data { size: 4 }) }, b"kept".to_vec())));
        assert!(s.set("a", Value::On(false)).is_none() && !s.has_work(), "no page yet");
        assert!(s.take_up());
        assert_eq!(settings(&mut s, 2, true), None, "those of another time");
        assert!(matches!(settings(&mut s, 3, true), Some(Action::Settings { session: 3, .. })));
        assert_eq!(s.set("a", Value::On(false)), None);
        assert_eq!(handed(&mut s), ToPlugin::Set { session: 3, id: "a".into(), value: Value::On(false) });
        assert!(matches!(s.set("gone", Value::On(false)), Some(Action::Settings { session: 3, .. })), "the page as it is comes back");
        assert!(!s.has_work(), "and the plug-in is told nothing");
        let Some(Action::Save { request, bytes }) = save(&mut s, 1) else { panic!() };
        assert_eq!(bytes, b"x");
        s.saved(request, SaveOutcome::Saved);
        assert_eq!(handed(&mut s), ToPlugin::Saved { request: RequestId(1), outcome: SaveOutcome::Saved });
        assert_eq!(ask(&mut s, FromPlugin::Ui { tree: tree() }), None, "there is no panel");
        for _ in 0..=MAX_EVENTS {
            s.set("a", Value::On(true));
        }
        assert!(s.set("a", Value::On(true)).is_some(), "so many wait");
        s.close_settings();
        assert_eq!(handed(&mut s), ToPlugin::SettingsClose { session: 3 }, "before what waited for it");
        assert_eq!(settings(&mut s, 3, true), None);
        assert_eq!(save(&mut s, 2), None);
        assert_eq!(handed(&mut s), ToPlugin::Saved { request: RequestId(2), outcome: SaveOutcome::Failed });
        s.open_settings(4, None);
        s.close_settings();
        assert!(!s.has_work() && !s.has_settings_open(), "an open that waited is taken back");
    }

    #[test]
    fn the_settings_and_the_panel_take_nothing_from_each_other() {
        let mut s = opened();
        s.open_settings(1, Some(Record::Failed));
        assert_eq!(handed(&mut s), ToPlugin::SettingsOpen { session: 1, record: Some(RecordOutcome::Failed) });
        settings(&mut s, 1, true);
        s.event(Event::Clicked { id: "x".into() });
        s.set("a", Value::On(false));
        assert!(matches!(save(&mut s, 1), Some(Action::Save { .. })), "the panel saw the record");
        s.close();
        assert_eq!(handed(&mut s), ToPlugin::Set { session: 1, id: "a".into(), value: Value::On(false) }, "the click was the panel's");
        assert_eq!(handed(&mut s), ToPlugin::Close);
        assert!(!s.queue.iter().any(|o| matches!(o, Outgoing::Message(ToPlugin::Saved { .. }, _))), "the save is still on its way");
        assert_eq!(save(&mut s, 2), None);
        assert_eq!(handed(&mut s), ToPlugin::Saved { request: RequestId(2), outcome: SaveOutcome::Failed }, "neither open one saw it");
        let mut s = opened();
        s.open_settings(1, Some(Record::Empty));
        handed(&mut s);
        s.close_settings();
        assert_eq!(handed(&mut s), ToPlugin::SettingsClose { session: 1 });
        assert!(s.is_open() && matches!(ask(&mut s, FromPlugin::Ui { tree: tree() }), Some(Action::Ui(_))));
    }

    fn dropped(name: &str) -> Dropped {
        Dropped { path: PathBuf::from(format!(r"C:\图\{name}")), name: name.into(), size: 3 }
    }

    /// Drops one picture, handed over; its number.
    fn drop_one(s: &mut Session) -> FileId {
        s.drop_files("drop", vec![dropped("a.PNG"), dropped("b.txt")]);
        let ToPlugin::Event { event: Event::Dropped { files, .. } } = handed(s) else { panic!() };
        assert_eq!(files.len(), 1, "the zone takes pictures");
        assert_eq!(files[0].path.as_deref(), Some(r"C:\图\a.PNG"));
        files[0].file
    }

    fn read(request: u32, file: FileId) -> FromPlugin {
        FromPlugin::Read { request: RequestId(request), file }
    }

    #[test]
    fn a_dropped_file_is_read_under_a_number_of_the_hosts_and_answered_under_the_plug_ins() {
        let mut s = opened();
        let file = drop_one(&mut s);
        let Some(Action::Read { request, path, .. }) = ask(&mut s, read(70, file)) else { panic!() };
        assert_eq!(path, dropped("a.PNG").path);
        assert_eq!(s.receive(read(70, file), &[]), Err(Fault::Request(RequestId(70))), "still open");
        s.saved(request, SaveOutcome::Saved);
        assert!(s.hand_over().is_none(), "an answer of another kind is not one");
        s.file_read(request, FileOutcome::Data { size: 9 }, vec![1, 2, 3]);
        assert_eq!(s.hand_over(), Some(Outgoing::Message(ToPlugin::File { request: RequestId(70), outcome: FileOutcome::Data { size: 3 } }, vec![1, 2, 3])));
        s.file_read(request, FileOutcome::Missing, vec![]);
        assert!(!s.has_work(), "answered once");
        assert_eq!(ask(&mut s, read(71, FileId(99))), None);
        assert_eq!(handed(&mut s), ToPlugin::File { request: RequestId(71), outcome: FileOutcome::Missing });
    }

    #[test]
    fn a_plug_in_may_ask_any_https_host_and_write_without_a_permission() {
        let mut s = opened();
        let http = FromPlugin::Http { request: RequestId(1), method: Method::Get, url: "https://any.example/x".into(), headers: vec![], wait: None, after: Some(2) };
        let Some(Action::Http { target, wait, after, .. }) = ask(&mut s, http) else { panic!() };
        assert_eq!((target.host.as_str(), wait.as_secs(), after.as_secs()), ("any.example", u64::from(protocol::DEFAULT_WAIT), 2));
        let write = FromPlugin::Write { request: RequestId(2), name: "a.png".into(), beside: None };
        assert!(matches!(s.receive(write, b"x"), Ok(Some(Action::Write { .. }))));
    }

    #[test]
    fn a_reveal_is_one_for_each_event_and_passed_over_at_any_other_time() {
        let mut s = opened();
        let write = FromPlugin::Write { request: RequestId(1), name: "a.png".into(), beside: None };
        let Ok(Some(Action::Write { request, .. })) = s.receive(write, b"x") else { panic!() };
        s.written(request, Ok(r"C:\out\a (1).png".into()));
        let ToPlugin::Written { outcome: WriteOutcome::Written { file, name }, .. } = handed(&mut s) else { panic!() };
        assert_eq!(name, "a (1).png");
        let reveal = FromPlugin::Reveal { file };
        assert_eq!(ask(&mut s, reveal.clone()), None, "an answer is not something the person did");
        let click = || Event::Clicked { id: "x".into() };
        s.event(click());
        on_its_way(&mut s);
        assert_eq!(ask(&mut s, reveal.clone()), None, "sent before it knew of the click");
        assert!(s.take_up() && !s.take_up());
        assert_eq!(ask(&mut s, reveal.clone()), Some(Action::Reveal { path: r"C:\out\a (1).png".into() }));
        assert_eq!(ask(&mut s, reveal.clone()), None, "a second one");
        s.event(click());
        handed(&mut s);
        s.done();
        assert_eq!(ask(&mut s, reveal.clone()), None, "after the event was handled");
        s.event(click());
        let passed_over = on_its_way(&mut s);
        s.too_long(passed_over);
        assert_eq!(ask(&mut s, reveal), None, "for an event it was not told");
        s.event(click());
        handed(&mut s);
        assert_eq!(s.receive(FromPlugin::Reveal { file: FileId(99) }, &[]), Err(Fault::Reveal(FileId(99))));
    }

    #[test]
    fn a_question_is_answered_once_by_its_number_and_only_the_newest() {
        let mut s = Session::new(Limits::default());
        let said = |ask, answer: Option<Answer>| FromPlugin::Answer { ask, answer };
        let love = || Some(Answer { title: "love".into(), text: "爱".into(), ..Answer::default() });
        assert_eq!(ask(&mut s, said(0, love())), None, "nobody asked");
        assert_eq!(ask(&mut s, said(1, love())), None, "nor for that");
        assert_eq!(s.ask(" lov\n", AskFrom::Typed), Some(1));
        assert_eq!(ask(&mut s, said(1, love())), None, "a guess, sent before it was asked");
        assert_eq!(s.hand_over(), Some(Outgoing::Ask { ask: 1, text: "lov".into(), from: AskFrom::Typed }));
        assert_eq!(ask(&mut s, said(1, love())), None, "nor has it taken it up");
        assert!(s.take_up());
        s.done();
        assert_eq!(ask(&mut s, said(2, love())), None, "a number to come");
        assert_eq!(ask(&mut s, said(1, love())), Some(Action::Answer { ask: 1, answer: love() }), "with no panel, and after it was done with the question");
        assert_eq!(ask(&mut s, said(1, None)), None, "once");
        // Two more while it is at work with one: the first of those is never told.
        assert_eq!(s.ask("love", AskFrom::Attached), Some(2));
        assert_eq!(s.hand_over(), Some(Outgoing::Ask { ask: 2, text: "love".into(), from: AskFrom::Attached }));
        assert_eq!((s.ask("lover", AskFrom::Keyword), s.ask("lovers", AskFrom::Keyword)), (Some(3), Some(4)));
        assert!(s.take_up());
        assert_eq!(ask(&mut s, said(2, love())), None, "late: another was asked since");
        assert_eq!(ask(&mut s, said(4, love())), None, "that one is on its way still");
        assert_eq!((s.hand_over(), s.hand_over()), (Some(Outgoing::Ask { ask: 4, text: "lovers".into(), from: AskFrom::Keyword }), None));
        assert!(s.take_up());
        assert_eq!(ask(&mut s, said(3, love())), None);
        assert_eq!(ask(&mut s, said(4, None)), Some(Action::Answer { ask: 4, answer: None }), "nothing to say is an answer");
        let long = Some(Answer { text: "x".repeat(protocol::MAX_ANSWER + 1), ..love().unwrap() });
        assert_eq!(s.receive(said(4, long), &[]), Err(Fault::Message(protocol::Fault::Answer)));
        assert_eq!(s.receive(said(4, Some(Answer { title: "a\u{1b}".into(), ..Answer::default() })), &[]), Err(Fault::Message(protocol::Fault::Answer)));
    }

    #[test]
    fn a_text_that_is_none_or_too_long_is_not_asked_about() {
        let mut s = Session::new(Limits::default());
        for text in ["", " \n\u{3000}", &"词".repeat(MAX_ASK + 1)] {
            assert_eq!(s.ask(text, AskFrom::Attached), None);
        }
        assert!(!s.has_work());
        assert_eq!(s.ask(&format!(" {}\n", "词".repeat(MAX_ASK)), AskFrom::Attached), Some(1), "numbers are for what is asked");
        s.drop_waiting();
        assert!(!s.has_work() && s.asked.is_none(), "the plug-in ends");
    }

    #[test]
    fn a_panel_opened_from_an_answer_is_told_which_and_the_text_after_it() {
        let mut s = Session::new(Limits::default());
        assert_eq!(s.ask("love", AskFrom::Keyword), Some(1));
        assert!(matches!(s.hand_over(), Some(Outgoing::Ask { ask: 1, .. })) && s.take_up());
        s.done();
        s.open(Some(1), None);
        s.input("love");
        assert_eq!(handed(&mut s), ToPlugin::Open { api: API, record: None, app: None, account: None, answer: Some(1) });
        assert_eq!(handed(&mut s), ToPlugin::Input { text: "love".into() });
        // A question beside the panel takes nothing from it.
        assert_eq!(s.ask("hate", AskFrom::Typed), Some(2));
        assert!(matches!(s.hand_over(), Some(Outgoing::Ask { ask: 2, .. })) && s.take_up());
        assert!(s.is_open() && matches!(ask(&mut s, FromPlugin::Ui { tree: tree() }), Some(Action::Ui(_))));
        assert_eq!(ask(&mut s, FromPlugin::Answer { ask: 2, answer: None }), Some(Action::Answer { ask: 2, answer: None }));
    }

    #[test]
    fn a_paste_is_one_for_each_event_and_shares_it_with_a_reveal() {
        let mut s = opened();
        let paste = |s: &mut Session, bytes: &[u8]| s.receive(FromPlugin::Paste, bytes);
        let click = || Event::Clicked { id: "x".into() };
        assert_eq!(paste(&mut s, b"a"), Ok(None), "nothing the person did");
        s.input("typed");
        handed(&mut s);
        assert_eq!(paste(&mut s, b"a"), Ok(None), "nor is a text typed after the keyword");
        s.event(click());
        on_its_way(&mut s);
        assert_eq!(paste(&mut s, b"a"), Ok(None), "sent before it knew of the click");
        assert!(s.take_up());
        assert_eq!(paste(&mut s, "爱\nlove".as_bytes()), Ok(Some(Action::Paste { text: "爱\nlove".into() })));
        assert_eq!(paste(&mut s, b"a"), Ok(None), "a second one");
        assert_eq!(ask(&mut s, FromPlugin::Reveal { file: FileId(1) }), None, "one place to go for one click");
        s.event(click());
        handed(&mut s);
        s.done();
        assert_eq!(paste(&mut s, b"a"), Ok(None), "after the event was handled");
        for (bytes, fits) in [(vec![b'a'; protocol::MAX_PASTE], true), (vec![b'a'; protocol::MAX_PASTE + 1], false), (vec![], false), (b"a\xff".to_vec(), false), (b"a\0b".to_vec(), false)] {
            s.event(click());
            handed(&mut s);
            let got = paste(&mut s, &bytes);
            assert_eq!(matches!(got, Ok(Some(Action::Paste { .. }))), fits, "{}", bytes.len());
            assert!(fits || got == Err(Fault::Message(protocol::Fault::Paste)));
        }
        s.event(click());
        s.close();
        handed(&mut s);
        assert_eq!(paste(&mut s, b"a"), Ok(None), "with no panel");
    }

    fn tool(request: u32) -> FromPlugin {
        FromPlugin::Tool { request: RequestId(request), tool: "GMAIL_FETCH_EMAILS".into() }
    }

    /// Opened, for a plug-in that is an app and connected.
    fn an_app() -> Session {
        let mut s = Session::new(Limits::default());
        s.app(AppState::Ready);
        assert!(!s.has_work(), "told with the panel");
        s.open(None, None);
        assert_eq!(handed(&mut s), ToPlugin::Open { api: API, record: None, app: Some(AppState::Ready), account: None, answer: None });
        s.done();
        s
    }

    #[test]
    fn a_tool_is_called_with_a_json_object_and_answered_with_what_it_gave() {
        let mut s = an_app();
        let Ok(Some(Action::Tool { request, tool: name, arguments })) = s.receive(tool(7), br#"{"max":5}"#) else { panic!() };
        assert_eq!((name.as_str(), arguments.as_str()), ("GMAIL_FETCH_EMAILS", r#"{"max":5}"#));
        assert_eq!(s.receive(tool(7), b"{}"), Err(Fault::Request(RequestId(7))), "still open");
        s.tool_done(request, ToolOutcome::Done, b"[1]".to_vec());
        assert_eq!(s.hand_over(), Some(Outgoing::Message(ToPlugin::Tool { request: RequestId(7), outcome: ToolOutcome::Done }, b"[1]".to_vec())));
        assert!(s.take_up());
        let outcome = |s: &mut Session, outcome, result| {
            let Ok(Some(Action::Tool { request, .. })) = s.receive(tool(8), b"{}") else { panic!() };
            s.tool_done(request, outcome, result);
            s.hand_over()
        };
        let told = |outcome| Some(Outgoing::Message(ToPlugin::Tool { request: RequestId(8), outcome }, vec![]));
        assert_eq!(outcome(&mut s, ToolOutcome::Busy, b"left out".to_vec()), told(ToolOutcome::Busy));
        assert!(s.take_up());
        let too_long = vec![0; s.payload_limit() + 1];
        assert_eq!(outcome(&mut s, ToolOutcome::Done, too_long), told(ToolOutcome::TooLarge));
        assert!(s.take_up());
        assert_eq!(s.receive(tool(9), &vec![b' '; protocol::MAX_ARGUMENTS + 1]), Ok(None));
        assert_eq!(handed(&mut s), ToPlugin::Tool { request: RequestId(9), outcome: ToolOutcome::TooLarge });
        assert_eq!(s.receive(tool(10), b"[]"), Err(Fault::Message(protocol::Fault::Payload)));
    }

    #[test]
    fn a_plug_in_that_is_no_app_calls_no_tool_and_one_without_its_panel_is_answered_at_once() {
        let mut s = opened();
        assert_eq!(s.receive(tool(1), b"{}"), Ok(None));
        assert_eq!(handed(&mut s), ToPlugin::Tool { request: RequestId(1), outcome: ToolOutcome::Refused });
        s.event(Event::Clicked { id: "x".into() });
        handed(&mut s);
        assert_eq!(ask(&mut s, FromPlugin::Connect), None);

        let mut s = an_app();
        assert!(matches!(s.receive(tool(1), b"{}"), Ok(Some(Action::Tool { .. }))));
        s.close();
        assert_eq!(handed(&mut s), ToPlugin::Close);
        let unreachable = |n| ToPlugin::Tool { request: RequestId(n), outcome: ToolOutcome::Unreachable };
        assert_eq!(handed(&mut s), unreachable(1));
        assert_eq!(s.receive(tool(2), b"{}"), Ok(None));
        assert_eq!(handed(&mut s), unreachable(2));
    }

    fn pass(request: u32) -> FromPlugin {
        FromPlugin::Pass { request: RequestId(request) }
    }

    /// Opened, for a plug-in that uses the account.
    fn with_account(account: AccountState) -> Session {
        let mut s = Session::new(Limits::default());
        s.account(account);
        s.open(None, None);
        assert_eq!(handed(&mut s), ToPlugin::Open { api: API, record: None, app: None, account: Some(account), answer: None });
        s.done();
        s
    }

    #[test]
    fn a_pass_is_the_answers_payload_and_goes_with_no_other_outcome() {
        let mut s = with_account(AccountState::Ready);
        let granted = PassOutcome::Granted { seconds: 60 };
        for (outcome, payload) in [(granted, b"secret".to_vec()), (PassOutcome::Declined, vec![])] {
            let Some(Action::Pass { request, ask: false }) = ask(&mut s, pass(3)) else { panic!() };
            assert_eq!(s.receive(pass(3), &[]), Err(Fault::Request(RequestId(3))), "still open");
            s.passed(request, outcome, b"secret".to_vec());
            assert_eq!(s.hand_over(), Some(Outgoing::Message(ToPlugin::Pass { request: RequestId(3), outcome }, payload)));
            assert!(s.take_up());
        }
    }

    #[test]
    fn the_person_is_asked_once_for_what_they_did_and_not_unasked() {
        let mut s = with_account(AccountState::Ask);
        let asks = |s: &mut Session, n| match ask(s, pass(n)) {
            Some(Action::Pass { ask, .. }) => ask,
            other => panic!("{other:?}"),
        };
        assert!(!asks(&mut s, 1), "an open panel is not something the person did in it");
        let click = |s: &mut Session| {
            s.event(Event::Clicked { id: "x".into() });
            handed(s);
        };
        click(&mut s);
        assert_eq!([asks(&mut s, 2), asks(&mut s, 3)], [true, false]);
        assert_eq!(ask(&mut s, FromPlugin::SignIn), None, "one of the two for each event");
        click(&mut s);
        assert_eq!([(); 2].map(|()| ask(&mut s, FromPlugin::SignIn)), [Some(Action::SignIn), None]);
        click(&mut s);
        s.done();
        assert!(!asks(&mut s, 4), "after the event was handled");
        assert_eq!(ask(&mut s, FromPlugin::SignIn), None);
    }

    #[test]
    fn a_plug_in_that_does_not_use_the_account_gets_no_pass_and_opens_no_sign_in() {
        let mut s = opened();
        assert_eq!(ask(&mut s, pass(1)), None);
        assert_eq!(handed(&mut s), ToPlugin::Pass { request: RequestId(1), outcome: PassOutcome::Refused });
        s.event(Event::Clicked { id: "x".into() });
        handed(&mut s);
        assert_eq!(ask(&mut s, FromPlugin::SignIn), None);
    }

    #[test]
    fn a_pass_may_be_asked_for_with_no_panel_and_the_account_is_told_with_the_next() {
        let mut s = with_account(AccountState::Ready);
        assert!(matches!(ask(&mut s, pass(1)), Some(Action::Pass { .. })));
        s.close();
        assert_eq!(handed(&mut s), ToPlugin::Close);
        assert_eq!(handed(&mut s), ToPlugin::Pass { request: RequestId(1), outcome: PassOutcome::Unreachable });
        let Some(Action::Pass { request, ask: false }) = ask(&mut s, pass(2)) else { panic!() };
        s.passed(request, PassOutcome::Out, vec![]);
        assert_eq!(handed(&mut s), ToPlugin::Pass { request: RequestId(2), outcome: PassOutcome::Out });
        s.account(AccountState::Out);
        assert!(!s.has_work());
        s.open(None, None);
        assert_eq!(handed(&mut s), ToPlugin::Open { api: API, record: None, app: None, account: Some(AccountState::Out), answer: None });
        s.account(AccountState::Waiting);
        s.account(AccountState::Ask);
        assert_eq!(handed(&mut s), ToPlugin::Account { account: AccountState::Ask }, "the last alone");
        assert!(!s.has_work());
    }

    #[test]
    fn an_app_is_told_of_its_service_when_that_changes_while_its_panel_is_open() {
        let mut s = an_app();
        s.app(AppState::Ready);
        assert!(!s.has_work(), "as it was");
        s.app(AppState::Out);
        s.app(AppState::Apart);
        assert_eq!(handed(&mut s), ToPlugin::App { app: AppState::Apart }, "the last alone");
        assert!(!s.has_work());
        s.app(AppState::Out);
        s.close();
        assert_eq!(handed(&mut s), ToPlugin::Close, "the panel it was for is gone");
        s.app(AppState::Ready);
        assert!(!s.has_work());
        s.open(None, None);
        assert_eq!(handed(&mut s), ToPlugin::Open { api: API, record: None, app: Some(AppState::Ready), account: None, answer: None });
    }

    #[test]
    fn a_connect_is_one_for_each_event_and_shares_it_with_a_reveal() {
        let mut s = an_app();
        assert_eq!(ask(&mut s, FromPlugin::Connect), None, "nothing the person did");
        let click = || Event::Clicked { id: "x".into() };
        s.event(click());
        on_its_way(&mut s);
        assert_eq!(ask(&mut s, FromPlugin::Connect), None, "sent before it knew of the click");
        assert!(s.take_up());
        assert_eq!(ask(&mut s, FromPlugin::Connect), Some(Action::Connect));
        assert_eq!(ask(&mut s, FromPlugin::Connect), None, "a second one");
        assert_eq!(ask(&mut s, FromPlugin::Reveal { file: FileId(1) }), None, "one window for one click");
    }

    #[test]
    fn closing_fails_what_was_asked_and_a_late_answer_meets_no_newer_request() {
        let mut s = opened();
        let file = drop_one(&mut s);
        let Some(Action::Read { request: old, .. }) = ask(&mut s, read(1, file)) else { panic!() };
        s.receive(FromPlugin::Picture { picture: PictureId(1) }, &[0; 10]).unwrap();
        s.input("typed and not handed over");
        s.close();
        s.close();
        assert!(s.tree().is_none() && s.picture(PictureId(1)).is_none() && s.picture_bytes() == 0 && s.file(file).is_none());
        assert_eq!(handed(&mut s), ToPlugin::Close);
        assert_eq!(handed(&mut s), ToPlugin::File { request: RequestId(1), outcome: FileOutcome::Missing });
        assert!(!s.has_work());

        s.open(None, None);
        assert_eq!(handed(&mut s), ToPlugin::Open { api: API, record: None, app: None, account: None, answer: None });
        ask(&mut s, FromPlugin::Ui { tree: tree() });
        let newer = drop_one(&mut s);
        assert_ne!(newer, file, "a number is not used twice");
        let Some(Action::Read { request, .. }) = ask(&mut s, read(1, newer)) else { panic!() };
        s.file_read(old, FileOutcome::Data { size: 1 }, vec![9]);
        assert!(s.hand_over().is_none());
        s.file_read(request, FileOutcome::Data { size: 1 }, vec![1]);
        assert!(s.hand_over().is_some());
    }

    #[test]
    fn a_tree_from_before_the_panel_opened_again_is_not_that_panels() {
        let mut s = opened();
        s.close();
        s.open(None, None);
        assert_eq!(handed(&mut s), ToPlugin::Close);
        assert_eq!(ask(&mut s, FromPlugin::Ui { tree: tree() }), None);
        assert_eq!(ask(&mut s, FromPlugin::Close), None);
        assert!(s.is_open());
        on_its_way(&mut s);
        for message in [FromPlugin::Ui { tree: tree() }, FromPlugin::Close, FromPlugin::Save { request: RequestId(1) }] {
            assert_eq!(ask(&mut s, message), None, "sent before it knew of the panel");
        }
        assert!(s.is_open() && s.tree().is_none());
        s.take_up();
        assert_eq!(handed(&mut s), ToPlugin::Saved { request: RequestId(1), outcome: SaveOutcome::Failed });
        assert!(ask(&mut s, FromPlugin::Ui { tree: tree() }).is_some());
        assert_eq!(ask(&mut s, FromPlugin::Close), Some(Action::Close));
        assert!(!s.is_open() && !s.has_work(), "the plug-in closed it: it is not told");
    }

    #[test]
    fn a_panel_closed_before_the_plug_in_took_it_up_is_not_opened_by_that() {
        let mut s = Session::new(Limits::default());
        s.open(None, None);
        on_its_way(&mut s);
        s.close();
        s.open(None, None);
        s.take_up();
        assert_eq!(ask(&mut s, FromPlugin::Close), None, "from the panel before");
        assert_eq!(handed(&mut s), ToPlugin::Close);
        assert_eq!(ask(&mut s, FromPlugin::Close), None);
        assert!(matches!(handed(&mut s), ToPlugin::Open { .. }));
        assert_eq!(ask(&mut s, FromPlugin::Close), Some(Action::Close));
    }

    /// Its gauges are the plug-in's, not the panel's: they pass with none open, each with its own icon.
    #[test]
    fn gauges_pass_with_a_panel_and_without() {
        let mut s = Session::new(Limits::default());
        let gauge = |icon: u32, text: &str| ft_plugin_core::protocol::Gauge { icon, text: text.into(), ..Default::default() };
        let sent = || FromPlugin::Gauges { gauges: vec![gauge(1, "a"), gauge(2, "b")] };
        let icon = |icon: &[u8]| GaugePictures { icon: icon.to_vec(), ..GaugePictures::default() };
        let shown = Some(Action::Gauges(vec![(gauge(1, "a"), icon(&[7])), (gauge(2, "b"), icon(&[8, 9]))]));
        assert_eq!(s.receive(sent(), &[7, 8, 9]), Ok(shown.clone()));
        let frames = ft_plugin_core::moving::Frames { count: 24, fps: 12 };
        let moves = ft_plugin_core::protocol::Gauge { moving: Some(ft_plugin_core::moving::Around { light: 2, dark: 1, frames }), ..gauge(1, "c") };
        let around = Action::Gauges(vec![(moves.clone(), GaugePictures { icon: vec![1], light: vec![2, 3], dark: vec![4] }), (gauge(1, "d"), icon(&[5]))]);
        assert_eq!(s.receive(FromPlugin::Gauges { gauges: vec![moves, gauge(1, "d")] }, &[1, 2, 3, 4, 5]), Ok(Some(around)));
        s.open(None, None);
        assert!(matches!(handed(&mut s), ToPlugin::Open { .. }));
        assert_eq!(s.receive(sent(), &[7, 8, 9]), Ok(shown));
        assert_eq!(s.receive(sent(), &[7, 8]), Err(Fault::Message(protocol::Fault::Gauges)));
        s.done();
        s.shown();
        s.shown();
        assert_eq!((s.hand_over(), s.hand_over()), (Some(Outgoing::Shown), None), "once is enough");
    }

    /// So is its strip. What the person does on it waits for its turn, and of a drag only where it is by then.
    #[test]
    fn a_strip_passes_with_a_panel_and_without_and_is_told_what_was_done() {
        use ft_plugin_core::strip::Strip;
        let mut s = Session::new(Limits::default());
        let strip = |picture| Box::new(Strip { picture, title: "a".into(), ..Strip::default() });
        assert_eq!(s.receive(FromPlugin::Strip { strip: Some(strip(2)) }, &[7, 8]), Ok(Some(Action::Strip(Some((strip(2), vec![7, 8]))))));
        s.open(None, None);
        assert!(matches!(handed(&mut s), ToPlugin::Open { .. }));
        assert_eq!(s.receive(FromPlugin::Strip { strip: None }, &[]), Ok(Some(Action::Strip(None))));
        assert_eq!(s.receive(FromPlugin::Strip { strip: Some(strip(2)) }, &[7]), Err(Fault::Message(protocol::Fault::Strip)));
        assert_eq!(s.receive(FromPlugin::Strip { strip: None }, &[7]), Err(Fault::Message(protocol::Fault::Strip)));
        s.done();
        let press = || Act::Pressed { button: "next".into() };
        for act in [Act::Sought { at: 1 }, press(), Act::Sought { at: 2 }, press()] {
            s.strip(act);
        }
        let told: Vec<_> = std::iter::from_fn(|| s.hand_over()).collect();
        assert_eq!(told, [press(), Act::Sought { at: 2 }, press()].map(Outgoing::Strip));
    }

    /// Only the file wanted last is told, and only of that one is heard that it shows, once it was told. A panel is not needed.
    #[test]
    fn a_preview_is_of_the_file_that_is_wanted_last() {
        let mut s = Session::new(Limits::default());
        let shows = |number| FromPlugin::Preview { number, window: 9, trouble: String::new() };
        assert_eq!(s.receive(shows(1), &[]), Ok(None), "none was wanted");
        for number in [1, 2] {
            s.preview(Some((number, false, vec![0x61])));
        }
        assert_eq!(s.receive(shows(2), &[]), Ok(None), "the plug-in does not have it yet");
        assert_eq!((s.hand_over(), s.hand_over()), (Some(Outgoing::Preview(Some((2, false, vec![0x61])))), None));
        assert_eq!(s.receive(shows(1), &[]), Ok(None), "of the one before");
        assert_eq!(s.receive(shows(2), &[]), Ok(Some(Action::Preview { number: 2, window: 9, trouble: String::new() })));
        s.preview(Some((3, true, Vec::new())));
        s.preview(None);
        assert_eq!((s.hand_over(), s.hand_over()), (Some(Outgoing::Preview(None)), None));
        assert_eq!(s.receive(shows(2), &[]), Ok(None), "it is over");
        let long = "x".repeat(protocol::MAX_NOTICE + 1);
        assert!(s.receive(FromPlugin::Preview { number: 3, window: 0, trouble: long }, &[]).is_err());
    }

    /// Its answer to the question about its removal counts once it was handed that, and once. A panel is not needed.
    #[test]
    fn a_removal_is_answered_once_and_only_when_it_was_asked_for() {
        let mut s = Session::new(Limits::default());
        let answer = |s: &mut Session, go| s.receive(FromPlugin::Removal { go }, &[]);
        assert_eq!(answer(&mut s, true), Ok(None), "nobody asked");
        s.removing();
        s.removing();
        assert_eq!(answer(&mut s, true), Ok(None), "sent before it knew of the question");
        assert_eq!(s.hand_over(), Some(Outgoing::Removing));
        assert_eq!(s.hand_over(), None, "asked once");
        s.done();
        assert_eq!(answer(&mut s, false), Ok(Some(Action::Removal { go: false })), "however late");
        assert_eq!(answer(&mut s, true), Ok(None));
    }

    /// A window that came up without an `Open` is closed once, and an `Open` before that takes it over.
    #[test]
    fn a_window_that_no_open_asked_for_is_told_of_and_closed_once() {
        let mut s = Session { may_stay: true, ..Session::new(Limits::default()) };
        assert_eq!(ask(&mut s, FromPlugin::Close), None, "there is none");
        assert_eq!(ask(&mut s, FromPlugin::Opened), Some(Action::Opened));
        assert_eq!((ask(&mut s, FromPlugin::Close), ask(&mut s, FromPlugin::Close)), (Some(Action::Close), None));
        assert_eq!(ask(&mut s, FromPlugin::Opened), Some(Action::Opened));
        s.open(None, None);
        assert!(matches!(handed(&mut s), ToPlugin::Open { .. }));
        assert_eq!((ask(&mut s, FromPlugin::Close), ask(&mut s, FromPlugin::Close)), (Some(Action::Close), None));
        assert!(!s.is_open());
        // Whether it is kept running has nothing to do with a panel, and only the last of it is news.
        assert_eq!(ask(&mut s, FromPlugin::Stay { on: true }), Some(Action::Stay { on: true }));
        s.done();
        s.stays(true);
        s.stays(false);
        assert_eq!((s.hand_over(), s.hand_over()), (Some(Outgoing::Stays(false)), None));
    }

    /// One that was not told whether it is kept running gets nowhere with either, and has no window to close.
    #[test]
    fn only_a_plug_in_that_may_stay_asks_to_or_opens_by_itself() {
        let mut s = Session::new(Limits::default());
        for message in [FromPlugin::Stay { on: true }, FromPlugin::Stay { on: false }, FromPlugin::Opened, FromPlugin::Close] {
            assert_eq!(ask(&mut s, message.clone()), None, "{message:?}");
        }
        // Its panel is as any other.
        s.open(None, None);
        assert!(matches!(handed(&mut s), ToPlugin::Open { .. }));
        assert_eq!(ask(&mut s, FromPlugin::Opened), None);
        assert_eq!((ask(&mut s, FromPlugin::Close), ask(&mut s, FromPlugin::Close)), (Some(Action::Close), None));
    }

    /// The input window comes to the front for the plug-in's window in the panel, and for nothing else of its.
    #[test]
    fn only_its_window_in_the_panel_brings_the_input_window_to_the_front() {
        let mut s = Session::new(Limits::default());
        assert_eq!(ask(&mut s, FromPlugin::Front), None);
        s.open(None, None);
        assert!(matches!(handed(&mut s), ToPlugin::Open { .. }));
        assert_eq!(ask(&mut s, FromPlugin::Front), None);
        let window = Tree { root: Node { id: "w".into(), kind: Kind::Window { window: 7, height: 0, back: false, keys: false, action: None } } };
        assert!(ask(&mut s, FromPlugin::Ui { tree: window }).is_some());
        assert_eq!(ask(&mut s, FromPlugin::Front), Some(Action::Front));
        assert!(ask(&mut s, FromPlugin::Ui { tree: tree() }).is_some());
        assert_eq!(ask(&mut s, FromPlugin::Front), None);
    }

    #[test]
    fn an_open_not_handed_over_is_taken_back() {
        let mut s = Session::new(Limits::default());
        s.theme(true);
        s.open(None, None);
        s.input("x");
        s.theme(false);
        s.language("zh-CN");
        s.language("en");
        s.close();
        assert_eq!(s.hand_over(), Some(Outgoing::Theme(false)));
        assert_eq!(s.hand_over(), Some(Outgoing::Language("en")), "only the newest");
        assert!(s.hand_over().is_none());
    }

    #[test]
    fn with_no_panel_a_notice_passes_and_a_request_is_answered_at_once() {
        let mut s = Session::new(Limits::default());
        let notice = FromPlugin::Notify { text: "x".into(), level: Level::Info };
        assert!(ask(&mut s, notice).is_some());
        assert_eq!(ask(&mut s, FromPlugin::Ui { tree: tree() }), None);
        assert_eq!(ask(&mut s, FromPlugin::Save { request: RequestId(5) }), None);
        assert_eq!(handed(&mut s), ToPlugin::Saved { request: RequestId(5), outcome: SaveOutcome::Failed });
        for i in 0..64 {
            assert_eq!(ask(&mut s, read(i, FileId(1))), None);
        }
        assert_eq!(s.receive(read(64, FileId(1)), &[]), Err(Fault::Replies));
    }

    #[test]
    fn a_record_that_could_not_be_read_is_not_written_over() {
        for (record, saves) in [(None, false), (Some(Record::Failed), false), (Some(Record::Unreadable), true), (Some(Record::Data(vec![1])), true)] {
            let mut s = Session::new(Limits::default());
            s.open(None, record);
            handed(&mut s);
            assert_eq!(s.receive(FromPlugin::Save { request: RequestId(1) }, b"new").unwrap().is_some(), saves);
        }
        let mut s = Session::new(Limits { frame_bytes: wire::HEADER + wire::MAX_JSON + 10, ..Limits::default() });
        s.open(None, Some(Record::Data(vec![1; 11])));
        assert_eq!(s.hand_over(), Some(Outgoing::Message(ToPlugin::Open { api: API, record: Some(RecordOutcome::Failed), app: None, account: None, answer: None }, vec![])), "longer than this host hands over");
        assert!(s.take_up());
        assert_eq!(s.receive(FromPlugin::Save { request: RequestId(1) }, b"new"), Ok(None));
        let mut s = opened();
        assert_eq!(s.receive(FromPlugin::Save { request: RequestId(1) }, &vec![0; protocol::MAX_RECORD + 1]), Ok(None));
        assert_eq!(handed(&mut s), ToPlugin::Saved { request: RequestId(1), outcome: SaveOutcome::TooLarge });
    }

    #[test]
    fn a_response_longer_than_a_frame_is_told_as_too_large() {
        let mut s = opened();
        s.too_long(ToPlugin::Http { request: RequestId(3), outcome: HttpOutcome::Response { status: 200, headers: vec![] } });
        assert_eq!(handed(&mut s), ToPlugin::Http { request: RequestId(3), outcome: HttpOutcome::TooLarge });
        s.too_long(ToPlugin::Input { text: "x".into() });
        assert!(!s.has_work());
    }

    #[test]
    fn so_many_requests_may_be_open() {
        let mut s = opened();
        for i in 0..MAX_REQUESTS as u32 {
            assert!(s.receive(FromPlugin::Save { request: RequestId(i) }, b"x").unwrap().is_some());
        }
        assert_eq!(s.receive(FromPlugin::Save { request: RequestId(9999) }, b"x"), Err(Fault::Requests));
    }

    #[test]
    fn answers_not_handed_over_count_as_requests_and_their_bytes_are_bounded() {
        let mut s = opened();
        for i in 0..MAX_REQUESTS as u32 {
            let Some(Action::Save { request, .. }) = s.receive(FromPlugin::Save { request: RequestId(i) }, b"x").unwrap() else { panic!() };
            s.saved(request, SaveOutcome::Saved);
        }
        assert_eq!(s.receive(FromPlugin::Save { request: RequestId(9999) }, b"x"), Err(Fault::Requests));
        handed(&mut s);
        assert!(s.receive(FromPlugin::Save { request: RequestId(9999) }, b"x").is_ok());

        let mut s = Session::new(Limits { frame_bytes: wire::HEADER + wire::MAX_JSON + 10, ..Limits::default() });
        s.open(None, None);
        handed(&mut s);
        ask(&mut s, FromPlugin::Ui { tree: tree() });
        let file = drop_one(&mut s);
        let mut outcomes = Vec::new();
        for (i, size) in [6, 4, 1].into_iter().enumerate() {
            let Some(Action::Read { request, .. }) = ask(&mut s, read(i as u32, file)) else { panic!() };
            s.file_read(request, FileOutcome::Data { size }, vec![0; size as usize]);
        }
        while let Some(Outgoing::Message(ToPlugin::File { outcome, .. }, _)) = s.hand_over() {
            outcomes.push(outcome);
        }
        assert_eq!(outcomes, [FileOutcome::Data { size: 6 }, FileOutcome::Data { size: 4 }, FileOutcome::Failed]);
    }

    #[test]
    fn a_number_still_waited_for_is_not_used_again_whatever_would_come_of_it() {
        let mut s = opened();
        let file = drop_one(&mut s);
        let Some(Action::Read { request, .. }) = ask(&mut s, read(1, file)) else { panic!() };
        let again = Err(Fault::Request(RequestId(1)));
        assert_eq!(s.receive(read(1, FileId(99)), &[]), again, "a file that is not there");
        assert_eq!(s.receive(FromPlugin::Save { request: RequestId(1) }, &vec![0; protocol::MAX_RECORD + 1]), again);
        s.file_read(request, FileOutcome::Missing, vec![]);
        assert_eq!(s.receive(read(1, file), &[]), again, "answered, and the answer not handed over");
        handed(&mut s);
        assert!(s.receive(read(1, file), &[]).is_ok());
    }

    #[test]
    fn a_number_used_again_before_its_answer_was_handed_over_is_one_still_open() {
        let mut s = opened();
        let file = drop_one(&mut s);
        let Some(Action::Read { request, .. }) = ask(&mut s, read(1, file)) else { panic!() };
        s.done();
        s.file_read(request, FileOutcome::Missing, vec![]);
        on_its_way(&mut s);
        // Two with one number were on their way; the second is looked at once the first is answered.
        assert_eq!(s.receive(read(1, file), &[]), Err(Fault::Request(RequestId(1))));
        s.take_up();
        assert!(matches!(ask(&mut s, read(1, file)), Some(Action::Read { .. })), "but it may be, once it has the answer");
        // With no panel the answer is the host's own.
        let mut s = Session::new(Limits::default());
        assert_eq!(ask(&mut s, read(2, file)), None);
        on_its_way(&mut s);
        assert_eq!(s.receive(read(2, file), &[]), Err(Fault::Request(RequestId(2))));
        s.take_up();
        assert_eq!(ask(&mut s, read(2, file)), None);
    }

    #[test]
    fn what_is_typed_while_the_plug_in_is_at_work_takes_the_place_of_what_waits() {
        let mut s = opened();
        for text in ["a", "ab", "abc"] {
            s.input(text);
        }
        for (id, value) in [("x", "1"), ("x", "12"), ("y", "2")] {
            s.event(Event::Changed { id: id.into(), value: value.into() });
        }
        s.input("d");
        let changed = |id: &str, value: &str| ToPlugin::Event { event: Event::Changed { id: id.into(), value: value.into() } };
        for expected in [changed("x", "12"), changed("y", "2"), ToPlugin::Input { text: "d".into() }] {
            assert_eq!(handed(&mut s), expected);
        }
        assert!(!s.has_work());
    }

    #[test]
    fn a_sliders_newest_number_takes_the_place_of_the_one_that_waits() {
        let slider = |enabled| Kind::Slider { value: 0, min: 0, max: 100, step: 1, shown: true, unit: "%".into(), enabled, sounds: None, muted: false };
        let shown = |enabled| Tree { root: Node { id: "all".into(), kind: Kind::Column { children: ["a", "b"].map(|id| Node { id: id.into(), kind: slider(enabled) }).to_vec() } } };
        let slid = |id: &str, value, done| Event::Slid { id: id.into(), value, done };
        let told = |event| ToPlugin::Event { event };
        let click = || Event::Clicked { id: "apply".into() };
        let mut s = opened();
        ask(&mut s, FromPlugin::Ui { tree: shown(true) });
        for value in 1..50 {
            s.event(slid("a", value, false));
        }
        s.event(slid("a", 50, true));
        s.event(click());
        s.event(slid("b", 7, false));
        s.event(slid("a", 60, false));
        s.event(slid("b", 8, true));
        for expected in [slid("a", 50, true), click(), slid("a", 60, false), slid("b", 8, true)] {
            assert_eq!(handed(&mut s), told(expected));
        }
        assert!(!s.has_work());
        // Where it was left is told though nothing else has room, and goes with the slider.
        (0..2 * MAX_EVENTS).for_each(|_| s.event(click()));
        s.event(slid("a", 70, true));
        s.event(slid("b", 9, true));
        assert_eq!(s.queue.len(), MAX_EVENTS + 2);
        ask(&mut s, FromPlugin::Ui { tree: shown(false) });
        assert_eq!(s.queue.len(), MAX_EVENTS);
        // Nor is a number told that the slider goes to no more, whatever waits behind it.
        let mut s = opened();
        ask(&mut s, FromPlugin::Ui { tree: shown(true) });
        s.event(slid("a", 80, true));
        s.event(click());
        s.event(slid("a", 50, true));
        s.event(slid("b", 51, true));
        let mut tree = shown(true);
        let Kind::Column { children } = &mut tree.root.kind else { panic!() };
        for child in children {
            let Kind::Slider { max, .. } = &mut child.kind else { panic!() };
            *max = 50;
        }
        ask(&mut s, FromPlugin::Ui { tree });
        assert_eq!([handed(&mut s), handed(&mut s)], [told(click()), told(slid("a", 50, true))]);
        assert!(!s.has_work());
        // Also when it comes after that tree, or from a slider that is not there.
        s.event(slid("a", 80, true));
        s.event(slid("c", 1, true));
        assert!(!s.has_work());
        // Not held up by a text that was too long.
        let mut s = opened();
        ask(&mut s, FromPlugin::Ui { tree: shown(true) });
        s.input("long");
        refused(&mut s);
        s.event(slid("a", 1, true));
        assert_eq!(handed(&mut s), told(slid("a", 1, true)));
    }

    #[test]
    fn so_many_events_may_wait_and_the_newest_text_among_them() {
        let mut s = opened();
        for i in 0..3 * MAX_EVENTS {
            s.input(&i.to_string());
            s.event(Event::Clicked { id: "x".into() });
            s.drop_files("drop", vec![dropped("a.png")]);
        }
        assert!(s.queue.len() <= MAX_EVENTS + 1, "{}", s.queue.len());
        assert!(s.files.len() <= MAX_EVENTS, "one that is not told is not kept");
        let texts: Vec<_> = s.queue.iter().filter_map(|o| if let Outgoing::Message(ToPlugin::Input { text }, _) = o { Some(text.clone()) } else { None }).collect();
        assert_eq!(texts.last(), Some(&(3 * MAX_EVENTS - 1).to_string()));

        // What was done with a text is told after that text, however full it is, and with answers in between.
        let mut s = opened();
        let click = || Event::Clicked { id: "apply".into() };
        s.input("one");
        (0..2 * MAX_EVENTS).for_each(|_| s.event(click()));
        s.input("two");
        s.receive(read(1, FileId(99)), &[]).unwrap();
        s.input("three");
        s.event(click());
        assert_eq!(handed(&mut s), ToPlugin::Input { text: "one".into() });
        for _ in 1..MAX_EVENTS {
            assert_eq!(handed(&mut s), ToPlugin::Event { event: click() });
        }
        assert_eq!(handed(&mut s), ToPlugin::Input { text: "three".into() });
        assert!(matches!(handed(&mut s), ToPlugin::File { .. }) && !s.has_work());
    }

    /// The tree now has text fields with these ids.
    fn show(s: &mut Session, ids: &[&str]) {
        let field = || Kind::TextField { value: String::new(), placeholder: String::new(), masked: false };
        let children = ids.iter().map(|id| Node { id: id.to_string(), kind: field() }).collect();
        ask(s, FromPlugin::Ui { tree: Tree { root: Node { id: "all".into(), kind: Kind::Column { children } } } });
    }

    /// Handed over, and found to be too long.
    fn refused(s: &mut Session) {
        let message = on_its_way(s);
        s.too_long(message);
    }

    #[test]
    fn nothing_is_done_with_the_text_before_one_that_was_too_long() {
        let click = || Event::Clicked { id: "apply".into() };
        let mut s = opened();
        s.input("long");
        s.event(click());
        s.event(Event::Changed { id: "other".into(), value: "x".into() });
        s.drop_files("drop", vec![dropped("a.png")]);
        s.input("short");
        s.event(click());
        refused(&mut s);
        assert!(s.take_untold() && !s.take_untold());
        assert!(matches!(handed(&mut s), ToPlugin::Event { event: Event::Changed { .. } }));
        assert_eq!(handed(&mut s), ToPlugin::Input { text: "short".into() });
        assert!(s.files.is_empty(), "the drop was not told either");
        assert_eq!(handed(&mut s), ToPlugin::Event { event: click() });

        // A field's, until its next text or until it is gone.
        for gone in [false, true] {
            show(&mut s, &["f"]);
            s.event(Event::Submitted { id: "f".into(), value: "long".into() });
            refused(&mut s);
            s.event(click());
            assert!(s.hand_over().is_none());
            if gone {
                ask(&mut s, FromPlugin::Ui { tree: tree() });
            } else {
                s.event(Event::Changed { id: "f".into(), value: "ok".into() });
                handed(&mut s);
            }
            s.event(click());
            assert_eq!(handed(&mut s), ToPlugin::Event { event: click() }, "{gone}");
        }
    }

    #[test]
    fn each_text_that_was_too_long_has_to_be_mended() {
        let click = || Event::Clicked { id: "apply".into() };
        let mut s = opened();
        show(&mut s, &["f"]);
        s.input("long");
        s.event(Event::Changed { id: "f".into(), value: "long".into() });
        refused(&mut s);
        refused(&mut s);
        s.event(Event::Submitted { id: "f".into(), value: "ok".into() });
        s.event(click());
        assert_eq!(handed(&mut s), ToPlugin::Event { event: Event::Changed { id: "f".into(), value: "ok".into() } }, "its text, and no more");
        assert!(s.hand_over().is_none(), "the other's is not mended");
        s.input("ok");
        assert_eq!(handed(&mut s), ToPlugin::Input { text: "ok".into() });
        s.event(click());
        assert_eq!(handed(&mut s), ToPlugin::Event { event: click() });
    }

    #[test]
    fn the_newest_text_of_every_field_waits_though_nothing_else_has_room() {
        let changed = |id: &str, value: &str| Event::Changed { id: id.into(), value: value.into() };
        let click = || Event::Clicked { id: "apply".into() };
        let mut s = opened();
        show(&mut s, &["a", "b"]);
        s.event(changed("a", "before"));
        (0..2 * MAX_EVENTS).for_each(|_| s.event(click()));
        for n in 0..50 {
            s.event(changed("a", &format!("a{n}")));
            s.event(changed("b", &format!("b{n}")));
            s.input(&n.to_string());
        }
        s.event(click());
        assert_eq!(handed(&mut s), ToPlugin::Event { event: changed("a", "before") }, "the clicks were made with it");
        for _ in 1..MAX_EVENTS {
            assert_eq!(handed(&mut s), ToPlugin::Event { event: click() });
        }
        s.event(click());
        let last: Vec<_> = std::iter::from_fn(|| s.has_work().then(|| handed(&mut s))).collect();
        let text = |event| ToPlugin::Event { event };
        assert_eq!(last, [text(changed("a", "a49")), text(changed("b", "b49")), ToPlugin::Input { text: "49".into() }, text(click())]);
    }

    #[test]
    fn a_text_whose_field_went_while_it_waited_needs_no_mending() {
        let mut s = opened();
        // Something was done with it, so it is still told.
        s.event(Event::Changed { id: "gone".into(), value: "long".into() });
        s.event(Event::Clicked { id: "apply".into() });
        ask(&mut s, FromPlugin::Ui { tree: tree() });
        refused(&mut s);
        assert!(!s.take_untold());
        assert!(matches!(handed(&mut s), ToPlugin::Event { event: Event::Clicked { .. } }));
    }

    #[test]
    fn lines_typed_in_a_text_area_are_not_told_to_the_field_in_its_place() {
        let mut s = opened();
        for value in ["一", "一\n二"] {
            s.event(Event::Changed { id: "f".into(), value: value.into() });
            s.event(Event::Submitted { id: "f".into(), value: value.into() });
        }
        show(&mut s, &["f"]);
        assert_eq!(handed(&mut s), ToPlugin::Event { event: Event::Changed { id: "f".into(), value: "一".into() } });
        assert_eq!(handed(&mut s), ToPlugin::Event { event: Event::Submitted { id: "f".into(), value: "一".into() } });
        s.event(Event::Clicked { id: "x".into() });
        assert_eq!(handed(&mut s), ToPlugin::Event { event: Event::Clicked { id: "x".into() } });
        // Also when they come after that tree.
        s.event(Event::Changed { id: "f".into(), value: "一\n二".into() });
        s.event(Event::Submitted { id: "f".into(), value: "一\n二".into() });
        assert!(!s.has_work());
    }

    #[test]
    fn a_field_whose_place_a_button_took_needs_no_mending() {
        let click = || Event::Clicked { id: "f".into() };
        let button = || Tree { root: Node { id: "f".into(), kind: Kind::Button { label: "f".into(), enabled: true, strong: false } } };
        let mut s = opened();
        show(&mut s, &["f"]);
        s.event(Event::Changed { id: "f".into(), value: "long".into() });
        refused(&mut s);
        ask(&mut s, FromPlugin::Ui { tree: button() });
        s.event(click());
        assert_eq!(handed(&mut s), ToPlugin::Event { event: click() });
        // The same when it went before the text was found to be too long.
        show(&mut s, &["f"]);
        s.event(Event::Changed { id: "f".into(), value: "long".into() });
        let message = on_its_way(&mut s);
        ask(&mut s, FromPlugin::Ui { tree: button() });
        s.too_long(message);
        s.event(click());
        assert_eq!(handed(&mut s), ToPlugin::Event { event: click() });
    }

    #[test]
    fn the_newest_files_written_are_kept_and_an_older_one_is_passed_over() {
        let mut s = opened();
        // Never written, and numbered before all that are.
        let given = drop_one(&mut s);
        s.done();
        let mut first = None;
        for n in 0..MAX_WRITTEN + 10 {
            if n == MAX_WRITTEN {
                assert_eq!((s.written.len(), s.forgotten), (MAX_WRITTEN, None));
                s.event(Event::Clicked { id: "x".into() });
                handed(&mut s);
                assert_eq!(s.receive(FromPlugin::Reveal { file: given }, &[]), Err(Fault::Reveal(given)), "all there may be, and none forgotten");
                s.done();
            }
            let write = FromPlugin::Write { request: RequestId(1), name: "a.png".into(), beside: None };
            let Ok(Some(Action::Write { request, .. })) = s.receive(write, b"x") else { panic!() };
            s.written(request, Ok(format!(r"C:\out\{n}.png").into()));
            let ToPlugin::Written { outcome: WriteOutcome::Written { file, .. }, .. } = handed(&mut s) else { panic!() };
            first.get_or_insert(file);
            s.done();
        }
        assert_eq!(s.written.len(), MAX_WRITTEN);
        let mut reveal = |file| {
            s.event(Event::Clicked { id: "x".into() });
            handed(&mut s);
            s.receive(FromPlugin::Reveal { file }, &[])
        };
        let first = first.unwrap();
        assert_eq!(reveal(first), Ok(None));
        assert_eq!(reveal(given), Err(Fault::Reveal(given)), "dropped, and still there");
        assert_eq!(reveal(FileId(first.0 + 10)), Ok(Some(Action::Reveal { path: r"C:\out\10.png".into() })));
        assert_eq!(reveal(FileId(u32::MAX)), Err(Fault::Reveal(FileId(u32::MAX))));
    }

    #[test]
    fn texts_of_fields_that_come_and_go_do_not_pile_up() {
        let changed = |id: &str| Event::Changed { id: id.into(), value: "x".into() };
        let mut s = opened();
        s.input("typed");
        for n in 0..3 * MAX_EVENTS {
            let id = format!("f{n}");
            show(&mut s, &[&id, "stays"]);
            s.event(changed(&id));
            s.event(changed("stays"));
        }
        let last = format!("f{}", 3 * MAX_EVENTS - 1);
        let rest: Vec<_> = std::iter::from_fn(|| s.has_work().then(|| handed(&mut s))).collect();
        assert_eq!(rest, [ToPlugin::Input { text: "typed".into() }, ToPlugin::Event { event: changed(&last) }, ToPlugin::Event { event: changed("stays") }]);
        // Nor does one that is nowhere, once there is no room.
        (0..MAX_EVENTS).for_each(|_| s.event(Event::Clicked { id: "apply".into() }));
        s.event(changed("nowhere"));
        assert_eq!(s.queue.len(), MAX_EVENTS);
    }

    #[test]
    fn files_the_plug_in_was_not_told_of_are_not_kept() {
        let mut s = opened();
        drop_one(&mut s);
        for _ in 0..3 {
            s.drop_files("drop", vec![dropped("a.png"), dropped("b.png")]);
            refused(&mut s);
        }
        assert_eq!(s.files.len(), 1);
        assert!(s.take_untold());
    }

    #[test]
    fn pictures_are_bounded_by_number_and_by_bytes() {
        let mut s = opened();
        for i in 0..MAX_PICTURES as u32 {
            s.receive(FromPlugin::Picture { picture: PictureId(i) }, &[1]).unwrap();
        }
        assert_eq!(s.receive(FromPlugin::Picture { picture: PictureId(999) }, &[1]), Err(Fault::Pictures));
        assert_eq!(s.receive(FromPlugin::Picture { picture: PictureId(0) }, &[1, 2]), Ok(Some(Action::Picture(PictureId(0)))));
        assert_eq!(s.picture_bytes(), MAX_PICTURES + 1);
        assert_eq!(s.receive(FromPlugin::Picture { picture: PictureId(0) }, &vec![0; Limits::default().picture_bytes]), Err(Fault::Pictures));
    }
}
