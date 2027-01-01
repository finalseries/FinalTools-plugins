//! The canvases in the plug-in's own folder: a file each, and a copy of every picture that is on one, so that a drawing can go
//! on from it whatever became of the file in the Downloads folder.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;

use image::ImageDecoder;
use lang::{tr, Text};
use serde::{Deserialize, Serialize};

use super::graph::{Draw, Graph, Id, Kind};
use crate::api::Format;
use crate::picture::{self, Origin};

const VERSION: u32 = 1;
/// A canvas is some thousand bytes, and more with long texts.
const MOST: u64 = 32 << 20;
/// Pictures of one drawing that are kept to be chosen from.
pub const VERSIONS: usize = 12;

/// Where the person looks: what of the canvas is in the window's corner, and how large it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub x: f32,
    pub y: f32,
    pub k: f32,
}

/// A picture that a service made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Made {
    /// Its name among the copies.
    pub file: String,
    pub size: (u32, u32),
    /// See [`Graph::recipe`].
    pub recipe: String,
    pub origin: Origin,
    /// What was sent in place of the person's words, if it was said better.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// Where it was saved for the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
}

/// What came of a drawing so far, and which of it counts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Results {
    pub all: Vec<Made>,
    pub at: usize,
}

impl Results {
    pub fn now(&self) -> Option<&Made> {
        self.all.get(self.at)
    }

