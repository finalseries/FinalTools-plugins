//! What is to be done, and the file it is kept in.
//!
//! Each has a number of its own that never changes, the time it was changed last, and a mark when it is gone in place of being away:
//! what two computers need to agree on it later. The file is in the plug-in's own folder and not in FinalTools' record, which comes with
//! a panel only, and a reminder is due without one.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::day::{clock, Day, Moment};
use crate::when::{self, Written};

/// Characters of a title.
pub const MAX_TITLE: usize = 200;
/// Longer than this, a text that was brought along is a passage: a day in the middle of it stays there.
const SHORT: usize = 40;
/// What this program reads. One that is higher is a later one's, and left alone.
const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Due::is_none")]
    pub due: Due,
    /// Later than it is due: the person asked to be told again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<Moment>,
    /// The person has seen that it is due.
    #[serde(default, skip_serializing_if = "is_false")]
    pub told: bool,
    /// In Unix milliseconds, as the two after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<u64>,
    pub made: u64,
    pub changed: u64,
    /// It was deleted, and has no title any more.
    #[serde(default, skip_serializing_if = "is_false")]
    pub gone: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The day something is for, its time, and when that ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Due {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<Day>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minute: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u16>,
}

impl Due {
    pub fn is_none(&self) -> bool {
        self.day.is_none()
    }

    pub fn on(day: Day) -> Due {
        Due {
            day: Some(day),
            ..Due::default()
        }
    }

    pub fn moment(&self) -> Option<Moment> {
        let (day, minute) = self.day.zip(self.minute)?;
        Some(Moment { day, minute })
    }

    /// 明天 15:00, 周五 14:00–15:00 or 周五; empty without a day.
    pub fn said(&self, today: Day) -> String {
        let Some(day) = self.day else {
            return String::new();
        };
        match self.hours() {
            hours if hours.is_empty() => day.said(today),
            hours => format!("{} {hours}", day.said(today)),
        }
    }

    pub fn hours(&self) -> String {
        match (self.minute, self.until) {
            (Some(from), Some(to)) => format!("{}–{}", clock(from), clock(to)),
            (Some(at), None) => clock(at),
            _ => String::new(),
        }
    }

    /// What a file may say, made to hold together.
    fn sound(mut self) -> Due {
        let of_a_day = |m: &u16| *m < crate::day::DAY;
        self.minute = self.minute.filter(|m| of_a_day(m) && self.day.is_some());
        let from = self.minute;
        self.until = self
            .until
            .filter(|m| of_a_day(m) && from < Some(*m) && from.is_some());
        self
    }
}

impl From<&Written> for Due {
    fn from(w: &Written) -> Due {
        Due {
            day: Some(w.day),
            minute: w.starts.or(w.minute),
            until: w.starts.and(w.minute),
        }
    }
}

impl Task {
    /// When the person is to be told.
    pub fn rings(&self) -> Option<Moment> {
        let waits = self.is_open() && !self.told;
        self.again.or(self.due.moment()).filter(|_| waits)
    }

    pub fn is_open(&self) -> bool {
        !self.gone && self.done.is_none()
    }
}

/// What a line says is to be done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub title: String,
    pub due: Due,
    /// It is written to come again and again, and is put down once.
    pub repeats: bool,
}

/// `text` on one line, without what cannot be seen, and no longer than a title may be.
pub fn line(text: &str) -> String {
    let words = text
        .split_whitespace()
        .map(|w| w.replace(char::is_control, ""));
    let line: Vec<_> = words.filter(|w| !w.is_empty()).collect();
    let line = line.join(" ");
    match line.char_indices().nth(MAX_TITLE) {
        None => line,
        Some(_) => line.chars().take(MAX_TITLE - 1).chain(['…']).collect(),
    }
}

impl Draft {
    /// None where there is nothing in it. `brought`: it was written for something else, and only copied here.
    pub fn read(text: &str, now: Moment, brought: bool) -> Option<Draft> {
        let text = line(text);
        if !text.chars().any(char::is_alphanumeric) {
            return None;
        }
        let Some(w) = when::find(&text, now) else {
            let due = Due::default();
            return Some(Draft {
                title: text,
                due,
                repeats: false,
            });
        };
        let rest = when::without(&text, &w).trim().to_owned();
        let edge = w.from == 0 || w.to == text.len();
        // 每周五例会 is what it is called. Without its day a long passage would not read right, and with nothing else the day is the title.
        let stays = w.repeats
            || !rest.chars().any(char::is_alphanumeric)
            || (brought && !edge && text.chars().count() > SHORT);
        Some(Draft {
            due: (&w).into(),
            repeats: w.repeats,
            title: if stays { text } else { rest },
        })
    }

