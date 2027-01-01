//! The part that stays: hears the ring, the panel and the settings, one after another on a thread of its own.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use drag_ring::look::{Motion, Painter, Scene};
use drag_ring::{Hears, Icon, Next, Part, Ring, Say};
use ft_plugin_guest::core::protocol::{FromPlugin, PictureId};
use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::core::ui::{Event, Tree};
use ft_plugin_guest::Remote;
use lang::{tr, trf, Text};
use ring_link::{Taken, CONVERT};

use crate::apps::{self, App};
use crate::panel::{self, Look};
use crate::store::{name_of, Item, Program, Store, Trouble, WAYS};
use crate::win::{self, Dots};
use crate::{keys, page};

/// Whoever is first may go on: the hub with what is asked, or whoever asked with that it is not to be done.
#[derive(Clone, Default)]
pub struct Claim(Arc<AtomicBool>);

impl Claim {
    pub fn is_first(&self) -> bool {
        !self.0.swap(true, SeqCst)
    }
}

pub enum Word {
    /// Answered when the panel has something on it.
    Open(Remote, Sender<()>),
    Input(String),
    Event(Event),
    Close,
    Dark(bool),
    /// The person changed it: what is shown is said again, which it is after every word.
    Language,
    Page(Sender<Page>),
    Set(String, Value, Claim, Sender<Result<(), String>>),
    /// The programs Windows lists.
    Found(Vec<App>),
    /// The hotkey was pressed, and there is nothing on the ring.
    Nothing,
    /// It was let go at this, as it was when the ring opened.
    Opens(Item),
    /// What became of that, by its name.
    Opened(String, Result<(), String>),
    /// Files were dropped, and the other plug-in did not take them, or did not say.
    Lost(Taken),
    /// Everything is to end.
    End(Sender<()>),
}

/// The words are taken until [`Word::End`].
pub fn start(data: PathBuf) -> Sender<Word> {
    let (words, heard) = channel();
    let to = words.clone();
    std::thread::spawn(move || {
        let _com = win::begin();
        let mut hub = Hub::new(&data, to);
        hub.apply();
        hub.run(&heard);
    });
    words
}

/// What the ring's thread answers with, at once.
#[derive(Default)]
struct Now {
    parts: Vec<Part>,
    /// What each opens, by its number.
    items: Vec<(u8, Item)>,
    files: bool,
}

struct Ear {
    words: Sender<Word>,
    now: Arc<Mutex<Now>>,
    /// What is on the ring that is open: it opens what it shows, whatever is set meanwhile.
    held: Mutex<Vec<(u8, Item)>>,
}

impl Ear {
    fn now<T>(&self, what: impl FnOnce(&Now) -> T) -> T {
        what(&self.now.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Hears for Ear {
    /// A 格式转换 from before there was this plug-in has its own ring, and does not say that it is there.
    fn listens(&self) -> bool {
        self.now(|n| n.files) && ring_link::is_served(CONVERT)
    }

    fn offers(&self, files: &[PathBuf]) -> Vec<Part> {
        let part = |o: ring_link::Offer| Part {
            id: o.id,
            name: o.name,
            note: o.note,
            way: o.way,
            icon: None,
        };
        let offers = ring_link::offers(CONVERT, files);
        offers.into_iter().map(part).collect()
    }

    /// The other says how it goes, where this ring was.
    fn chosen(&self, files: Vec<PathBuf>, id: u8, at: (i32, i32)) -> Next {
        match ring_link::take(CONVERT, &files, id, at) {
            Taken::Yes => Next::Elsewhere,
            not => {
                let _ = self.words.send(Word::Lost(not));
                Next::Here
            }
        }
    }

    fn held(&self) -> Vec<Part> {
        let (parts, items) = self.now(|n| (n.parts.clone(), n.items.clone()));
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = items;
        if parts.is_empty() {
            let _ = self.words.send(Word::Nothing);
        }
        parts
    }

    fn opens(&self, id: u8) {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, item)) = held.iter().find(|(n, _)| *n == id) {
            let _ = self.words.send(Word::Opens(item.clone()));
        }
    }
}

struct Hub {
    words: Sender<Word>,
    store: Store,
    ring: Option<Ring>,
    /// Others keep their rings closed for as long as it is there.
    here: Option<ring_link::Here>,
    now: Arc<Mutex<Now>>,
    /// Why there is no ring. Nothing that is done here brings it.
    no_ring: Option<Trouble>,
    /// What went wrong last.
    trouble: Option<Trouble>,
    /// Of files that were looked at, whether or not they have one.
    pictures: HashMap<PathBuf, Option<Dots>>,
    /// The ring as it is, for the settings.
    drawn_ring: Option<Vec<u8>>,
    panel: Option<Panel>,
    /// All that were on the settings' page: each keeps its number.
    programs: Vec<Program>,
}

/// As long as it is open.
struct Panel {
    remote: Remote,
    drawn: Option<Tree>,
    typed: String,
    search: apps::Search,
    /// All that was shown to be put on the ring: a row keeps its number, and means the same for as long as this is open.
    shown: Vec<App>,
    sent: HashMap<PathBuf, PictureId>,
    is_looking: bool,
    /// Nothing was shown yet: only the pictures that are here are.
    is_new: bool,
}

impl Hub {
    fn new(data: &Path, words: Sender<Word>) -> Hub {
        Hub {
            words,
            store: Store::open(data),
            ring: None,
            here: None,
            now: Arc::default(),
            no_ring: None,
            trouble: None,
            pictures: HashMap::new(),
            drawn_ring: None,
            panel: None,
            programs: Vec::new(),
        }
    }

