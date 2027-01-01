//! What the person set, in a file of the plug-in's own folder. It is never emptied without a word: one that cannot be
//! understood is put aside under another name, and one that cannot be read is not written over.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lang::{tr, trf};
use preview_window::desk::Likings;
use serde::{Deserialize, Serialize};

use crate::panel;

const NAME: &str = "settings.json";
const VERSION: u32 = 1;
/// A longer file is none of this plug-in's.
const LONGEST: u64 = 1 << 20;
/// Another program may have it for a moment: a search, a backup.
const TRIES: u32 = 5;
const BETWEEN: Duration = Duration::from_millis(60);

/// Characters of an extension, and extensions, at most.
const LONG: usize = 32;
const MANY: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Settings {
    /// Whether Space does anything.
    pub on: bool,
    /// Whether a Space that is held shows the preview only so long.
    pub hold: bool,
    /// Whether the preview goes when the person goes elsewhere.
    pub leave: bool,
    /// Extensions of files that are not shown: lower case, without the dot.
    pub skip: Vec<String>,
    /// What was liked last of each format.
    pub likings: Likings,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            on: true,
            hold: true,
            leave: false,
            skip: Vec::new(),
            likings: Likings::new(),
        }
    }
}

/// Why something is not set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    Empty,
    Long,
    Forbidden(char),
    Dot,
    /// This one is in the list.
    There(String),
    Full,
    /// The file could not be read before, and can be now.
    Back,
    Unread,
    /// For this reason of Windows'.
    Unsaved(i32),
    Large,
}

impl Refused {
    pub fn text(&self) -> String {
        let text = match self {
            Refused::Empty => tr!(
                "请输入扩展名，例如 mp4",
                "Enter a file extension, such as mp4"
            ),
            Refused::Long => {
                return trf!(
                    "扩展名最多 {LONG} 个字符",
                    "File extensions can be up to {LONG} characters"
                )
            }
            Refused::Forbidden(c) if c.is_control() => tr!(
                "扩展名里有看不见的字符",
                "The file extension has a character that can’t be seen"
            ),
            Refused::Forbidden(bad) => {
                return trf!(
                    "扩展名里不能有 {bad}",
                    "File extensions can’t contain {bad}"
                )
            }
            Refused::Dot => tr!(
                "只写最后一个点后面的部分，例如 gz",
                "Enter only the part after the last period, such as gz"
            ),
            Refused::There(name) => {
                return trf!("{name} 已经在清单里", "{name} is already in the list")
            }
            Refused::Full => {
                return trf!(
                    "最多 {MANY} 项，请先移除不需要的",
                    "The list can have up to {MANY} types. Remove one first"
                )
            }
            Refused::Back => tr!("设置文件可以读取了，已恢复原来的设置，请再改一次", "The settings file can be read again, and your settings are back. Make the change again"),
            Refused::Unread => tr!(
                "设置文件打不开，没有保存。请稍后再试",
                "Couldn’t open the settings file, so nothing was saved. Try again later"
            ),
            Refused::Unsaved(code) => {
                return trf!(
                    "设置没有保存（错误 {code}）",
                    "The settings weren’t saved (error {code})"
                )
            }
            Refused::Large => tr!(
                "设置太多，没有保存",
                "There are too many settings, so they weren’t saved"
            ),
        };
        text.into()
    }
}

impl Settings {
    /// By the id of what it is switched with.
    pub fn switch(&mut self, id: &str, on: bool) -> Result<(), Refused> {
        match id {
            panel::ON => self.on = on,
            panel::HOLD => self.hold = on,
            panel::LEAVE => self.leave = on,
            _ => {}
        }
        Ok(())
    }

    /// `written` is as the person wrote it. Says why not, if so.
    pub fn add(&mut self, written: &str) -> Result<(), Refused> {
        let name = written.trim();
        let name = name.strip_prefix('.').unwrap_or(name).trim();
        let name = name.to_lowercase();
        let forbidden = |c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c);
        if name.is_empty() {
            return Err(Refused::Empty);
        }
        if name.chars().count() > LONG {
            return Err(Refused::Long);
        }
        if let Some(bad) = name.chars().find(|&c| forbidden(c)) {
            return Err(Refused::Forbidden(bad));
        }
        // What is before it would never be looked at.
        if name.contains('.') {
            return Err(Refused::Dot);
        }
        if self.skip.contains(&name) {
            return Err(Refused::There(name));
        }
        if self.skip.len() >= MANY {
            return Err(Refused::Full);
        }
        self.skip.push(name);
        Ok(())
    }
}