    /// What is put down, in one line under its title; see [`about`].
    pub fn about(&self, now: Moment, remind: bool) -> String {
        about(&self.due, now, remind, self.repeats)
    }
}

/// 明天 15:00 提醒, 周五 or 没有日期. That the person is told of it is said only where that is so: not with that turned off, `remind`, nor
/// of a time that is over.
pub fn about(due: &Due, now: Moment, remind: bool, repeats: bool) -> String {
    let said = due.said(now.day);
    let mut said = match due.moment() {
        _ if said.is_empty() => "没有日期".into(),
        None => said,
        Some(at) if at <= now => format!("{said}，时间已过，不会提醒"),
        Some(_) if remind => format!("{said} 提醒"),
        Some(_) => format!("{said}，提醒已关闭"),
    };
    if repeats {
        said += "，先记这一次，还不会重复";
    }
    said
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Cards come up when something is due.
    pub remind: bool,
    /// And with a sound.
    pub sound: bool,
    /// What was selected or copied can be put down from FinalTools' list.
    pub offer: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            remind: true,
            sound: true,
            offer: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    version: u32,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub tasks: Vec<Task>,
}

/// The moment something is done: on the wall, and in Unix milliseconds.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub wall: Moment,
    pub unix: u64,
}

/// The open ones as they are shown.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sorted<'a> {
    pub today: Vec<&'a Task>,
    /// Of a day before.
    pub late: Vec<&'a Task>,
    pub later: Vec<&'a Task>,
    /// Without a day.
    pub some: Vec<&'a Task>,
}

impl Book {
    pub fn find(&self, id: &str) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id && !t.gone)
    }

    /// One that is already over when it is put down is not told of.
    pub fn add(&mut self, id: String, draft: &Draft, now: Now) {
        self.tasks.push(Task {
            id,
            title: draft.title.clone(),
            due: draft.due,
            again: None,
            told: draft.due.moment().is_some_and(|m| m <= now.wall),
            done: None,
            made: now.unix,
            changed: now.unix,
            gone: false,
        });
    }

    /// Changes one that is there. How it was before.
    pub fn change(&mut self, id: &str, now: Now, how: impl FnOnce(&mut Task)) -> Option<Task> {
        let task = self.tasks.iter_mut().find(|t| t.id == id && !t.gone)?;
        let before = task.clone();
        how(task);
        task.changed = now.unix;
        Some(before)
    }

    pub fn set_due(&mut self, id: &str, due: Due, now: Now) -> Option<Task> {
        self.change(id, now, |t| {
            if t.due != due {
                t.due = due;
                t.again = None;
                t.told = due.moment().is_some_and(|m| m <= now.wall);
            }
        })
    }

    /// What is left of it is its number and the mark.
    pub fn remove(&mut self, id: &str, now: Now) -> Option<Task> {
        self.change(id, now, |t| {
            *t = Task {
                title: String::new(),
                due: Due::default(),
                again: None,
                told: false,
                done: None,
                gone: true,
                ..t.clone()
            }
        })
    }

    /// Back to how it was.
    pub fn restore(&mut self, before: Task, now: Now) {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == before.id) {
            *task = Task {
                changed: now.unix,
                ..before
            };
        }
    }

    pub fn sorted(&self, today: Day) -> Sorted<'_> {
        let mut all = Sorted::default();
        for task in self.tasks.iter().filter(|t| t.is_open()) {
            match task.due.day {
                None => all.some.push(task),
                Some(day) if day == today => all.today.push(task),
                Some(day) if day < today => all.late.push(task),
                Some(_) => all.later.push(task),
            }
        }
        // Of one day those without a time come last.
        let by_time = |t: &&Task| (t.due.day, t.due.minute.unwrap_or(u16::MAX), t.made);
        for part in [&mut all.today, &mut all.late, &mut all.later] {
            part.sort_by_key(by_time);
        }
        all.some.sort_by_key(|t| std::cmp::Reverse(t.made));
        all
    }

    /// Those that are done, the last first.
    pub fn done(&self) -> Vec<&Task> {
        let mut done: Vec<_> = self
            .tasks
            .iter()
            .filter(|t| !t.gone && t.done.is_some())
            .collect();
        done.sort_by_key(|t| std::cmp::Reverse(t.done));
        done
    }

    /// Those the person is to be told of now, the longest due first, and when the next one is.
    pub fn due(&self, now: Moment) -> (Vec<&Task>, Option<Moment>) {
        if !self.settings.remind {
            return (vec![], None);
        }
        let of = |t| Task::rings(t).map(|at| (at, t));
        let (mut due, later): (Vec<_>, Vec<_>) = self
            .tasks
            .iter()
            .filter_map(of)
            .partition(|(at, _)| *at <= now);
        due.sort_by_key(|(at, t)| (*at, t.made));
        let next = later.iter().map(|(at, _)| *at).min();
        (due.into_iter().map(|(_, t)| t).collect(), next)
    }
}

