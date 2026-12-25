//! Reads one history, also while its browser runs.
//!
//! A running browser keeps its database locked for itself, so asking SQLite the usual way gives "database is locked". A lock
//! is only about SQLite's own rules, though: the file can be read. Chromium's is told to be `immutable`, which leaves the
//! locks alone and writes nothing. The browser may write in that moment, about every ten seconds; then what was read is read
//! again.
//!
//! Firefox writes new pages to a log beside its database first (`-wal`), which an `immutable` one is read without. So both
//! files are copied to the plug-in's own folder, read there and removed.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::browsers::Engine;
use crate::sqlite::{Database, Failed};

/// A page, with the last time it was visited, in millionths of a second since 1970.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visit {
    pub url: String,
    pub title: String,
    pub time: i64,
    /// How many times it was visited.
    pub count: u32,
}

/// Pages taken from one history, the newest: a bound on the memory, which hardly any history comes to.
const MAX: u32 = 200_000;
/// An address longer than this is a picture or a page written into its own address, and no page to find again.
const MAX_URL: usize = 8_192;
const GIVEN_UP: Failed = Failed(-1);
const TRIES: u32 = 4;
const PAUSE: Duration = Duration::from_millis(40);

/// The pages in `file`, in no order. `own` is a folder for the copy, which is made and removed again. It is given up as soon
/// as nobody `wants` it any more.
pub fn read(
    engine: Engine,
    file: &Path,
    own: &Path,
    wants: &dyn Fn() -> bool,
) -> Result<Vec<Visit>, Failed> {
    steady(|| stamp(file), || once(engine, file, own, wants), wants)
}

/// Looks until nothing was written meanwhile, by the `stamp` before and after. When that never comes, what was read whole at
/// last is better than nothing.
fn steady<S: PartialEq, T>(
    stamp: impl Fn() -> S,
    mut look: impl FnMut() -> Result<T, Failed>,
    wants: &dyn Fn() -> bool,
) -> Result<T, Failed> {
    let mut whole = Err(GIVEN_UP);
    for n in 0..TRIES {
        if n > 0 {
            std::thread::sleep(PAUSE);
        }
        if !wants() {
            return Err(GIVEN_UP);
        }
        let before = stamp();
        match look() {
            Ok(found) if before == stamp() => return Ok(found),
            Ok(found) => whole = Ok(found),
            Err(e) if whole.is_err() => whole = Err(e),
            Err(_) => {}
        }
    }
    whole
}

/// Another one when a file was written to.
fn stamp(file: &Path) -> [Option<(u64, SystemTime)>; 2] {
    [file.to_path_buf(), log_of(file)].map(|f| {
        let about = fs::metadata(f).ok()?;
        Some((about.len(), about.modified().ok()?))
    })
}

fn once(
    engine: Engine,
    file: &Path,
    own: &Path,
    wants: &dyn Fn() -> bool,
) -> Result<Vec<Visit>, Failed> {
    if has_log(file) {
        let copy = Copy::of(file, own, wants).map_err(|_| GIVEN_UP)?;
        // The log is worked in as it is opened, which takes writing. Closed before the copy goes: an open file stays.
        let db = Database::open(&uri(&copy.file, ""), true)?;
        let pages = pages(engine, &db);
        drop(db);
        pages
    } else {
        pages(engine, &Database::open(&uri(file, "?immutable=1"), false)?)
    }
}

/// Whether the database is one with a log (`-wal`), by the byte that says so, and there is something in it.
fn has_log(file: &Path) -> bool {
    let mut head = [0; 20];
    let read = File::open(file).and_then(|mut f| f.read_exact(&mut head));
    let log = fs::metadata(log_of(file)).is_ok_and(|log| log.len() > 0);
    read.is_ok() && head[18] == 2 && log
}

fn log_of(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push("-wal");
    name.into()
}

fn uri(file: &Path, how: &str) -> String {
    let mut uri = String::from("file:///");
    for c in file.to_string_lossy().chars() {
        match c {
            '\\' => uri.push('/'),
            '%' => uri.push_str("%25"),
            '?' => uri.push_str("%3f"),
            '#' => uri.push_str("%23"),
            c => uri.push(c),
        }
    }
    uri + how
}