    fn run(mut self, heard: &Receiver<Word>) {
        while let Ok(word) = heard.recv() {
            if let Word::End(done) = word {
                (self.here, self.ring) = (None, None);
                let _ = done.send(());
                return;
            }
            self.hear(word);
            self.draw();
        }
    }

    fn hear(&mut self, word: Word) {
        match word {
            Word::Open(remote, done) => {
                self.panel = Some(Panel {
                    remote,
                    drawn: None,
                    typed: String::new(),
                    search: apps::Search::new(apps::desktop()),
                    shown: Vec::new(),
                    sent: HashMap::new(),
                    is_looking: true,
                    is_new: true,
                });
                // Another program may have let go of the keys since.
                self.trouble = self.holds().err();
                let words = self.words.clone();
                std::thread::spawn(move || words.send(Word::Found(apps::installed())));
                // The pictures of what is on the desktop take a moment, and come right after.
                self.draw();
                if let Some(panel) = &mut self.panel {
                    panel.is_new = false;
                }
                let _ = done.send(());
            }
            Word::Close => {
                self.panel = None;
                let settings = &self.store.now;
                self.pictures.retain(|path, _| settings.has(path));
            }
            Word::Input(text) => {
                if let Some(panel) = &mut self.panel {
                    panel.typed = text;
                }
            }
            Word::Found(all) => {
                if let Some(panel) = &mut self.panel {
                    panel.is_looking = false;
                    panel.search.replace(all);
                }
            }
            Word::Event(event) => {
                if let Some(done) = self.event(event) {
                    self.trouble = done.err();
                }
            }
            Word::Dark(dark) => {
                if let Some(ring) = &self.ring {
                    ring.dark(dark);
                }
            }
            Word::Page(answer) => {
                let has_files = ring_link::is_served(CONVERT);
                let ring = self.ring_drawn();
                let numbers = self.programs();
                let programs: Vec<_> = numbers.iter().map(|n| (*n, &self.programs[*n])).collect();
                let settings = &self.store.now;
                let page = page::of(settings, ring.as_deref(), has_files, &programs);
                let _ = answer.send(page);
            }
            Word::Set(id, value, claim, answer) => {
                if claim.is_first() {
                    let done = self.set(&id, &value);
                    let _ = answer.send(done.map_err(|t| t.says()));
                }
            }
            Word::Nothing => {
                self.says(Say::Failed {
                    what: tr!("还没有应用", "No apps yet").into(),
                    then: tr!("打开「快捷圆环」放几个上来", "Add some in Quick Ring").into(),
                });
            }
            Word::Opens(item) => self.open(&item),
            Word::Opened(name, Err(why)) => {
                if let Some(ring) = &self.ring {
                    ring.say(Say::Failed {
                        what: trf!("没有打开 {name}", "Couldn’t open {name}"),
                        then: why,
                    });
                }
            }
            Word::Lost(taken) => {
                let (what, then) = match taken {
                    Taken::Unknown => (
                        tr!("没有回应", "No response"),
                        tr!("先看看原文件旁边有没有结果", "Check next to the original"),
                    ),
                    _ => (
                        tr!("没有转", "Not converted"),
                        tr!("「格式转换」没有接，请再试一次", "Drop the files again"),
                    ),
                };
                if let Some(ring) = &self.ring {
                    ring.say(Say::Failed {
                        what: what.into(),
                        then: then.into(),
                    });
                }
            }
            Word::Language | Word::Opened(_, Ok(())) | Word::End(_) => {}
        }
    }

