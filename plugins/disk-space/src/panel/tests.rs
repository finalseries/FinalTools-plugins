//! The panel over scans and a desktop that are made up.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ft_plugin_guest::core::protocol::{FromPlugin, Level, ToPlugin};
use ft_plugin_guest::core::ui::{
    Action, Dial, Event, Kind as Part, ListRow, Rings, Slice, Tree, HUES, WHOLE,
};
use ft_plugin_guest::{deliver, sent};

use super::rings::{slices, Extra, DEEP, MOST, THIN};
use super::source::{Entry, Id, Kind, Progress, Reader, Reading, ROOT};
use super::state::{Done, Meant, State, View, Work};
use super::{tree, DiskSpace};
use crate::desktop::{Binned, Desktop, Drive};
use crate::guard::Verdict;

const GB: u64 = 1 << 30;

/// A scan that is what the test says.
#[derive(Default)]
struct Made {
    root: PathBuf,
    all: Mutex<Vec<Thing>>,
    ended: Mutex<bool>,
    stopped: Mutex<bool>,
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

    fn remove(&self, id: Id) {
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

    fn recycle(&self, path: &Path) -> Binned {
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
        scan: Mutex::new(scan),
        seen: Mutex::default(),
    })
}

/// The plug-in as FinalTools has it, all work done at once.
struct Shown {
    plugin: DiskSpace,
    fake: Arc<Fake>,
    tree: Tree,
    said: Vec<(String, Level)>,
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
            said: Vec::new(),
        };
        shown.tell(ToPlugin::Open {
            api: 2,
            record: None,
            app: None,
            account: None,
        });
        shown
    }

    fn tell(&mut self, message: ToPlugin) {
        deliver(&mut self.plugin, message, &[]);
        self.take();
    }

    fn take(&mut self) {
        self.said.clear();
        for (message, _) in sent() {
            match message {
                FromPlugin::Ui { tree } => {
                    assert_eq!(tree.check(), Ok(()), "{tree:#?}");
                    self.tree = tree;
                }
                FromPlugin::Notify { text, level } => self.said.push((text, level)),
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
    assert_eq!(shown.labels()[0], "看看系统盘 (C:)");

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
    assert_eq!(
        shown.said[0].0,
        "打不开“Data (D:)”，它可能不在了，或没有权限"
    );
    assert_eq!(dials(&shown.tree).0.len(), 2);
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
    assert_eq!(shown.titles(), ["films", "Note.txt", "12,304 个小文件"]);
    let rings = shown.rings();
    assert_eq!(
        (rings.title.as_str(), rings.value.as_str()),
        ("Data (D:)", "100 GB")
    );
    assert_eq!(rings.note, "正在扫描… 12,307 个文件");
    assert!(rings.busy && !rings.back);
    assert_eq!(rings.list, "list");
    assert_eq!(shown.rows()[0].subtitle, "占 80% · 2 个文件");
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
    assert_eq!(rings.note, "12,312 个文件");
    let other = rings.slices.iter().find(|s| s.id == "other").unwrap();
    let other = (other.id.as_str(), other.share, other.rest);
    assert_eq!(other, ("other", WHOLE / 10 * 8, true));
    assert_eq!(shown.titles()[0], "其他占用");
    assert_eq!(shown.rows()[1].subtitle, "占 18% · 7 个文件");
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
            assert!(shown.rings().note.ends_with("没有扫完"));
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
    assert_eq!(shown.says("about"), "“stuff” · 100 GB");
    shown.row(f.films);
    let rings = shown.rings();
    assert_eq!((rings.title.as_str(), rings.back), ("films", true));
    assert_eq!(shown.titles(), ["old", "second.mp4"]);
    assert_eq!(shown.action("move").label, "把“films”移到回收站");
    // One further out, in a folder that is not open.
    shown.slice(f.first);
    assert_eq!(shown.rings().chosen, format!("n{}", f.first.0));
    assert_eq!(shown.rings().title, "films");
    assert_eq!(shown.says("about"), "已选中“first.mp4” · 60 GB");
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
    assert_eq!(shown.rows()[1].subtitle, "已选中 · 占 15%");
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
    assert_eq!(shown.labels()[0], "打开所在位置");
    shown.typed("il");
    assert_eq!(shown.labels()[0], "打开“films”");
    shown.act("first");
    // The text did what it was for.
    assert_eq!(shown.titles(), ["old", "second.mp4"]);
    shown.typed("nothing");
    assert_eq!(shown.titles(), [""; 0]);
    assert_eq!(shown.says("about"), "没有名字里有“nothing”的");
    shown.typed("");
    assert_eq!(shown.titles().len(), 2);
}

#[test]
fn a_question_comes_before_anything_is_moved() {
    let f = films(r"D:\stuff");
    f.scan.end();
    let mut shown = looking(&f, r"D:\stuff");
    shown.beat();
    shown.row(f.films);
    shown.seen();
    for answer in ["no", "enter", "row"] {
        shown.click("move");
        assert_eq!(shown.says("title"), "把“films”移到回收站？");
        assert_eq!(shown.says("amount"), "80 GB · 2 个文件");
        assert_eq!(shown.says("path"), r"D:\stuff\films");
        assert!(shown.tree.actions().is_none(), "Enter is for no action");
        match answer {
            "no" => shown.click("no"),
            "enter" => {
                let text = String::new();
                shown.event(Event::Entered { text });
            }
            _ => shown.row(f.old),
        }
        assert_eq!(shown.says("title"), "");
    }
    assert!(shown.seen().is_empty());

    // The folder it was in is shown then, without it.
    shown.click("move");
    shown.click("yes");
    assert_eq!(shown.seen(), [r"recycle D:\stuff\films\old"]);
    let said = "已移到回收站，清空回收站后才会腾出 60 GB";
    assert_eq!(shown.said, [(said.to_string(), Level::Info)]);
    assert_eq!(shown.rings().title, "films");
    assert_eq!(shown.titles(), ["second.mp4"]);
    assert_eq!(shown.rings().value, "20 GB");
    let before = shown.tree.clone();
    shown.slice(f.first);
    assert_eq!(shown.tree, before, "it went with its folder");
}

#[test]
fn only_what_may_be_moved_can_be() {
    let f = films(r"D:\stuff");
    let mut shown = looking(&f, r"D:\stuff");
    *shown.fake.verdict.lock().unwrap() = Verdict::Never("Windows 要用它");
    shown.row(f.films);
    assert!(!shown.enabled("move") && !shown.action("move").enabled);
    assert_eq!(shown.says("about"), "Windows 要用它");
    shown.slice(f.first);
    assert_eq!(shown.says("about"), "“first.mp4”：Windows 要用它");
    shown.slice(f.first);
    // Pressed before that tree was there.
    shown.click("move");
    assert_eq!(shown.said[0].0, "Windows 要用它");
    assert_eq!(shown.says("title"), "");
    *shown.fake.verdict.lock().unwrap() = Verdict::Careful("有程序可能打不开");
    shown.row(f.old);
    assert!(shown.enabled("move"));
    shown.click("move");
    assert_eq!(shown.says("why"), "有程序可能打不开");
    assert!(shown.says("amount").ends_with("还在扫描"));
}

#[test]
fn each_end_of_a_move_has_its_words() {
    for (binned, begins, level, gone) in [
        (Binned::Done, "已移到回收站", Level::Info, true),
        (Binned::Gone, "它已经不在了", Level::Info, true),
        (
            Binned::WouldDelete,
            "没有移走：回收站放不下",
            Level::Warning,
            false,
        ),
        (
            Binned::Changed,
            "没有移走：它和扫描时",
            Level::Warning,
            false,
        ),
        (
            Binned::Refused,
            "没有移走：它正在使用",
            Level::Warning,
            false,
        ),
    ] {
        let f = films(r"D:\stuff");
        let mut shown = looking(&f, r"D:\stuff");
        *shown.fake.binned.lock().unwrap() = binned;
        shown.row(f.note);
        shown.click("move");
        shown.click("yes");
        let (said, how) = &shown.said[0];
        assert!(said.starts_with(begins) && *how == level, "{said}");
        assert!(said.chars().count() < 50, "one line: {said}");
        assert_eq!(!shown.titles().contains(&"Note.txt"), gone, "{binned:?}");
        assert_eq!(shown.says("title"), "");
    }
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
    };
    assert_eq!(state.event(clicked("yes")), Some(work));
    let moving = tree::tree(&mut state);
    assert_eq!(moving.check(), Ok(()));
    assert!(says(&moving, "title").starts_with("正在把“films”"));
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
    assert!(state.notices()[0].0.starts_with("上一次还没移完"));
    assert!(f.scan.entry(f.films).is_some());
}

#[test]
fn what_went_to_the_recycle_bin_still_takes_up_the_drive() {
    let f = films(r"D:\");
    let mut shown = looking(&f, "d");
    *shown.fake.drives.lock().unwrap() = vec![drive('D', "", 1000 * GB, 900 * GB)];
    f.scan.end();
    shown.beat();
    shown.row(f.note);
    shown.click("move");
    shown.click("yes");
    let rings = shown.rings();
    assert_eq!(rings.value, "100 GB");
    assert!(rings.slices.iter().any(|s| s.label == "刚移到回收站的"));
    assert_eq!(
        shown.titles(),
        ["films", "刚移到回收站的", "12,304 个小文件"]
    );
}

#[test]
fn the_folder_the_scan_began_with_can_go() {
    let f = films(r"D:\stuff");
    let mut shown = looking(&f, r"D:\stuff");
    shown.click("move");
    shown.click("yes");
    assert_eq!(dials(&shown.tree).0.len(), 2);
    assert!(shown.said[0].0.starts_with("已移到回收站"));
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
    assert!(says(&tree, "amount").starts_with("80 GB · 正在扫描…"));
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
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let settled = |plugin: &DiskSpace| {
        let panel = super::lock(plugin.panel.as_ref().unwrap());
        matches!(&panel.state.view, View::Look(look) if look.settled)
    };
    while !settled(&plugin) {
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let trees = sent();
    assert!(trees.len() >= 3, "the drives, the opening and the end");
    let panel = Arc::downgrade(plugin.panel.as_ref().unwrap());
    deliver(&mut plugin, ToPlugin::Close, &[]);
    while panel.strong_count() > 0 {
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(5));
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
    let mut shown = Shown::new(Some(scan));
    shown.typed(r"D:\stuff");
    shown.act("go");
    let row = shown.rows().iter().find(|r| r.title == "shut").unwrap();
    assert_eq!(row.subtitle, "没有权限查看");
    shown.row(shut);
    assert_eq!(shown.says("about"), "没有权限查看");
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
}

/// The slices of the root, after everything FinalTools asks of them and the panel promises was looked at.
fn checked(scan: &Made, extras: &[Extra], hues: &mut HashMap<Id, u8>) -> Vec<Slice> {
    let whole = scan.entry(ROOT).unwrap().size + extras.iter().map(|e| e.size).sum::<u64>();
    let all = slices(scan, ROOT, whole, extras, hues, |e| e.name.clone());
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
    scan.grow(all[9], 500, 1);
    scan.folder(ROOT, "new");
    let after = checked(&scan, &[], &mut hues);
    assert_ne!(before[0].id, after[0].id);
    assert_eq!(colours(&before), colours(&after));
}
