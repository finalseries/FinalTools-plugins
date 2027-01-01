//! The pictures of the sites, as the browsers keep them beside their histories. A page has the one it had in the browser it
//! was visited in last; or else that of another page of the same site; or else what another browser has. No site is asked
//! for its picture.
//!
//! What is in there came from the sites. So a picture is taken only if it is small and whole as a PNG file, which is what
//! both kinds of browser keep. Firefox also keeps SVG files as they are: those are passed over.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;
use std::path::PathBuf;
use std::sync::Arc;

use crate::browsers::{Engine, Source};
use crate::read::{open, stamp, steady, Opened, MAX_URL};
use crate::sqlite::{Database, Failed};

/// The bytes of a PNG file.
pub type Icon = Arc<[u8]>;

/// Bytes of one picture. Those of 32 pixels have hardly 4,000.
const MAX_BYTES: usize = 64 << 10;
/// Pixels a side.
const MAX_SIDE: u32 = 256;
/// Pixels a side that are wanted: FinalTools shows 24 units.
const SIDE: u32 = 32;
/// Rows looked through in one database.
const MAX_ROWS: u32 = 500_000;
/// Pictures looked at for one page.
const MAX_IDS: usize = 8;
/// A database with a log is copied to be read. A larger one is left alone.
const MAX_COPY: u64 = 256 << 20;

/// The databases of the sources, in their order. A new one after each reading of the histories.
pub type Places = Arc<[(Engine, PathBuf)]>;

pub fn places(sources: &[Source]) -> Places {
    let place = |s: &Source| (s.browser.engine, s.icons());
    sources.iter().map(place).collect()
}

#[derive(Clone)]
pub struct Wanted {
    pub url: String,
    /// The source that it was visited in last.
    pub source: usize,
}

/// The pages whose pictures are wanted.
#[derive(Clone)]
pub struct Look {
    pub places: Places,
    pub pages: Vec<Wanted>,
}

impl Look {
    /// Makes one of the two. The pages of databases that were read again since are asked for again.
    pub fn with(self, mut newer: Look) -> Look {
        if Arc::ptr_eq(&self.places, &newer.places) {
            newer.pages.extend(self.pages);
        }
        newer
    }
}

pub struct Icons {
    /// Where copies are made, each in a folder of its own.
    own: PathBuf,
    places: Places,
    /// What need not be opened again.
    known: HashMap<usize, Known>,
}

enum Known {
    /// Copied once for all looks in the same reading: each word that is typed is a look.
    Copy(Opened),
    Broken,
}

impl Icons {
    pub fn new(own: PathBuf) -> Icons {
        Icons {
            own,
            places: Arc::new([]),
            known: HashMap::new(),
        }
    }

    /// The picture of each page, in their order. It is given up as soon as nobody `wants` them any more.
    pub fn find(&mut self, look: &Look, wants: &dyn Fn() -> bool) -> Vec<Option<Icon>> {
        // Once the panel is gone, stop this look, including retries and other sources.
        // Remember cancellation separately from SQLite and copy errors.
        let active = Cell::new(true);
        let wants = &|| {
            active.set(active.get() && wants());
            active.get()
        };
        if !Arc::ptr_eq(&self.places, &look.places) {
            self.known.clear();
            self.places = look.places.clone();
        }
        let mut found = vec![None; look.pages.len()];
        // Each page where it was seen last, and then what is left everywhere else.
        for own in [true, false] {
            for place in 0..look.places.len() {
                let left: Vec<usize> = (0..look.pages.len())
                    .filter(|&i| found[i].is_none())
                    .filter(|&i| (look.pages[i].source == place) == own)
                    .collect();
                if left.is_empty() {
                    continue;
                }
                if !wants() {
                    return found;
                }
                let urls: Vec<&str> = left.iter().map(|&i| &*look.pages[i].url).collect();
                for (i, icon) in left.iter().zip(self.of(place, &urls, wants)) {
                    found[*i] = icon;
                }
            }
        }
        found
    }

