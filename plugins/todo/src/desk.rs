//! What the plug-in knows and does: one for the whole process, for the panel, the settings, the answers in FinalTools' list and the
//! cards are all about the same tasks. Nothing here touches Windows: [`Desktop`] does.

use std::collections::BTreeMap;

use ft_plugin_guest::core::process::AskFrom;
use ft_plugin_guest::core::protocol::{Answer, Level, ToPlugin};
use ft_plugin_guest::core::settings::{Page as Settings, Value};
use ft_plugin_guest::core::ui::{Event, Tree};
use ft_plugin_guest::Remote;
use shown_pictures::Pictures;

use crate::day::{Day, Moment};
use crate::scene::{self, Act, Card, Of, Scene};
use crate::tasks::{line, Book, Draft, Due, Now, Store, Task, Trouble};
use crate::{view, when};

/// Minutes until a card comes up again.
const AGAIN: i32 = 10;

/// What is needed of the computer.
pub trait Desktop: Send {
    fn now(&self) -> Now;
    /// A number that nothing else has.
    fn number(&self) -> String;
}

/// What the person did last, which can be taken back.
#[derive(Clone, Debug)]
pub(crate) enum Undo {
    /// Put down just now: the number of it.
    Added(String),
    Done(Task),
    Removed(Task),
    /// Another day or title.
    Changed(Task),
}

impl Undo {
    fn id(&self) -> &str {
        match self {
            Undo::Added(id) => id,
            Undo::Done(task) | Undo::Removed(task) | Undo::Changed(task) => &task.id,
        }
    }
}

/// What FinalTools' list said of a text, which is what is put down when the person takes it: 半小时后 was read then.
struct Asked {
    ask: u32,
    text: String,
    brought: bool,
    draft: Draft,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    List,
    /// Those that are done.
    Done,
    Edit(Edit),
}

/// One that is being changed: what is in the two fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Edit {
    pub id: String,
    pub title: String,
    pub when: String,
    /// What was put into the second one, and what it means.
    was: (String, Due),
    /// What it says now, as it was understood when it was written; none where it was not.
    pub due: Option<Due>,
    /// The person chose another day or time here.
    moved: bool,
}

impl Edit {
    fn new(task: &Task, today: Day) -> Edit {
        let when = task.due.said(today);
        Edit {
            id: task.id.clone(),
            title: task.title.clone(),
            was: (when.clone(), task.due),
            due: Some(task.due),
            when,
            moved: false,
        }
    }

    fn read(&self, now: Moment) -> Option<Due> {
        let when = self.when.trim();
        if when == self.was.0 {
            return Some(self.was.1);
        }
        if when.is_empty() {
            return Some(Due::default());
        }
        let found = when::find(when, now)?;
        // 明天或后天 is not all said with 明天.
        let rest = when::without(when, &found);
        (!found.repeats && !rest.chars().any(char::is_alphanumeric)).then(|| (&found).into())
    }

    /// Another day, with the time that is there; or none at all. What it means is known, and not read from the field: 今天 10:00 once
    /// that is gone is read as 22:00.
    fn set_day(&mut self, day: Option<Day>, now: Moment) {
        let due = match day {
            None => Due::default(),
            day => Due {
                day,
                ..self.due.unwrap_or_default()
            },
        };
        self.when = due.said(now.day);
        self.was = (self.when.clone(), due);
        self.due = Some(due);
        self.moved = true;
    }
}

pub struct Desk {
    pub(crate) book: Book,
    store: Store,
    /// Why nothing is kept.
    pub(crate) trouble: Option<Trouble>,
    /// What was there was no such file, and is beside it now.
    pub(crate) aside: bool,
    /// The disk did not take the last change.
    pub(crate) unsaved: bool,
    remote: Remote,
    pictures: Pictures,
    pc: Box<dyn Desktop>,
    open: bool,
    /// Opened from an answer: the first text is put down at once.
    takes: Option<Asked>,
    asked: Option<Asked>,
    pub(crate) page: Page,
    /// What is in the input box.
    pub(crate) text: String,
    /// What that says, as it was understood when it was written: what the person has seen is what is put down.
    pub(crate) draft: Option<Draft>,
    /// The text that was put down, as long as it is still in the box.
    pub(crate) added: Option<String>,
    pub(crate) undo: Option<Undo>,
    /// How often more was asked for of each long list.
    pub(crate) more: BTreeMap<String, usize>,
    /// What the panel shows.
    drawn: Option<Tree>,
    /// What the clock looks at again changed.
    pub changes: u64,
}