    /// One more, which counts from now on if `chosen`.
    pub fn add(&mut self, made: Made, chosen: bool) {
        self.all.push(made);
        if chosen {
            self.at = self.all.len() - 1;
        }
        if self.all.len() > VERSIONS {
            // The oldest one that is not looked at.
            let oldest = usize::from(self.at == 0);
            self.all.remove(oldest);
            self.at -= usize::from(self.at > oldest);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Board {
    v: u32,
    pub graph: Graph,
    #[serde(default)]
    pub results: BTreeMap<Id, Results>,
    #[serde(default)]
    pub view: Option<View>,
}

impl Board {
    pub fn new(graph: Graph) -> Board {
        Board {
            v: VERSION,
            graph,
            ..Board::default()
        }
    }

    /// The name of the picture a box gives, if it has one.
    pub fn picture(&self, id: Id) -> Option<&str> {
        match &self.graph.node(id)?.kind {
            Kind::Picture(given) => given.file.as_deref(),
            Kind::Draw(_) => Some(&self.results.get(&id)?.now()?.file),
            Kind::Words { .. } => None,
        }
    }

    pub fn recipe(&self, id: Id) -> String {
        let picture = |id| self.picture(id).map(String::from);
        self.graph.recipe(id, picture)
    }

    /// Its picture is one of what it says now.
    pub fn right(&self, id: Id) -> bool {
        let made = self.results.get(&id).and_then(Results::now);
        made.is_some_and(|m| m.recipe == self.recipe(id))
    }

    fn files(&self) -> impl Iterator<Item = &str> {
        let given = self.graph.nodes.iter().filter_map(|n| match &n.kind {
            Kind::Picture(given) => given.file.as_deref(),
            _ => None,
        });
        let made = self.results.values().flat_map(|r| &r.all);
        given.chain(made.map(|m| m.file.as_str()))
    }
}

/// Why a canvas cannot be opened.
#[derive(Debug, PartialEq, Eq)]
pub enum Closed {
    /// A later version of the plug-in wrote it.
    Newer,
    Unreadable,
}

/// A canvas in the list.
#[derive(Clone, Debug)]
pub struct Listed {
    pub path: PathBuf,
    pub title: String,
}

/// What is kept for all canvases.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The library's pictures that the person likes, by the names of their files.
    pub liked: BTreeSet<String>,
    /// How the last drawing was set, for the next one.
    pub draw: Option<Draw>,
}

#[derive(Clone, Debug)]
pub struct Book {
    folder: PathBuf,
}

impl Book {
    /// `folder` is the plug-in's, and there. It goes with the plug-in and is never made again.
    pub fn new(folder: &Path) -> Book {
        let folder = folder.join("canvas");
        let _ = fs::create_dir(&folder);
        let _ = fs::create_dir(folder.join("pictures"));
        Book { folder }
    }

    fn kept_at(&self) -> PathBuf {
        self.folder.with_file_name("canvas.json")
    }

    pub fn kept(&self) -> Kept {
        let bytes = fs::read(self.kept_at()).ok();
        let kept = bytes.and_then(|b| serde_json::from_slice::<Kept>(&b).ok());
        let mut kept = kept.unwrap_or_default();
        if let Some(draw) = &mut kept.draw {
            draw.mend();
        }
        kept
    }

    pub fn keep(&self, kept: &Kept) -> io::Result<()> {
        write_whole(&self.kept_at(), &serde_json::to_vec(kept)?)
    }

    /// Most recently changed first, with the greater path first on a tie.
    fn recent_paths(&self) -> impl Iterator<Item = PathBuf> {
        let mut all: Vec<_> = self
            .paths()
            .map(|path| {
                let time = fs::metadata(&path).and_then(|m| m.modified());
                (time.unwrap_or(SystemTime::UNIX_EPOCH), path)
            })
            .collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        all.into_iter().map(|(_, path)| path)
    }

    /// Open the first readable canvas in menu order.
    pub fn latest(&self) -> Option<(PathBuf, Board)> {
        self.recent_paths()
            .find_map(|path| read(&path).ok().map(|board| (path, board)))
    }

    /// The one that was changed last first.
    pub fn list(&self) -> Vec<Listed> {
        self.recent_paths()
            .map(|path| {
                let title = match read(&path) {
                    Ok(board) => board
                        .graph
                        .title()
                        .unwrap_or_else(|| tr!("空画布", "Empty Canvas").into()),
                    Err(Closed::Newer) => {
                        tr!("要更新插件才能打开", "Update the extension to open this").into()
                    }
                    Err(Closed::Unreadable) => tr!("打不开的画布", "Can’t be opened").into(),
                };
                Listed { path, title }
            })
            .collect()
    }

    fn paths(&self) -> impl Iterator<Item = PathBuf> {
        let all = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        all.map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
    }

    /// A name that no canvas has.
    pub fn fresh(&self) -> PathBuf {
        self.folder.join(format!("{}.json", unique()))
    }

    pub fn save(&self, path: &Path, board: &Board) -> io::Result<()> {
        write_whole(path, &serde_json::to_vec(board)?)
    }

    pub fn picture(&self, name: &str) -> PathBuf {
        self.folder.join("pictures").join(name)
    }

    /// Keeps a copy of a picture. Gives its name.
    pub fn put(&self, bytes: &[u8]) -> io::Result<String> {
        let kind = Format::of(bytes).ok_or(ErrorKind::InvalidData)?;
        let name = format!("{}.{}", unique(), kind.extension());
        fs::write(self.picture(&name), bytes)?;
        Ok(name)
    }

    /// Takes away the copies that are on no canvas any more. Not while there is a canvas that cannot be read: nobody knows what
    /// is on that.
    pub fn sweep(&self) {
        let mut used = std::collections::HashSet::new();
        for path in self.paths() {
            let Ok(board) = read(&path) else { return };
            used.extend(board.files().map(std::ffi::OsString::from));
        }
        let all = fs::read_dir(self.folder.join("pictures"));
        for file in all.into_iter().flatten().flatten() {
            if !used.contains(&file.file_name()) {
                let _ = fs::remove_file(file.path());
            }
        }
    }
}

/// Whole or not at all.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    let mut file = fs::File::create(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&new, path)
}

pub fn read(path: &Path) -> Result<Board, Closed> {
    #[derive(Deserialize)]
    struct Head {
        v: u32,
    }
    let small = fs::metadata(path).is_ok_and(|m| m.len() <= MOST);
    let bytes = small.then(|| fs::read(path).ok()).flatten();
    let bytes = bytes.ok_or(Closed::Unreadable)?;
    let head: Head = serde_json::from_slice(&bytes).map_err(|_| Closed::Unreadable)?;
    if head.v > VERSION {
        return Err(Closed::Newer);
    }
    let mut board: Board = serde_json::from_slice(&bytes).map_err(|_| Closed::Unreadable)?;
    board.graph.mend();
    let last = board.results.keys().max().copied();
    board.graph.number_from(last.unwrap_or(0));
    // A box that is gone cannot be had back any more.
    let graph = &board.graph;
    board.results.retain(|id, _| graph.draw(*id).is_some());
    for r in board.results.values_mut() {
        r.at = r.at.min(r.all.len().saturating_sub(1));
    }
    let fits = |v: &View| v.x.is_finite() && v.y.is_finite() && v.k.is_finite() && v.k > 0.;
    board.view = board.view.filter(fits);
    Ok(board)
}

/// Later ones come after earlier ones.
fn unique() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.map_or(0, |n| n.as_micros());
    format!("{now:015x}-{next:03x}")
}

