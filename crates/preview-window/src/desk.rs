//! What is to be seen in which window. No clock, no thread, no window: whoever has them says what happened, and is told what
//! to do.
//!
//! What was asked for last is what counts. Everything that takes time has a number, a file that is read ([`Load`]) and a
//! window, and what is said of a number that is not wanted any more is not heard.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::time::{Duration, Instant};

use safe_read::location::{extension, visible};
use safe_read::{Place, Selected, State, View};

/// So many windows can be pinned.
pub const MOST: usize = 6;
/// The [`Front::run`] of what is seen first in a window.
pub const FIRST: u64 = 1;
/// So long nothing says that a file is being read, or what was seen before is seen still.
const PATIENCE: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    File,
    /// Or a drive.
    Folder,
    /// Not on a disk.
    Other,
}

/// What a preview is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subject {
    pub what: What,
    /// None of [`What::Other`].
    pub path: Option<OsString>,
    /// With its extension.
    pub name: OsString,
    /// How File Explorer writes the name.
    pub title: String,
    pub size: Option<u64>,
    pub modified: Option<u64>,
    /// File Explorer's own name for it, by which it finds it again.
    pub id: Vec<u16>,
}

/// What a person likes of a format, such as whether long lines are broken.
pub type Likings = BTreeMap<String, i64>;

/// What is set, for every window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// Extensions of files that are not shown: lower case, without the dot.
    pub skip: Vec<String>,
    /// Close the preview when the person goes elsewhere.
    pub leave: bool,
    /// What was liked last. A window has its own from when it shows a file on.
    pub likings: Likings,
    /// What the person reads. None leaves it as it is.
    pub language: Option<lang::Lang>,
}

impl Rules {
    fn skips(&self, subject: &Subject) -> bool {
        let is = |name: &OsStr| extension(name).is_some_and(|e| self.skip.contains(&e));
        subject.what == What::File && !self.skip.is_empty() && is(&subject.name)
    }
}

/// The number of a window.
pub type Id = u64;
/// The one beside the results of FinalTools. Those that are counted begin at 1.
pub const BESIDE: Id = 0;
/// The number of a file that is read, once for each time it was chosen.
pub type Load = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Start(Load, Selected),
    /// Look at it again; with `true` have its content brought here first.
    Again(Load, bool),
    End(Load),
    /// There is something else to be seen in this window, which may be a new one.
    Draw(Id),
    Gone(Id),
    /// No window follows the selection any more, and it was not the selection's doing.
    Left,
    /// There is no window any more.
    Empty,
}

/// What is seen in a window. All of it is of one file.
#[derive(Clone, Debug)]
pub struct Front {
    pub subject: Subject,
    pub view: View,
    /// The same as long as that file is only read again.
    pub(crate) load: Load,
    skipped: bool,
    /// Counts the times that the file was read from its beginning.
    pub run: u64,
    /// Since when a word that it is being read is held back.
    held: Option<Instant>,
    /// It is not read any more: only what there is of it is still seen.
    ended: bool,
}

impl Front {
    fn end(&mut self) -> Option<Effect> {
        (!std::mem::replace(&mut self.ended, true)).then_some(Effect::End(self.load))
    }
}

#[derive(Debug)]
struct Next {
    subject: Subject,
    load: Load,
    skipped: bool,
    since: Instant,
}

#[derive(Debug, Default)]
pub struct Window {
    pub pinned: bool,
    pub front: Option<Front>,
    next: Option<Next>,
    /// How many are selected in all.
    pub total: u32,
    pub likings: Likings,
    /// Whether what is seen now may give the window its size. Not when the same is only read again.
    pub sizes: bool,
    /// Of what was asked for last, in the one beside the results.
    pub number: u32,
}

#[derive(Debug, Default)]
pub struct Desk {
    rules: Rules,
    windows: BTreeMap<Id, Window>,
    active: Option<Id>,
    numbers: u64,
    /// When the person closed the preview that followed the selection.
    closed: Option<Instant>,
}

impl Desk {
    pub fn active(&self) -> Option<Id> {
        self.active
    }

    pub fn window(&self, id: Id) -> Option<&Window> {
        self.windows.get(&id)
    }

    /// What is on its way to this window, as it is to be seen if it takes its time.
    pub fn awaited(&self, id: Id) -> Option<(&Subject, View)> {
        let next = self.windows.get(&id)?.next.as_ref()?;
        Some((&next.subject, loading(&next.subject)))
    }