impl Desk {
    pub fn new(store: Store, remote: Remote, pc: Box<dyn Desktop>) -> Desk {
        let (book, aside, trouble) = match store.load() {
            Ok((book, aside)) => (book, aside, None),
            Err(trouble) => (Book::default(), false, Some(trouble)),
        };
        Desk {
            book,
            store,
            trouble,
            aside,
            unsaved: false,
            remote,
            pictures: Pictures::default(),
            pc,
            open: false,
            takes: None,
            asked: None,
            page: Page::List,
            text: String::new(),
            draft: None,
            added: None,
            undo: None,
            more: BTreeMap::new(),
            drawn: None,
            changes: 0,
        }
    }

    pub(crate) fn now(&self) -> Now {
        self.pc.now()
    }

    /// Whether the keys of a page may have Esc ([`ft_plugin_guest::core::ui::ESC`]).
    pub(crate) fn takes_esc(&self) -> bool {
        self.remote.takes_rings()
    }

    /// Keeps what was changed, if it may.
    fn keep(&mut self) {
        self.changes += 1;
        self.unsaved = self.trouble.is_some() || self.store.save(&self.book).is_err();
    }

    fn draw(&mut self) {
        if self.open {
            self.put(view::tree(self));
        }
    }

    fn put(&mut self, tree: Tree) {
        self.drawn = Some(tree.clone());
        self.pictures.show(&self.remote, tree);
    }

    /// The panel and the settings as they are now, after something changed while the person looks.
    fn show(&mut self) {
        self.draw();
        self.remote.settings(view::settings(self));
    }

    pub fn hear(&mut self, message: ToPlugin) {
        match message {
            ToPlugin::Open { answer, .. } => {
                let asked = self.asked.take();
                self.takes = asked.filter(|a| Some(a.ask) == answer);
                self.open = true;
                self.drawn = None;
                // FinalTools has none of an earlier opening.
                self.pictures = Pictures::default();
                for (id, bytes) in view::PICTURES {
                    self.pictures.put(&self.remote, id, bytes);
                }
                self.changes += 1;
                (self.page, self.text) = (Page::List, String::new());
                (self.draft, self.more) = (None, BTreeMap::new());
                (self.added, self.undo) = (None, None);
                // The text is on its way, and the list would be seen for a moment before it.
                if self.takes.is_none() {
                    self.draw();
                }
            }
            ToPlugin::Input { text } => {
                let takes = self.takes.take();
                if text != self.text || takes.is_some() {
                    let brought = takes.as_ref().is_some_and(|a| a.brought);
                    self.draft = match &takes {
                        Some(asked) if asked.text == text => Some(asked.draft.clone()),
                        _ => Draft::read(&text, self.now().wall, brought),
                    };
                }
                self.text = text;
                if self.added.as_deref() != Some(&self.text) {
                    self.added = None;
                }
                if !self.text.trim().is_empty() {
                    self.page = Page::List;
                }
                if takes.is_some() {
                    self.put_down();
                }
                self.draw();
            }
            ToPlugin::Event { event } => {
                self.heard(event);
                self.draw();
            }
            ToPlugin::Close => {
                self.open = false;
                (self.page, self.takes) = (Page::List, None);
                (self.added, self.undo) = (None, None);
                (self.text, self.draft) = (String::new(), None);
            }
            _ => {}
        }
    }

    /// Puts down what is in the box, once.
    fn put_down(&mut self) {
        if self.added.is_some() {
            return;
        }
        let now = self.now();
        let Some(draft) = self.draft.clone() else {
            return;
        };
        let id = self.pc.number();
        self.book.add(id.clone(), &draft, now);
        self.added = Some(self.text.clone());
        self.undo = Some(Undo::Added(id));
        self.keep();
    }

    fn finish(&mut self, id: &str) {
        let now = self.now();
        let before = self.book.change(id, now, |t| t.done = Some(now.unix));
        self.did(before.map(Undo::Done));
    }

    /// Something was done that can be taken back, if it was.
    fn did(&mut self, undo: Option<Undo>) {
        if undo.is_some() {
            self.undo = undo;
            self.keep();
        }
    }

    fn take_back(&mut self) {
        let now = self.now();
        match self.undo.take() {
            None => return,
            Some(Undo::Added(id)) => {
                self.book.remove(&id, now);
                self.added = None;
            }
            Some(Undo::Done(before) | Undo::Removed(before) | Undo::Changed(before)) => {
                self.book.restore(before, now);
            }
        }
        self.keep();
    }