fn pages(engine: Engine, db: &Database) -> Result<Vec<Visit>, Failed> {
    // Hidden ones are what a page brought along: frames, and the stops on the way to another.
    let sql = match engine {
        Engine::Chromium => {
            "SELECT url, title, last_visit_time, visit_count FROM urls \
             WHERE hidden = 0 AND last_visit_time > 0 ORDER BY last_visit_time DESC"
        }
        Engine::Firefox => {
            "SELECT url, title, last_visit_date, visit_count FROM moz_places \
             WHERE hidden = 0 AND last_visit_date > 0 ORDER BY last_visit_date DESC"
        }
    };
    let mut pages = Vec::new();
    db.each(&format!("{sql} LIMIT {MAX}"), |row| {
        let url = row.text(0);
        if url.len() <= MAX_URL && is_page(&url) {
            pages.push(Visit {
                title: row.text(1),
                time: since_1970(engine, row.number(2)),
                count: row.number(3).try_into().unwrap_or(0),
                url,
            });
        }
    })?;
    Ok(pages)
}

/// What can be opened again: not a browser's own pages, nor an extension's.
fn is_page(url: &str) -> bool {
    ["https://", "http://", "file://"]
        .iter()
        .any(|s| url.starts_with(s))
}

/// Both count millionths of a second, Chromium from 1601 and Firefox from 1970.
fn since_1970(engine: Engine, time: i64) -> i64 {
    match engine {
        Engine::Chromium => time.saturating_sub(11_644_473_600_000_000),
        Engine::Firefox => time,
    }
}

/// A copy of a database with its log, gone when this is.
struct Copy {
    folder: PathBuf,
    file: PathBuf,
}

impl Copy {
    fn of(file: &Path, own: &Path, wants: &dyn Fn() -> bool) -> io::Result<Copy> {
        fs::create_dir_all(own)?;
        let copy = Copy {
            folder: own.into(),
            file: own.join("copy.sqlite"),
        };
        copied(file, &copy.file, wants)?;
        copied(&log_of(file), &log_of(&copy.file), wants)?;
        Ok(copy)
    }
}