    /// At the pointer.
    fn says(&self, say: Say) {
        if let Some(ring) = &self.ring {
            ring.here();
            ring.say(say);
        }
    }

    /// None if it was about nothing.
    fn event(&mut self, event: Event) -> Option<Result<(), Trouble>> {
        match event {
            Event::Dropped { files, .. } => {
                let mut done = Ok(());
                for path in files.into_iter().filter_map(|f| f.path) {
                    let path = PathBuf::from(path);
                    done = done.and(self.add(&name_of(&path), &path));
                }
                Some(done)
            }
            Event::RowButton { row, .. } | Event::RowClicked { row, .. }
                if row.starts_with('m') =>
            {
                let number: usize = row[1..].parse().ok()?;
                let app = self.panel.as_ref()?.shown.get(number)?.clone();
                Some(self.add(&app.name, &app.path))
            }
            Event::RowButton { row, button, .. } if button == panel::REMOVE => {
                let number = row.strip_prefix('i')?.parse().ok()?;
                Some(self.store.remove(number).inspect(|()| self.show()))
            }
            Event::Entered { text } => {
                let found = self.panel.as_mut()?.search.find(&text);
                // The first that is seen: what is on the ring is not among them.
                let is_new = |a: &&App| !self.store.now.has(&a.path);
                let app = found.iter().find(is_new).or(found.first())?.clone();
                Some(self.add(&app.name, &app.path))
            }
            _ => None,
        }
    }

    fn add(&mut self, name: &str, path: &Path) -> Result<(), Trouble> {
        self.store.add(name, path)?;
        self.show();
        Ok(())
    }

    fn set(&mut self, id: &str, value: &Value) -> Result<(), Trouble> {
        let mut now = self.store.now.clone();
        let text = value.text().unwrap_or_default();
        match (id, value.on()) {
            (page::LAUNCH, Some(on)) => now.launch = on,
            (page::FULL, Some(on)) => now.full = on,
            (page::FILES, Some(on)) => {
                // The keys have nothing to do with it.
                now.files = on;
                self.store.change(now)?;
                self.show();
                return Ok(());
            }
            (page::KEYS, _) => {
                if text.is_empty() {
                    return Err(Text::new(
                        "要有一个键。不想用的话，把「启动圆环」关掉",
                        "A shortcut is required. If you don’t want one, turn off “Use the ring to open apps”."
                    ).into());
                }
                keys::read(text)?;
                (now.keys, now.is_chosen) = (text.into(), true);
            }
            (page::PRESS, _) if text == page::TWICE => {
                (now.keys, now.is_chosen) = (keys::TWICE.into(), true);
            }
            (page::PRESS, _) => {
                if now.keys == keys::TWICE {
                    // Any that are free.
                    now.keys.clear();
                }
                now.is_chosen = true;
            }
            (id, Some(on)) if id.starts_with(page::NOT_IN) => {
                let number = id[page::NOT_IN.len()..].parse().ok();
                let program = number.and_then(|n: usize| self.programs.get(n));
                let program = program.ok_or(Text::new(
                    "没有找到这个程序，重新打开这一页再试",
                    "Couldn’t find this app. Reopen this page and try again.",
                ))?;
                now.not_in.retain(|p| p.file != program.file);
                if on {
                    now.not_in.push(program.clone());
                }
            }
            _ => return self.set_item(id, text),
        }
        let was = std::mem::replace(&mut self.store.now, now.clone());
        // Keys that another program has are not kept.
        let given = self.hold_any();
        now.keys.clone_from(&self.store.now.keys);
        self.store.now = was;
        if let Err(why) = given.and_then(|()| self.store.change(now)) {
            let _ = self.hold();
            return Err(why);
        }
        self.show();
        Ok(())
    }

