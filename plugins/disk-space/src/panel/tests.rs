//! The panel over scans and a desktop that are made up.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::{FromPlugin, Level, ToPlugin};
use ft_plugin_guest::core::ui::{
    Action, Dial, Event, Kind as Part, ListRow, Rings, Slice, Tree, HUES, WHOLE,
};
use ft_plugin_guest::{deliver, sent};
use lang::{has_chinese, Lang, Text};

use super::order::{Inside, Orders, LOOK};
use super::rings::{colour, slices, Extra, Open, DEEP, MOST, THIN};
use super::source::{Entry, Id, Kind, Progress, Reader, Reading, ROOT};
use super::state::{Done, Meant, State, View, Work, ROWS};
use super::{tree, DiskSpace};
use crate::desktop::{Binned, Desktop, Drive, Seen};
use crate::guard::{Verdict, CLOUD};

const GB: u64 = 1 << 30;

/// A scan that is what the test says.
#[derive(Default)]
struct Made {
    root: PathBuf,
    all: Mutex<Vec<Thing>>,
    ended: Mutex<bool>,
    stopped: Mutex<bool>,
    /// Held by what is being moved.
    paused: Arc<AtomicBool>,
    /// How often it was asked what is in a folder.
    asked: AtomicUsize,
}

struct Held(Arc<AtomicBool>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

struct Thing {
    entry: Entry,
    parent: Option<Id>,
    gone: bool,
}

impl Made {
    fn new(root: &str) -> Made {
        let made = Made {
            root: root.into(),
            ..Made::default()
        };
        made.put(None, Kind::Folder, root, 0, 0);
        made
    }

    fn put(&self, parent: Option<Id>, kind: Kind, name: &str, size: u64, files: u64) -> Id {
        let mut all = self.all.lock().unwrap();
        let id = Id(all.len() as u32);
        let (name, denied) = (name.into(), false);
        all.push(Thing {
            entry: Entry {
                id,
                kind,
                name,
                size: 0,
                files: 0,
                denied,
            },
            parent,
            gone: false,
        });
        drop(all);
        self.grow(id, size, files);
        id
    }

    fn folder(&self, parent: Id, name: &str) -> Id {
        self.put(Some(parent), Kind::Folder, name, 0, 0)
    }

    fn file(&self, parent: Id, name: &str, size: u64) -> Id {
        self.put(Some(parent), Kind::File, name, size, 1)
    }

    /// It and all it is in.
    fn grow(&self, id: Id, size: u64, files: u64) {
        let mut all = self.all.lock().unwrap();
        let mut at = Some(id);
        while let Some(id) = at {
            let thing = &mut all[id.0 as usize];
            thing.entry.size += size;
            thing.entry.files += files;
            at = thing.parent;
        }
    }

    fn at(&self, path: &Path) -> Option<Entry> {
        let many = self.all.lock().unwrap().len() as u32;
        let id = (0..many).map(Id).find(|id| {
            let is = self.path(*id);
            is.is_some_and(|p| p == path)
        });
        self.entry(id?)
    }

    fn deny(&self, id: Id) {
        self.all.lock().unwrap()[id.0 as usize].entry.denied = true;
    }

    fn end(&self) {
        *self.ended.lock().unwrap() = true;
    }
}

impl Reading for Made {
    fn progress(&self) -> Progress {
        let root = self.entry(ROOT).unwrap();
        Progress {
            files: root.files,
            bytes: root.size,
            done: *self.ended.lock().unwrap(),
            ..Progress::default()
        }
    }

    fn stop(&self) {
        *self.stopped.lock().unwrap() = true;
        self.end();
    }

    fn entry(&self, id: Id) -> Option<Entry> {
        let all = self.all.lock().unwrap();
        let thing = all.get(id.0 as usize).filter(|t| !t.gone)?;
        Some(thing.entry.clone())
    }

    fn children(&self, id: Id, most: usize) -> Vec<Entry> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let all = self.all.lock().unwrap();
        let of = all.iter().filter(|t| t.parent == Some(id) && !t.gone);
        let mut of: Vec<Entry> = of.map(|t| t.entry.clone()).collect();
        of.sort_by_key(|e| std::cmp::Reverse(e.size));
        of.truncate(most);
        of
    }

    fn parent(&self, id: Id) -> Option<Id> {
        self.all.lock().unwrap().get(id.0 as usize)?.parent
    }

    fn path(&self, id: Id) -> Option<PathBuf> {
        let entry = self.entry(id).filter(|e| e.kind != Kind::Small)?;
        match self.parent(id) {
            Some(parent) => Some(self.path(parent)?.join(entry.name)),
            None => Some(self.root.clone()),
        }
    }

    fn pause(&self) -> Box<dyn Any> {
        self.paused.store(true, Ordering::Relaxed);
        Box::new(Held(self.paused.clone()))
    }

    fn remove(&self, id: Id) {
        assert!(self.paused.load(Ordering::Relaxed), "it may not go on yet");
        let entry = self.entry(id).unwrap();
        let mut all = self.all.lock().unwrap();
        let mut at = Some(id);
        while let Some(id) = at {
            let thing = &mut all[id.0 as usize];
            thing.entry.size -= entry.size;
            thing.entry.files -= entry.files;
            at = thing.parent;
        }
        let mut gone = vec![id];
        while let Some(id) = gone.pop() {
            all[id.0 as usize].gone = true;
            let inside = all.iter().filter(|t| t.parent == Some(id));
            gone.extend(inside.map(|t| t.entry.id));
        }
    }
}

/// A computer that is what the test says.
struct Fake {
    drives: Mutex<Vec<Drive>>,
    verdict: Mutex<Verdict>,
    binned: Mutex<Binned>,
    chosen: Option<PathBuf>,
    /// There is something at each path.
    there: Mutex<bool>,
    /// Whether what is there is a folder, and how large a file is, where that is not what the scan found.
    now: Mutex<Option<(bool, u64)>>,
    /// How long a move takes.
    takes: Duration,
    scan: Mutex<Option<Arc<Made>>>,
    seen: Mutex<Vec<String>>,
}

impl Fake {
    fn saw(&self, what: &str, path: &Path) {
        let line = format!("{what} {}", path.display());
        self.seen.lock().unwrap().push(line);
    }
}

impl Desktop for Fake {
    fn drives(&self) -> Vec<Drive> {
        self.drives.lock().unwrap().clone()
    }

    fn choose_folder(&self) -> Option<PathBuf> {
        self.chosen.clone()
    }

    fn reveal(&self, path: &Path) {
        self.saw("reveal", path);
    }

    fn verdict(&self, _: &Path) -> Verdict {
        *self.verdict.lock().unwrap()
    }

    fn seen(&self, path: &Path) -> Option<Seen> {
        let scan = self.scan.lock().unwrap().clone();
        let found = scan.and_then(|s| s.at(path));
        let found = found.map_or((true, 0), |e| (e.kind == Kind::Folder, e.size));
        let (folder, size) = self.now.lock().unwrap().unwrap_or(found);
        let there = *self.there.lock().unwrap();
        there.then(|| Seen::made(folder, size))
    }

    fn recycle(&self, path: &Path, _: &Seen, told: Option<Text>) -> Binned {
        std::thread::sleep(self.takes);
        if let Verdict::Careful(why) = *self.verdict.lock().unwrap() {
            assert_eq!(told, Some(why));
        }
        let scan = self.scan.lock().unwrap().clone();
        let paused = scan.is_none_or(|s| s.paused.load(Ordering::Relaxed));
        assert!(paused, "the scan would have it open");
        self.saw("recycle", path);
        *self.binned.lock().unwrap()
    }
}

impl Reader for Fake {
    fn start(&self, root: &Path) -> io::Result<Arc<dyn Reading>> {
        self.saw("start", root);
        let scan = self.scan.lock().unwrap().clone();
        Ok(scan.ok_or(io::ErrorKind::NotFound)?)
    }
}

fn drive(letter: char, label: &str, total: u64, free: u64) -> Drive {
    Drive {
        root: format!("{letter}:\\").into(),
        label: label.into(),
        total,
        free,
    }
}

fn fake(scan: Option<Arc<Made>>) -> Arc<Fake> {
    Arc::new(Fake {
        drives: Mutex::new(vec![
            drive('C', "", 1000 * GB, 40 * GB),
            drive('D', "Data", 2000 * GB, 1000 * GB),
        ]),
        verdict: Mutex::new(Verdict::Allowed),
        binned: Mutex::new(Binned::Done),
        chosen: Some(r"E:\picked".into()),
        there: Mutex::new(true),
        now: Mutex::default(),
        takes: Duration::ZERO,
        scan: Mutex::new(scan),
        seen: Mutex::default(),
    })
}

/// The plug-in as FinalTools has it, all work done at once.
struct Shown {
    plugin: DiskSpace,
    fake: Arc<Fake>,
    tree: Tree,
}

