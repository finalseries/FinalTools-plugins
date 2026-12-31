//! What the person set and what is on the ring, in a file of the plug-in's own folder.

use std::io;
use std::path::{Path, PathBuf};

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
    pub keys: String,
    /// Whether the person said so. Until then it is one that no other program has.
    pub is_chosen: bool,
    /// In a program that has the whole screen too.
    pub full: bool,
    /// Whether the ring opens for files that are dragged.
    pub files: bool,
    /// By their places.
    pub items: [Option<Item>; WAYS.len()],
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
            keys: crate::keys::FIRST.into(),
            is_chosen: false,
            full: false,
            files: true,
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
    pub now: Settings,
}

impl Store {
    pub fn open(folder: &Path) -> Store {
        let read = std::fs::read(folder.join(NAME)).ok();
        let now = read.and_then(|text| serde_json::from_slice(&text).ok());
        Store {
            folder: folder.into(),
            now: now.unwrap_or_default(),
        }
    }

    /// Both what counts and what is in the file, or neither.
    pub fn change(&mut self, now: Settings) -> Result<(), String> {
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
        let number = now.items.iter().flatten().map(|i| i.number).max();
        let mut number = number.map_or(0, |n| n.wrapping_add(1));
        let copy = is_shortcut(path).then(|| {
            let kept = self.folder.join(KEPT);
            let end = path.extension().unwrap_or_default().to_string_lossy();
            let to = |n: u32| kept.join(format!("{n}.{end}"));
            // One that could not be taken away is not another's.
            while to(number).exists() {
                number += 1;
            }
            let done =
                std::fs::create_dir_all(&kept).and_then(|()| std::fs::copy(path, to(number)));
            done.ok().map(|_| format!("{number}.{end}"))
        });
        now.items[place] = Some(Item {
            number,
            name: named(name),
            path: path.into(),
            copy: copy.flatten(),
        });
        self.change(now)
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
        let is_there = item.path.to_string_lossy().starts_with(APPS) || item.path.exists();
        match &item.copy {
            Some(copy) if !is_there => self.folder.join(KEPT).join(copy),
            _ => item.path.clone(),
        }
    }
}

pub fn is_shortcut(path: &Path) -> bool {
    let end = path.extension().unwrap_or_default();
    ["lnk", "url"].iter().any(|e| end.eq_ignore_ascii_case(e))
}

/// One line, and not too long.
fn named(name: &str) -> String {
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
        store.remove(item.number).unwrap();
        assert!(!copy.exists() && store.now.items[1].is_none());
        // What is free is filled first.
        for n in 0..7 {
            store.add("x", &folder.0.join(n.to_string())).unwrap();
        }
        assert_eq!(names(&store)[1], "x");
        let full = store.add("y", &folder.0).unwrap_err();
        assert!(full.contains("最多 8 个"));

        // What cannot be read is as if it was not there.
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