    fn heard(&mut self, event: Event) {
        let now = self.now();
        match event {
            Event::Entered { .. } => self.put_down(),
            Event::Acted { action, .. } => match &*action {
                view::ADD => self.put_down(),
                view::SAVE => self.save_edit(),
                view::DELETE => {
                    if let Page::Edit(edit) = &self.page {
                        let id = edit.id.clone();
                        self.page = Page::List;
                        let before = self.book.remove(&id, now);
                        self.did(before.map(Undo::Removed));
                    }
                }
                view::BACK => self.page = Page::List,
                _ => {}
            },
            Event::Clicked { id } => match &*id {
                view::UNDO => self.take_back(),
                view::ALL_DONE => self.page = Page::Done,
                view::BACK => self.page = Page::List,
                _ => {
                    if let Some(list) = id.strip_prefix(view::MORE) {
                        *self.more.entry(list.into()).or_default() += 1;
                    } else if let Page::Edit(edit) = &mut self.page {
                        if let Some(day) = view::quick_day(&id, now.wall.day) {
                            edit.set_day(day, now.wall);
                        }
                    }
                }
            },
            Event::RowClicked { list, row } => match view::part_of(&list) {
                view::DRAFT => self.put_down(),
                view::DONE => {
                    let before = self.book.change(&row, now, |t| {
                        // What was due meanwhile is not told of all at once.
                        t.told |= t.again.or(t.due.moment()).is_some_and(|m| m <= now.wall);
                        t.done = None;
                    });
                    self.did(before.map(Undo::Changed));
                }
                _ => self.finish(&row),
            },
            Event::RowButton { row, button, .. } => match &*button {
                view::EDIT => {
                    if let Some(task) = self.book.find(&row) {
                        self.page = Page::Edit(Edit::new(task, now.wall.day));
                    }
                }
                view::TODAY => {
                    let due = self.book.find(&row).map(|t| t.due);
                    let due = due.map(|due| Due {
                        day: Some(now.wall.day),
                        ..due
                    });
                    let before = due.and_then(|due| self.book.set_due(&row, due, now));
                    self.did(before.map(Undo::Changed));
                }
                view::DELETE => {
                    let before = self.book.remove(&row, now);
                    self.did(before.map(Undo::Removed));
                }
                _ => {}
            },
            Event::Changed { id, value } => self.typed(&id, value),
            Event::Submitted { id, value } => {
                self.typed(&id, value);
                self.save_edit();
            }
            _ => {}
        }
    }

    fn typed(&mut self, id: &str, value: String) {
        let now = self.now().wall;
        if let Page::Edit(edit) = &mut self.page {
            match id {
                view::TITLE => edit.title = value,
                view::WHEN if edit.when != value => {
                    edit.when = value;
                    edit.due = edit.read(now);
                    edit.moved = true;
                }
                _ => {}
            }
        }
    }

    fn save_edit(&mut self) {
        let now = self.now();
        let Page::Edit(edit) = &self.page else { return };
        let (id, title) = (edit.id.clone(), line(&edit.title));
        let Some(due) = edit.due.filter(|_| !title.is_empty()) else {
            return;
        };
        self.page = Page::List;
        let Some(before) = self.book.find(&id).cloned() else {
            return;
        };
        if before.title == title && before.due == due {
            return;
        }
        self.book.set_due(&id, due, now);
        self.book.change(&id, now, |t| t.title = title);
        self.did(Some(Undo::Changed(before)));
    }

    /// What is said of a text in FinalTools' list, with no panel open.
    pub fn answer(&mut self, ask: u32, text: &str, from: AskFrom) -> Option<Answer> {
        self.asked = None;
        let brought = match from {
            AskFrom::Attached if self.book.settings.offer => true,
            AskFrom::Keyword => false,
            _ => return None,
        };
        // Said in the panel, and not that it can be put down.
        if self.trouble.is_some() {
            return None;
        }
        let now = self.now().wall;
        let draft = Draft::read(text, now, brought)?;
        self.asked = Some(Asked {
            ask,
            text: text.into(),
            brought,
            draft: draft.clone(),
        });
        let about = draft.about(now, self.book.settings.remind);
        let (title, text) = match brought {
            true => ("加到待办".into(), format!("{} · {about}", draft.title)),
            false => (draft.title, about),
        };
        Some(Answer {
            title,
            note: String::new(),
            text,
            enter: "记下".into(),
            offer: brought,
        })
    }

    pub fn settings(&self) -> Settings {
        view::settings(self)
    }