/// The size of a picture of the person's as it is seen, or why it cannot be used.
pub fn usable(bytes: &[u8]) -> Result<(u32, u32), Text> {
    let Some(format) = Format::of(bytes) else {
        return Err(Text::new(
            "只能用 PNG、JPG 或 WebP",
            "Only PNG, JPG, and WebP images can be used",
        ));
    };
    if bytes.len() as u64 > crate::MAX_REFERENCE_BYTES {
        return Err(crate::TOO_LARGE);
    }
    let size = match format {
        Format::Webp => {
            let kind = image::ImageFormat::WebP;
            let reader = image::ImageReader::with_format(io::Cursor::new(bytes), kind);
            reader.into_dimensions().ok()
        }
        _ => picture::size(bytes),
    };
    match size {
        Some((w, h)) if picture::complete(bytes) => {
            // A phone writes how it was held.
            let how = orientation(bytes).map_or(1, |o| o.to_exif());
            Ok(if how >= 5 { (h, w) } else { (w, h) })
        }
        _ => Err(Text::new(
            "图片不完整或读不了",
            "This image is incomplete or can’t be read",
        )),
    }
}

fn orientation(bytes: &[u8]) -> Option<image::metadata::Orientation> {
    let reader = image::ImageReader::new(io::Cursor::new(bytes));
    let decoder = reader.with_guessed_format().ok()?.into_decoder();
    decoder.ok()?.orientation().ok()
}

/// Its pixels for the screen, upright, no side longer than `side`.
pub fn pixels(path: &Path, side: u32) -> Option<image::RgbaImage> {
    let bytes = fs::read(path).ok()?;
    let how = orientation(&bytes);
    let mut picture = image::load_from_memory(&bytes).ok()?;
    if picture.width().max(picture.height()) > side {
        picture = picture.thumbnail(side, side);
    }
    if let Some(how) = how {
        picture.apply_orientation(how);
    }
    let mut pixels = picture.into_rgba8();
    // The window has blue first.
    pixels.pixels_mut().for_each(|p| p.0.swap(0, 2));
    Some(pixels)
}

/// A whole picture, the way up it is to be seen.
pub fn upright(bytes: &[u8]) -> Option<image::DynamicImage> {
    let how = orientation(bytes);
    let mut picture = image::load_from_memory(bytes).ok()?;
    if let Some(how) = how {
        picture.apply_orientation(how);
    }
    Some(picture)
}

/// One that was copied somewhere as something the services do not take, as a PNG.
pub fn as_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let picture = image::load_from_memory(bytes).ok()?;
    let mut png = Vec::new();
    let to = &mut io::Cursor::new(&mut png);
    picture.write_to(to, image::ImageFormat::Png).ok()?;
    Some(png)
}

