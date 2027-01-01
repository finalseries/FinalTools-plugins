//! What the person set and what is on the ring, in a file of the plug-in's own folder.

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

const NAME: &str = "settings.json";
/// Where shortcuts are kept too.
const KEPT: &str = "items";
/// The places of the ring in the order they are filled, in degrees from the top on, and what each is called.
pub const WAYS: [(u16, &str); 8] = [
    (0, "上"),
    (90, "右"),
    (180, "下"),
    (270, "左"),
    (45, "右上"),
    (135, "右下"),
    (225, "左下"),
    (315, "左上"),
];
/// More would not be read on the ring.
const LONG: usize = 40;
/// Programs that Windows lists have an address and no file.
pub const APPS: &str = r"shell:AppsFolder\";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Whether the hotkey opens the ring, and which it is.
    pub launch: bool,
    /// Empty until one of [`TOGETHER`](crate::keys::TOGETHER) is free, for who wants such.
    pub keys: String,
    /// Whether the person said so.
    pub is_chosen: bool,
    /// In a program that has the whole screen too.
    pub full: bool,
    /// Where the keys open no ring.
    pub not_in: Vec<Program>,
    /// Whether the ring opens for files that are dragged.
    pub files: bool,
    /// The number of the next one.
    next: u32,
    /// By their places.
    pub items: [Option<Item>; WAYS.len()],
}

/// A program the keys are left to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    /// The name of its file, in small letters: it may be somewhere else tomorrow.
    pub file: String,
    pub name: String,
}

/// Something to open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// No two have the same, and none has that of one before.
    pub number: u32,
    pub name: String,
    /// A file, a folder, or an address with [`APPS`].
    pub path: PathBuf,
    /// The name of a copy among [`KEPT`]: a shortcut on the desktop may be thrown away once it is on the ring.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            launch: true,
            keys: crate::keys::TWICE.into(),
            is_chosen: false,
            full: false,
            not_in: Vec::new(),
            files: true,
            next: 0,
            items: Default::default(),
        }
    }
}

impl Settings {
    pub fn place(&self, number: u32) -> Option<usize> {
        let is = |i: &Option<Item>| i.as_ref().is_some_and(|i| i.number == number);
        self.items.iter().position(is)
    }

    pub fn has(&self, path: &Path) -> bool {
        self.items.iter().flatten().any(|i| i.path == path)
    }
}

pub struct Store {
    folder: PathBuf,
    /// The file is there and could not be read: nothing is written over it.
    is_unread: bool,
    pub now: Settings,
}