    fn of(&mut self, place: usize, urls: &[&str], wants: &dyn Fn() -> bool) -> Vec<Option<Icon>> {
        let (engine, file) = &self.places[place];
        let read = match self.known.get(&place) {
            Some(Known::Copy(copy)) => icons(*engine, &copy.db, urls, wants),
            Some(Known::Broken) => return Vec::new(),
            None => {
                let size = stamp(file).iter().flatten().map(|(size, _)| size).sum();
                if !file.is_file() || (MAX_COPY..).contains(&size) {
                    self.known.insert(place, Known::Broken);
                    return Vec::new();
                }
                let own = self.own.join(place.to_string());
                let mut copy = None;
                let once = || {
                    // The folder is the same for the next one.
                    copy = None;
                    let opened = open(file, &own, wants)?;
                    let read = icons(*engine, &opened.db, urls, wants);
                    copy = Some(opened).filter(Opened::is_copy);
                    read
                };
                let read = steady(|| stamp(file), once, wants);
                if let Some(copy) = copy.filter(|_| read.is_ok()) {
                    self.known.insert(place, Known::Copy(copy));
                }
                read
            }
        };
        read.unwrap_or_else(|_| {
            if wants() {
                self.known.insert(place, Known::Broken);
            }
            Vec::new()
        })
    }
}

/// The pictures of the page or the site of one name, each with the length of its address. Those of the shortest are first,
/// which is the nearest to the front page.
#[derive(Default)]
struct Near(Vec<(usize, i64)>);

impl Near {
    fn add(&mut self, length: usize, id: i64) {
        if let Some(at) = self.0.iter().position(|known| known.1 == id) {
            if self.0[at].0 <= length {
                return;
            }
            self.0.remove(at);
        }
        let at = self.0.partition_point(|known| known.0 <= length);
        if at < MAX_IDS {
            self.0.insert(at, (length, id));
            self.0.truncate(MAX_IDS);
        }
    }

    /// The pictures of one address after another.
    fn each(&self) -> impl Iterator<Item = Vec<i64>> + '_ {
        let of = |same: &[(usize, i64)]| same.iter().map(|known| known.1).collect();
        self.0.chunk_by(|a, b| a.0 == b.0).map(of)
    }
}

/// Encode only the origins as hex literals. With an ASCII origin, lossy UTF-8
/// conversion cannot introduce a match that the byte range missed.
fn origins(urls: &[&str]) -> Option<String> {
    let mut sites = BTreeSet::new();
    let mut values = String::new();
    for url in urls {
        let origin = site(url)?;
        if !origin.is_ascii() || origin.len() > MAX_URL {
            return None;
        }
        if sites.insert(origin) {
            if !values.is_empty() {
                values.push(',');
            }
            values.push_str("(CAST(X'");
            for byte in origin.bytes() {
                write!(values, "{byte:02x}").ok()?;
            }
            values.push_str("' AS TEXT))");
            if values.len() > 16 * 1024 {
                return None;
            }
        }
    }

    Some(values)
}