    pub fn windows(&self) -> impl Iterator<Item = Id> + '_ {
        self.windows.keys().copied()
    }

    /// Those with something in them.
    fn shown(&self) -> impl Iterator<Item = Id> + '_ {
        let shown = self.windows.iter().filter(|(_, w)| w.front.is_some());
        shown.map(|(id, _)| *id)
    }

    pub fn is_full(&self) -> bool {
        self.windows.values().filter(|w| w.pinned).count() >= MOST
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    fn number(&mut self) -> u64 {
        self.numbers += 1;
        self.numbers
    }

    /// Shows this beside the results, whatever the other windows do. What is seen there stays until there is something of it, but
    /// that file is let go of at once: it is not selected any more, and this one may take long.
    pub fn beside(&mut self, number: u32, subject: Subject, now: Instant) -> Vec<Effect> {
        let window = self.windows.entry(BESIDE).or_default();
        window.number = number;
        let ends = window.front.as_mut().and_then(Front::end);
        let mut effects: Vec<_> = ends.into_iter().collect();
        effects.extend(self.begin(BESIDE, subject, now));
        effects
    }

    /// Nothing is to be seen there any more.
    pub fn beside_over(&mut self) -> Vec<Effect> {
        self.remove(BESIDE)
    }

    /// The number of what is seen there, once that is what was asked for last. Not as long as there is only the word that it is
    /// read.
    pub fn beside_seen(&self) -> Option<u32> {
        let window = self.windows.get(&BESIDE).filter(|w| w.next.is_none())?;
        let front = window.front.as_ref()?;
        (front.view.state != State::Loading).then_some(window.number)
    }

    /// The window that waits for this file.
    pub fn waits(&self, load: Load) -> Option<Id> {
        let is_it = |w: &Window| w.next.as_ref().is_some_and(|n| n.load == load);
        let found = self.windows.iter().find(|(_, w)| is_it(w));
        found.map(|(id, _)| *id)
    }

    /// What is set counts at once for the preview that follows. A pinned one keeps what it has.
    pub fn set(&mut self, rules: Rules, now: Instant) -> Vec<Effect> {
        self.rules = rules;
        let Some((id, window)) = self
            .active
            .and_then(|id| Some((id, self.windows.get(&id)?)))
        else {
            return Vec::new();
        };
        let next = window.next.as_ref().map(|n| (&n.subject, n.skipped));
        let front = window.front.as_ref().map(|f| (&f.subject, f.skipped));
        match next.or(front) {
            Some((subject, skipped)) if self.rules.skips(subject) != skipped => {
                let subject = subject.clone();
                self.begin(id, subject, now)
            }
            _ => Vec::new(),
        }
    }

    /// Shows this in the preview that follows the selection. `pressed` is when the person asked for one: without it none is
    /// opened, for the one that followed was closed meanwhile.
    pub fn show(
        &mut self,
        subject: Subject,
        total: u32,
        pressed: Option<Instant>,
        now: Instant,
    ) -> Vec<Effect> {
        let (id, since) = match (self.active, pressed) {
            (Some(id), _) => (id, now),
            (None, Some(at)) if self.closed.is_none_or(|closed| at > closed) => {
                let id = self.number();
                self.active = Some(id);
                self.windows.insert(id, Window::default());
                (id, at)
            }
            (None, _) => return Vec::new(),
        };
        if let Some(window) = self.windows.get_mut(&id) {
            window.total = total;
        }
        self.begin(id, subject, since)
    }

    pub fn total(&mut self, total: u32) -> Vec<Effect> {
        let Some(window) = self.active.and_then(|id| self.windows.get_mut(&id)) else {
            return Vec::new();
        };
        window.total = total;
        let shown = window.front.is_some();
        self.active
            .filter(|_| shown)
            .map(Effect::Draw)
            .into_iter()
            .collect()
    }

    /// Has the file read. What is seen stays until there is something of it.
    fn begin(&mut self, id: Id, subject: Subject, since: Instant) -> Vec<Effect> {
        let load = self.number();
        let skipped = self.rules.skips(&subject);
        let Some(window) = self.windows.get_mut(&id) else {
            return Vec::new();
        };
        let chosen = selected(&subject, skipped);
        let next = Next {
            subject,
            load,
            skipped,
            since,
        };
        let before = window.next.replace(next);
        let mut effects: Vec<_> = before.map(|n| Effect::End(n.load)).into_iter().collect();
        effects.push(Effect::Start(load, chosen));
        effects
    }

    /// The selection says so, or what is set.
    pub fn close_active(&mut self) -> Vec<Effect> {
        self.active.map_or_else(Vec::new, |id| self.remove(id))
    }

    /// The person says so, of this window.
    pub fn close(&mut self, id: Id, now: Instant) -> Vec<Effect> {
        let left = self.active == Some(id);
        let mut effects = self.remove(id);
        if left {
            self.closed = Some(now);
            effects.push(Effect::Left);
        }
        effects
    }

    fn remove(&mut self, id: Id) -> Vec<Effect> {
        let was_full = self.is_full();
        let Some(window) = self.windows.remove(&id) else {
            return Vec::new();
        };
        if self.active == Some(id) {
            self.active = None;
        }
        // What is seen goes first, whatever the rest takes.
        let mut effects = vec![Effect::Gone(id)];
        effects.extend(window.next.map(|n| Effect::End(n.load)));
        effects.extend(window.front.and_then(|mut f| f.end()));
        if self.windows.is_empty() {
            effects.push(Effect::Empty);
        }
        if was_full && !self.is_full() {
            // One more can be pinned now.
            effects.extend(self.shown().map(Effect::Draw));
        }
        effects
    }

    /// Keeps what is seen in this window, also if another file is on its way there. None if there are as many as may be.
    pub fn pin(&mut self, id: Id) -> Option<Vec<Effect>> {
        let is_full = self.is_full();
        let window = self.windows.get_mut(&id)?;
        if window.pinned || window.front.is_none() {
            return Some(Vec::new());
        }
        if is_full {
            return None;
        }
        window.pinned = true;
        window.total = 1;
        let dropped = window.next.take().map(|n| Effect::End(n.load));
        self.active = None;
        let mut effects: Vec<_> = dropped.into_iter().collect();
        effects.push(Effect::Left);
        // The others show whether one more can be.
        effects.extend(self.shown().map(Effect::Draw));
        Some(effects)
    }

    /// Reads what is seen in this window again.
    pub fn reload(&mut self, id: Id, now: Instant) -> Vec<Effect> {
        let Some(window) = self.windows.get_mut(&id) else {
            return Vec::new();
        };
        let Some(front) = &mut window.front else {
            return Vec::new();
        };
        // Another one is on its way, and is read from its beginning.
        if window.next.is_some() {
            return Vec::new();
        }
        window.sizes = false;
        let skipped = self.rules.skips(&front.subject);
        if skipped == front.skipped {
            return vec![Effect::Again(front.load, false)];
        }
        // What is set changed since: it is another card now, or none.
        let subject = front.subject.clone();
        self.begin(id, subject, now)
    }

    /// Has the content of what is seen brought here, and shows it.
    pub fn fetch(&mut self, id: Id) -> Vec<Effect> {
        let window = self.windows.get(&id).filter(|w| w.next.is_none());
        let front = window.and_then(|w| w.front.as_ref());
        front
            .map(|f| Effect::Again(f.load, true))
            .into_iter()
            .collect()
    }

    /// The person likes this from now on. The other windows that are open are as they were.
    pub fn like(&mut self, id: Id, what: &str, how: i64) {
        self.rules.likings.insert(what.into(), how);
        if let Some(window) = self.windows.get_mut(&id) {
            window.likings.insert(what.into(), how);
        }
    }

    /// The window has its size of what is seen.
    pub fn sized(&mut self, id: Id) {
        if let Some(window) = self.windows.get_mut(&id) {
            window.sizes = false;
        }
    }

    /// What there is to say of a file that is read.
    pub fn seen(&mut self, load: Load, mut view: View, now: Instant) -> Vec<Effect> {
        let of = |w: &Window| {
            let front = w.front.as_ref().map(|f| f.load);
            front == Some(load) || w.next.as_ref().map(|n| n.load) == Some(load)
        };
        let Some((&id, window)) = self.windows.iter_mut().find(|(_, w)| of(w)) else {
            return Vec::new();
        };
        let is_loading = view.state == State::Loading;
        let front = window.front.as_ref().filter(|f| f.load == load);
        let next = window.next.as_ref().map(|n| &n.subject);
        if let Some(name) = front.map(|f| &f.subject).or(next).and_then(named) {
            view.name = name;
        }
        if let Some(front) = window.front.as_mut().filter(|f| f.load == load) {
            if is_loading && front.view.state != State::Loading {
                front.held.get_or_insert(now);
                return Vec::new();
            }
            if front.held.take().is_some() || is_loading {
                front.run += 1;
            }
            front.view = view;
            // One that is about to go is not drawn once more.
            return if window.next.is_none() {
                vec![Effect::Draw(id)]
            } else {
                Vec::new()
            };
        }
        if is_loading {
            // For that there is a time.
            return Vec::new();
        }
        let next = window.next.take();
        let likings = &self.rules.likings;
        next.map_or_else(Vec::new, |next| turn(id, window, next, view, likings))
    }

    /// Time went by.
    pub fn tick(&mut self, now: Instant) -> Vec<Effect> {
        let mut effects = Vec::new();
        for (&id, window) in &mut self.windows {
            // Beside the results FinalTools itself says that it is read.
            let is_late = |n: &mut Next| id != BESIDE && now > n.since + PATIENCE;
            if let Some(next) = window.next.take_if(is_late) {
                let view = loading(&next.subject);
                effects.extend(turn(id, window, next, view, &self.rules.likings));
            }
            if window.next.is_some() {
                // What is seen stays until there is something of that.
                continue;
            }
            if let Some(front) = &mut window.front {
                if front.held.is_some_and(|since| now > since + PATIENCE) {
                    front.held = None;
                    front.run += 1;
                    front.view = loading(&front.subject);
                    effects.push(Effect::Draw(id));
                }
            }
        }
        effects
    }

    pub fn due(&self) -> Option<Instant> {
        let since = self.windows.iter().filter_map(|(&id, w)| match &w.next {
            Some(next) => (id != BESIDE).then_some(next.since),
            None => w.front.as_ref().and_then(|f| f.held),
        });
        let first = since.min();
        first.map(|since| since + PATIENCE + Duration::from_millis(1))
    }
}