    fn set_item(&mut self, id: &str, text: &str) -> Result<(), Trouble> {
        let number = |before: &str| id.strip_prefix(before).and_then(|n| n.parse().ok());
        if let Some(number) = number(page::NAME) {
            self.store.rename(number, text)?;
        } else if let Some(number) = number(page::WAY) {
            self.store
                .turn(number, text.parse().unwrap_or(WAYS.len()))?;
        } else if let Some(number) = number(page::REMOVE) {
            self.store.remove(number)?;
        }
        self.show();
        Ok(())
    }

    /// The ring is there, with all that is on it.
    fn apply(&mut self) {
        let ear = Ear {
            words: self.words.clone(),
            now: self.now.clone(),
            held: Mutex::default(),
        };
        self.begin(Ring::start(ear));
    }

    fn begin(&mut self, ring: std::io::Result<Ring>) {
        match ring {
            Ok(ring) => {
                self.ring = Some(ring);
                self.here = ring_link::here().ok();
                self.trouble = self.holds().err();
            }
            Err(e) => self.no_ring = Some(Trouble::NoRing(e.into())),
        }
        self.show();
    }

    /// The same, or with the first keys that no other program has where there are none yet. They stay empty if there is no such.
    fn hold_any(&mut self) -> Result<(), Trouble> {
        let settings = &self.store.now;
        // Without a ring nobody knows which are free.
        if self.ring.is_none() || !settings.launch || !settings.keys.is_empty() {
            return self.hold();
        }
        for keys in keys::TOGETHER {
            self.store.now.keys = keys.into();
            if self.hold().is_ok() {
                return Ok(());
            }
        }
        self.store.now.keys.clear();
        self.hold()
    }

    /// As it is set. What was found is the same from now on.
    fn holds(&mut self) -> Result<(), Trouble> {
        let had = self.store.now.keys.is_empty();
        self.hold_any()?;
        if had && !self.store.now.keys.is_empty() {
            return self.store.change(self.store.now.clone()).inspect_err(|_| {
                // It is looked for again the next time.
                self.store.now.keys.clear();
                let _ = self.hold();
            });
        }
        Ok(())
    }

    /// The numbers of those the keys are left to, and of those that are open now.
    fn programs(&mut self) -> Vec<usize> {
        let mut all = self.store.now.not_in.clone();
        for program in win::running() {
            if !all.iter().any(|p| p.file == program.file) {
                all.push(program);
            }
        }
        let mut number = |program: Program| {
            let known = self.programs.iter().position(|p| p.file == program.file);
            known.unwrap_or_else(|| {
                self.programs.push(program);
                self.programs.len() - 1
            })
        };
        all.into_iter().map(&mut number).collect()
    }

    /// The hotkey is as it is set, or not there.
    fn hold(&self) -> Result<(), Trouble> {
        let Some(ring) = &self.ring else {
            return Ok(());
        };
        let settings = &self.store.now;
        let keys = (settings.launch && !settings.keys.is_empty())
            .then(|| keys::read(&settings.keys))
            .transpose()?;
        let not_in = settings.not_in.iter().map(|p| p.file.clone()).collect();
        match ring.hold(keys, settings.full, not_in) || keys.is_none() {
            true => Ok(()),
            false if settings.keys == keys::TWICE => Err(Text::new(
                "现在听不到键盘，重新打开 FinalTools 再试",
                "The ring can’t detect Ctrl right now. Reopen FinalTools and try again.",
            )
            .into()),
            false => Err(Trouble::Taken(settings.keys.clone())),
        }
    }

    /// What is on the ring is so from now on.
    fn show(&mut self) {
        self.drawn_ring = None;
        let parts = self.parts();
        let items = self.store.now.items.iter().cloned().enumerate();
        let items = items.filter_map(|(n, item)| Some((n as u8, item?)));
        let now = Now {
            parts,
            items: items.collect(),
            files: self.store.now.files,
        };
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = now;
    }

