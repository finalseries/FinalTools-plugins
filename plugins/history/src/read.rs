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
use crate::sqlite::{Database, Failed, Row};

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
pub(crate) const MAX_URL: usize = 8_192;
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
pub(crate) fn steady<S: PartialEq, T>(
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
        let result = look();
        // Don't sleep for a retry or return an earlier snapshot after cancellation.
        if !wants() {
            return Err(GIVEN_UP);
        }
        match result {
            Ok(found) if before == stamp() => return Ok(found),
            Ok(found) => whole = Ok(found),
            Err(e) if whole.is_err() => whole = Err(e),
            Err(_) => {}
        }
    }
    whole
}

/// Another one when a file was written to.
pub(crate) fn stamp(file: &Path) -> [Option<(u64, SystemTime)>; 2] {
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
    // Only one reader gets a larger cache. Declare the guard first so even on error
    // SQLite closes before another reader can take its place.
    static LARGE_CACHE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let cache;
    let opened = open(file, own, wants)?;
    if engine == Engine::Firefox
        && opened.is_copy()
        && crate::desktop::room_for_history_cache()
        && scattered(&opened.db)
    {
        cache = LARGE_CACHE.try_lock();
        if cache.is_ok() {
            // Following the time index can reread the same large pages thousands of times.
            let _ = opened.db.each("PRAGMA cache_size=-49152", |_| {});
        }
    }
    pages(engine, &opened.db, wants)
}

/// Sample the visit-time index without sorting. With no such index, or when nearby
/// entries rarely jump hundreds of rows apart, keep SQLite's default page cache.
fn scattered(db: &Database) -> bool {
    let mut large = false;
    if db
        .each("PRAGMA page_size", |row| large = row.number(0) >= 32 * 1024)
        .is_err()
        || !large
    {
        return false;
    }
    let mut last = None;
    let mut jumps = 0;
    let sample = "SELECT rowid FROM moz_places INDEXED BY moz_places_lastvisitdateindex
                  WHERE last_visit_date > 0 LIMIT 256";
    let result = db.each(sample, |row| {
        let id = row.number(0);
        if last.replace(id).is_some_and(|old| id.abs_diff(old) > 256) {
            jumps += 1;
        }
    });
    result.is_ok() && jumps >= 16
}

/// A browser's database, open to be read.
pub(crate) struct Opened {
    // Closed before the copy goes: an open file stays.
    pub db: Database,
    copy: Option<Copy>,
}

impl Opened {
    /// It has all that was written until now, and nothing that is written later.
    pub fn is_copy(&self) -> bool {
        self.copy.is_some()
    }
}