/// Writes a picture into a folder of the person's under a name that is free, marked as one from the Internet.
pub fn give(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let (stem, end) = name.rsplit_once('.').unwrap_or((name, "png"));
    for n in 1..10_000 {
        let name = match n {
            1 => format!("{stem}.{end}"),
            n => format!("{stem} ({n}).{end}"),
        };
        let path = folder.join(name);
        let mut file = match fs::File::create_new(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        if let Err(e) = file.write_all(bytes) {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(e);
        }
        drop(file);
        // Not every disk can keep that.
        let mut note = path.clone().into_os_string();
        note.push(":Zone.Identifier");
        let _ = fs::write(note, "[ZoneTransfer]\r\nZoneId=3\r\n");
        return Ok(path);
    }
    Err(ErrorKind::AlreadyExists.into())
}

pub fn downloads() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    // SAFETY: the path is copied and then given back.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let copy = std::ffi::OsString::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.0.cast()));
        Some(copy.into())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::canvas::graph::tests::draw;
    use crate::canvas::graph::Given;
    use crate::wallet::tests::Folder;

    pub fn png(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
        let mut out = Vec::new();
        let pixels = image::RgbImage::from_pixel(width, height, image::Rgb(color));
        let kind = image::ImageFormat::Png;
        pixels
            .write_to(&mut io::Cursor::new(&mut out), kind)
            .unwrap();
        out
    }

    pub fn made(file: &str, recipe: &str) -> Made {
        Made {
            file: file.into(),
            size: (4, 3),
            recipe: recipe.into(),
            origin: Origin {
                prompt: "猫".into(),
                model: String::new(),
                size: String::new(),
                quality: String::new(),
                created: None,
            },
            said: None,
            path: None,
        }
    }

    #[test]
    fn the_latest_canvas_follows_menu_order_and_is_read_anew() {
        let folder = Folder::new();
        let book = Book::new(&folder.0);
        assert_eq!(book.latest(), None);
        let board = Board::new(Graph::default());
        let save = |name: &str, seconds| {
            let path = book.folder.join(name);
            fs::write(&path, serde_json::to_vec(&board).unwrap()).unwrap();
            let time = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(time)
                .unwrap();
            path
        };
        let older = save("z.json", 100);
        let first = save("a.json", 200);
        let last = save("b.json", 200);
        save("other.JSON", 300);
        save("draft.new", 300);
        let listed: Vec<_> = book.list().into_iter().map(|l| l.path).collect();
        let expected = [last, first, older];
        assert_eq!(listed, expected);
        for path in expected {
            assert_eq!(book.latest(), Some((path.clone(), board.clone())));
            fs::remove_file(path).unwrap();
        }
        assert_eq!(book.latest(), None);
    }

    #[test]
    fn opening_the_latest_skips_unreadable_canvases_and_leaves_them_alone() {
        let folder = Folder::new();
        let book = Book::new(&folder.0);
        let path = book.fresh();
        let mut board = Board::new(Graph::default());
        board.graph.add(0., 0., draw("猫"));
        board.view = Some(View {
            x: 0.,
            y: 0.,
            k: -1.,
        });
        book.save(&path, &board).unwrap();
        let bytes = fs::read(&path).unwrap();
        let newer = book.fresh();
        let broken = book.fresh();
        let large = book.fresh();
        fs::write(&newer, r#"{"v":2}"#).unwrap();
        fs::write(&broken, "{").unwrap();
        fs::File::create_new(&large)
            .unwrap()
            .set_len(MOST + 1)
            .unwrap();

        board.view = None;
        assert_eq!(book.latest(), Some((path.clone(), board)));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::remove_file(path).unwrap();
        assert_eq!(book.latest(), None);
        assert_eq!(fs::read(&newer).unwrap(), br#"{"v":2}"#);
        assert_eq!(fs::read(&broken).unwrap(), b"{");
        assert_eq!(fs::metadata(&large).unwrap().len(), MOST + 1);
        let list = book.list();
        assert_eq!(list.len(), 3);
        for item in list {
            let title = if item.path == newer {
                "要更新插件才能打开"
            } else {
                "打不开的画布"
            };
            assert_eq!(item.title, title);
        }
    }

    #[test]
    fn a_canvas_comes_back_and_its_pictures_stay() {
        let folder = Folder::new();
        let book = Book::new(&folder.0);
        let (mine, own) = (png(4, 3, [9; 3]), png(5, 5, [1; 3]));
        let (mine, own) = (book.put(&mine).unwrap(), book.put(&own).unwrap());
        let gone = book.put(&png(1, 1, [0; 3])).unwrap();
        let mut graph = Graph::default();
        let from = graph.add(
            0.,
            0.,
            Kind::Picture(Given {
                file: Some(mine.clone()),
                name: "我的.png".into(),
                size: (4, 3),
                path: None,
            }),
        );
        let to = graph.add(300., 0., draw("画\n两行"));
        graph.link(from, to).unwrap();
        let mut board = Board::new(graph);
        assert!(!board.right(to));
        let recipe = board.recipe(to);
        board
            .results
            .entry(to)
            .or_default()
            .add(made(&own, &recipe), true);
        board.view = Some(View {
            x: 1.,
            y: 2.,
            k: 0.5,
        });
        assert!(board.right(to));
        assert_eq!(board.picture(to), Some(own.as_str()));
        let path = book.fresh();
        book.save(&path, &board).unwrap();
        assert_eq!(read(&path), Ok(board.clone()));
        let list = book.list();
        assert_eq!((list.len(), list[0].title.as_str()), (1, "画"));
        book.sweep();
        let there = |name: &str| book.picture(name).exists();
        assert!(there(&mine) && there(&own) && !there(&gone));

        // One that cannot be read may have pictures of its own.
        let extra = book.put(&png(1, 1, [0; 3])).unwrap();
        let other = book.fresh();
        fs::write(&other, r#"{"v": 2, "graph": 7}"#).unwrap();
        assert_eq!(read(&other), Err(Closed::Newer));
        book.sweep();
        assert!(there(&extra));
        fs::write(&other, "{").unwrap();
        assert_eq!(read(&other), Err(Closed::Unreadable));
        book.sweep();
        assert!(there(&extra));
        *board.graph.text_mut(to).unwrap() = "别的".into();
        assert!(!board.right(to), "it says something else now");
    }

    #[test]
    fn sweep_keeps_shared_and_older_pictures_by_exact_name() {
        let folder = Folder::new();
        let book = Book::new(&folder.0);
        for name in ["猫.png", "é.png", "e\u{301}.png", "other.png"] {
            fs::write(book.picture(name), b"picture").unwrap();
        }
        for older in ["é.png", "other.png"] {
            let mut board = Board::new(Graph::default());
            let id = board.graph.add(0., 0., draw("猫"));
            let results = board.results.entry(id).or_default();
            results.add(made(older, ""), false);
            results.add(made("猫.png", ""), true);
            book.save(&book.fresh(), &board).unwrap();
        }

        book.sweep();
        for name in ["猫.png", "é.png", "other.png"] {
            assert!(book.picture(name).exists());
        }
        assert!(!book.picture("e\u{301}.png").exists());
    }

    #[test]
    fn the_one_that_is_looked_at_never_goes() {
        let mut r = Results::default();
        for n in 0..VERSIONS {
            r.add(made(&n.to_string(), ""), n == 0);
        }
        assert_eq!((r.at, r.all.len()), (0, VERSIONS));
        r.add(made("new", ""), false);
        assert_eq!(r.now().unwrap().file, "0");
        assert_eq!(r.all[1].file, "2");
        r.at = 5;
        let has = r.now().unwrap().file.clone();
        r.add(made("newer", ""), false);
        assert_eq!(r.now().unwrap().file, has);
        r.add(made("newest", ""), true);
        assert_eq!(
            (r.now().unwrap().file.as_str(), r.all.len()),
            ("newest", VERSIONS)
        );
    }

    #[test]
    fn a_picture_takes_no_other_file_s_name() {
        let folder = Folder::new();
        let first = give(&folder.0, "猫_1x1.png", b"1").unwrap();
        let second = give(&folder.0, "猫_1x1.png", b"2").unwrap();
        assert_eq!(second.file_name().unwrap(), "猫_1x1 (2).png");
        assert_eq!(
            (fs::read(first).unwrap(), fs::read(second).unwrap()),
            (b"1".to_vec(), b"2".to_vec())
        );
        assert!(give(&folder.0.join("none"), "a.png", b"").is_err());
        assert!(downloads().is_some());
    }

    #[test]
    fn only_a_whole_picture_is_taken() {
        let whole = png(6, 4, [7; 3]);
        assert_eq!(usable(&whole), Ok((6, 4)));
        assert!(usable(&whole[..whole.len() - 20]).is_err());
        assert!(usable(b"GIF89a").is_err());
        let mut webp = Vec::new();
        let pixels = image::RgbImage::from_pixel(8, 2, image::Rgb([1; 3]));
        let kind = image::ImageFormat::WebP;
        pixels
            .write_to(&mut io::Cursor::new(&mut webp), kind)
            .unwrap();
        assert_eq!(usable(&webp), Ok((8, 2)));
    }

    #[test]
    fn what_is_liked_and_how_it_was_set_is_kept_beside_the_canvases() {
        let folder = Folder::new();
        let book = Book::new(&folder.0);
        assert_eq!(book.kept(), Kept::default());
        let mut kept = Kept::default();
        kept.liked.insert("猫.png".into());
        kept.draw = Some(Draw {
            rewrite: false,
            ..Draw::default()
        });
        book.keep(&kept).unwrap();
        assert_eq!(book.kept(), kept);
        assert!(book.list().is_empty(), "it is no canvas");
        fs::write(book.kept_at(), "damaged").unwrap();
        assert_eq!(book.kept(), Kept::default());
    }
}