impl Store {
    pub fn open(folder: &Path) -> Store {
        let mut read = std::fs::read(folder.join(NAME));
        for _ in 0..10 {
            if !matches!(&read, Err(e) if e.kind() != ErrorKind::NotFound) {
                break;
            }
            // Another program may look at it just now.
            std::thread::sleep(Duration::from_millis(50));
            read = std::fs::read(folder.join(NAME));
        }
        let is_unread = matches!(&read, Err(e) if e.kind() != ErrorKind::NotFound);
        let now = read
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok());
        let mut now: Settings = now.unwrap_or_default();
        if !now.is_chosen {
            // 0.1.0 began with others.
            now.keys = crate::keys::TWICE.into();
        }
        for item in now.items.iter_mut().flatten() {
            // Only what is made here is opened or thrown away.
            item.copy = item.copy.take().filter(|c| is_copy(c));
            now.next = now.next.max(item.number.saturating_add(1));
        }
        Store {
            folder: folder.into(),
            is_unread,
            now,
        }
    }

    /// Both what counts and what is in the file, or neither.
    pub fn change(&mut self, now: Settings) -> Result<(), String> {
        if self.is_unread {
            return Err("原来的设置读不出来，没有保存。重新打开 FinalTools 再试".into());
        }
        let write = || -> io::Result<()> {
            let file = self.folder.join(NAME);
            let new = file.with_extension("json.new");
            std::fs::write(&new, serde_json::to_vec_pretty(&now)?)?;
            std::fs::rename(&new, &file)
        };
        write().map_err(|e| format!("设置没有保存（{e}）"))?;
        let was = std::mem::replace(&mut self.now, now);
        for copy in was.items.iter().flatten().filter_map(|i| i.copy.as_ref()) {
            let is_used = |i: &Item| i.copy.as_ref() == Some(copy);
            if !self.now.items.iter().flatten().any(is_used) {
                let _ = std::fs::remove_file(self.folder.join(KEPT).join(copy));
            }
        }
        Ok(())
    }

    /// On the first place that is free.
    pub fn add(&mut self, name: &str, path: &Path) -> Result<(), String> {
        if self.now.has(path) {
            return Err(format!("「{name}」已经在圆环上了"));
        }
        let mut now = self.now.clone();
        let Some(place) = now.items.iter().position(Option::is_none) else {
            return Err(format!("圆环上最多 {} 个，先移除一个", WAYS.len()));
        };
        let kept = self.folder.join(KEPT);
        let end = path.extension().unwrap_or_default();
        let end = end.to_string_lossy().to_ascii_lowercase();
        let copy = |n: u32| format!("{n}.{end}");
        // One that could not be taken away is not another's.
        let after = |n: u32| n.checked_add(1).ok_or("设置里的编号用完了，没有放上去");
        while is_shortcut(path) && kept.join(copy(now.next)).exists() {
            now.next = after(now.next)?;
        }
        let number = now.next;
        now.next = after(number)?;
        let copy = is_shortcut(path).then(|| copy(number));
        if let Some(copy) = &copy {
            let done = std::fs::create_dir_all(&kept);
            let done = done.and_then(|()| std::fs::copy(path, kept.join(copy)));
            done.map_err(|e| format!("「{name}」没有放上去（{e}）"))?;
        }
        now.items[place] = Some(Item {
            number,
            name: named(name),
            path: path.into(),
            copy: copy.clone(),
        });
        self.change(now).inspect_err(|_| {
            if let Some(copy) = copy {
                let _ = std::fs::remove_file(kept.join(copy));
            }
        })
    }

    pub fn remove(&mut self, number: u32) -> Result<(), String> {
        let mut now = self.now.clone();
        if let Some(place) = now.place(number) {
            now.items[place] = None;
        }
        self.change(now)
    }

    pub fn rename(&mut self, number: u32, name: &str) -> Result<(), String> {
        let name = named(name);
        if name.is_empty() {
            return Err("要有一个名字".into());
        }
        let mut now = self.now.clone();
        for item in now.items.iter_mut().flatten() {
            if item.number == number {
                item.name.clone_from(&name);
            }
        }
        self.change(now)
    }

    /// Whatever was there comes to where this one was.
    pub fn turn(&mut self, number: u32, to: usize) -> Result<(), String> {
        let mut now = self.now.clone();
        if let Some(from) = now.place(number).filter(|_| to < WAYS.len()) {
            now.items.swap(from, to);
        }
        self.change(now)
    }

    /// Where it is now: the copy, once what it was made of is gone.
    pub fn path(&self, item: &Item) -> PathBuf {
        let is_there = || item.path.to_string_lossy().starts_with(APPS) || item.path.exists();
        match &item.copy {
            Some(copy) if !is_there() => self.folder.join(KEPT).join(copy),
            _ => item.path.clone(),
        }
    }
}

/// A name as [`Store::add`] gives them: a number and a kind, and nothing of another folder.
fn is_copy(name: &str) -> bool {
    let parts = name.split_once('.');
    parts.is_some_and(|(number, end)| {
        let is_number = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        is_number && ["lnk", "url"].iter().any(|e| end.eq_ignore_ascii_case(e))
    })
}

pub fn is_shortcut(path: &Path) -> bool {
    let end = path.extension().unwrap_or_default();
    ["lnk", "url"].iter().any(|e| end.eq_ignore_ascii_case(e))
}

/// One line, and not too long.
pub fn named(name: &str) -> String {
    let name = name.chars().filter(|c| !c.is_control()).take(LONG);
    name.collect::<String>().trim().to_owned()
}

/// What a file is called where it is seen.
pub fn name_of(path: &Path) -> String {
    let is_known = is_shortcut(path)
        || path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    let name = match is_known {
        true => path.file_stem(),
        false => path.file_name(),
    };
    // A drive has none.
    let name = name.map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy());
    let ends = [" - 快捷方式", " - 捷徑", " - Shortcut"];
    let short = ends.iter().find_map(|end| name.strip_suffix(end));
    short.unwrap_or(&name).to_owned()
}