/// From what was seen in the window to the next, as it is liked by now.
fn turn(id: Id, window: &mut Window, next: Next, view: View, likings: &Likings) -> Vec<Effect> {
    window.likings.clone_from(likings);
    let run = window.front.as_ref().map_or(FIRST, |f| f.run + 1);
    let same = window
        .front
        .as_ref()
        .is_some_and(|f| f.subject == next.subject);
    let front = Front {
        subject: next.subject,
        view,
        load: next.load,
        skipped: next.skipped,
        run,
        held: None,
        ended: false,
    };
    window.sizes |= !same;
    let before = window.front.replace(front);
    let mut effects = vec![Effect::Draw(id)];
    effects.extend(before.and_then(|mut f| f.end()));
    effects
}

fn selected(subject: &Subject, skipped: bool) -> Selected {
    match &subject.path {
        _ if skipped => Selected::Skipped(subject.name.to_string_lossy().into_owned()),
        Some(path) if subject.what == What::Folder => Selected::Folder(path.into()),
        Some(path) => Selected::File(path.into()),
        None => {
            let name = subject.title.clone();
            match place(&subject.id) {
                Some(place) => Selected::Place { place, name },
                None => Selected::Item {
                    name,
                    size: subject.size,
                    modified: subject.modified,
                },
            }
        }
    }
}

/// By the names Windows has given its own.
/// <https://learn.microsoft.com/en-us/windows/win32/shell/knownfolderid>
fn place(id: &[u16]) -> Option<Place> {
    let id = String::from_utf16_lossy(id).to_uppercase();
    [
        ("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", Place::Computer),
        ("::{645FF040-5081-101B-9F08-00AA002F954E}", Place::Bin),
    ]
    .into_iter()
    .find_map(|(name, place)| (id == name).then_some(place))
}

/// A drive has no name but the one File Explorer writes.
fn named(subject: &Subject) -> Option<String> {
    let path = subject.path.as_ref().map(std::path::Path::new);
    let none = path.is_none_or(|p| p.file_name().is_none());
    none.then(|| visible(&subject.title))
        .filter(|t| !t.is_empty())
}

fn loading(subject: &Subject) -> View {
    let name = named(subject).unwrap_or_else(|| visible(&subject.name.to_string_lossy()));
    View {
        choice: 1,
        name,
        state: State::Loading,
        actual: None,
        changed: false,
        gone: false,
    }
}

#[cfg(test)]
mod tests;