    fn parts(&mut self) -> Vec<Part> {
        let items = self.store.now.items.clone();
        let mut part = |(n, item): (usize, Option<Item>)| {
            let item = item?;
            let icon = self.picture(&item.path, Some(&item));
            Some(Part {
                id: n as u8,
                name: item.name,
                note: String::new(),
                way: WAYS[n].0,
                icon: icon.and_then(|i| Icon::new(i.side, i.side, i.all)),
            })
        };
        items
            .into_iter()
            .enumerate()
            .filter_map(&mut part)
            .collect()
    }

    /// Of something that is on the ring there may be only the copy.
    fn picture(&mut self, path: &Path, item: Option<&Item>) -> Option<Dots> {
        if let Some(known) = self.pictures.get(path) {
            return known.clone();
        }
        let there = item.map_or_else(|| path.to_owned(), |i| self.store.path(i));
        let made = win::picture(&there);
        self.pictures.insert(path.into(), made.clone());
        made
    }

    fn ring_drawn(&mut self) -> Option<Vec<u8>> {
        if self.drawn_ring.is_none() {
            let parts = self.now.lock().unwrap_or_else(PoisonError::into_inner);
            self.drawn_ring = draw(&parts.parts);
        }
        self.drawn_ring.clone()
    }

    fn open(&self, item: &Item) {
        let Some(ring) = &self.ring else {
            return;
        };
        let dots = self.pictures.get(&item.path).cloned().flatten();
        ring.say(Say::Opens {
            what: item.name.clone(),
            icon: dots.and_then(|i| Icon::new(i.side, i.side, i.all)),
        });
        let (path, name, words) = (self.store.path(item), item.name.clone(), self.words.clone());
        // A program may take its time to answer.
        std::thread::spawn(move || words.send(Word::Opened(name, win::start(&path))));
    }

    fn draw(&mut self) {
        let Some(mut panel) = self.panel.take() else {
            return;
        };
        let settings = self.store.now.clone();
        let more = match panel.typed.trim().is_empty() {
            true => panel
                .search
                .desktop()
                .iter()
                .take(apps::MOST)
                .cloned()
                .collect(),
            false => panel.search.find(&panel.typed),
        };
        let mut rows = Vec::new();
        for app in more.into_iter().filter(|a| !settings.has(&a.path)) {
            let known = panel.shown.iter().position(|a| a.path == app.path);
            rows.push(known.unwrap_or(panel.shown.len()));
            if known.is_none() {
                panel.shown.push(app);
            }
        }
        let more: Vec<_> = rows.into_iter().map(|n| (n, &panel.shown[n])).collect();
        let trouble = self.trouble.as_ref().or(self.no_ring.as_ref());
        let trouble = trouble.map(Trouble::says);
        let look = Look {
            settings: &settings,
            typed: &panel.typed,
            more: &more,
            is_looking: panel.is_looking,
            trouble: trouble.as_deref(),
            has_files: ring_link::is_served(CONVERT),
        };
        let (remote, sent) = (&panel.remote, &mut panel.sent);
        let tree = panel::of(&look, |path| {
            if let Some(known) = sent.get(path) {
                return Some(*known);
            }
            if panel.is_new && !self.pictures.contains_key(path) {
                return None;
            }
            let item = settings.items.iter().flatten().find(|i| i.path == path);
            let dots = self.picture(path, item)?;
            let picture = PictureId(sent.len() as u32 + 1);
            remote.send(&FromPlugin::Picture { picture }, &dots.png());
            sent.insert(path.into(), picture);
            Some(picture)
        });
        if panel.drawn.as_ref() != Some(&tree) {
            panel.remote.ui(tree.clone());
            panel.drawn = Some(tree);
        }
        self.panel = Some(panel);
    }
}

/// The ring with these, the first of them chosen, in a file.
fn draw(parts: &[Part]) -> Option<Vec<u8>> {
    let map = Painter::default().paint(&Scene {
        parts,
        files: 0,
        now: Motion::opened(parts.first().map(|p| (0, p.way))).now(),
        say: None,
        time: 0.4,
        said: 1.0,
        dark: false,
        scale: 1.5,
    })?;
    let side = map.width();
    let all = map.take();
    Some(Dots { side, all }.png())
}

#[cfg(test)]
mod tests;