/// Opens the browser's file itself, or a copy in the folder `own` when it has a log.
pub(crate) fn open(file: &Path, own: &Path, wants: &dyn Fn() -> bool) -> Result<Opened, Failed> {
    if !has_log(file) {
        let db = Database::open(&uri(file, "?immutable=1"), false)?;
        return Ok(Opened { db, copy: None });
    }
    let copy = Copy::of(file, own, wants).map_err(|_| GIVEN_UP)?;
    // The log is worked in as it is opened, which takes writing.
    let db = Database::open(&uri(&copy.file, ""), true)?;
    let copy = Some(copy);
    Ok(Opened { db, copy })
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

fn pages(engine: Engine, db: &Database, wants: &dyn Fn() -> bool) -> Result<Vec<Visit>, Failed> {
    // Hidden ones are what a page brought along: frames, and the stops on the way to another.
    let sql = match engine {
        Engine::Chromium => {
            if let Some(pages) = chromium_scan(db)? {
                return Ok(pages);
            }
            if let Some(pages) = wide_chromium(db, wants)? {
                return Ok(pages);
            }
            if !wants() {
                return Err(GIVEN_UP);
            }
            format!("SELECT {COLUMNS} {VISIBLE} ORDER BY last_visit_time DESC")
        }
        Engine::Firefox => "SELECT url, title, last_visit_date, visit_count FROM moz_places \
             WHERE hidden = 0 AND last_visit_date > 0 ORDER BY last_visit_date DESC"
            .to_owned(),
    };
    let mut pages = Vec::new();
    // Count rows even when every address in a batch is discarded.
    let mut rows = 0u32;
    db.try_each(&format!("{sql} LIMIT {MAX}"), |row| {
        if rows.is_multiple_of(256) && !wants() {
            return Err(GIVEN_UP);
        }
        rows += 1;
        add(&mut pages, engine, row);
        Ok(())
    })?;
    Ok(pages)
}

const COLUMNS: &str = "url, title, last_visit_time, visit_count";
const VISIBLE: &str = "FROM urls WHERE hidden = 0 AND last_visit_time > 0";

/// Chromium normally has no index by time. When all the rows fit, sorting the visits avoids
/// moving addresses and titles through SQLite's temporary tree. Leave indexed order (including
/// ties) and the selection of the newest MAX from a larger history to SQLite.
fn chromium_scan(db: &Database) -> Result<Option<Vec<Visit>>, Failed> {
    // A view can hide a time index (and its tie order). A column named rowid can
    // hide the integer key, making the two endpoint lookups scans instead.
    // When the schema can't be checked, keep the original ordered query.
    let eligible = "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'urls' COLLATE NOCASE
        AND NOT EXISTS (SELECT 1 FROM pragma_table_xinfo('urls') WHERE name = 'rowid' COLLATE NOCASE)
        AND NOT EXISTS (SELECT 1 FROM pragma_index_list('urls') AS i, pragma_index_info(i.name) AS c
                        WHERE c.name = 'last_visit_time' COLLATE NOCASE)";
    let mut can_scan = false;
    if db.each(eligible, |_| can_scan = true).is_err() || !can_scan {
        return Ok(None);
    }

    // Gaps and hidden rows only make the true rowid span conservative.
    let mut fits = false;
    let bounds = db.each(
        "SELECT (SELECT min(rowid) FROM urls), (SELECT max(rowid) FROM urls)",
        |row| {
            fits = row.number(0).abs_diff(row.number(1)) < u64::from(MAX);
        },
    );
    if bounds.is_err() || !fits {
        return Ok(None);
    }

    // A live file can grow after the probe. Count before filtering URLs and never copy the extra row.
    let mut pages = Vec::new();
    let mut rows = 0;
    let mut integers = true;
    let sql = format!(
        "SELECT {COLUMNS}, typeof(last_visit_time) = 'integer' {VISIBLE} LIMIT {}",
        MAX + 1
    );
    db.each(&sql, |row| {
        rows += 1;
        integers &= row.number(4) != 0;
        if rows <= MAX && integers {
            add(&mut pages, Engine::Chromium, row);
        }
    })?;
    if rows > MAX || !integers {
        return Ok(None);
    }
    // Keep the table scan order for visits at the same time, as SQLite's unindexed sort does.
    pages.sort_by_key(|page| std::cmp::Reverse(page.time));
    Ok(Some(pages))
}

/// Without LIMIT, SQLite can merge sorted runs instead of updating a temporary
/// B-tree full of URLs and titles. Stop after MAX raw rows in that same statement:
/// an immutable file can change between selecting times and fetching the pages.
fn wide_chromium(db: &Database, wants: &dyn Fn() -> bool) -> Result<Option<Vec<Visit>>, Failed> {
    // Bound the full sort by both the rowid span and the database size (256 MiB).
    // Only a plain rowid table with at most ordinary URL indexes: even an index
    // on hidden can change which ties survive LIMIT. Older SQLite may lack the
    // table-valued pragmas, in which case we keep the original ordered query.
    const LIMIT: u32 = 2 * MAX;
    let plain = "SELECT (SELECT min(rowid) FROM urls), (SELECT max(rowid) FROM urls)
        FROM pragma_table_list('urls') WHERE type = 'table' AND wr = 0
        AND (SELECT page_count * page_size FROM pragma_page_count, pragma_page_size) <= 268435456
        AND NOT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'urls' COLLATE NOCASE
                        AND instr(lower(sql), 'collate'))
        AND NOT EXISTS (SELECT 1 FROM pragma_table_xinfo('urls')
                        WHERE hidden OR name = 'rowid' COLLATE NOCASE OR (pk AND name != 'id' COLLATE NOCASE))
        AND NOT EXISTS (SELECT 1 FROM pragma_index_list('urls') i, pragma_index_xinfo(i.name) c
                        WHERE i.partial OR (c.key AND (c.cid < 0 OR c.name != 'url' COLLATE NOCASE
                              OR c.seqno OR c.desc OR c.coll != 'BINARY')))";
    let mut first = 0;
    let mut last = 0;
    let bounds = db.each(plain, |row| {
        first = row.number(0);
        last = row.number(1);
    });
    let span = last.saturating_sub(first);
    if bounds.is_err() || !(i64::from(MAX)..i64::from(LIMIT)).contains(&span) {
        return Ok(None);
    }

    // LIMIT can skip later payloads when the newest rows come first. A burst
    // of revisits can fool either sample alone, so check both the ends and
    // the rowid quartiles. Ignore the 64 most extreme times on each side.
    for inset in [0, span / 4] {
        let early = first + inset;
        let late = last - inset;
        let probe = format!("SELECT 1 WHERE
            (SELECT last_visit_time FROM
                (SELECT last_visit_time, hidden FROM urls WHERE rowid >= {early} ORDER BY rowid LIMIT 256)
                WHERE hidden = 0 AND last_visit_time > 0 ORDER BY last_visit_time LIMIT 1 OFFSET 64)
            < (SELECT last_visit_time FROM
                (SELECT last_visit_time, hidden FROM urls WHERE rowid <= {late} ORDER BY rowid DESC LIMIT 256)
                WHERE hidden = 0 AND last_visit_time > 0 ORDER BY last_visit_time DESC LIMIT 1 OFFSET 64)");
        let mut sort = false;
        if db.each(&probe, |_| sort = true).is_err() || !sort {
            return Ok(None);
        }
    }

    // Avoid sorting twice if a fractional time turns up near the cutoff.
    let odd = "SELECT 1 FROM urls WHERE typeof(last_visit_time) != 'integer' LIMIT 1";
    let mut fallback = false;
    if db.each(odd, |_| fallback = true).is_err() || fallback {
        return Ok(None);
    }
    if !wants() {
        return Err(GIVEN_UP);
    }

    // Recheck the actual rows. SQLite's unindexed LIMIT sort takes equal
    // times in table scan order.
    let sql = format!(
        "SELECT {COLUMNS}, typeof(last_visit_time) = 'integer' {VISIBLE}
         ORDER BY last_visit_time DESC, rowid"
    );
    let mut pages = Vec::new();
    let mut rows = 0u32;
    let mut cancelled = false;
    let result = db.try_each(&sql, |row| {
        if rows.is_multiple_of(256) && !wants() {
            cancelled = true;
            return Err(GIVEN_UP);
        }
        if row.number(4) == 0 {
            return Err(GIVEN_UP);
        }
        add(&mut pages, Engine::Chromium, row);
        rows += 1;
        if rows == MAX {
            return Err(GIVEN_UP);
        }
        Ok(())
    });
    if result.is_ok() || rows == MAX {
        return Ok(Some(pages));
    }
    if cancelled {
        return Err(GIVEN_UP);
    }
    // The full sort can run out of temporary space even when LIMIT fits.
    // Drop any partial result here. The original query reports its own errors.
    Ok(None)
}

fn add(pages: &mut Vec<Visit>, engine: Engine, row: &Row) {
    let url = row.text(0);
    if url.len() <= MAX_URL && is_page(&url) {
        pages.push(Visit {
            title: row.text(1),
            time: since_1970(engine, row.number(2)),
            count: row.number(3).try_into().unwrap_or(0),
            url,
        });
    }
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
pub mod tests {
    use super::*;
    use crate::testing::Folder;

    const CHROMIUM: &str =
        "CREATE TABLE urls (url, title, last_visit_time INTEGER, hidden INTEGER DEFAULT 0, visit_count INTEGER DEFAULT 1)";
    const FIREFOX: &str =
        "CREATE TABLE moz_places (url, title, last_visit_date INTEGER, hidden INTEGER DEFAULT 0, visit_count INTEGER DEFAULT 1)";

    pub fn make(file: &Path, sql: &[&str]) -> Database {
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

    fn assert_chromium_order(db: &Database) {
        let mut expected = Vec::new();
        db.each(
            "SELECT url, title, last_visit_time, visit_count FROM urls
             WHERE hidden = 0 AND last_visit_time > 0 ORDER BY last_visit_time DESC LIMIT 200000",
            |row| add(&mut expected, Engine::Chromium, row),
        )
        .unwrap();
        assert_eq!(pages(Engine::Chromium, db, &|| true).unwrap(), expected);
    }

    #[test]
    fn chromium_matches_sqlite_for_ties_and_unusual_values() {
        let folder = Folder::new();
        let file = folder.path().join("History");
        let db = make(
            &file,
            &[
                CHROMIUM,
                "CREATE INDEX urls_url_index ON urls(url)",
                "INSERT INTO urls VALUES
                    ('https://z/', NULL, 7, 0, -1),
                    ('https://old/', 'Old', 1, 0, NULL),
                    ('file:///a', 'A', 7, 0, 4294967296),
                    ('http://new/', 'New', 9, 0, 3),
                    ('chrome://settings/', '', 8, 0, 1),
                    ('https://' || hex(zeroblob(4096)), '', 8, 0, 1)",
            ],
        );
        assert_chromium_order(&db);
        // Integer conversion alone loses the order of fractional times.
        db.each(
            "INSERT INTO urls VALUES ('https://later/', '', 7.5, 0, 1)",
            |_| (),
        )
        .unwrap();
        assert_chromium_order(&db);
        db.each("DELETE FROM urls WHERE last_visit_time = 7.5", |_| ())
            .unwrap();
        db.each("CREATE INDEX by_time ON urls(last_visit_time)", |_| ())
            .unwrap();
        assert_chromium_order(&db);
    }

    #[test]
    fn chromium_uses_sqlite_order_when_a_view_hides_the_time_index() {
        let folder = Folder::new();
        let db = make(
            &folder.path().join("History"),
            &[
                CHROMIUM,
                "INSERT INTO urls VALUES
                    ('https://b/', '', 7, 0, 1),
                    ('https://a/', '', 7, 0, 1)",
                "ALTER TABLE urls RENAME TO history",
                "CREATE INDEX by_time ON history(last_visit_time)",
                "CREATE VIEW urls AS SELECT rowid AS rowid, * FROM history",
            ],
        );
        assert_eq!(chromium_scan(&db).unwrap(), None);
        assert_chromium_order(&db);
        db.each("DROP VIEW urls", |_| ()).unwrap();
        db.each("CREATE VIEW urls AS SELECT * FROM history", |_| ())
            .unwrap();
        assert_eq!(chromium_scan(&db).unwrap(), None);
        assert_chromium_order(&db);
    }

    #[test]
    fn chromium_skips_the_probe_when_a_column_shadows_rowid() {
        let folder = Folder::new();
        let db = make(
            &folder.path().join("History"),
            &[
                CHROMIUM,
                "ALTER TABLE urls ADD COLUMN RowId INTEGER DEFAULT 0",
                "INSERT INTO urls (url, last_visit_time) VALUES ('https://a/', 7)",
            ],
        );
        assert_eq!(chromium_scan(&db).unwrap(), None);
        assert_eq!(pages(Engine::Chromium, &db, &|| true).unwrap().len(), 1);
    }

    #[test]
    fn chromium_limits_raw_rows_before_filtering_addresses() {
        let folder = Folder::new();
        let file = folder.path().join("History");
        let db = make(
            &file,
            &[
                CHROMIUM,
                // Expired rows can leave a large starting ID even when the remaining rows fit.
                "INSERT INTO urls (rowid, url, title, last_visit_time) VALUES
                    (1000001, 'https://first/', '', 7),
                    (1000002, 'https://second/', '', 7)",
                &format!(
                    "WITH RECURSIVE s(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM s WHERE i < {})
                          INSERT INTO urls SELECT 'chrome://settings/', '', 8, 0, 1 FROM s",
                    MAX - 2
                ),
            ],
        );
        let first = visit("https://first/", "", since_1970(Engine::Chromium, 7), 1);
        let second = visit("https://second/", "", first.time, 1);
        assert_eq!(
            chromium_scan(&db).unwrap(),
            Some(vec![first.clone(), second.clone()])
        );
        // Even if some rows are ineligible, a larger span leaves selection to SQLite.
        db.each(
            "INSERT INTO urls VALUES
                ('https://hidden/', '', 9, 1, 1),
                ('https://never/', '', 0, 0, 1)",
            |_| (),
        )
        .unwrap();
        assert_eq!(chromium_scan(&db).unwrap(), None);
        assert_eq!(
            pages(Engine::Chromium, &db, &|| true).unwrap(),
            [first.clone(), second]
        );
        // A newer row at the end displaces the second tie, even though its URL is discarded.
        db.each(
            "INSERT INTO urls VALUES ('about:blank', '', 10, 0, 1)",
            |_| (),
        )
        .unwrap();
        assert_eq!(pages(Engine::Chromium, &db, &|| true).unwrap(), [first]);
    }

    #[test]
    fn sparse_chromium_ids_leave_ties_to_sqlite_without_overflow() {
        let folder = Folder::new();
        let db = make(
            &folder.path().join("History"),
            &[
                CHROMIUM,
                "INSERT INTO urls (rowid, url, title, last_visit_time) VALUES
                    (-9223372036854775808, 'https://first/', '', 7),
                    (9223372036854775807, 'https://second/', '', 7)",
            ],
        );
        assert_eq!(chromium_scan(&db).unwrap(), None);
        let time = since_1970(Engine::Chromium, 7);
        assert_eq!(
            pages(Engine::Chromium, &db, &|| true).unwrap(),
            [
                visit("https://first/", "", time, 1),
                visit("https://second/", "", time, 1)
            ]
        );
    }

    #[test]
    fn wide_chromium_preserves_sqlite_ties_and_rejects_other_scan_orders() {
        let folder = Folder::new();
        let db = make(
            &folder.path().join("History"),
            &[
                "CREATE TABLE urls(id INTEGER PRIMARY KEY, url, title, last_visit_time INTEGER, hidden INTEGER DEFAULT 0, visit_count INTEGER DEFAULT 1)",
                "CREATE INDEX urls_url_index ON urls(url)",
                "INSERT INTO urls (rowid, url, title, last_visit_time) VALUES
                    (1, 'https://z/', 'First', 7),
                    (2, 'chrome://hidden/', '', 8),
                    (200001, 'https://a/', 'Second', 7)",
                "WITH RECURSIVE s(i) AS (VALUES(3) UNION ALL SELECT i+1 FROM s WHERE i < 800)
                 INSERT INTO urls (id, url, last_visit_time) SELECT (i-2)*250, 'chrome://internal', 7+i%2 FROM s",
            ],
        );
        assert_eq!(chromium_scan(&db).unwrap(), None);
        if db
            .each("SELECT 1 FROM pragma_table_list('urls')", |_| ())
            .is_ok()
        {
            assert!(wide_chromium(&db, &|| true).unwrap().is_some());
        }
        assert_chromium_order(&db);
        for index in [
            "(hidden, id DESC)",
            "(url COLLATE NOCASE)",
            "(lower(url))",
            "(url) WHERE hidden = 0",
            "(last_visit_time)",
        ] {
            db.each(&format!("CREATE INDEX other ON urls{index}"), |_| ())
                .unwrap();
            assert_eq!(wide_chromium(&db, &|| true).unwrap(), None);
            assert_chromium_order(&db);
            db.each("DROP INDEX other", |_| ()).unwrap();
        }
        db.each(
            "UPDATE urls SET last_visit_time = 7.5 WHERE rowid = 200001",
            |_| (),
        )
        .unwrap();
        assert_eq!(wide_chromium(&db, &|| true).unwrap(), None);
        assert_chromium_order(&db);
    }

    fn wide_history(file: &Path) -> Database {
        make(
            file,
            &[
                CHROMIUM,
                "INSERT INTO urls (rowid, url, title, last_visit_time)
                 VALUES (200001, 'https://a/', 'First', 7)",
                "WITH RECURSIVE s(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM s WHERE i < 2000)
                 INSERT INTO urls (rowid, url, last_visit_time) SELECT 1+(i-1)*100, 'chrome://internal', i+8 FROM s",
            ],
        )
    }

    #[test]
    fn a_burst_of_revisits_does_not_force_a_full_sort_of_newest_first_history() {
        let folder = Folder::new();
        let db = wide_history(&folder.path().join("History"));
        db.each(
            "UPDATE urls SET last_visit_time = CASE WHEN rowid >= 170000 THEN 400000 ELSE 300000-rowid END",
            |_| (),
        )
        .unwrap();
        assert_eq!(wide_chromium(&db, &|| true).unwrap(), None);
        assert_chromium_order(&db);
    }

    #[test]
    fn a_failed_full_sort_can_still_read_with_limit() {
        let folder = Folder::new();
        let db = wide_history(&folder.path().join("History"));
        if db
            .each("SELECT 1 FROM pragma_table_list('urls')", |_| ())
            .is_err()
        {
            return; // Older SQLite without the schema pragmas.
        }
        assert!(wide_chromium(&db, &|| true).unwrap().is_some());
        let first = std::cell::Cell::new(true);
        let found = pages(Engine::Chromium, &db, &|| {
            if first.replace(false) {
                // After the probes, make the extra sort key fail. The original
                // query never requests rowid and can still return the page.
                db.each(
                    "CREATE TEMP VIEW urls AS SELECT *, abs(-9223372036854775808) AS rowid FROM main.urls",
                    |_| (),
                )
                .unwrap();
            }
            true
        });
        assert_eq!(db.each("SELECT rowid FROM urls", |_| ()), Err(Failed(1)));
        assert_eq!(
            found.unwrap(),
            [visit(
                "https://a/",
                "First",
                since_1970(Engine::Chromium, 7),
                1
            )]
        );
    }

    #[test]
    fn wide_chromium_cancels_and_retries_a_live_write() {
        let folder = Folder::new();
        let file = folder.path().join("History");
        let own = folder.path().join("own");
        let writer = wide_history(&file);
        let asked = std::cell::Cell::new(0);
        let cancel_once = || asked.replace(asked.get() + 1) != 1;
        assert_eq!(
            pages(Engine::Chromium, &writer, &cancel_once),
            Err(GIVEN_UP)
        );
        let calls = std::cell::Cell::new(0);
        let visits = read(Engine::Chromium, &file, &own, &|| {
            if calls.replace(calls.get() + 1) == 3 {
                writer
                    .each(
                        "UPDATE urls SET title = 'After' WHERE rowid = 200001",
                        |_| (),
                    )
                    .unwrap();
                writer
                    .each("CREATE TABLE padding AS SELECT zeroblob(16384)", |_| ())
                    .unwrap();
            }
            true
        })
        .unwrap();
        assert_eq!(
            visits,
            [visit(
                "https://a/",
                "After",
                since_1970(Engine::Chromium, 7),
                1
            )]
        );
        assert!(!own.exists());
    }

    #[test]
    fn a_larger_cache_is_only_considered_for_scattered_index_entries() {
        let folder = Folder::new();
        let db = make(
            &folder.path().join("places.sqlite"),
            &[
                "PRAGMA page_size = 32768",
                FIREFOX,
                "WITH RECURSIVE s(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM s WHERE i < 1024)
                 INSERT INTO moz_places SELECT 'https://a/', '', i, 0, 1 FROM s",
            ],
        );
        assert!(!scattered(&db));
        db.each(
            "CREATE INDEX moz_places_lastvisitdateindex ON moz_places(last_visit_date)",
            |_| (),
        )
        .unwrap();
        assert!(!scattered(&db));
        db.each(
            "UPDATE moz_places SET last_visit_date = 1 + (rowid * 513) % 1024",
            |_| (),
        )
        .unwrap();
        assert!(scattered(&db));
        db.each("PRAGMA page_size = 4096", |_| ()).unwrap();
        db.each("VACUUM", |_| ()).unwrap();
        assert!(!scattered(&db));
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
        // The next read must see a change to a page already read, even with the same visit time.
        db.each("UPDATE moz_places SET title = 'Changed'", |_| ())
            .unwrap();
        let pages = read(Engine::Firefox, &file, &own, &|| true).unwrap();
        assert_eq!(
            pages,
            [visit("https://a.b/", "Changed", 1_700_000_000_123_456, 3)]
        );
        assert!(!own.exists());
        drop(db);
        // Closed, the log is gone and the database alone has it all.
        assert!(!has_log(&file));
        assert_eq!(read(Engine::Firefox, &file, &own, &|| true).unwrap(), pages);
    }

    #[test]
    fn cancellation_among_filtered_rows_discards_the_visits_and_the_copy() {
        let folder = Folder::new();
        let file = folder.path().join("places.sqlite");
        let own = folder.path().join("own");
        let _writer = make(
            &file,
            &[
                "PRAGMA journal_mode = WAL",
                FIREFOX,
                "INSERT INTO moz_places VALUES ('https://first/', 'A', 2, 0, 1)",
                "WITH RECURSIVE s(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM s WHERE i < 512)
                 INSERT INTO moz_places SELECT 'about:blank', '', 1, 0, 1 FROM s",
            ],
        );
        let opened = open(&file, &own, &|| true).unwrap();
        assert!(opened.is_copy());
        let first = std::cell::Cell::new(true);
        assert_eq!(
            pages(Engine::Firefox, &opened.db, &|| first.replace(false)),
            Err(GIVEN_UP)
        );
        drop(opened);
        assert!(!own.exists());
        assert_eq!(
            read(Engine::Firefox, &file, &own, &|| true).unwrap(),
            [visit("https://first/", "A", 2, 1)]
        );
        assert!(!own.exists());
    }

    #[test]
    fn a_reader_can_stop_before_a_later_sqlite_error() {
        let folder = Folder::new();
        let db = make(&folder.path().join("History"), &[]);
        let sql = "SELECT 1 UNION ALL SELECT abs(-9223372036854775808)";
        assert_eq!(db.try_each(sql, |_| Err(GIVEN_UP)), Err(GIVEN_UP));
        let mut numbers = Vec::new();
        assert_eq!(
            db.each(sql, |row| numbers.push(row.number(0))),
            Err(Failed(1))
        );
        assert_eq!(numbers, [1]);
    }

    #[test]
    fn cancellation_on_the_last_try_discards_an_earlier_snapshot() {
        let attempts = std::cell::Cell::new(0);
        let result = steady(
            || attempts.get(),
            || {
                attempts.set(attempts.get() + 1);
                if attempts.get() == TRIES {
                    Err(GIVEN_UP)
                } else {
                    Ok(1)
                }
            },
            &|| attempts.get() < TRIES,
        );
        assert_eq!(result, Err(GIVEN_UP));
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