/// In pieces, so that a large one does not hold up the end of the process.
fn copied(from: &Path, to: &Path, wants: &dyn Fn() -> bool) -> io::Result<()> {
    let (mut from, mut to) = (File::open(from)?, File::create(to)?);
    let mut piece = vec![0; 1 << 20];
    loop {
        if !wants() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        match from.read(&mut piece)? {
            0 => return Ok(()),
            length => to.write_all(&piece[..length])?,
        }
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    const CHROMIUM: &str =
        "CREATE TABLE urls (url, title, last_visit_time INTEGER, hidden INTEGER DEFAULT 0, visit_count INTEGER DEFAULT 1)";
    const FIREFOX: &str =
        "CREATE TABLE moz_places (url, title, last_visit_date INTEGER, hidden INTEGER DEFAULT 0, visit_count INTEGER DEFAULT 1)";

    fn make(file: &Path, sql: &[&str]) -> Database {
        fs::write(file, b"").unwrap();
        let db = Database::open(&uri(file, ""), true).unwrap();
        for sql in sql {
            db.each(sql, |_| ()).unwrap();
        }
        db
    }

    fn visit(url: &str, title: &str, time: i64, count: u32) -> Visit {
        Visit {
            url: url.into(),
            title: title.into(),
            time,
            count,
        }
    }

    #[test]
    fn a_history_is_read_while_its_browser_has_it_locked() {
        let folder = Folder::new();
        // Everything an address of a file has to say in another way.
        let file = folder.path().join("a #1 100% 历史");
        let db = make(
            &file,
            &[
                CHROMIUM,
                "INSERT INTO urls VALUES ('https://a.b/', '一', 13442574218457473, 0, 7), ('https://frame/', '', 13442574218457473, 1, 1), ('chrome://settings/', '', 13442574218457473, 0, 1), ('https://never/', '', 0, 0, 1), ('https://no.title/', NULL, 11644473600000000, 0, NULL)",
                "PRAGMA locking_mode = EXCLUSIVE",
                "BEGIN EXCLUSIVE",
            ],
        );
        let usual = Database::open(&uri(&file, ""), false).unwrap();
        let locked = usual.each("SELECT * FROM urls", |_| ());
        assert_eq!(locked, Err(Failed(5)), "or this test shows nothing");

        let own = folder.path().join("own");
        let read = read(Engine::Chromium, &file, &own, &|| true).unwrap();
        let pages = [
            visit("https://a.b/", "一", 1_798_100_618_457_473, 7),
            visit("https://no.title/", "", 0, 0),
        ];
        assert_eq!(read, pages);
        assert!(!own.exists());
        drop(db);
    }

    #[test]
    fn what_is_only_in_firefox_s_log_is_read_and_no_copy_stays() {
        let folder = Folder::new();
        let file = folder.path().join("places.sqlite");
        let db = make(
            &file,
            &[
                "PRAGMA locking_mode = EXCLUSIVE",
                "PRAGMA journal_mode = WAL",
                "PRAGMA wal_autocheckpoint = 0",
                FIREFOX,
                "INSERT INTO moz_places VALUES ('https://a.b/', 'A', 1700000000123456, 0, 3), ('https://unvisited/', 'B', NULL, 0, 0)",
            ],
        );
        assert!(has_log(&file));
        let own = folder.path().join("own");
        // Nobody wants it from the first piece of the copy on.
        let asked = std::cell::Cell::new(0);
        let given_up = read(Engine::Firefox, &file, &own, &|| {
            asked.replace(asked.get() + 1) < 1
        });
        assert_eq!((given_up, own.exists()), (Err(GIVEN_UP), false));
        let pages = read(Engine::Firefox, &file, &own, &|| true).unwrap();
        assert_eq!(
            pages,
            [visit("https://a.b/", "A", 1_700_000_000_123_456, 3)]
        );
        assert!(!own.exists());
        drop(db);
        // Closed, the log is gone and the database alone has it all.
        assert!(!has_log(&file));
        assert_eq!(read(Engine::Firefox, &file, &own, &|| true).unwrap(), pages);
    }

    #[test]
    fn it_looks_again_until_nothing_was_written_meanwhile() {
        // Each look says what it finds and whether something was written in it.
        let looks = |looks: &[(Result<i32, Failed>, bool)]| {
            let (written, at) = (std::cell::Cell::new(0), std::cell::Cell::new(0));
            let look = || {
                let (found, writes) = looks[at.replace(at.get() + 1)];
                written.set(written.get() + i32::from(writes));
                found
            };
            (steady(|| written.get(), look, &|| true), at.get())
        };
        let failed = Err(Failed(11));
        assert_eq!(looks(&[(Ok(1), false)]), (Ok(1), 1));
        // One that failed in quiet does not make the one before it good.
        assert_eq!(
            looks(&[(Ok(1), true), (failed, false), (Ok(3), false)]),
            (Ok(3), 3)
        );
        assert_eq!(
            looks(&[
                (Ok(1), true),
                (Ok(2), true),
                (failed, true),
                (failed, false)
            ]),
            (Ok(2), 4)
        );
        assert_eq!(looks(&[(failed, false); 4]), (failed, 4));
    }

    #[test]
    fn what_is_no_history_fails_and_is_left_alone() {
        let folder = Folder::new();
        let file = folder.path().join("History");
        let own = folder.path().join("own");
        assert!(read(Engine::Chromium, &file, &own, &|| true).is_err());
        assert!(!file.exists());
        fs::write(&file, b"this is no database, whatever it is called").unwrap();
        assert!(read(Engine::Chromium, &file, &own, &|| true).is_err());
        make(&file, &[FIREFOX]);
        assert!(read(Engine::Chromium, &file, &own, &|| true).is_err());
    }
}