    /// The person set a row. Why it did not come about, if it did not.
    pub fn set(&mut self, id: &str, value: &Value) -> Result<(), String> {
        let now = self.now();
        let settings = &mut self.book.settings;
        match (id, value) {
            (view::REMIND, Value::On(on)) => settings.remind = *on,
            (view::SOUND, Value::On(on)) => settings.sound = *on,
            (view::OFFER, Value::On(on)) => settings.offer = *on,
            (view::CLEAR, _) => {
                let done: Vec<_> = self.book.done().iter().map(|t| t.id.clone()).collect();
                for id in done {
                    self.book.remove(&id, now);
                }
                self.undo = None;
            }
            _ => return Ok(()),
        }
        self.keep();
        self.draw();
        match self.unsaved {
            true => Err(view::UNSAVED.into()),
            false => Ok(()),
        }
    }

    /// What the cards are now, and how many minutes until there is another.
    pub fn cards(&self) -> (Scene, Option<i64>) {
        let now = self.now().wall;
        let (due, next) = self.book.due(now);
        let card = |task: &&Task| Card {
            of: Of {
                id: task.id.clone(),
                at: task.rings().unwrap_or(now),
            },
            title: task.title.clone(),
            due: task.due.said(now.day),
            tomorrow: tomorrow(&task.due, now.day).said(now.day),
        };
        let scene = Scene {
            dark: self.remote.dark(),
            sound: self.book.settings.sound,
            cards: due.iter().take(scene::MOST).map(card).collect(),
            more: due.len().saturating_sub(scene::MOST),
            last: due.iter().filter_map(|t| t.rings()).max(),
        };
        (scene, next.map(|next| now.until(next)))
    }

    /// The person pressed something on a card. One that is not due any more was changed in the panel just before, and the card was
    /// about what it no longer is.
    pub fn act(&mut self, act: Act) {
        let now = self.now();
        let meant = |task: &&&Task| match &act {
            Act::Done(of) | Act::Later(of) | Act::Tomorrow(of) | Act::Close(of) => {
                task.id == of.id && task.rings() == Some(of.at)
            }
            Act::CloseAll(last) => task.rings().is_some_and(|at| at <= *last),
        };
        let due = self.book.due(now.wall).0;
        let ids: Vec<_> = due.iter().filter(meant).map(|t| t.id.clone()).collect();
        if ids.is_empty() {
            return;
        }
        for id in &ids {
            match act {
                Act::Done(_) => self.book.change(id, now, |t| t.done = Some(now.unix)),
                Act::Later(_) => self.book.change(id, now, |t| {
                    t.again = Some(now.wall.plus(AGAIN));
                }),
                Act::Tomorrow(_) => {
                    let due = self.book.find(id).map(|t| tomorrow(&t.due, now.wall.day));
                    due.and_then(|due| self.book.set_due(id, due, now))
                }
                Act::Close(_) | Act::CloseAll(_) => self.book.change(id, now, |t| t.told = true),
            };
        }
        // What the panel would take back is how it was before this.
        if self
            .undo
            .as_ref()
            .is_some_and(|u| ids.iter().any(|id| id == u.id()))
        {
            self.undo = None;
        }
        self.follow(&ids);
        self.keep();
        if self.unsaved {
            // The card is gone, and the panel, which says so too, may not be there.
            self.remote.notify(view::UNSAVED, Level::Warning);
        }
        self.show();
    }

    /// One of these was changed by its card while the person changes it in the panel: that goes on with how it is now.
    fn follow(&mut self, ids: &[String]) {
        let today = self.now().wall.day;
        let Page::Edit(edit) = &mut self.page else {
            return;
        };
        if !ids.contains(&edit.id) {
            return;
        }
        let Some(task) = self.book.find(&edit.id) else {
            return;
        };
        match edit.moved {
            // Nothing was written yet that would be lost.
            false if !task.is_open() && edit.title == task.title => self.page = Page::List,
            false => {
                edit.when = task.due.said(today);
                edit.was = (edit.when.clone(), task.due);
                edit.due = Some(task.due);
            }
            true => {}
        }
    }

    /// The clock went on: what an open panel says of today, and of a time that is over by now, is another.
    pub fn tick(&mut self) {
        // Before the first drawing its text is still to come.
        if !self.open || self.drawn.is_none() {
            return;
        }
        let tree = view::tree(self);
        if self.drawn.as_ref() != Some(&tree) {
            self.put(tree);
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
}

/// The same time of the next day.
fn tomorrow(due: &Due, today: Day) -> Due {
    Due {
        day: Some(today.plus(1)),
        ..*due
    }
}

#[cfg(test)]
#[path = "desk/tests.rs"]
mod tests;