/// As it is in the file.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    version: u32,
    enabled: bool,
    hold: bool,
    /// Not in a file of an earlier version.
    #[serde(default)]
    leave: bool,
    skip: Vec<String>,
    #[serde(default)]
    likings: Likings,
    /// The name of the file with what was damaged, until the person has seen that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    damaged: Option<String>,
}

/// What there is to say about the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Trouble {
    /// It is there and cannot be read now.
    Unread,
    /// It was damaged, and is kept under this name.
    Damaged(String),
}

pub(crate) struct Store {
    file: PathBuf,
    now: Settings,
    damaged: Option<String>,
    /// What is in the file is known, so it may be written over.
    known: bool,
}

impl Store {
    pub fn open(folder: &Path) -> Store {
        let mut store = Store {
            file: folder.join(NAME),
            now: Settings::default(),
            damaged: None,
            known: false,
        };
        store.look();
        store
    }

    pub fn now(&self) -> &Settings {
        &self.now
    }

    pub fn trouble(&self) -> Option<Trouble> {
        if !self.known {
            return Some(Trouble::Unread);
        }
        self.damaged.clone().map(Trouble::Damaged)
    }

    /// Reads the file, if that did not work so far.
    pub fn look(&mut self) {
        if self.known {
            return;
        }
        let found = match read(&self.file) {
            Ok(None) => Some((Settings::default(), None)),
            Ok(Some(text)) => understand(&text).or_else(|| self.put_aside()),
            Err(_) => None,
        };
        if let Some((now, damaged)) = found {
            (self.now, self.damaged, self.known) = (now, damaged, true);
        }
    }

    fn put_aside(&self) -> Option<(Settings, Option<String>)> {
        let time = SystemTime::now().duration_since(UNIX_EPOCH);
        let time = time.map_or(0, |t| t.as_secs());
        let names = (0..100).map(|n| match n {
            0 => format!("settings.damaged-{time}.json"),
            n => format!("settings.damaged-{time}-{n}.json"),
        });
        for name in names {
            let to = self.file.with_file_name(&name);
            // Nothing is written over; nobody else makes files here.
            if to.symlink_metadata().is_ok() {
                continue;
            }
            std::fs::rename(&self.file, &to).ok()?;
            let (now, damaged) = (Settings::default(), Some(name));
            // So that it is told also if this process ends before anybody asks. Without that it is as it was, for the next
            // time; and if not even that can be, it is told now at least.
            let written = write(&self.file, &now, damaged.as_ref());
            if written.is_err() && std::fs::rename(&to, &self.file).is_ok() {
                return None;
            }
            return Some((now, damaged));
        }
        None
    }

    /// Changes what is set and keeps it, both or neither. Says why not, if so.
    pub fn change(
        &mut self,
        how: impl FnOnce(&mut Settings) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        self.keep(how, self.damaged.clone())
    }

    /// The person has seen that the file was damaged.
    pub fn seen(&mut self) -> Result<(), Refused> {
        self.keep(|_| Ok(()), None)
    }

    fn keep(
        &mut self,
        how: impl FnOnce(&mut Settings) -> Result<(), Refused>,
        damaged: Option<String>,
    ) -> Result<(), Refused> {
        if !self.known {
            self.look();
            // Also when it can be read now: what the person saw was not what is in it.
            return Err(if self.known {
                Refused::Back
            } else {
                Refused::Unread
            });
        }
        let mut new = self.now.clone();
        how(&mut new)?;
        write(&self.file, &new, damaged.as_ref()).map_err(|e| match e.raw_os_error() {
            Some(code) => Refused::Unsaved(code),
            None => Refused::Large,
        })?;
        (self.now, self.damaged) = (new, damaged);
        Ok(())
    }
}