/// Find just the mapping rows that could contribute to this look. If we cannot
/// reproduce the table scan cheaply and in its original order, keep the scan.
fn chromium_rows(db: &Database, urls: &[&str]) -> Option<String> {
    const LIMIT: usize = 2048;
    if urls.is_empty() || urls.len() > 200 {
        return None;
    }
    // For tiny databases the extra queries can cost more than the scan.
    let mut pages = 0;
    db.each("PRAGMA page_count", |row| pages = row.number(0))
        .ok()?;
    if pages < 64 {
        return None;
    }

    // Chromium's single-column indexes cannot cover the old scan. A covering
    // index could change which eight IDs survive ties in Near.
    let mut indexed = false;
    db.each(
        "SELECT 1 FROM pragma_index_list('icon_mapping') i JOIN pragma_index_xinfo(i.name) c
         WHERE i.name = 'icon_mapping_page_url_idx' AND i.partial = 0
           AND c.seqno = 0 AND c.name = 'page_url' AND c.coll = 'BINARY'
           AND NOT EXISTS (SELECT 1 FROM pragma_index_list('icon_mapping') j
                           JOIN pragma_index_info(j.name) k WHERE k.seqno > 0)
           AND NOT EXISTS (SELECT 1 FROM pragma_table_xinfo('icon_mapping')
                           WHERE name = 'rowid' COLLATE NOCASE OR (pk AND name <> 'id'))
           AND (SELECT encoding FROM pragma_encoding) = 'UTF-8'",
        |_| indexed = true,
    )
    .ok()?;
    if !indexed {
        return None;
    }

    // A small span proves that the scan's limit never cuts off a row, even
    // with gaps. BLOBs sort after all text but Row::text would read them too.
    let mut span = None;
    db.each(
        "SELECT (SELECT min(rowid) FROM icon_mapping), (SELECT max(rowid) FROM icon_mapping),
                EXISTS (SELECT 1 FROM icon_mapping INDEXED BY icon_mapping_page_url_idx
                        WHERE page_url COLLATE BINARY >= X'')",
        |row| {
            let (first, last) = (row.number(0), row.number(1));
            if first.abs_diff(last) < u64::from(MAX_ROWS) && row.number(2) == 0 {
                span = Some(first..=last);
            }
        },
    )
    .ok()?;
    let span = span?;

    // In UTF-8 the bare origin and every suffix starting with '/', '?' or '#'
    // precede origin + '@'. The usual Rust checks discard other prefix matches.
    let values = origins(urls)?;
    let sql = format!(
        "WITH sites(origin) AS (VALUES {values})
         SELECT rowid FROM sites CROSS JOIN icon_mapping INDEXED BY icon_mapping_page_url_idx
         WHERE page_url COLLATE BINARY >= origin AND page_url COLLATE BINARY < origin || '@'
         LIMIT {}",
        LIMIT + 1
    );
    let mut ids = String::new();
    let mut count = 0;
    db.try_each(&sql, |row| {
        let id = row.number(0);
        // The browser may have appended mappings since the bounds check.
        if count == LIMIT || !span.contains(&id) {
            return Err(Failed(-1));
        }
        if count > 0 {
            ids.push(',');
        }
        write!(ids, "{id}").unwrap();
        count += 1;
        Ok(())
    })
    .ok()?;
    // IN also removes duplicates from overlapping ranges. Keep only rowids
    // until now, so even very long addresses are read one at a time.
    Some(format!(
        "SELECT page_url, icon_id FROM icon_mapping WHERE rowid IN ({ids}) ORDER BY rowid"
    ))
}

fn icons(
    engine: Engine,
    db: &Database,
    urls: &[&str],
    wants: &dyn Fn() -> bool,
) -> Result<Vec<Option<Icon>>, Failed> {
    let names = urls.iter().flat_map(|url| [Some(*url), site(url)]);
    let mut near: HashMap<&str, Near> = names.flatten().map(|n| (n, Near::default())).collect();
    let sql = match engine {
        Engine::Chromium => chromium_rows(db, urls)
            .unwrap_or_else(|| "SELECT page_url, icon_id FROM icon_mapping".to_owned()),
        // The picture at the root of a site stands for all of its pages, and Firefox does not say so for each.
        Engine::Firefox => format!(
            "SELECT p.page_url, i.id FROM moz_pages_w_icons p
                 JOIN moz_icons_to_pages t ON t.page_id = p.id JOIN moz_icons i ON i.id = t.icon_id
                 WHERE i.width BETWEEN 1 AND {MAX_SIDE}
             UNION ALL SELECT icon_url, id FROM moz_icons
                 WHERE root = 1 AND width BETWEEN 1 AND {MAX_SIDE}"
        ),
    };
    let sql = format!("SELECT * FROM ({sql}) LIMIT {MAX_ROWS}");
    let mut rows = 0usize;
    db.try_each(&sql, |row| {
        if rows.is_multiple_of(256) && !wants() {
            return Err(Failed(-1));
        }
        rows += 1;
        let (url, id) = (row.text(0), row.number(1));
        if url.len() > MAX_URL {
            return Ok(());
        }
        if let Some(page) = near.get_mut(url.as_str()) {
            page.add(url.len(), id);
        }
        if let Some(site) = site(&url).and_then(|s| near.get_mut(s)) {
            site.add(url.len(), id);
        }
        Ok(())
    })?;
    let mut read: HashMap<Vec<i64>, Option<Icon>> = HashMap::new();
    let mut found = Vec::with_capacity(urls.len());
    for url in urls {
        let mut icon = None;
        let names = [Some(*url), site(url)].into_iter().flatten();
        for ids in names.flat_map(|name| near[name].each()) {
            icon = match read.get(&ids) {
                Some(known) => known.clone(),
                None => {
                    if !wants() {
                        return Err(Failed(-1));
                    }
                    let best = best(engine, db, &ids)?;
                    read.insert(ids, best.clone());
                    best
                }
            };
            if icon.is_some() {
                break;
            }
        }
        found.push(icon);
    }
    Ok(found)
}