/// Why what is there is not read, and nothing may be written over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// It is a later version's.
    Newer,
    /// Something holds it, or the disk does not give it.
    Locked,
}

pub struct Store(PathBuf);

const FILE: &str = "todo.json";

impl Store {
    pub fn new(folder: &Path) -> Store {
        Store(folder.join(FILE))
    }

    /// What is kept, and whether there was something that is no such file: it is put aside then, under another name, and not lost.
    pub fn load(&self) -> Result<(Book, bool), Trouble> {
        let kept = match std::fs::read(&self.0) {
            Ok(kept) => kept,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Book::default(), false))
            }
            Err(_) => return Err(Trouble::Locked),
        };
        #[derive(Deserialize)]
        struct Head {
            version: u32,
        }
        let head = serde_json::from_slice::<Head>(&kept);
        if head.is_ok_and(|h| h.version > VERSION) {
            return Err(Trouble::Newer);
        }
        // Two of one number cannot be told apart: what is meant for one would be done to the other.
        let apart = |book: &Book| {
            let mut seen = std::collections::HashSet::new();
            book.tasks.iter().all(|t| seen.insert(t.id.clone()))
        };
        if let Some(mut book) = serde_json::from_slice::<Book>(&kept).ok().filter(apart) {
            for task in &mut book.tasks {
                task.due = task.due.sound();
                task.again = task.again.filter(|m| m.minute < crate::day::DAY);
            }
            return Ok((book, false));
        }
        let aside = |n: u32| self.0.with_file_name(format!("todo.broken-{n}.json"));
        let free = (1..1000).map(aside).find(|to| !to.exists());
        let moved = free.is_some_and(|to| std::fs::rename(&self.0, to).is_ok());
        match moved {
            true => Ok((Book::default(), true)),
            false => Err(Trouble::Locked),
        }
    }

    /// All of it or nothing, also when the power goes.
    pub fn save(&self, book: &Book) -> std::io::Result<()> {
        let book = Book {
            version: VERSION,
            ..book.clone()
        };
        let text = serde_json::to_vec_pretty(&book)?;
        let new = self.0.with_extension("json.new");
        let mut file = std::fs::File::create(&new)?;
        file.write_all(&text)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(new, &self.0)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn day(text: &str) -> Day {
        Day::try_from(text.to_owned()).unwrap()
    }

    /// Tuesday 8 December 2026 at that time.
    pub fn at(hour: u16, minute: u16) -> Now {
        let minute = hour * 60 + minute;
        Now {
            wall: Moment {
                day: day("2026-12-08"),
                minute,
            },
            unix: 1_000_000 + u64::from(minute),
        }
    }

    fn read(text: &str) -> (String, String) {
        let draft = Draft::read(text, at(10, 0).wall, false).unwrap();
        (draft.about(at(10, 0).wall, true), draft.title)
    }

    fn book(all: &[&str]) -> Book {
        let mut book = Book::default();
        for (n, text) in all.iter().enumerate() {
            let now = Now {
                unix: n as u64,
                ..at(10, 0)
            };
            let draft = Draft::read(text, now.wall, false).unwrap();
            book.add(format!("t{n}"), &draft, now);
        }
        book
    }

    fn titles(of: &[&Task]) -> Vec<String> {
        of.iter().map(|t| t.title.clone()).collect()
    }

    #[test]
    fn a_line_is_what_and_when() {
        let said = |text: &str, about: &str, title: &str| {
            assert_eq!(read(text), (about.into(), title.into()), "{text}");
        };
        said(
            "明天下午3点 给小王回电话",
            "明天 15:00 提醒",
            "给小王回电话",
        );
        said("买牛奶", "没有日期", "买牛奶");
        said("周五交报告", "周五", "交报告");
        // It is told of when it begins.
        said("明天14:00-15:00 开会", "明天 14:00–15:00 提醒", "开会");
        said("明天下午3点", "明天 15:00 提醒", "明天下午3点");
        said(
            "每周五下午3点例会",
            "周五 15:00 提醒，先记这一次，还不会重复",
            "每周五下午3点例会",
        );
        said(" 买\t牛奶\n和\u{7}鸡蛋 ", "没有日期", "买 牛奶 和鸡蛋");
        for none in ["", "  ", "。。", "-"] {
            assert_eq!(Draft::read(none, at(10, 0).wall, false), None);
        }
        let long = "很".repeat(300);
        let title = read(&long).1;
        assert!(title.chars().count() == MAX_TITLE && title.ends_with('…'));
    }

    #[test]
    fn a_passage_that_was_copied_stays_whole() {
        let passage = "各位同事：请大家明天下午3点到三楼会议室开会，讨论下个季度的安排，记得提前看一遍资料，谢谢大家的配合。";
        let draft = |brought| Draft::read(passage, at(10, 0).wall, brought).unwrap();
        assert_eq!(draft(true).title, passage);
        assert_eq!(draft(true).due, draft(false).due);
        assert_eq!(draft(true).due.minute, Some(15 * 60));
        assert!(!draft(false).title.contains("明天"));
        let short = Draft::read("请明天下午3点来开会", at(10, 0).wall, true).unwrap();
        assert_eq!(short.title, "请来开会");
    }

    #[test]
    fn they_stand_by_day_and_time() {
        let mut b = book(&[
            "今天 买菜",
            "今天18:00 做饭",
            "今天12:30 吃饭",
            "后天 体检",
            "明天 取件",
            "学琴",
            "写信",
        ]);
        let monday = Due::on(day("2026-12-07"));
        b.add(
            "late".into(),
            &Draft {
                title: "还书".into(),
                due: monday,
                repeats: false,
            },
            at(10, 0),
        );
        let s = b.sorted(day("2026-12-08"));
        assert_eq!(titles(&s.today), ["吃饭", "做饭", "买菜"]);
        assert_eq!(titles(&s.late), ["还书"]);
        assert_eq!(titles(&s.later), ["取件", "体检"]);
        assert_eq!(titles(&s.some), ["写信", "学琴"]);
        // The next day all of it is where it is then.
        let s = b.sorted(day("2026-12-09"));
        assert_eq!((s.today.len(), s.late.len()), (1, 4));
    }

    #[test]
    fn it_is_told_of_once_it_is_due_and_not_when_it_is_put_down_late() {
        let mut b = book(&[
            "今天早上9点打卡",
            "今天10:30 开会",
            "今天11:00 回电话",
            "今天 买菜",
        ]);
        let due = |b: &Book, h, m| {
            let (due, next) = b.due(at(h, m).wall);
            (titles(&due), next.map(|n| n.minute))
        };
        assert_eq!(due(&b, 10, 0), (vec![], Some(630)));
        assert_eq!(due(&b, 10, 30), (vec!["开会".into()], Some(660)));
        // However much later it is looked at, both are there, the first one first.
        let all = vec!["开会".to_owned(), "回电话".into()];
        assert_eq!(due(&b, 23, 0), (all, None));
        b.change("t1", at(10, 30), |t| t.told = true);
        b.change("t2", at(11, 0), |t| t.again = Some(at(11, 10).wall));
        assert_eq!(due(&b, 11, 0), (vec![], Some(670)));
        assert_eq!(due(&b, 11, 10), (vec!["回电话".into()], None));
        b.change("t2", at(11, 10), |t| t.done = Some(1));
        assert_eq!(due(&b, 12, 0), (vec![], None));
        // Another time is told of again.
        let due_at = |h: u16| Due {
            minute: Some(h * 60),
            ..Due::on(day("2026-12-08"))
        };
        b.set_due("t1", due_at(15), at(12, 0));
        assert_eq!(due(&b, 15, 0).0, ["开会"]);
        b.settings.remind = false;
        assert_eq!(due(&b, 15, 0), (vec![], None));
    }

    #[test]
    fn what_is_deleted_leaves_its_number_and_comes_back() {
        let mut b = book(&["明天 取件"]);
        let whole = b.tasks[0].clone();
        let before = b.remove("t0", at(10, 5)).unwrap();
        assert_eq!(before, whole);
        let left = &b.tasks[0];
        assert!(left.gone && left.title.is_empty() && left.due.is_none() && left.id == "t0");
        assert_eq!(left.changed, at(10, 5).unix);
        assert_eq!(b.find("t0"), None);
        assert_eq!(b.change("t0", at(10, 6), |t| t.told = true), None);
        b.restore(before, at(10, 7));
        let back = b.find("t0").unwrap();
        assert_eq!((&back.title, back.changed), (&whole.title, at(10, 7).unix));
    }

    /// A folder of a test's own, gone after it.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new() -> Folder {
            static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let folder = std::env::temp_dir().join(format!("ft-todo-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_is_kept_is_read_as_it_was() {
        let folder = Folder::new();
        let store = Store::new(&folder.0);
        assert_eq!(store.load(), Ok((Book::default(), false)));
        let mut b = book(&["明天14:00-15:00 开会", "买牛奶"]);
        b.settings.sound = false;
        b.change("t1", at(10, 0), |t| t.again = Some(at(11, 0).wall));
        store.save(&b).unwrap();
        b.version = VERSION;
        assert_eq!(store.load(), Ok((b, false)));
        assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 1);
    }

    #[test]
    fn a_file_that_is_not_understood_is_never_written_over() {
        let folder = Folder::new();
        let (store, file) = (Store::new(&folder.0), folder.0.join(FILE));
        std::fs::write(&file, r#"{"version":2,"tasks":"another way"}"#).unwrap();
        assert_eq!(store.load(), Err(Trouble::Newer));
        for n in 1..3 {
            std::fs::write(&file, "{\"version\":1,").unwrap();
            assert_eq!(store.load(), Ok((Book::default(), true)));
            let aside = folder.0.join(format!("todo.broken-{n}.json"));
            assert_eq!(std::fs::read_to_string(aside).unwrap(), "{\"version\":1,");
        }
        assert!(!file.exists());
        // A time that is none, and an end before the start.
        let odd = r#"{"version":1,"tasks":[
            {"id":"a","title":"x","due":{"minute":5},"made":1,"changed":1},
            {"id":"b","title":"x","due":{"day":"2026-12-08","minute":9999},"made":1,"changed":1},
            {"id":"c","title":"x","due":{"day":"2026-12-08","minute":60,"until":5},"made":1,"changed":1}]}"#;
        std::fs::write(&file, odd).unwrap();
        let (b, _) = store.load().unwrap();
        let of = |n: usize| (b.tasks[n].due.minute, b.tasks[n].due.until);
        assert_eq!(
            [of(0), of(1), of(2)],
            [(None, None), (None, None), (Some(60), None)]
        );
        // Told again at a time that is none: it is told when it is due.
        let again = r#"{"version":1,"tasks":[{"id":"a","title":"x","due":{"day":"2026-12-08","minute":60},
            "again":{"day":"2026-12-08","minute":1440},"made":1,"changed":1}]}"#;
        std::fs::write(&file, again).unwrap();
        let (b, _) = store.load().unwrap();
        assert_eq!(b.tasks[0].rings().map(|m| m.minute), Some(60));
        // Two that cannot be told apart.
        let twice = r#"{"version":1,"tasks":[{"id":"a","title":"x","made":1,"changed":1},
            {"id":"a","title":"y","done":2,"made":1,"changed":1}]}"#;
        std::fs::write(&file, twice).unwrap();
        assert_eq!(store.load(), Ok((Book::default(), true)));
        let aside = folder.0.join("todo.broken-3.json");
        assert_eq!(std::fs::read_to_string(aside).unwrap(), twice);
    }
}