#[cfg(test)]
pub mod tests {
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    /// A folder that goes with the test.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Folder {
            let name = format!("quick-ring-{}-{name}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::create_dir(&path).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_is_on_the_ring_stays_where_it_is() {
        let folder = Folder::new("store");
        let game = folder.0.join("Dota 2.url");
        std::fs::write(&game, "[InternetShortcut]\nURL=steam://rungameid/570\n").unwrap();
        let data = folder.0.join("data");
        std::fs::create_dir(&data).unwrap();
        let mut store = Store::open(&data);
        assert_eq!(store.now, Settings::default());
        store.add(&name_of(&game), &game).unwrap();
        store
            .add("记事本", Path::new(r"shell:AppsFolder\Notepad"))
            .unwrap();
        assert!(store.add("again", &game).unwrap_err().contains("已经在"));
        // The second goes to the top, and the first comes to where that was.
        let second = store.now.items[1].as_ref().unwrap().number;
        store.turn(second, 0).unwrap();
        store.rename(second, " 我的\n记事本 ").unwrap();
        assert!(store.rename(second, " ").is_err());
        let again = Store::open(&data);
        assert_eq!(again.now, store.now);
        let names = |s: &Store| {
            s.now
                .items
                .clone()
                .map(|i| i.map_or(String::new(), |i| i.name))
        };
        assert_eq!(names(&again)[..3], ["我的记事本", "Dota 2", ""]);

        // Without the shortcut there is the copy, for as long as it is on the ring.
        let item = store.now.items[1].clone().unwrap();
        assert_eq!(store.path(&item), game);
        std::fs::remove_file(&game).unwrap();
        let copy = store.path(&item);
        assert!(copy.starts_with(&data) && copy.exists());
        std::fs::copy(&copy, &game).unwrap();
        assert_eq!(store.path(&item), game);
        // A shell address still wins even if the settings name a copy.
        let mut app = store.now.items[0].clone().unwrap();
        app.copy.clone_from(&item.copy);
        assert_eq!(store.path(&app), app.path);
        store.remove(item.number).unwrap();
        assert!(!copy.exists() && store.now.items[1].is_none());
        // What is free is filled first.
        for n in 0..7 {
            store.add("x", &folder.0.join(n.to_string())).unwrap();
        }
        assert_eq!(names(&store)[1], "x");
        let missing = store.now.items[1].as_ref().unwrap();
        assert_eq!(store.path(missing), missing.path);
        let full = store.add("y", &folder.0).unwrap_err();
        assert!(full.contains("最多 8 个"));

        // None has a number that another had, even after a new start.
        let last = store.now.items.iter().flatten().map(|i| i.number).max();
        store.remove(last.unwrap()).unwrap();
        let mut store = Store::open(&data);
        store.add("z", &folder.0).unwrap();
        assert!(store
            .now
            .items
            .iter()
            .flatten()
            .any(|i| i.number > last.unwrap()));

        // A copy is one of those here, whatever the file says.
        let mine = folder.0.join("mine.lnk");
        std::fs::write(&mine, "mine").unwrap();
        for copy in [
            "../../mine.lnk",
            mine.to_str().unwrap(),
            r"..\1.lnk",
            "1.exe",
            ".url",
        ] {
            let mut now = store.now.clone();
            now.items[0].as_mut().unwrap().copy = Some(copy.into());
            std::fs::write(data.join(NAME), serde_json::to_vec(&now).unwrap()).unwrap();
            assert_eq!(Store::open(&data).now.items[0].as_ref().unwrap().copy, None);
        }
        store = Store::open(&data);
        store
            .remove(store.now.items[0].as_ref().unwrap().number)
            .unwrap();
        assert!(mine.exists());

        assert!(is_copy("0.LNK") && is_copy("12.Url") && !is_copy("x.lnk"));
        // Numbers do not begin again.
        let next = std::mem::replace(&mut store.now.next, u32::MAX);
        assert!(store.add("last", &folder.0.join("last")).is_err());
        store.now.next = next;

        // One that cannot be copied is not put there.
        assert!(store.add("gone", &folder.0.join("gone.lnk")).is_err());
        assert!(store.now.items[0].is_none());

        // While another program has the file, what is in it stays.
        let was = std::fs::read(data.join(NAME)).unwrap();
        let mut open = std::fs::OpenOptions::new();
        open.read(true).share_mode(0);
        let alone = open.open(data.join(NAME)).unwrap();
        let mut unread = Store::open(&data);
        drop(alone);
        assert!(unread.change(Settings::default()).is_err());
        assert_eq!(std::fs::read(data.join(NAME)).unwrap(), was);

        // What is not understood is as if it was not there.
        std::fs::write(data.join(NAME), "broken").unwrap();
        assert_eq!(Store::open(&data).now, Settings::default());
        std::fs::write(data.join(NAME), "{\"files\": false, \"later\": 1}").unwrap();
        assert!(!Store::open(&data).now.files && Store::open(&data).now.launch);
    }

    #[test]
    fn a_name_is_what_is_seen() {
        for (path, name) in [
            (r"C:\桌面\Dota 2.url", "Dota 2"),
            (
                r"C:\桌面\Visual Studio Code - 快捷方式.lnk",
                "Visual Studio Code",
            ),
            (r"C:\x\app.v2.EXE", "app.v2"),
            (r"C:\x\报告.docx", "报告.docx"),
            (r"C:\x\我的.文件夹", "我的.文件夹"),
            (r"D:\", r"D:\"),
        ] {
            assert_eq!(name_of(Path::new(path)), name);
        }
    }
}