/// Of these pictures the smallest that is large enough, or else the largest.
fn best(engine: Engine, db: &Database, ids: &[i64]) -> Result<Option<Icon>, Failed> {
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
    let ids = ids.join(",");
    let (data, from) = match engine {
        Engine::Chromium => (
            "image_data",
            format!("favicon_bitmaps WHERE icon_id IN ({ids})"),
        ),
        Engine::Firefox => ("data", format!("moz_icons WHERE id IN ({ids})")),
    };
    let sql = format!(
        "SELECT {data} FROM {from} AND length({data}) BETWEEN 1 AND {MAX_BYTES}
         ORDER BY CASE WHEN width >= {SIDE} THEN width ELSE 100000 - width END LIMIT {MAX_IDS}"
    );
    let mut best = None;
    db.each(&sql, |row| {
        if best.is_none() {
            best = Some(row.bytes(0)).filter(|b| is_icon(b)).map(Icon::from);
        }
    })?;
    Ok(best)
}

/// `https://a.b` of `https://a.b/c`: what the browsers call the origin.
pub fn site(url: &str) -> Option<&str> {
    let start = ["https://", "http://"]
        .iter()
        .find(|s| url.starts_with(**s))?;
    let host = &url[start.len()..];
    let end = host.find(['/', '?', '#']).unwrap_or(host.len());
    (end > 0).then(|| &url[..start.len() + end])
}

