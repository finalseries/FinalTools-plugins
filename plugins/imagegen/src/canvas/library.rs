//! Every picture the plug-in made that is still in the Downloads folder. Each
//! file says in itself what it was made of, so nothing has to be kept about them: what the person moves away or deletes in
//! Explorer is gone here as well, and what was made before there was a canvas is here.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use lang::{tr, trf};
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

use super::recycle;
use crate::picture::{self, Origin};

/// What a picture was made of stands at its beginning. It is mostly this short, and never longer than that.
const HEAD: u64 = 64 << 10;
const LONG_HEAD: u64 = 2 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    pub origin: Origin,
    pub size: (u32, u32),
    /// When it was made, in seconds since 1970.
    pub time: u64,
}

/// A file as it was when it was looked into. One that is no picture of ours is known as well.
type Known = (SystemTime, u64, Option<Item>);

#[derive(Debug, Default)]
pub struct Library {
    known: HashMap<PathBuf, Known>,
}

impl Library {
    /// The newest first. Only files that are new or changed since the last time are looked into.
    pub fn read(&mut self, folder: &Path) -> io::Result<Vec<Item>> {
        let mut known = HashMap::new();
        for entry in fs::read_dir(folder)?.flatten() {
            let path = entry.path();
            let end = path.extension().and_then(|e| e.to_str());
            let ours = ["png", "jpg", "jpeg"];
            if !end.is_some_and(|e| ours.iter().any(|o| e.eq_ignore_ascii_case(o))) {
                continue;
            }
            // What is only in the cloud is not fetched for this: that is not a plain file, or its size says so.
            let Ok(about) = entry.metadata() else {
                continue;
            };
            if !about.is_file() || away(&about) {
                continue;
            }
            let time = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let one = match self.known.remove(&path) {
                Some(one) if (one.0, one.1) == (time, about.len()) => one,
                _ => (time, about.len(), look(&path, time)),
            };
            known.insert(path, one);
        }
        self.known = known;
        let mut all: Vec<Item> = self.known.values().filter_map(|k| k.2.clone()).collect();
        all.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| b.path.cmp(&a.path)));
        Ok(all)
    }
}

/// Reading it would fetch it from the cloud.
fn away(about: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    const OFFLINE: u32 = 0x1000;
    about.file_attributes() & (RECALL_ON_DATA_ACCESS | OFFLINE) != 0
}

fn look(path: &Path, time: SystemTime) -> Option<Item> {
    let head = |most: u64| {
        let mut bytes = Vec::new();
        let file = File::open(path).ok()?;
        file.take(most).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    };
    let mut bytes = head(HEAD)?;
    let mut origin = picture::origin(&bytes);
    if origin.is_none() && picture::mentions_origin(&bytes) {
        bytes = head(LONG_HEAD)?;
        origin = picture::origin(&bytes);
    }
    let origin = origin?;
    let written = time.duration_since(SystemTime::UNIX_EPOCH);
    Some(Item {
        path: path.into(),
        size: picture::size(&bytes)?,
        time: origin
            .created
            .unwrap_or_else(|| written.map_or(0, |t| t.as_secs())),
        origin,
    })
}

/// How far the person's clock is from the world's, in seconds.
pub fn offset() -> i64 {
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: it is written into what is given, which is of its size.
    let now = unsafe { GetTimeZoneInformation(&mut zone) };
    let summer = match now {
        1 => zone.StandardBias,
        2 => zone.DaylightBias,
        _ => 0,
    };
    -60 * i64::from(zone.Bias + summer)
}

/// The day of a time as the person says it. Both times are the person's own.
pub fn day(time: u64, now: u64) -> String {
    const DAY: u64 = 86_400;
    match (now / DAY).checked_sub(time / DAY) {
        Some(0) => return tr!("今天", "Today").into(),
        Some(1) => return tr!("昨天", "Yesterday").into(),
        _ => {}
    }
    let (year, month, day) = crate::name::date(time);
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let named = MONTHS[month as usize - 1];
    if year == crate::name::date(now).0 {
        trf!("{month}月{day}日", "{named} {day}")
    } else {
        trf!("{year}年{month}月{day}日", "{named} {day}, {year}")
    }
}

/// A file in the recycle bin: where it was, and where it is now.
pub type Gone = (PathBuf, PathBuf);