impl Shown {
    fn new(scan: Option<Arc<Made>>) -> Shown {
        let fake = fake(scan);
        let plugin = DiskSpace::with(fake.clone(), fake.clone(), false);
        let nothing = ft_plugin_guest::core::ui::Node {
            id: "none".into(),
            kind: Part::Divider,
        };
        let mut shown = Shown {
            plugin,
            fake,
            tree: Tree { root: nothing },
        };
        shown.tell(ToPlugin::Open {
            api: 2,
            record: None,
            app: None,
            account: None,
            answer: None,
        });
        shown
    }

    fn tell(&mut self, message: ToPlugin) {
        deliver(&mut self.plugin, message, &[]);
        self.take();
    }

    fn take(&mut self) {
        for (message, _) in sent() {
            match message {
                FromPlugin::Ui { tree } => {
                    assert_eq!(tree.check(), Ok(()), "{tree:#?}");
                    self.tree = tree;
                }
                other => panic!("{other:?}"),
            }
        }
    }

    fn beat(&mut self) -> bool {
        let panel = Arc::downgrade(self.plugin.panel.as_ref().unwrap());
        let more = self.plugin.crew.beat(&panel);
        self.take();
        more
    }

    fn event(&mut self, event: Event) {
        self.tell(ToPlugin::Event { event });
    }

    fn typed(&mut self, text: &str) {
        self.tell(ToPlugin::Input { text: text.into() });
    }

    fn click(&mut self, id: &str) {
        self.event(Event::Clicked { id: id.into() });
    }

    /// Once the question is there long enough.
    fn answer(&mut self, id: &str) {
        let mut panel = super::lock(self.plugin.panel.as_ref().unwrap());
        if let View::Look(look) = &mut panel.state.view {
            look.asked = None;
        }
        drop(panel);
        self.click(id);
    }

    fn moves(&mut self, id: Id) {
        self.row(id);
        self.click("move");
        self.answer("yes");
    }

    fn act(&mut self, action: &str) {
        let fits = self.tree.acts("actions", action);
        assert!(fits, "{action} in {:?}", self.labels());
        self.event(Event::Acted {
            id: "actions".into(),
            action: action.into(),
        });
    }

    fn slice(&mut self, id: Id) {
        self.event(Event::SliceClicked {
            id: "rings".into(),
            slice: format!("n{}", id.0),
        });
    }

    fn row(&mut self, id: Id) {
        self.event(Event::RowClicked {
            list: "list".into(),
            row: format!("n{}", id.0),
        });
    }

    fn rings(&self) -> &Rings {
        match self.tree.find("rings").map(|n| &n.kind) {
            Some(Part::Rings(rings)) => rings,
            _ => panic!("no rings: {:#?}", self.tree),
        }
    }

    fn rows(&self) -> &[ListRow] {
        rows(&self.tree)
    }

    fn titles(&self) -> Vec<&str> {
        self.rows().iter().map(|r| r.title.as_str()).collect()
    }

    fn says(&self, id: &str) -> &str {
        says(&self.tree, id)
    }

    fn labels(&self) -> Vec<&str> {
        let all = self.tree.actions().map_or(&[][..], |(_, all)| all);
        all.iter().map(|a| a.label.as_str()).collect()
    }

    fn action(&self, id: &str) -> &Action {
        let all = self.tree.actions().unwrap().1;
        all.iter().find(|a| a.id == id).unwrap()
    }

    /// What the button under the rings says.
    fn button(&self) -> &str {
        let all = ["move", "stop", "drives"].map(|id| self.tree.find(id).map(|n| &n.kind));
        match all.into_iter().flatten().next() {
            Some(Part::Button { label, .. }) => label,
            other => panic!("{other:?}"),
        }
    }

    /// What Esc does.
    fn esc(&self) -> Option<&str> {
        let all = self.tree.actions()?.1;
        let esc = all.iter().find(|a| a.shortcut == "esc")?;
        Some(esc.id.as_str())
    }

    fn enabled(&self, id: &str) -> bool {
        matches!(
            self.tree.find(id).map(|n| &n.kind),
            Some(Part::Button { enabled: true, .. })
        )
    }

    fn seen(&self) -> Vec<String> {
        std::mem::take(&mut *self.fake.seen.lock().unwrap())
    }
}

fn rows(tree: &Tree) -> &[ListRow] {
    match tree.find("list").map(|n| &n.kind) {
        Some(Part::List { rows }) => rows,
        _ => panic!("no list: {tree:#?}"),
    }
}

fn says<'a>(tree: &'a Tree, id: &str) -> &'a str {
    match tree.find(id).map(|n| &n.kind) {
        Some(Part::Text { text, .. }) => text,
        _ => "",
    }
}

fn dials(tree: &Tree) -> (&[Dial], &[Dial]) {
    match tree.find("drives").map(|n| &n.kind) {
        Some(Part::Dials { dials, rest, .. }) => (dials, rest),
        _ => panic!("no dials: {tree:#?}"),
    }
}

/// A folder with a folder in a folder and two files.
struct Films {
    scan: Arc<Made>,
    films: Id,
    old: Id,
    first: Id,
    note: Id,
}

fn films(root: &str) -> Films {
    let scan = Arc::new(Made::new(root));
    let films = scan.folder(ROOT, "films");
    let old = scan.folder(films, "old");
    let first = scan.file(old, "first.mp4", 60 * GB);
    scan.file(films, "second.mp4", 20 * GB);
    let note = scan.file(ROOT, "Note.txt", 15 * GB);
    scan.put(Some(ROOT), Kind::Small, "", 5 * GB, 12_304);
    Films {
        scan,
        films,
        old,
        first,
        note,
    }
}

fn looking(films: &Films, typed: &str) -> Shown {
    let mut shown = Shown::new(Some(films.scan.clone()));
    shown.typed(typed);
    shown.act("go");
    shown
}