/// A PNG file of a size that a site's picture may have, with all its parts to the end. What is in them FinalTools checks as
/// it decodes them.
fn is_icon(bytes: &[u8]) -> bool {
    let Some(mut rest) = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n") else {
        return false;
    };
    if bytes.len() > MAX_BYTES {
        return false;
    }
    let number = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let (mut first, mut pixels) = (true, false);
    // Each part: its length, its name, that many bytes, and a sum of four.
    while let Some((head, after)) = rest.split_at_checked(8) {
        let length = number(head) as usize;
        let Some((body, after)) = after.split_at_checked(length) else {
            return false;
        };
        let Some((_, after)) = after.split_at_checked(4) else {
            return false;
        };
        let name = &head[4..];
        let side = 1..=MAX_SIDE;
        let fits = || side.contains(&number(body)) && side.contains(&number(&body[4..]));
        if first && !(name == b"IHDR" && length == 13 && fits()) {
            return false;
        }
        first = false;
        pixels |= name == b"IDAT";
        if name == b"IEND" {
            return pixels;
        }
        rest = after;
    }
    false
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::read::tests::make;
    use crate::testing::Folder;

    /// A PNG file as far as the plug-in looks at it. `mark` tells it from others.
    pub fn png(side: u32, mark: &str) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let side = side.to_be_bytes();
        let head = [&side[..], &side, &[8, 6, 0, 0, 0]].concat();
        for (name, body) in [("IHDR", &*head), ("IDAT", mark.as_bytes()), ("IEND", &[])] {
            png.extend((body.len() as u32).to_be_bytes());
            png.extend(name.as_bytes());
            png.extend(body);
            png.extend([0; 4]);
        }
        png
    }

    fn hex(bytes: &[u8]) -> String {
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        format!("X'{hex}'")
    }

    const CHROMIUM: [&str; 2] = [
        "CREATE TABLE icon_mapping (id INTEGER PRIMARY KEY, page_url LONGVARCHAR NOT NULL, icon_id INTEGER, page_url_type INTEGER DEFAULT 0)",
        "CREATE TABLE favicon_bitmaps (id INTEGER PRIMARY KEY, icon_id INTEGER NOT NULL, last_updated INTEGER DEFAULT 0, image_data BLOB, width INTEGER DEFAULT 0, height INTEGER DEFAULT 0, last_requested INTEGER DEFAULT 0)",
    ];
    const FIREFOX: [&str; 3] = [
        "CREATE TABLE moz_icons (id INTEGER PRIMARY KEY, icon_url TEXT NOT NULL, fixed_icon_url_hash INTEGER NOT NULL DEFAULT 0, width INTEGER NOT NULL DEFAULT 0, root INTEGER NOT NULL DEFAULT 0, data BLOB)",
        "CREATE TABLE moz_pages_w_icons (id INTEGER PRIMARY KEY, page_url TEXT NOT NULL, page_url_hash INTEGER NOT NULL DEFAULT 0)",
        "CREATE TABLE moz_icons_to_pages (page_id INTEGER NOT NULL, icon_id INTEGER NOT NULL, PRIMARY KEY (page_id, icon_id)) WITHOUT ROWID",
    ];

    fn run(db: &Database, sql: &str) {
        db.each(sql, |_| ()).unwrap();
    }

    fn map(db: &Database, url: &str, icon: i64) {
        run(
            db,
            &format!("INSERT INTO icon_mapping (page_url, icon_id) VALUES ('{url}', {icon})"),
        );
    }

    fn bitmap(db: &Database, icon: i64, width: u32, bytes: &[u8]) {
        let bytes = hex(bytes);
        run(db, &format!("INSERT INTO favicon_bitmaps (icon_id, image_data, width, height) VALUES ({icon}, {bytes}, {width}, {width})"));
    }

    fn look(places: &Places, pages: &[(&str, usize)]) -> Look {
        let page = |(url, source): &(&str, usize)| Wanted {
            url: url.to_string(),
            source: *source,
        };
        Look {
            places: places.clone(),
            pages: pages.iter().map(page).collect(),
        }
    }

    /// The marks of the pictures found.
    fn marks(found: &[Option<Icon>]) -> Vec<String> {
        let mark = |icon: &Icon| {
            // After the head, which is 33 bytes, and the length and the name.
            let length = u32::from_be_bytes(icon[33..37].try_into().unwrap()) as usize;
            String::from_utf8(icon[41..41 + length].to_vec()).unwrap()
        };
        let mark = |icon: &Option<Icon>| icon.as_ref().map(mark).unwrap_or_default();
        found.iter().map(mark).collect()
    }

    fn indexed(db: &Database) {
        run(
            db,
            "CREATE INDEX icon_mapping_page_url_idx ON icon_mapping(page_url)",
        );
        run(
            db,
            "CREATE INDEX icon_mapping_icon_id_idx ON icon_mapping(icon_id)",
        );
        run(
            db,
            "CREATE INDEX favicon_bitmaps_icon_id ON favicon_bitmaps(icon_id)",
        );
        // Enough unrelated data to exercise the index even in a small fixture.
        run(
            db,
            "INSERT INTO favicon_bitmaps(icon_id,image_data) VALUES (-1,zeroblob(300000))",
        );
    }

    #[test]
    fn indexed_mappings_keep_the_first_eight_ties_and_the_same_page_and_site_matches() {
        let folder = Folder::new();
        let db = make(&folder.path().join("Favicons"), &CHROMIUM);
        // The only usable picture is first in table order and ninth in index order.
        for (id, suffix) in "zyxwvutsr".chars().enumerate() {
            map(&db, &format!("https://a/{suffix}"), id as i64 + 1);
        }
        bitmap(&db, 1, 32, &png(32, "first"));
        bitmap(&db, 0, 16, &png(16, "zero"));
        run(
            &db,
            "INSERT INTO icon_mapping(page_url,icon_id) VALUES
            ('https://a.b#x', 1), ('https://a.b?q', NULL), ('http://o''neil', 1),
            (CAST('https://bad/' || X'FF' AS TEXT), NULL)",
        );
        let urls = [
            "https://a/other",
            "https://a.b?q",
            "https://a.b",
            "http://o'neil/",
            "https://bad/\u{fffd}",
        ];
        let read = || marks(&icons(Engine::Chromium, &db, &urls, &|| true).unwrap());
        let scan = read();
        assert_eq!(scan, ["first", "zero", "first", "first", "zero"]);
        indexed(&db);
        assert!(chromium_rows(&db, &urls).is_some());
        assert_eq!(read(), scan);
        run(&db, "INSERT INTO icon_mapping(page_url,icon_id) VALUES (CAST('https://a/other' AS BLOB), NULL)");
        assert!(chromium_rows(&db, &urls).is_none());
        assert_eq!(read()[0], "zero");
    }

    #[test]
    fn unusual_or_large_lookups_keep_the_scan() {
        let folder = Folder::new();
        let db = make(&folder.path().join("Favicons"), &CHROMIUM);
        indexed(&db);
        let urls = ["https://a/"];
        for url in ["", " https://a/", "file:///a", "https://例/"] {
            assert!(chromium_rows(&db, &[url]).is_none());
        }
        run(
            &db,
            "INSERT INTO icon_mapping(id,page_url) VALUES (-7,'https://a/'), (499992,'https://b/')",
        );
        assert!(chromium_rows(&db, &urls).is_some());
        run(&db, "UPDATE icon_mapping SET id = 499993 WHERE id > 0");
        assert!(chromium_rows(&db, &urls).is_none());
        run(&db, "DELETE FROM icon_mapping");
        run(
            &db,
            "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x < 2049)
                  INSERT INTO icon_mapping(page_url) SELECT 'https://a/' || x FROM n",
        );
        assert!(chromium_rows(&db, &urls).is_none());
        run(&db, "DELETE FROM icon_mapping");
        run(
            &db,
            "CREATE INDEX covering ON icon_mapping(page_url,icon_id)",
        );
        assert!(chromium_rows(&db, &urls).is_none());
        run(&db, "DROP INDEX covering");
        run(&db, "DROP INDEX icon_mapping_page_url_idx");
        assert!(chromium_rows(&db, &urls).is_none());
    }

    #[test]
    fn chromium_s_are_read_while_the_browser_has_them_locked() {
        let folder = Folder::new();
        let file = folder.path().join("Favicons");
        let db = make(&file, &CHROMIUM);
        map(&db, "https://a.b/deep/page?q=1", 2);
        map(&db, "https://a.b/", 1);
        map(&db, "https://docs.a.b/sheet", 3);
        bitmap(&db, 1, 16, &png(16, "small"));
        bitmap(&db, 1, 32, &png(32, "front"));
        bitmap(&db, 1, 128, &png(128, "large"));
        bitmap(&db, 2, 16, &png(16, "deep"));
        bitmap(&db, 3, 32, &png(32, "sheet"));
        run(&db, "PRAGMA locking_mode = EXCLUSIVE");
        run(&db, "BEGIN EXCLUSIVE");

        let places: Places = Arc::new([(Engine::Chromium, file)]);
        let mut icons = Icons::new(folder.path().join("own"));
        let pages = [
            ("https://a.b/deep/page?q=1", 0),
            ("https://a.b/another", 0),
            ("https://docs.a.b/other", 0),
            // Another origin each.
            ("http://a.b/", 0),
            ("https://a.b.c/", 0),
            ("file:///C:/a.html", 0),
        ];
        let found = icons.find(&look(&places, &pages), &|| true);
        assert_eq!(marks(&found), ["deep", "front", "sheet", "", "", ""]);
        assert!(!folder.path().join("own").exists());
    }

    #[test]
    fn what_is_no_picture_is_passed_over() {
        let folder = Folder::new();
        let file = folder.path().join("Favicons");
        let db = make(&file, &CHROMIUM);
        let mut cut = png(32, "cut");
        cut.truncate(cut.len() - 5);
        let mut torn = png(32, "torn");
        torn[33..37].copy_from_slice(&u32::MAX.to_be_bytes());
        let bad = [
            b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(),
            b"\x00\x00\x01\x00\x01\x00".to_vec(),
            png(0, "none"),
            png(MAX_SIDE + 1, "large"),
            png(32, &"long".repeat(MAX_BYTES / 4)),
            cut,
            torn,
        ];
        for (at, bytes) in bad.iter().enumerate() {
            assert!(!is_icon(bytes), "{at}");
            // Each says it is just right, and the good one is last.
            bitmap(&db, 1, 32, bytes);
        }
        map(&db, "https://a/", 1);
        map(&db, "https://none/", 2);
        map(&db, "https://null/", 3);
        // The front page's is none, the one of a page behind it is.
        map(&db, "https://b/", 4);
        map(&db, "https://b/behind", 5);
        bitmap(&db, 4, 32, b"<svg/>");
        bitmap(&db, 5, 32, &png(32, "behind"));
        run(
            &db,
            "INSERT INTO favicon_bitmaps (icon_id, width) VALUES (3, 32)",
        );
        let places: Places = Arc::new([(Engine::Chromium, file)]);
        let pages = [
            ("https://a/", 0),
            ("https://none/", 0),
            ("https://null/", 0),
            ("https://b/another", 0),
        ];
        let all = look(&places, &pages);
        let mut icons = Icons::new(folder.path().join("own"));
        let own = marks(&icons.find(&all, &|| true));
        assert_eq!(own, ["", "", "", "behind"]);
        bitmap(&db, 1, 16, &png(16, "good"));
        let own = marks(&icons.find(&all, &|| true));
        assert_eq!(own, ["good", "", "", "behind"]);
        assert_eq!(marks(&icons.find(&all, &|| false)), ["", "", "", ""]);
    }

    #[test]
    fn a_cancelled_scan_neither_retries_nor_marks_the_source_broken() {
        let folder = Folder::new();
        let file = folder.path().join("Favicons");
        let db = make(&file, &CHROMIUM);
        run(
            &db,
            "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<512)
             INSERT INTO icon_mapping(page_url,icon_id) SELECT 'https://other/' || i, 2 FROM n",
        );
        map(&db, "https://a/", 1);
        bitmap(&db, 1, 32, &png(32, "last"));
        let places: Places = Arc::new([
            (Engine::Chromium, file),
            (Engine::Chromium, folder.path().join("missing")),
        ]);
        let all = look(&places, &[("https://a/", 0)]);
        let mut icons = Icons::new(folder.path().join("own"));
        // Give up only once, after find, steady and the first block of rows.
        let checks = Cell::new(0);
        let wants = || checks.replace(checks.get() + 1) != 3;
        assert_eq!(marks(&icons.find(&all, &wants)), [""]);
        assert_eq!(checks.get(), 4);
        assert!(icons.known.is_empty());
        assert_eq!(marks(&icons.find(&all, &|| true)), ["last"]);
    }

    fn firefox(folder: &Folder) -> (PathBuf, Database) {
        let file = folder.path().join("favicons.sqlite");
        let start = [
            "PRAGMA locking_mode = EXCLUSIVE",
            "PRAGMA journal_mode = WAL",
            "PRAGMA wal_autocheckpoint = 0",
        ];
        let db = make(&file, &[&start[..], &FIREFOX].concat());
        let icon = |id: i64, url: &str, width: u32, root: u8, bytes: &[u8]| {
            let bytes = hex(bytes);
            run(&db, &format!("INSERT INTO moz_icons (id, icon_url, width, root, data) VALUES ({id}, '{url}', {width}, {root}, {bytes})"));
        };
        icon(1, "https://a.b/i.png", 16, 0, &png(16, "small"));
        icon(2, "https://a.b/i.png", 48, 0, &png(48, "page"));
        // An SVG file has the largest width there is.
        icon(3, "https://a.b/i.svg", 65535, 0, b"<svg/>");
        icon(4, "https://root/favicon.ico", 32, 1, &png(32, "root"));
        for (page, url) in [(1, "https://a.b/one"), (2, "https://a.b/")] {
            run(
                &db,
                &format!("INSERT INTO moz_pages_w_icons (id, page_url) VALUES ({page}, '{url}')"),
            );
        }
        run(
            &db,
            "INSERT INTO moz_icons_to_pages VALUES (1, 1), (1, 2), (1, 3), (2, 3)",
        );
        (file, db)
    }

    #[test]
    fn firefox_s_are_read_out_of_its_log_and_the_copy_goes_in_the_end() {
        let folder = Folder::new();
        let (file, db) = firefox(&folder);
        let own = folder.path().join("own");
        let places: Places = Arc::new([(Engine::Firefox, file.clone())]);
        let mut icons = Icons::new(own.clone());
        let pages = [
            ("https://a.b/one", 0),
            // The front page has an SVG file alone.
            ("https://a.b/two", 0),
            ("https://root/never/said", 0),
            ("https://else/", 0),
        ];
        let all = look(&places, &pages);
        assert_eq!(
            marks(&icons.find(&all, &|| true)),
            ["page", "page", "root", ""]
        );
        assert!(own.join("0").exists(), "for the next look");
        run(&db, "UPDATE moz_icons SET root = 0");
        assert_eq!(marks(&icons.find(&all, &|| true))[2], "root", "the copy");
        // After the next reading of the histories.
        let places: Places = Arc::new([(Engine::Firefox, file)]);
        assert_eq!(marks(&icons.find(&look(&places, &pages), &|| true))[2], "");
        drop(icons);
        assert!(!own.join("0").exists());
        drop(db);
    }

    #[test]
    fn cancellation_discards_an_unfinished_copy_but_keeps_a_good_one() {
        let folder = Folder::new();
        let (file, db) = firefox(&folder);
        let places: Places = Arc::new([(Engine::Firefox, file)]);
        let all = look(&places, &[("https://a.b/one", 0), ("https://root/", 0)]);
        let own = folder.path().join("own");
        let copy = own.join("0");
        let mut icons = Icons::new(own);
        assert_eq!(marks(&icons.find(&all, &|| !copy.exists())), ["", ""]);
        assert!(!copy.exists());
        assert!(icons.known.is_empty());
        assert_eq!(marks(&icons.find(&all, &|| true)), ["page", "root"]);

        // With the copy ready, stop between the two bitmap queries.
        run(&db, "UPDATE moz_icons SET root = 0");
        let checks = Cell::new(0);
        let wants = || checks.replace(checks.get() + 1) < 3;
        assert_eq!(marks(&icons.find(&all, &wants)), ["", ""]);
        assert_eq!(checks.get(), 4);
        assert_eq!(marks(&icons.find(&all, &|| true)), ["page", "root"]);
        drop(icons);
        assert!(!copy.exists());
    }

    #[test]
    fn a_page_has_the_picture_of_its_own_browser_or_else_of_another() {
        let folder = Folder::new();
        let (firefox, _db) = firefox(&folder);
        let chromium = folder.path().join("Favicons");
        let db = make(&chromium, &CHROMIUM);
        indexed(&db);
        map(&db, "https://a.b/one", 1);
        bitmap(&db, 1, 32, &png(32, "chromium"));
        let broken = folder.path().join("broken");
        folder.write(&broken, b"this is no database, whatever it is called");
        let places: Places = Arc::new([
            (Engine::Chromium, folder.path().join("missing")),
            (Engine::Chromium, broken),
            (Engine::Chromium, chromium),
            (Engine::Firefox, firefox),
        ]);
        let pages = [
            ("https://a.b/one", 2),
            ("https://a.b/one", 3),
            ("https://a.b/one", 0),
            ("https://root/", 1),
            ("https://else/", 2),
        ];
        let mut icons = Icons::new(folder.path().join("own"));
        let found = icons.find(&look(&places, &pages), &|| true);
        assert_eq!(marks(&found), ["chromium", "page", "chromium", "root", ""]);
    }

    #[test]
    fn looks_that_wait_are_one() {
        let places: Places = Arc::new([]);
        let urls = |look: Look| look.pages.into_iter().map(|p| p.url).collect::<Vec<_>>();
        let (old, new) = (look(&places, &[("a", 0)]), look(&places, &[("b", 0)]));
        assert_eq!(urls(old.with(new)), ["b", "a"]);
        let old = look(&places, &[("a", 0)]);
        let again: Places = vec![(Engine::Firefox, PathBuf::new())].into();
        assert_eq!(urls(old.with(look(&again, &[("b", 0)]))), ["b"]);
    }

    #[test]
    #[ignore = "reads the pictures of this computer, and prints how many"]
    fn how_many_there_are_here() {
        let sources = crate::browsers::Folders::own().sources();
        let own = Folder::new();
        let mut pages = Vec::new();
        for (source, about) in sources.iter().enumerate() {
            let own = own.path().join("history");
            let read = crate::read::read(about.browser.engine, &about.file, &own, &|| true);
            let mut visits = read.unwrap_or_default();
            visits.sort_by_key(|v| std::cmp::Reverse(v.time));
            pages.extend(
                visits
                    .into_iter()
                    .take(60)
                    .map(|v| Wanted { url: v.url, source }),
            );
        }
        let look = Look {
            places: places(&sources),
            pages,
        };
        let mut icons = Icons::new(own.path().join("icons"));
        for _ in 0..3 {
            let began = std::time::Instant::now();
            let found = icons.find(&look, &|| true);
            let some = found.iter().flatten().count();
            println!("{some} of {} pages in {:?}", found.len(), began.elapsed());
        }
    }
}