/// Puts them in the recycle bin. Gives those that are there now, and how many are not.
pub fn delete(files: Vec<PathBuf>) -> (Vec<Gone>, usize) {
    let all = files.len();
    let gone: Vec<Gone> = files
        .into_iter()
        .filter_map(|file| Some((file.clone(), recycle::recycle(&file)?)))
        .collect();
    let left = all - gone.len();
    (gone, left)
}

/// Takes them out of the recycle bin again. Gives how many could not be.
pub fn put_back(gone: Vec<Gone>) -> usize {
    let back = |(was, now): &Gone| !was.exists() && fs::rename(now, was).is_ok();
    gone.iter().filter(|g| !back(g)).count()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::canvas::book::tests::png;
    use crate::wallet::tests::Folder;

    pub fn made(folder: &Path, name: &str, prompt: &str, created: Option<u64>) -> PathBuf {
        let origin = Origin {
            prompt: prompt.into(),
            model: "m".into(),
            size: "auto".into(),
            quality: "low".into(),
            created,
        };
        let path = folder.join(name);
        fs::write(&path, picture::with_origin(png(30, 20, [9; 3]), &origin)).unwrap();
        path
    }

    #[test]
    fn what_was_made_is_there_and_nothing_else() {
        let folder = Folder::new();
        let mut library = Library::default();
        fs::write(folder.0.join("holiday.png"), png(4, 4, [1; 3])).unwrap();
        fs::write(folder.0.join("broken.PNG"), b"no picture").unwrap();
        fs::write(folder.0.join("words.txt"), b"words").unwrap();
        fs::create_dir(folder.0.join("folder.png")).unwrap();
        made(&folder.0, "old.png", "旧的", Some(100));
        // Whatever it is called now, and however much was written.
        let long = "长".repeat(60_000);
        made(&folder.0, "renamed.PNG", &long, Some(200));
        let all = library.read(&folder.0).unwrap();
        let prompts: Vec<_> = all.iter().map(|i| i.origin.prompt.as_str()).collect();
        assert_eq!(prompts, [long.as_str(), "旧的"]);
        assert_eq!((all[1].size, all[1].time), ((30, 20), 100));

        // Changed, new, and gone.
        made(&folder.0, "old.png", "换了一张新的", Some(300));
        let new = made(&folder.0, "new.png", "没写时间", None);
        fs::remove_file(folder.0.join("renamed.PNG")).unwrap();
        let all = library.read(&folder.0).unwrap();
        assert_eq!((all.len(), &all[0].path), (2, &new), "it was written now");
        assert_eq!(all[1].origin.prompt, "换了一张新的");
        assert!(library.read(&folder.0.join("none")).is_err());
    }

    #[test]
    fn what_is_deleted_can_be_had_back() {
        let folder = Folder::new();
        let one = made(&folder.0, "one.png", "一", Some(1));
        let bytes = fs::read(&one).unwrap();
        let (gone, left) = delete(vec![one.clone(), folder.0.join("none.png")]);
        assert_eq!((gone.len(), left, one.exists()), (1, 1, false));
        assert_eq!(put_back(gone.clone()), 0);
        assert_eq!(fs::read(&one).unwrap(), bytes);
        // Nothing that has its name meanwhile is written over.
        assert_eq!(put_back(gone), 1);
    }

    #[test]
    fn days_are_said_as_people_do() {
        // 2026-12-30 01:00.
        let now = 1_798_592_400;
        lang::with(lang::Lang::Zh, || {
            assert_eq!(day(now, now), "今天");
            assert_eq!(day(now - 7_200, now), "昨天");
            assert_eq!(day(now - 8 * 86_400, now), "12月22日");
            assert_eq!(day(now - 370 * 86_400, now), "2025年12月25日");
            assert_eq!(day(now + 90_000, now), "12月31日", "a clock that is wrong");
        });
        lang::with(lang::Lang::En, || {
            assert_eq!(
                [day(now, now), day(now - 7_200, now)],
                ["Today", "Yesterday"]
            );
            assert_eq!(day(now - 8 * 86_400, now), "Dec 22");
            assert_eq!(day(now - 370 * 86_400, now), "Dec 25, 2025");
        });
        assert!(offset().abs() <= 15 * 3_600);
    }
}