#[test]
fn it_opens_with_the_drives() {
    let mut shown = Shown::new(None);
    let (all, rest) = dials(&shown.tree);
    assert!(rest.is_empty());
    assert_eq!(all[0].title, "系统盘 (C:)");
    assert_eq!((all[0].value.as_str(), all[0].unit.as_str()), ("40", "GB"));
    assert_eq!(all[0].note, "共 0.97 TB");
    assert_eq!((all[0].rings[0].value, all[0].level), (96, Level::Error));
    assert_eq!(all[1].title, "Data (D:)");
    assert_eq!((all[1].rings[0].value, all[1].level), (50, Level::Info));
    assert_eq!(shown.labels()[0], "扫描系统盘 (C:)");

    // Whatever comes for something that is not there does nothing.
    let before = shown.tree.clone();
    for id in ["yes", "no", "up", "move", "gone", "rings", "stop"] {
        shown.click(id);
    }
    shown.row(ROOT);
    shown.slice(Id(7));
    shown.event(Event::RowButton {
        list: "drives".into(),
        row: "drive-X".into(),
        button: "look".into(),
    });
    assert_eq!((&shown.tree, shown.seen().len()), (&before, 0));

    // It cannot be opened, and one is told and can go on.
    shown.event(Event::RowButton {
        list: "drives".into(),
        row: "drive-D".into(),
        button: "look".into(),
    });
    assert_eq!(shown.seen(), [r"start D:\"]);
    let said = "打不开“Data (D:)”，它可能不在了，或没有权限";
    assert_eq!(shown.says("hint"), said);
    assert_eq!(dials(&shown.tree).0.len(), 2);
}

/// From the drives to what came of a move, with nothing left in Chinese.
#[test]
fn all_of_it_is_in_english_too() {
    lang::with(Lang::En, || {
        let clean = |shown: &Shown| {
            let all = format!("{:?}", shown.tree);
            assert!(!has_chinese(&all), "{all}");
        };
        let mut shown = Shown::new(None);
        clean(&shown);
        let (all, _) = dials(&shown.tree);
        assert_eq!(all[0].title, "System Drive (C:)");
        assert_eq!(
            (all[0].label.as_str(), all[0].note.as_str()),
            ("Available", "0.97 TB total")
        );
        assert_eq!(shown.labels()[0], "Scan System Drive (C:)");
        for (typed, says) in [
            ("x", "There’s no X: drive"),
            ("films", "Enter a drive letter or the full path of a folder"),
        ] {
            shown.typed(typed);
            assert_eq!(shown.says("hint"), says);
        }
        shown.typed(r"D:\films");
        assert_eq!(shown.labels()[0], "Scan “films”");
        shown.act("go");
        clean(&shown);
        let said = "Couldn’t open “films”. It might be gone, or you might not have permission";
        assert_eq!(shown.says("hint"), said);

        let f = films(r"D:\");
        f.scan.folder(f.films, "$Recycle.Bin");
        let mut shown = looking(&f, "d");
        clean(&shown);
        assert_eq!(shown.rings().note, "Scanned 100 GB of 0.97 TB");
        assert_eq!(shown.rows()[0].subtitle, "80% · 2 files");
        assert_eq!(shown.titles()[2], "12,304 small files");
        f.scan.end();
        shown.beat();
        clean(&shown);
        assert_eq!(shown.titles()[0], "Other");
        shown.typed("nothing");
        assert_eq!(shown.says("about"), "No names with “nothing”");
        shown.typed("");
        shown.row(f.films);
        *shown.fake.verdict.lock().unwrap() = Verdict::Careful(CLOUD);
        shown.click("move");
        clean(&shown);
        assert_eq!(shown.says("question"), "Move “films” to the Recycle Bin?");
        assert_eq!(shown.says("facts"), "80 GB · 2 files");
        shown.answer("no");
        for binned in [
            Binned::WouldDelete,
            Binned::Changed,
            Binned::Refused,
            Binned::Warned,
            Binned::Done,
        ] {
            *shown.fake.binned.lock().unwrap() = binned;
            shown.click("move");
            shown.answer("yes");
            clean(&shown);
        }
        let said = "“films” is in the Recycle Bin. Empty it to free 80 GB";
        assert_eq!(shown.says("about"), said);
    });
}

/// What is open is said again, also what a scan is kept with, and a question is still the one that was put.
#[test]
fn another_language_is_taken_up_by_what_is_open() {
    let f = films(r"D:\");
    f.scan.end();
    let mut shown = looking(&f, "d");
    shown.beat();
    *shown.fake.verdict.lock().unwrap() = Verdict::Careful(CLOUD);
    shown.row(f.films);
    shown.click("move");
    lang::with(Lang::En, || {
        // `told` is for the whole process: here only what it is followed by.
        shown.plugin.change(|s| {
            s.language();
            None
        });
        shown.take();
        let all = format!("{:?}", shown.tree);
        assert!(!has_chinese(&all), "{all}");
        shown.answer("yes");
        assert!(shown.says("about").starts_with("“films” is in the"));
    });
    shown.plugin.change(|s| {
        s.language();
        None
    });
    shown.take();
    assert!(shown.says("about").starts_with("“films”已移到回收站"));
}

#[test]
fn a_computer_with_no_drives_or_with_many() {
    let desktop = fake(None);
    let mut state = State::new(desktop, "C:".into(), true, true);
    let first = tree::tree(&mut state);
    assert_eq!(says(&first, "hint"), "正在看有哪些盘…");
    assert_eq!(first.check(), Ok(()));
    state.did(Done::Drives(Vec::new()));
    let none = tree::tree(&mut state);
    assert_eq!(says(&none, "hint"), "没有找到硬盘，可以选一个文件夹");
    assert_eq!(none.check(), Ok(()));
    let many: Vec<_> = ('C'..='Z').map(|c| drive(c, "", 100, 200)).collect();
    state.did(Done::Drives(many));
    let all = tree::tree(&mut state);
    assert_eq!(all.check(), Ok(()));
    assert_eq!(dials(&all).0.len() + dials(&all).1.len(), 24);
    // An older FinalTools has no small cards: the others are rows.
    state.stacks = false;
    let all = tree::tree(&mut state);
    assert_eq!(all.check(), Ok(()));
    assert_eq!(dials(&all).1.len(), 0);
    let Some(Part::List { rows }) = all.find("more").map(|n| &n.kind) else {
        panic!("{all:#?}")
    };
    assert_eq!(rows.len(), 19);
    let row = Event::RowClicked {
        list: "more".into(),
        row: rows[0].id.clone(),
    };
    let root = PathBuf::from(r"H:\");
    assert_eq!(state.event(row), Some(Work::Start { turn: 1, root }));
}

#[test]
fn what_is_typed_names_a_drive_or_a_folder() {
    let mut state = State::new(fake(None), "C:".into(), true, true);
    // Not known yet which there are.
    state.typed("x");
    assert_eq!(state.meant(), Meant::Place(r"X:\".into()));
    state.did(Done::Drives(fake(None).drives()));
    for (text, meant) in [
        ("", Meant::Nothing),
        ("  ", Meant::Nothing),
        ("d", Meant::Place(r"D:\".into())),
        ("D:", Meant::Place(r"D:\".into())),
        (r"d:\", Meant::Place(r"D:\".into())),
        ("x", Meant::NoDrive('X')),
        ("7", Meant::Unknown),
        ("films", Meant::Unknown),
        (r"films\old", Meant::Unknown),
        (r#""C:\my films\""#, Meant::Place(r"C:\my films".into())),
        ("c:/a/../b", Meant::Place(r"c:\b".into())),
    ] {
        state.typed(text);
        assert_eq!(state.meant(), meant, "{text}");
        assert_eq!(tree::tree(&mut state).check(), Ok(()));
    }
}

#[test]
fn a_drive_from_the_start_to_the_end() {
    let f = films(r"D:\");
    let mut shown = looking(&f, "d");
    assert_eq!(shown.seen(), [r"start D:\"]);
    // The box still says `d`, which is no name to look for.
    assert_eq!(shown.titles(), ["films", "Note.txt", "1.23 万个小文件"]);
    let rings = shown.rings();
    assert_eq!(
        (rings.title.as_str(), rings.value.as_str()),
        ("Data (D:)", "100 GB")
    );
    assert_eq!(rings.note, "已扫描 100 GB / 0.97 TB");
    assert!(rings.busy && !rings.back);
    assert_eq!(rings.list, "list");
    assert_eq!(shown.rows()[0].subtitle, "80% · 2 个文件");
    assert_eq!(shown.rows()[1].right, "15 GB");
    // A drive is never moved.
    assert!(shown.labels().iter().all(|l| !l.contains("回收站")));
    assert!(shown.enabled("stop"));

    assert!(shown.beat(), "it goes on");
    assert!(sent().is_empty());
    f.scan.grow(f.old, 100 * GB, 5);
    assert!(shown.beat());
    assert_eq!(shown.rings().value, "200 GB");
    f.scan.end();
    assert!(!shown.beat(), "and ends with the scan");
    let rings = shown.rings();
    // 1000 GB are in use, and what was not found is said.
    assert_eq!((rings.value.as_str(), rings.busy), ("0.97 TB", false));
    assert_eq!(rings.note, "1.23 万个文件");
    let other = rings.slices.iter().find(|s| s.id == "other").unwrap();
    let other = (other.id.as_str(), other.share, other.rest);
    assert_eq!(other, ("other", WHOLE / 10 * 8, true));
    assert_eq!(shown.titles()[0], "其他占用");
    assert_eq!(shown.rows()[1].subtitle, "18% · 7 个文件");
    shown.click("drives");
    assert_eq!(dials(&shown.tree).0.len(), 2);
}

#[test]
fn what_was_not_found_is_said_only_if_it_is_much_and_true() {
    for (used, stopped, said) in [
        (100, false, false),
        (101, false, false),
        (102, false, true),
        // More was found than Windows says is used.
        (40, false, false),
        (900, true, false),
    ] {
        let f = films(r"D:\");
        let mut shown = looking(&f, "d");
        *shown.fake.drives.lock().unwrap() = vec![drive('D', "", 1000 * GB, (1000 - used) * GB)];
        if stopped {
            shown.act("stop");
            assert!(*f.scan.stopped.lock().unwrap());
            assert!(shown.rings().note == "没有扫完");
        }
        f.scan.end();
        shown.beat();
        let there = shown.titles().contains(&"其他占用");
        assert_eq!(there, said, "{used} {stopped}");
    }
}

#[test]
fn folders_open_files_are_marked_and_the_middle_leads_back() {
    let f = films(r"D:\stuff");
    let mut shown = looking(&f, r"D:\stuff");
    assert_eq!(shown.rings().title, "stuff");
    // Where the scan began nothing is asked about, and what the middle says is not said twice.
    assert_eq!((shown.says("about"), shown.button()), ("", "停止扫描"));
    assert!(shown.labels().iter().all(|l| !l.contains("回收站")));
    shown.row(f.films);
    let rings = shown.rings();
    assert_eq!((rings.title.as_str(), rings.back), ("films", true));
    assert_eq!(shown.titles(), ["old", "second.mp4"]);
    assert_eq!(shown.action("move").label, "把“films”移到回收站");
    assert_eq!(
        (shown.says("about"), shown.button()),
        ("", "把“films”移到回收站")
    );
    // One further out, in a folder that is not open.
    shown.slice(f.first);
    assert_eq!(shown.rings().chosen, format!("n{}", f.first.0));
    assert_eq!(shown.rings().title, "films");
    assert_eq!(
        (shown.says("about"), shown.button()),
        ("", "把“first.mp4”移到回收站")
    );
    assert_eq!(shown.action("move").label, "把“first.mp4”移到回收站");
    shown.seen();
    shown.act("where");
    assert_eq!(shown.seen(), [r"reveal D:\stuff\films\old\first.mp4"]);
    shown.slice(f.first);
    assert_eq!(shown.rings().chosen, "");
    shown.slice(f.old);
    assert_eq!(shown.rings().title, "old");
    shown.click("rings");
    assert_eq!(shown.rings().title, "films");
    shown.act("up");
    assert_eq!(shown.rings().title, "stuff");
    assert!(!shown.rings().back);
    shown.row(f.note);
    // FinalTools marks its row, for it has a slice.
    assert_eq!(shown.rows()[1].subtitle, "15%");
    // The many small ones are no thing of their own.
    let before = shown.tree.clone();
    shown.row(Id(6));
    shown.row(Id(99));
    assert_eq!(shown.tree, before);
}

#[test]
fn typing_leaves_the_names_that_have_it() {
    let f = films(r"D:\stuff");
    let mut shown = looking(&f, r"D:\stuff");
    shown.typed("NOTE");
    assert_eq!(shown.titles(), ["Note.txt"]);
    assert_eq!(shown.labels()[0], "选中“Note.txt”");
    shown.act("first");
    // The text did what it was for.
    assert_eq!(shown.titles().len(), 3);
    assert_eq!(shown.button(), "把“Note.txt”移到回收站");
    shown.typed("il");
    assert_eq!(shown.button(), "停止扫描", "something else is looked for");
    assert_eq!(shown.labels()[0], "打开“films”");
    shown.act("first");
    assert_eq!(shown.titles(), ["old", "second.mp4"]);
    shown.typed("nothing");
    assert_eq!(shown.titles(), [""; 0]);
    assert_eq!(shown.says("about"), "没有名字里有“nothing”的");
    assert!(!shown.action("first").enabled);
    shown.typed("");
    assert_eq!(shown.titles().len(), 2);
}

#[test]
fn a_short_list_of_matches_still_searches_the_whole_folder() {
    let scan = Made::new("root");
    for _ in 1..50_000 {
        scan.file(ROOT, "same", 2);
    }
    let last = scan.file(ROOT, "same tail", 1);
    scan.end();
    let mut shot = super::shot::Shot::default();
    let name = |e: &Entry| e.name.clone();
    shot.take(&scan, ROOT, Vec::new, name);

    let names = std::cell::Cell::new(0);
    shot.find(&scan, "same", |e| {
        names.set(names.get() + 1);
        name(e)
    });
    assert_eq!(names.get(), ROWS + 1);
    assert_eq!(shot.found.len(), ROWS + 1);
    let first = shot.found.clone();
    shot.find(&scan, "same tail", name);
    assert_eq!(shot.found, [scan.entry(last).unwrap()]);
    shot.find(&scan, "same", name);
    assert_eq!(shot.found, first);
    shot.find(&scan, "", name);
    assert!(shot.found.is_empty());
    shot.find(&scan, "same", name);
    assert_eq!(shot.found, first);
}

#[test]
fn only_matching_rows_count_towards_the_limit_as_the_scan_grows() {
    let scan = Arc::new(Made::new(r"D:\stuff"));
    scan.put(Some(ROOT), Kind::Small, "", 5000, 10);
    scan.folder(ROOT, "É空");
    scan.file(ROOT, "other", 4000);
    for _ in 1..ROWS {
        scan.file(ROOT, "É同名", 10);
    }
    let mut shown = Shown::new(Some(scan.clone()));
    shown.typed(r"D:\stuff");
    shown.act("go");
    shown.typed("é空");
    assert!(shown.rows().is_empty());
    assert!(!shown.action("first").enabled);
    shown.typed("é");
    assert_eq!(shown.titles(), vec!["É同名"; ROWS - 1]);
    scan.file(ROOT, "É末", 1);
    shown.beat();
    assert_eq!(shown.rows().len(), ROWS);
    assert_eq!(shown.titles()[ROWS - 1], "É末");
    scan.file(ROOT, "É首", 1000);
    shown.beat();
    assert_eq!(shown.rows().len(), ROWS + 1);
    assert_eq!(shown.titles()[ROWS - 1], "É同名");
    assert_eq!(shown.rows()[ROWS].id, "fewer");
    assert_eq!(shown.labels()[0], "选中“É首”");
    shown.act("first");
    assert_eq!(shown.button(), "把“É首”移到回收站");
}

#[test]
fn text_that_was_used_is_no_name_to_look_for() {
    let f = films(r"D:\stuff");
    let mut shown = looking(&f, r"D:\stuff");
    let all = ["films", "Note.txt", "1.23 万个小文件"];
    for (text, titles) in [
        (r"D:\stuff", &all[..]),
        (r"D:\stuffNO", &all[1..2]),
        (r"D:\stuff ", &all[..]),
        (r"D:\stuff no", &all[1..2]),
        (r"D:\stu", &all[..]),
        (r"D", &all[..]),
        (r"D:\stuffil", &all[..1]),
        // It is another text now, and stays that.
        ("no", &all[1..2]),
        ("", &all[..]),
        ("d", &[]),
    ] {
        shown.typed(text);
        assert_eq!(shown.titles(), titles, "{text}");
    }
    // The drives read a text whole.
    shown.typed("no");
    shown.click("drives");
    assert_eq!(shown.labels()[0], "扫描系统盘 (C:)");
    shown.typed("n");
    assert_eq!(shown.says("hint"), "没有 N: 盘");
    shown.typed(r"D:\stuff\films");
    assert_eq!(shown.labels()[0], "扫描“films”");
}

#[test]
fn enter_is_for_the_first_row_and_never_ends_a_scan() {
    let f = films(r"D:\stuff");
    let mut shown = looking(&f, r"D:\stuff");
    assert_eq!(shown.labels()[0], "打开“films”");
    shown.act("first");
    assert_eq!(shown.labels()[0], "打开“old”");
    shown.act("first");
    assert_eq!(shown.labels()[0], "选中“first.mp4”");
    shown.act("first");
    assert_eq!(shown.labels()[0], "取消选中“first.mp4”");
    assert_eq!(shown.labels()[1], "打开所在位置");
    shown.act("first");
    assert_eq!(shown.rings().chosen, "");
    assert!(!*f.scan.stopped.lock().unwrap());

    // With nothing to open there is nothing that it does.
    let mut empty = Shown::new(Some(Arc::new(Made::new(r"D:\stuff"))));
    empty.typed(r"D:\stuff");
    empty.act("go");
    assert_eq!(empty.action("first").label, "打开");
    assert!(!empty.action("first").enabled);
}

#[test]
fn esc_goes_one_back_until_there_is_none() {
    let f = films(r"D:\stuff");
    let mut shown = looking(&f, r"D:\stuff");
    assert_eq!(shown.esc(), None);
    shown.row(f.films);
    shown.row(f.old);
    shown.click("move");
    assert_eq!(shown.esc(), Some("no"));
    shown.act("no");
    assert_eq!((shown.esc(), shown.says("question")), (Some("up"), ""));
    shown.act("up");
    assert_eq!(shown.rings().title, "films");
    shown.act("up");
    assert_eq!(shown.esc(), None);
}

#[test]
fn a_question_comes_before_anything_is_moved() {
    let f = films(r"D:\stuff");
    f.scan.end();
    let mut shown = looking(&f, r"D:\stuff");
    shown.beat();
    shown.row(f.films);
    shown.seen();
    for answer in ["no", "enter", "row", "middle"] {
        shown.click("move");
        assert_eq!(shown.says("question"), "把“films”移到回收站？");
        assert_eq!(shown.says("facts"), "80 GB · 2 个文件");
        assert_eq!(shown.says("path"), r"D:\stuff\films");
        assert!(shown.says("after").contains("都可以还原"));
        assert_eq!(shown.rings().title, "films", "it is still in sight");
        match answer {
            "no" => shown.answer("no"),
            "enter" => {
                let text = String::new();
                shown.event(Event::Entered { text });
            }
            "middle" => shown.click("rings"),
            _ => {
                shown.row(f.old);
                shown.click("rings");
            }
        }
        assert_eq!(shown.says("question"), "");
    }
    assert!(shown.seen().is_empty());

    // The folder it was in is shown then, without it.
    shown.row(f.films);
    shown.moves(f.old);
    assert_eq!(shown.seen(), [r"recycle D:\stuff\films\old"]);
    assert!(!f.scan.paused.load(Ordering::Relaxed), "it goes on");
    let said = "“old”已移到回收站，清空后腾出 60 GB";
    assert_eq!(shown.says("about"), said);
    assert_eq!(shown.rings().title, "films");
    assert_eq!(shown.titles(), ["second.mp4"]);
    assert_eq!(shown.rings().value, "20 GB");
    // Another press there is not to take the folder it was in.
    assert_eq!(shown.button(), "换一个盘");
    assert!(shown.labels().iter().all(|l| !l.contains("回收站")));
    shown.click("move");
    assert_eq!(shown.says("question"), "");
    let before = shown.tree.clone();
    shown.slice(f.first);
    assert_eq!(shown.tree, before, "it went with its folder");
    // What was said goes with the next thing that is done.
    assert_eq!(shown.says("about"), "");
    shown.click("rings");
    shown.row(f.films);
    assert_eq!(shown.button(), "把“films”移到回收站");
}

#[test]
fn only_what_may_be_moved_can_be() {
    let f = films(r"D:\stuff");
    let mut shown = looking(&f, r"D:\stuff");
    *shown.fake.verdict.lock().unwrap() = Verdict::Never(Text::same("Windows 要用它"));
    shown.row(f.films);
    assert!(!shown.enabled("move") && !shown.action("move").enabled);
    assert_eq!(shown.says("about"), "Windows 要用它");
    shown.slice(f.first);
    assert_eq!(shown.says("about"), "Windows 要用它");
    assert_eq!(shown.button(), "把“first.mp4”移到回收站");
    shown.slice(f.first);
    // Pressed before that tree was there.
    shown.click("move");
    assert_eq!(shown.says("about"), "Windows 要用它");
    assert_eq!(shown.says("question"), "");
    *shown.fake.verdict.lock().unwrap() = Verdict::Careful(Text::same("有程序可能打不开"));
    shown.row(f.old);
    assert!(shown.enabled("move"));
    shown.click("move");
    assert_eq!(shown.says("why"), "有程序可能打不开");
    assert!(shown.says("after").contains("还原"));
    assert!(shown.says("facts").ends_with("还在扫描"));
    shown.answer("no");
    // Its reason says the opposite of what is said of the others.
    *shown.fake.verdict.lock().unwrap() = Verdict::Careful(CLOUD);
    shown.click("move");
    assert_eq!(shown.says("why"), CLOUD);
    assert!(!shown.says("after").contains("还原"));
    shown.answer("no");
    // It was taken away by somebody else.
    *shown.fake.there.lock().unwrap() = false;
    shown.click("move");
    assert_eq!(shown.says("question"), "");
    assert!(shown.says("about").starts_with("找不到“old”了"));
}

#[test]
fn a_question_is_about_what_is_there_now() {
    let f = films(r"D:\stuff");
    f.scan.end();
    let mut shown = looking(&f, r"D:\stuff");
    shown.beat();
    shown.row(f.note);
    // A folder has the file's name by now.
    *shown.fake.now.lock().unwrap() = Some((true, 0));
    shown.click("move");
    assert_eq!(shown.says("question"), "");
    assert!(shown.says("about").starts_with("没有移走：它和扫描时"));
    // It has grown since.
    *shown.fake.now.lock().unwrap() = Some((false, 16 * GB));
    shown.click("move");
    assert_eq!(shown.says("facts"), "16 GB");
    shown.answer("yes");
    assert!(shown.says("about").ends_with("清空后腾出 16 GB"));
    assert_eq!(shown.rings().value, "85 GB", "what the scan had of it went");
}

/// It was empty when the scan came by.
#[test]
fn a_file_that_was_empty_is_asked_about_as_it_is_now() {
    let scan = Arc::new(Made::new(r"D:\stuff"));
    let log = scan.file(ROOT, "a.log", 0);
    scan.end();
    let mut shown = Shown::new(Some(scan));
    shown.typed(r"D:\stuff");
    shown.act("go");
    shown.row(log);
    *shown.fake.now.lock().unwrap() = Some((false, 3 * GB));
    shown.click("move");
    assert_eq!(shown.says("facts"), "3 GB");
    shown.answer("yes");
    assert!(shown.says("about").ends_with("清空后腾出 3 GB"));
}

/// The program is told to end right after the person said yes, before any thread had its turn.
#[test]
fn the_end_waits_for_what_is_to_be_moved() {
    let f = films(r"D:\stuff");
    let mut fake = fake(Some(f.scan.clone()));
    Arc::get_mut(&mut fake).unwrap().takes = Duration::from_millis(300);
    let mut plugin = DiskSpace::with(fake.clone(), fake.clone(), true);
    let open = ToPlugin::Open {
        api: 2,
        record: None,
        app: None,
        account: None,
        answer: None,
    };
    deliver(&mut plugin, open, &[]);
    let mut looking = State::new(fake.clone(), "C:".into(), true, true);
    looking.typed(r"D:\stuff");
    looking.act_go();
    looking.did(Done::Started(1, Ok(f.scan.clone())));
    let row = format!("n{}", f.films.0);
    let list = "list".into();
    looking.event(Event::RowClicked { list, row });
    looking.event(Event::Clicked { id: "move".into() });
    if let View::Look(look) = &mut looking.view {
        look.asked = None;
    }
    super::lock(plugin.panel.as_ref().unwrap()).state = looking;
    let yes = ToPlugin::Event {
        event: Event::Clicked { id: "yes".into() },
    };
    deliver(&mut plugin, yes, &[]);
    assert_eq!(plugin.crew.waits.load(Ordering::Acquire), 1);
    let began = Instant::now();
    plugin.wait_for_moves();
    assert!(began.elapsed() < Duration::from_secs(1));
    let line = r"recycle D:\stuff\films".to_string();
    assert!(fake.seen.lock().unwrap().contains(&line));
}

/// How full the drives were at the end of a scan comes when another one is looked at.
#[test]
fn what_an_earlier_scan_asked_for_is_not_taken() {
    let f = films(r"D:\");
    let mut state = State::new(fake(None), "C:".into(), true, true);
    let drives = |free| vec![drive('D', "", 1000 * GB, free)];
    state.did(Done::Drives(drives(900 * GB)));
    state.typed("d");
    state.act_go();
    state.did(Done::Settled(0, drives(1)));
    state.did(Done::Started(1, Ok(f.scan.clone())));
    f.scan.end();
    assert_eq!(state.beat(), Some(Work::Settle { turn: 1 }));
    state.did(Done::Settled(1, drives(800 * GB)));
    state.did(Done::Settled(0, drives(1)));
    assert_eq!(state.drives, Some(drives(800 * GB)));
    assert!(!state.is_live());
}

#[test]
fn each_end_of_a_move_has_its_words() {
    for (binned, begins, gone) in [
        (Binned::Done, "“Note.txt”已移到回收站", true),
        (Binned::Gone, "“Note.txt”已经不在了", true),
        (Binned::Deleted, "“Note.txt”没有进回收站", true),
        (Binned::WouldDelete, "没有移走：回收站放不下", false),
        (Binned::Changed, "没有移走：它和扫描时", false),
        (Binned::Refused, "没有移走：它正在使用", false),
        (Binned::Warned, "没有移走：现在有了新的提醒", false),
    ] {
        let f = films(r"D:\");
        f.scan.end();
        let mut shown = looking(&f, "d");
        shown.beat();
        *shown.fake.binned.lock().unwrap() = binned;
        *shown.fake.drives.lock().unwrap() = vec![drive('D', "", 200 * GB, 115 * GB)];
        shown.moves(f.note);
        let said = shown.says("about");
        assert!(said.starts_with(begins), "{said}");
        assert!(said.chars().count() < 50, "one line: {said}");
        assert_eq!(!shown.titles().contains(&"Note.txt"), gone, "{binned:?}");
        assert_eq!(shown.says("question"), "");
        let bin = shown.titles().contains(&"刚移到回收站的");
        assert_eq!(bin, binned == Binned::Done);
        if matches!(binned, Binned::Gone | Binned::Deleted) {
            // It takes up nothing any more, so the rest of the drive is no more than before.
            assert_eq!(shown.rings().value, "85 GB");
        }
    }
}

#[test]
fn a_drive_that_is_no_letter_has_a_name_that_is_taken() {
    for root in [
        "\\\\server\\sh\u{85}are\\".to_string(),
        format!(r"\\server\{}\", "s".repeat(5000)),
    ] {
        let mut shown = Shown::new(Some(Arc::new(Made::new(&root))));
        shown.typed(&root);
        shown.act("go");
        assert!(shown.rings().title.starts_with(r"\\server\s"));
        shown.click("drives");
    }
}

#[test]
fn what_is_shown_is_asked_once() {
    let f = films(r"D:\stuff");
    let mut shown = looking(&f, r"D:\stuff");
    let asked = || f.scan.asked.swap(0, Ordering::Relaxed);
    assert!(asked() > 0);
    shown.beat();
    shown.row(f.note);
    shown.row(f.note);
    assert_eq!(asked(), 0, "it is as it was");
    for text in ["o", "ot", "x"] {
        shown.typed(text);
    }
    assert_eq!(asked(), 1, "all of it, to look for a name");
    f.scan.grow(f.old, GB, 1);
    shown.beat();
    assert!(asked() > 0);
}

#[test]
fn one_thing_is_moved_at_a_time() {
    let f = films(r"D:\stuff");
    let mut state = State::new(fake(None), "C:".into(), true, true);
    state.did(Done::Started(9, Ok(f.scan.clone())));
    let clicked = |id: &str| Event::Clicked { id: id.into() };
    let row = |id: Id| Event::RowClicked {
        list: "list".into(),
        row: format!("n{}", id.0),
    };
    state.typed(r"D:\stuff");
    state.event(clicked("go"));
    // Of an earlier scan, or an earlier panel.
    state.did(Done::Started(0, Ok(f.scan.clone())));
    assert!(!state.is_live());
    state.did(Done::Started(1, Ok(f.scan.clone())));
    assert!(state.is_live());
    state.event(row(f.films));
    state.event(clicked("move"));
    let work = Work::Recycle {
        turn: 1,
        id: f.films,
        path: r"D:\stuff\films".into(),
        seen: Seen::made(true, 0),
        told: None,
    };
    // The second click of a double click.
    let asked = tree::tree(&mut state);
    for button in ["yes", "no"] {
        assert_eq!(state.event(clicked(button)), None);
        assert_eq!(tree::tree(&mut state), asked);
    }
    if let View::Look(look) = &mut state.view {
        look.asked = None;
    }
    assert_eq!(state.event(clicked("yes")), Some(work));
    let moving = tree::tree(&mut state);
    assert_eq!(moving.check(), Ok(()));
    assert!(says(&moving, "question").starts_with("正在把“films”"));
    for event in [
        clicked("yes"),
        clicked("move"),
        clicked("drives"),
        clicked("rescan"),
        row(f.old),
        Event::Entered {
            text: String::new(),
        },
    ] {
        assert_eq!(state.event(event), None);
        assert_eq!(tree::tree(&mut state), moving);
    }
    // The one of a panel before is still on its way.
    state.did(Done::Recycled(1, f.films, None));
    let shown = tree::tree(&mut state);
    assert!(says(&shown, "about").starts_with("上一次还没移完"));
    assert!(f.scan.entry(f.films).is_some());
}

#[test]
fn what_went_to_the_recycle_bin_still_takes_up_the_drive() {
    let f = films(r"D:\");
    let mut shown = looking(&f, "d");
    *shown.fake.drives.lock().unwrap() = vec![drive('D', "", 1000 * GB, 900 * GB)];
    f.scan.end();
    shown.beat();
    shown.moves(f.note);
    let rings = shown.rings();
    assert_eq!(rings.value, "100 GB");
    assert!(rings.slices.iter().any(|s| s.label == "刚移到回收站的"));
    assert_eq!(
        shown.titles(),
        ["films", "刚移到回收站的", "1.23 万个小文件"]
    );
}

#[test]
fn a_folder_is_chosen_and_a_scan_begun_again() {
    let f = films(r"E:\picked");
    let mut shown = Shown::new(Some(f.scan.clone()));
    shown.click("choose");
    assert_eq!(shown.seen(), [r"start E:\picked"]);
    shown.row(f.films);
    shown.act("rescan");
    assert_eq!(shown.seen(), [r"start E:\picked"]);
    assert_eq!(shown.rings().title, "picked");
}

#[test]
fn an_older_finaltools_has_the_list_and_the_words() {
    let f = films(r"D:\stuff");
    let mut state = State::new(fake(None), "C:".into(), false, false);
    state.typed(r"D:\stuff");
    state.act_go();
    let opening = tree::tree(&mut state);
    assert_eq!(opening.check(), Ok(()));
    state.did(Done::Started(1, Ok(f.scan.clone())));
    let row = format!("n{}", f.films.0);
    let list = "list".into();
    state.event(Event::RowClicked { list, row });
    let tree = tree::tree(&mut state);
    assert_eq!(tree.check(), Ok(()));
    assert!(!format!("{tree:?}").contains("Rings"));
    assert_eq!(says(&tree, "title"), "films");
    assert_eq!(says(&tree, "amount"), "80 GB · 2 个文件");
    let no_esc = |tree: &Tree| {
        tree.actions().is_none_or(|(_, all)| {
            all.iter()
                .all(|a| a.shortcut != ft_plugin_guest::core::ui::ESC)
        })
    };
    assert!(no_esc(&tree) && tree.actions().is_some(), "Esc is its own");
    assert_eq!(rows(&tree).len(), 2);
    state.event(Event::Clicked { id: "up".into() });
    assert_eq!(says(&tree::tree(&mut state), "title"), "stuff");
}

impl State {
    fn act_go(&mut self) {
        let id = "go".into();
        assert!(self.event(Event::Clicked { id }).is_some());
    }
}

#[test]
fn close_ends_the_scan_and_opening_begins_anew() {
    let f = films(r"D:\");
    let mut shown = looking(&f, "d");
    let panel = Arc::downgrade(shown.plugin.panel.as_ref().unwrap());
    shown.tell(ToPlugin::Close);
    assert!(*f.scan.stopped.lock().unwrap());
    assert!(!shown.plugin.crew.beat(&panel));
    shown.click("drives");
    assert!(sent().is_empty());
    assert_eq!(
        Arc::strong_count(&f.scan),
        2,
        "the test's own, and the reader's"
    );
    shown.tell(ToPlugin::Open {
        api: 2,
        record: None,
        app: None,
        account: None,
        answer: None,
    });
    assert_eq!(dials(&shown.tree).0.len(), 2);
}

#[test]
fn the_threads_end_with_the_scan() {
    let f = films(r"D:\");
    let fake = fake(Some(f.scan.clone()));
    let mut plugin = DiskSpace::with(fake.clone(), fake, true);
    let open = ToPlugin::Open {
        api: 2,
        record: None,
        app: None,
        account: None,
        answer: None,
    };
    deliver(&mut plugin, open, &[]);
    let act = |action: &str| ToPlugin::Event {
        event: Event::Acted {
            id: "actions".into(),
            action: action.into(),
        },
    };
    deliver(&mut plugin, act("go"), &[]);
    f.scan.end();
    let until = Instant::now() + Duration::from_secs(20);
    let settled = |plugin: &DiskSpace| {
        let panel = super::lock(plugin.panel.as_ref().unwrap());
        matches!(&panel.state.view, View::Look(look) if look.settled)
    };
    while !settled(&plugin) {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    let trees = sent();
    assert!(trees.len() >= 3, "the drives, the opening and the end");
    let panel = Arc::downgrade(plugin.panel.as_ref().unwrap());
    deliver(&mut plugin, ToPlugin::Close, &[]);
    while panel.strong_count() > 0 {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn what_cannot_be_read_and_what_is_empty_says_so() {
    let scan = Arc::new(Made::new(r"D:\stuff"));
    let shut = scan.folder(ROOT, "shut");
    scan.deny(shut);
    let empty = scan.folder(ROOT, "empty");
    // Names that Linux tools can make, and one that is as long as they get.
    scan.file(ROOT, "a\nb\u{202e}gpj", 5);
    scan.file(ROOT, &"长".repeat(300), 5);
    scan.end();
    let mut shown = Shown::new(Some(scan.clone()));
    shown.typed(r"D:\stuff");
    shown.act("go");
    let row = shown.rows().iter().find(|r| r.title == "shut").unwrap();
    assert_eq!(row.subtitle, "没能查看，可能没有权限");
    shown.row(shut);
    assert_eq!(shown.says("about"), "没能查看，可能没有权限");
    shown.click("rings");
    scan.grow(shut, 5, 1);
    shown.row(shut);
    assert_eq!(shown.says("about"), "有些内容没能查看");
    shown.click("rings");
    shown.row(empty);
    assert_eq!(shown.says("about"), "里面没有文件");
    assert_eq!(shown.rings().value, "0 KB");
}

#[test]
fn a_list_is_as_long_as_one_can_use() {
    let scan = Arc::new(Made::new(r"D:\stuff"));
    for n in 0..1000u64 {
        scan.file(ROOT, &format!("file {n}"), 5000 + n);
    }
    let mut shown = Shown::new(Some(scan));
    shown.typed(r"D:\stuff");
    shown.act("go");
    assert_eq!(shown.rows().len(), 201);
    assert_eq!(shown.titles()[0], "file 999");
    assert_eq!(shown.titles()[200], "只列出最大的 200 项");
    // Those that are not listed are found as well.
    shown.typed("file 7");
    assert_eq!(shown.rows().len(), 111);
    assert_eq!(shown.titles()[110], "file 7");
    assert_eq!(shown.rings().slices.len(), 1);
    assert_eq!(shown.rings().slices[0].label, "其余较小的");
    let all = WHOLE - shown.rings().slices[0].share;
    assert_eq!(all, 0, "those that were not asked for too");
}

/// The slices of the root, after everything FinalTools asks of them and the panel promises was looked at.
fn checked(scan: &Made, extras: &[Extra], hues: &mut HashMap<Id, u8>) -> Vec<Slice> {
    let mut orders = Orders::default();
    let open = Open {
        reading: scan,
        id: ROOT,
        inside: &orders.inside(scan, ROOT, true, true),
        whole: scan.entry(ROOT).unwrap().size + extras.iter().map(|e| e.size).sum::<u64>(),
        extras,
        done: true,
    };
    colour(&open, hues, false);
    let all = slices(&open, &mut orders, hues, |e| e.name.clone());
    let first = all.iter().filter(|s| s.within.is_none() && !s.rest);
    let first: Vec<u8> = first.map(|s| s.hue).collect();
    let largest: HashSet<_> = first.iter().take(HUES.into()).collect();
    assert_eq!(largest.len(), first.len().min(HUES.into()), "{first:?}");
    for (n, hue) in first.iter().enumerate() {
        let next = first[(n + 1) % first.len()];
        assert!(first.len() == 1 || *hue != next, "{first:?}");
    }
    let rings = Rings {
        slices: all.clone(),
        ..Rings::default()
    };
    let depths = rings.depths().expect("each has room where it is");
    assert!(all.len() <= MOST, "{}", all.len());
    assert!(depths.iter().all(|d| *d <= DEEP));
    let ids: HashSet<&str> = all.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids.len(), all.len());
    for slice in &all {
        assert!(slice.hue < HUES);
        assert!(slice.rest || slice.share >= THIN, "{slice:?}");
        if let Some(within) = slice.within.map(|w| &all[w as usize]) {
            assert!(!within.rest && (slice.rest || slice.hue == within.hue));
        }
    }
    all
}

#[test]
fn slices_are_as_they_have_to_be_whatever_is_in_a_folder() {
    let none = Made::new("root");
    assert_eq!(checked(&none, &[], &mut HashMap::new()), []);
    for _ in 0..5 {
        none.file(ROOT, "empty", 0);
    }
    assert_eq!(checked(&none, &[], &mut HashMap::new()), []);

    let one = Made::new("root");
    let mut at = ROOT;
    for _ in 0..10 {
        at = one.folder(at, "in");
    }
    one.file(at, "alone", u64::MAX / 4);
    let all = checked(&one, &[], &mut HashMap::new());
    assert_eq!(all.len(), DEEP);
    assert!(all.iter().all(|s| s.share == WHOLE));

    // Thousands, of all sizes, on many levels; the same each time.
    let mut seed = 7u64;
    let mut next = |below: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) % below
    };
    for round in 0..30 {
        let scan = Made::new("root");
        let mut folders = vec![ROOT];
        for _ in 0..next(3000) {
            let parent = folders[next(folders.len() as u64) as usize];
            match next(10) {
                0..=2 => folders.push(scan.folder(parent, "folder")),
                3 => _ = scan.put(Some(parent), Kind::Small, "", next(9999), next(99)),
                _ => {
                    let size = 1u64 << next(1 + round);
                    _ = scan.file(parent, "file", size * next(3));
                }
            }
        }
        let extra = Extra {
            id: "other",
            label: "",
            about: "",
            size: next(1 << round),
        };
        checked(&scan, &[extra], &mut HashMap::new());
    }

    // As many as there can be of what is large enough.
    let wide = Made::new("root");
    for _ in 0..150 {
        let mut at = wide.folder(ROOT, "folder");
        for _ in 0..5 {
            at = wide.folder(at, "in");
        }
        wide.file(at, "file", 100);
    }
    let all = checked(&wide, &[], &mut HashMap::new());
    assert!(all.len() > MOST - 3, "{}", all.len());
    assert!(all[..150].iter().all(|s| s.within.is_none()));
}

#[test]
fn small_things_are_one_slice_and_say_how_many() {
    let scan = Made::new("root");
    scan.file(ROOT, "large", 9000);
    for _ in 0..38 {
        scan.file(ROOT, "little", 10);
    }
    scan.put(Some(ROOT), Kind::Small, "", 40, 100);
    let all = checked(&scan, &[], &mut HashMap::new());
    assert_eq!(all.len(), 2);
    assert_eq!((all[1].label.as_str(), all[1].rest), ("其余 138 项", true));
}

#[test]
fn a_colour_stays_while_others_pass() {
    let scan = Made::new("root");
    let all: Vec<Id> = (0..10)
        .map(|n| {
            let folder = scan.folder(ROOT, "folder");
            scan.file(folder, "file", 100 - n);
            folder
        })
        .collect();
    let mut hues = HashMap::new();
    let colours = |slices: &[Slice]| -> HashMap<String, u8> {
        let first = slices.iter().filter(|s| s.within.is_none());
        first.map(|s| (s.id.clone(), s.hue)).collect()
    };
    let before = checked(&scan, &[], &mut hues);
    assert_eq!(
        before[..8].iter().map(|s| s.hue).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5, 6, 7]
    );
    // One that has the colour of a larger one passes it: of the largest none have the same, and the others stay as they are.
    scan.grow(all[9], 500, 1);
    scan.folder(ROOT, "new");
    let after = checked(&scan, &[], &mut hues);
    assert_ne!(before[0].id, after[0].id);
    let (mut before, mut after) = (colours(&before), colours(&after));
    let second = format!("n{}", all[1].0);
    assert_eq!(
        (before.remove(&second), after.remove(&second)),
        (Some(1), Some(7))
    );
    assert_eq!(before, after);
}

#[test]
fn neighbours_never_have_the_same_colour() {
    let mut seed = 11u64;
    let mut next = |below: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) % below
    };
    for many in 1..30 {
        let scan = Made::new("root");
        let all: Vec<Id> = (0..many).map(|_| scan.file(ROOT, "file", 100)).collect();
        let mut hues = HashMap::new();
        for _ in 0..50 {
            // It looks at them itself.
            checked(&scan, &[], &mut hues);
            let one = all[next(many) as usize];
            scan.grow(one, next(400), 0);
        }
    }
}

#[test]
fn the_same_drive_looks_the_same_in_the_end() {
    let looks = |steps: &[(usize, u64)]| {
        let scan = Arc::new(Made::new(r"D:\stuff"));
        let all: Vec<Id> = (0..12)
            .map(|n| scan.folder(ROOT, &format!("folder {n}")))
            .collect();
        let mut shown = Shown::new(Some(scan.clone()));
        shown.typed(r"D:\stuff");
        shown.act("go");
        for (n, size) in steps {
            scan.grow(all[*n], *size, 1);
            shown.beat();
        }
        for (n, id) in all.iter().enumerate() {
            scan.grow(*id, 1000 - 10 * n as u64 - scan.entry(*id).unwrap().size, 1);
        }
        scan.end();
        shown.beat();
        let slices = shown.rings().slices.iter();
        slices.map(|s| (s.id.clone(), s.hue)).collect::<Vec<_>>()
    };
    let once = looks(&[]);
    assert_eq!(once[3].1, 3);
    assert_eq!(
        looks(&[(9, 700), (3, 500), (11, 80), (0, 600), (5, 550)]),
        once
    );
}

#[test]
fn rows_do_not_jump_while_they_are_counted() {
    let scan = Arc::new(Made::new(r"D:\stuff"));
    let a = scan.file(ROOT, "a", 100);
    let b = scan.file(ROOT, "b", 95);
    let c = scan.file(ROOT, "c", 50);
    let mut shown = Shown::new(Some(scan.clone()));
    shown.typed(r"D:\stuff");
    shown.act("go");
    let mut order = |titles: [&str; 3]| {
        shown.beat();
        assert_eq!(shown.titles(), titles);
        let slices: Vec<&str> = shown
            .rings()
            .slices
            .iter()
            .map(|s| s.label.as_str())
            .collect();
        assert_eq!(slices, titles, "the same");
    };
    order(["a", "b", "c"]);
    scan.grow(b, 14, 0);
    order(["a", "b", "c"]);
    scan.grow(b, 1, 0);
    order(["b", "a", "c"]);
    // And not back again at once.
    scan.grow(a, 15, 0);
    order(["b", "a", "c"]);
    // Past one, not past the other.
    scan.grow(c, 78, 0);
    order(["c", "b", "a"]);
    scan.grow(a, 14, 0);
    order(["c", "a", "b"]);
    scan.end();
    order(["a", "c", "b"]);
}

#[test]
fn what_is_new_is_put_where_it_belongs() {
    let scan = Made::new("root");
    let first = scan.file(ROOT, "first", 100);
    let last = scan.file(ROOT, "last", 10);
    let mut orders = Orders::default();
    let ids = |inside: Inside| inside.entries.iter().map(|e| e.id).collect::<Vec<_>>();
    assert_eq!(ids(orders.inside(&scan, ROOT, true, false)), [first, last]);
    orders.next();
    let new = scan.file(ROOT, "new", 11);
    let large = scan.file(ROOT, "large", 101);
    let all = ids(orders.inside(&scan, ROOT, true, false));
    assert_eq!(all, [large, first, new, last]);
    assert!(all.len() < LOOK);
}

#[test]
fn links_with_nothing_in_them_are_left_out() {
    let f = films(r"D:\stuff");
    f.scan.folder(ROOT, "All Users");
    let shut = f.scan.folder(ROOT, "shut");
    f.scan.deny(shut);
    let mut shown = looking(&f, r"D:\stuff");
    assert_eq!(
        shown.titles(),
        ["films", "Note.txt", "1.23 万个小文件", "shut"]
    );
    shown.typed("users");
    assert!(shown.titles().is_empty());
}

#[test]
fn a_marked_file_without_a_slice_says_so_in_its_row() {
    let f = films(r"D:\stuff");
    let tiny = f.scan.file(ROOT, "tiny", 5);
    let mut shown = looking(&f, r"D:\stuff");
    shown.row(tiny);
    assert_eq!(shown.rings().chosen, "");
    assert_eq!(shown.rows()[3].subtitle, "已选中 · 不到 1%");
}

/// Folders by their paths and what is in each, in GB.
const KEPT: [(&str, &[(&str, f64)]); 24] = [
    (
        r"视频\旅行",
        &[
            ("海边 4K.mp4", 86.4),
            ("山里的早晨.mp4", 61.2),
            ("夜市.mov", 38.5),
        ],
    ),
    (r"视频\生日", &[("吹蜡烛.mov", 52.8), ("合唱.mov", 27.1)]),
    (
        r"视频\录屏",
        &[("教程合集.mkv", 71.3), ("会议回放.mkv", 24.6)],
    ),
    (
        r"视频\电影",
        &[("纪录片.mkv", 48.9), ("动画短片.mkv", 22.4)],
    ),
    (r"视频", &[("待剪辑.mov", 33.7)]),
    (
        r"游戏\赛车",
        &[
            ("tracks.pak", 74.2),
            ("cars.pak", 46.8),
            ("sound.pak", 12.3),
        ],
    ),
    (
        r"游戏\太空探索",
        &[("planets.pak", 58.6), ("ships.pak", 21.9)],
    ),
    (r"游戏\像素农场", &[("world.dat", 9.4)]),
    (
        r"照片\2024",
        &[("春天", 28.6), ("夏天", 41.3), ("秋天", 19.8)],
    ),
    (r"照片\2025", &[("春天", 31.5), ("海岛", 44.7)]),
    (r"照片\原片", &[("RAW 01", 37.2), ("RAW 02", 25.4)]),
    (
        r"虚拟机\Linux",
        &[("disk.vhdx", 96.0), ("snapshot.vhdx", 41.5)],
    ),
    (r"虚拟机\测试机", &[("disk.vhdx", 48.2)]),
    (
        r"备份\旧笔记本",
        &[("系统镜像.wim", 68.3), ("文件.zip", 35.9)],
    ),
    (
        r"备份\手机",
        &[("2024 年.zip", 29.4), ("2025 年.zip", 33.8)],
    ),
    (
        r"下载\安装包",
        &[("开发工具.iso", 21.7), ("办公软件.iso", 14.2)],
    ),
    (r"下载\数据集", &[("街景.zip", 32.6), ("语音.zip", 18.1)]),
    (r"下载", &[("旧电脑的备份.zip", 46.5)]),
    (
        r"音乐\无损",
        &[("钢琴", 17.8), ("爵士", 14.6), ("民谣", 11.2)],
    ),
    (r"音乐\现场", &[("音乐节.flac", 8.9)]),
    (r"项目\动画", &[("渲染", 31.4), ("素材", 16.9)]),
    (r"项目\网站", &[("构建", 9.7), ("图片", 6.1)]),
    (r"文档\扫描件", &[("合同.pdf", 2.8), ("说明书.pdf", 1.9)]),
    (r"文档", &[("笔记", 1.4)]),
];

/// What those are called in the English pictures.
const NAMES: &[Text] = &[
    Text::new("视频", "Videos"),
    Text::new("旅行", "Travel"),
    Text::new("海边 4K.mp4", "Beach 4K.mp4"),
    Text::new("山里的早晨.mp4", "Morning in the Mountains.mp4"),
    Text::new("夜市.mov", "Night Market.mov"),
    Text::new("生日", "Birthdays"),
    Text::new("吹蜡烛.mov", "Blowing Out Candles.mov"),
    Text::new("合唱.mov", "Singing.mov"),
    Text::new("录屏", "Screen Recordings"),
    Text::new("教程合集.mkv", "Tutorials.mkv"),
    Text::new("会议回放.mkv", "Meeting Recording.mkv"),
    Text::new("电影", "Movies"),
    Text::new("纪录片.mkv", "Documentary.mkv"),
    Text::new("动画短片.mkv", "Animated Short.mkv"),
    Text::new("待剪辑.mov", "To Edit.mov"),
    Text::new("游戏", "Games"),
    Text::new("赛车", "Racing"),
    Text::new("太空探索", "Space Explorer"),
    Text::new("像素农场", "Pixel Farm"),
    Text::new("照片", "Photos"),
    Text::new("春天", "Spring"),
    Text::new("夏天", "Summer"),
    Text::new("秋天", "Fall"),
    Text::new("海岛", "Island"),
    Text::new("原片", "Originals"),
    Text::new("虚拟机", "Virtual Machines"),
    Text::new("测试机", "Test Machine"),
    Text::new("备份", "Backups"),
    Text::new("旧笔记本", "Old Laptop"),
    Text::new("系统镜像.wim", "System Image.wim"),
    Text::new("文件.zip", "Files.zip"),
    Text::new("手机", "Phone"),
    Text::new("2024 年.zip", "2024.zip"),
    Text::new("2025 年.zip", "2025.zip"),
    Text::new("下载", "Downloads"),
    Text::new("安装包", "Installers"),
    Text::new("开发工具.iso", "Developer Tools.iso"),
    Text::new("办公软件.iso", "Office Software.iso"),
    Text::new("数据集", "Datasets"),
    Text::new("街景.zip", "Street Views.zip"),
    Text::new("语音.zip", "Speech.zip"),
    Text::new("旧电脑的备份.zip", "Old PC Backup.zip"),
    Text::new("音乐", "Music"),
    Text::new("无损", "Lossless"),
    Text::new("钢琴", "Piano"),
    Text::new("爵士", "Jazz"),
    Text::new("民谣", "Folk"),
    Text::new("现场", "Live"),
    Text::new("音乐节.flac", "Festival.flac"),
    Text::new("项目", "Projects"),
    Text::new("动画", "Animation"),
    Text::new("渲染", "Renders"),
    Text::new("素材", "Footage"),
    Text::new("网站", "Website"),
    Text::new("构建", "Build"),
    Text::new("图片", "Images"),
    Text::new("文档", "Documents"),
    Text::new("扫描件", "Scans"),
    Text::new("合同.pdf", "Contract.pdf"),
    Text::new("说明书.pdf", "Manual.pdf"),
    Text::new("笔记", "Notes"),
];

fn called(name: &'static str) -> &'static str {
    let text = NAMES.iter().find(|t| t.both()[0] == name);
    text.map_or(name, |t| t.s())
}

fn kept() -> Arc<Made> {
    let scan = Arc::new(Made::new(r"D:\"));
    let mut folders = HashMap::from([(String::new(), ROOT)]);
    for (path, files) in KEPT {
        let mut at = String::new();
        let mut folder = ROOT;
        for name in path.split('\\').map(called) {
            at = format!(r"{at}\{name}");
            folder = *folders
                .entry(at.clone())
                .or_insert_with(|| scan.folder(folder, name));
        }
        for (name, size) in files {
            let (name, size) = (called(name), (size * GB as f64) as u64);
            match name.contains('.') {
                true => scan.file(folder, name, size),
                false => scan.put(Some(folder), Kind::Folder, name, size, size >> 23),
            };
        }
    }
    scan.put(Some(ROOT), Kind::Small, "", 2 * GB, 8_126);
    scan
}

#[test]
fn the_english_pictures_have_no_chinese_in_them() {
    lang::with(Lang::En, || {
        let scan = kept();
        scan.end();
        let mut shown = Shown::new(Some(scan.clone()));
        shown.typed("d");
        shown.act("go");
        let downloads = scan.at(Path::new(r"D:\Downloads")).unwrap().id;
        for folder in [None, Some(downloads)] {
            if let Some(folder) = folder {
                shown.row(folder);
            }
            let all = format!("{:?}", shown.tree);
            assert!(!has_chinese(&all), "{all}");
        }
    });
}

#[test]
#[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
fn store_shots() {
    let Some(mut shots) = ft_plugin_run::shots::Shots::of("disk-space") else {
        return;
    };
    let mut shoot = |shown: &Shown, name: &str, typed: &str| {
        let tree = shown.tree.clone();
        shots.take([(FromPlugin::Ui { tree }, Vec::new())]);
        shots.save(name, typed);
    };
    let scan = kept();
    let used = scan.entry(ROOT).unwrap().size;
    let mut shown = Shown::new(Some(scan.clone()));
    *shown.fake.drives.lock().unwrap() = vec![
        drive('C', "", 476 * GB, 31 * GB),
        drive('D', lang::tr!("资料", "Data"), 1863 * GB, 1863 * GB - used),
        drive(
            'E',
            lang::tr!("移动硬盘", "Portable Drive"),
            931 * GB,
            604 * GB,
        ),
    ];
    shown.tell(ToPlugin::Close);
    shown.tell(ToPlugin::Open {
        api: 2,
        record: None,
        app: None,
        account: None,
        answer: None,
    });
    shoot(&shown, "drives", "");

    shown.typed("d");
    shown.act("go");
    scan.end();
    shown.beat();
    shoot(&shown, "rings", "");

    let find = |path: &str| scan.at(Path::new(path)).unwrap().id;
    let downloads = format!(r"D:\{}", called("下载"));
    shown.row(find(&downloads));
    let backup = find(&format!(r"{downloads}\{}", called("旧电脑的备份.zip")));
    shown.row(backup);
    shown.click("move");
    shoot(&shown, "ask", "");
    shown.answer("yes");
    shoot(&shown, "moved", "");
}