/// None if there is none.
fn read(file: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut tries = 1;
    loop {
        let mut text = Vec::new();
        let read = File::open(file).and_then(|f| f.take(LONGEST + 1).read_to_end(&mut text));
        match read {
            Ok(_) => return Ok(Some(text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) if tries == TRIES => return Err(e),
            Err(_) => tries += 1,
        }
        std::thread::sleep(BETWEEN);
    }
}

fn understand(text: &[u8]) -> Option<(Settings, Option<String>)> {
    // Not all of it was read.
    if text.len() as u64 > LONGEST {
        return None;
    }
    let written: Written = serde_json::from_slice(text).ok()?;
    let mut settings = Settings {
        on: written.enabled,
        hold: written.hold,
        leave: written.leave,
        skip: Vec::new(),
        likings: written.likings,
    };
    for skip in &written.skip {
        settings.add(skip).ok()?;
    }
    (written.version == VERSION).then_some((settings, written.damaged))
}

/// All of it or nothing: the file is another one with the whole of it from one moment to the next.
fn write(file: &Path, settings: &Settings, damaged: Option<&String>) -> io::Result<()> {
    let written = Written {
        version: VERSION,
        enabled: settings.on,
        hold: settings.hold,
        leave: settings.leave,
        skip: settings.skip.clone(),
        likings: settings.likings.clone(),
        damaged: damaged.cloned(),
    };
    let text = serde_json::to_vec_pretty(&written)?;
    if text.len() as u64 > LONGEST {
        // It could not be read again.
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let new = file.with_extension("json.new");
    let done = File::create(&new)
        .and_then(|mut f| f.write_all(&text).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&new, file));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    /// A folder of the test's own, removed with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Folder {
            Folder(crate::folder::create("settings"))
        }

        fn with(text: &str) -> Folder {
            let folder = Folder::new();
            std::fs::write(folder.file(), text).unwrap();
            folder
        }

        fn file(&self) -> PathBuf {
            self.0.join(NAME)
        }

        fn names(&self) -> Vec<String> {
            let all = std::fs::read_dir(&self.0).unwrap();
            let mut all: Vec<_> = all
                .map(|f| f.unwrap().file_name().into_string().unwrap())
                .collect();
            all.sort();
            all
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_is_set_is_there_the_next_time() {
        let folder = Folder::new();
        let mut store = Store::open(&folder.0);
        assert_eq!((store.now(), store.trouble()), (&Settings::default(), None));
        assert!(folder.names().is_empty(), "nothing was set");
        store
            .change(|s| {
                (s.on, s.hold, s.leave) = (false, false, true);
                s.likings.insert("text.wrap".into(), 0);
                s.add(".MP4")
            })
            .unwrap();
        let again = Store::open(&folder.0);
        assert_eq!(again.now(), store.now());
        assert_eq!(again.now().skip, ["mp4"]);
        assert_eq!(folder.names(), [NAME]);
        let earlier = r#"{"version":1,"enabled":false,"hold":true,"skip":["mp4"]}"#;
        std::fs::write(folder.file(), earlier).unwrap();
        let store = Store::open(&folder.0);
        assert_eq!((store.now().on, store.trouble()), (false, None));
        assert!(!store.now().leave);
    }

    #[test]
    fn a_damaged_file_is_kept_and_told_of_until_it_is_seen() {
        let newer = r#"{"version":2,"enabled":false,"hold":true,"skip":[]}"#;
        let odd = r#"{"version":1,"enabled":true,"hold":true,"skip":["a/b"]}"#;
        for text in ["", "{", "null", "{}", "\0\0\0\0", newer, odd] {
            let folder = Folder::with(text);
            let store = Store::open(&folder.0);
            assert_eq!(store.now(), &Settings::default(), "{text}");
            let Some(Trouble::Damaged(name)) = store.trouble() else {
                panic!("{text}");
            };
            assert_eq!(std::fs::read_to_string(folder.0.join(&name)).unwrap(), text);

            let mut again = Store::open(&folder.0);
            assert_eq!(again.trouble(), store.trouble(), "not seen yet");
            again.change(|s| s.add("mp4")).unwrap();
            assert_eq!(again.trouble(), store.trouble());
            again.seen().unwrap();
            let last = Store::open(&folder.0);
            assert_eq!((last.trouble(), last.now()), (None, again.now()));
            assert_eq!(folder.names(), [&name, NAME], "it is kept");
        }
    }

    #[test]
    fn two_damaged_ones_at_a_time_are_both_kept() {
        let folder = Folder::with("one");
        Store::open(&folder.0);
        std::fs::write(folder.file(), "two").unwrap();
        Store::open(&folder.0);
        assert_eq!(folder.names().len(), 3);
    }

    #[test]
    fn one_that_cannot_be_read_is_not_written_over() {
        let text = r#"{"version":1,"enabled":false,"hold":true,"skip":["mp4"]}"#;
        let folder = Folder::with(text);
        let mut options = File::options();
        let held = options
            .read(true)
            .share_mode(0)
            .open(folder.file())
            .unwrap();
        let mut store = Store::open(&folder.0);
        assert_eq!(store.now(), &Settings::default());
        assert_eq!(store.trouble(), Some(Trouble::Unread));
        assert!(store.change(|s| s.add("zip")).is_err());
        drop(held);
        assert_eq!(std::fs::read_to_string(folder.file()).unwrap(), text);
        store.look();
        assert_eq!((store.now().on, store.trouble()), (false, None));
        store.change(|s| s.add("zip")).unwrap();
        assert_eq!(store.now().skip, ["mp4", "zip"]);
    }

    #[test]
    fn what_cannot_be_kept_is_not_set() {
        let folder = Folder::new();
        let mut store = Store::open(&folder.0);
        // In the place of the new file.
        std::fs::create_dir(folder.0.join("settings.json.new")).unwrap();
        let said = store.change(|s| s.add("zip"));
        assert!(said.is_err(), "{said:?}");
        assert_eq!(store.now(), &Settings::default());
    }

    #[test]
    fn a_damaged_one_that_cannot_be_told_of_later_stays_where_it_is() {
        let folder = Folder::with("{");
        std::fs::create_dir(folder.0.join("settings.json.new")).unwrap();
        let mut store = Store::open(&folder.0);
        assert_eq!(store.trouble(), Some(Trouble::Unread));
        assert_eq!(std::fs::read_to_string(folder.file()).unwrap(), "{");
        assert!(store.change(|s| s.add("zip")).is_err());
        std::fs::remove_dir(folder.0.join("settings.json.new")).unwrap();
        store.look();
        assert!(matches!(store.trouble(), Some(Trouble::Damaged(_))));
    }

    #[test]
    fn one_that_is_too_long_is_neither_taken_for_whole_nor_written() {
        let text = r#"{"version":1,"enabled":false,"hold":true,"skip":["mp4"]}"#;
        let long = format!("{text}{}more", " ".repeat(LONGEST as usize));
        let folder = Folder::with(&long);
        let store = Store::open(&folder.0);
        assert!(matches!(store.trouble(), Some(Trouble::Damaged(_))));
        assert_eq!(folder.names().len(), 2, "the whole of it is kept");

        // As it is written here it is longer than it was.
        let likings: Vec<_> = (0..90_000).map(|n| format!("\"{n:06}\":1")).collect();
        let text = format!(
            "{},\"likings\":{{{}}}}}",
            &text[..text.len() - 1],
            likings.join(",")
        );
        assert!(text.len() < LONGEST as usize);
        let folder = Folder::with(&text);
        let mut store = Store::open(&folder.0);
        assert_eq!((store.trouble(), store.now().on), (None, false));
        assert!(store.change(|s| s.add("zip")).is_err());
        assert_eq!(store.now().skip, ["mp4"]);
        assert_eq!(std::fs::read_to_string(folder.file()).unwrap(), text);
    }

    #[test]
    fn an_extension_is_taken_or_the_reason_is_told() {
        let mut settings = Settings::default();
        for (written, kept) in [
            ("MP4", "mp4"),
            (".zip", "zip"),
            (" .Ä ", "ä"),
            (". mp3", "mp3"),
            ("c++", "c++"),
        ] {
            settings.add(written).unwrap();
            assert_eq!(settings.skip.last().unwrap(), kept);
        }
        let long = "长".repeat(LONG + 1);
        for refused in [
            "", " ", ".", ". ", "zip", ".ZIP", ". mp4", "a/b", "a\tb", "..gz", "tar.gz", &long,
        ] {
            let before = settings.clone();
            assert!(settings.add(refused).is_err(), "{refused:?}");
            assert_eq!(settings, before);
        }
        settings.add(&long[3..]).unwrap();
        for n in settings.skip.len()..MANY {
            settings.add(&format!("x{n}")).unwrap();
        }
        assert_eq!(settings.skip.len(), 200);
        assert!(settings.add("one-more").unwrap_err().text().contains("200"));
    }

    #[test]
    fn why_something_is_not_set_is_said_in_english_too() {
        lang::with(lang::Lang::En, || {
            for refused in [
                Refused::Empty,
                Refused::Long,
                Refused::Forbidden('*'),
                Refused::Forbidden('\u{7}'),
                Refused::Dot,
                Refused::There("mp4".into()),
                Refused::Full,
                Refused::Back,
                Refused::Unread,
                Refused::Unsaved(5),
                Refused::Large,
            ] {
                assert!(!lang::has_chinese(&refused.text()), "{refused:?}");
            }
        });
    }
}
