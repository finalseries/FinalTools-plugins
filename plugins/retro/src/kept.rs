//! What is kept, all of it in the plug-in's own folder: which games there are and when they were played, and for each game what it
//! saved, where it was left, and the spots that the person kept. The files of the games themselves are never written to.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use lang::{tr, Text};
use serde::{Deserialize, Serialize};

use crate::carry::Pair;
use crate::edition::Make;
use crate::esde::Copies;
use crate::hands::Chosen;
use crate::picture::{pack, unpack, Picture};

/// How many spots of one game there are at most. One more takes the place of the oldest.
pub const SPOTS: usize = 12;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The person's folders and files with games as they were before they had a file of their own: [`Folder::places`].
    places: Vec<PathBuf>,
    /// By [`Known::id`].
    pub games: BTreeMap<String, Game>,
    /// What is in the files that were read before, by their path.
    pub known: BTreeMap<PathBuf, Known>,
    /// The keys and the buttons of a pad that the person chose.
    pub keys: Chosen,
    pub pad: Chosen,
    /// From 0 to 100. None is as loud as it comes.
    pub volume: Option<u8>,
    /// What is around a game, when the person chose it. [`Kept::case`] says what it is.
    pub case: Option<Case>,
    /// How it was said before there was more than one handheld. Never set, but kept until another is chosen.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    bare: bool,
}

impl Kept {
    pub fn case(&self) -> Case {
        let before = if self.bare { Case::Bare } else { Case::Drawn };
        self.case.unwrap_or(before)
    }
}

/// What is around a game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Case {
    /// The handheld that is drawn here.
    #[default]
    Drawn,
    /// One as it was sold.
    Photo,
    /// Nothing: the game is as large as the panel.
    Bare,
}

impl Case {
    pub const ALL: [Case; 3] = [Case::Drawn, Case::Photo, Case::Bare];

    pub fn name(self) -> &'static str {
        match self {
            Case::Drawn => tr!("画的掌机", "Illustrated"),
            Case::Photo => tr!("真机样子", "Photo"),
            Case::Bare => tr!("不要外壳", "No Shell"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Game {
    /// When it was last played, in seconds since 1970. 0 is never.
    pub played: u64,
    /// For how long, all in all.
    pub seconds: u64,
    pub spots: Vec<Spot>,
    /// The number that was given to a spot last. None is given twice, or one would have the picture of another.
    pub last_spot: u32,
    /// The person took it out of the library.
    pub hidden: bool,
}

/// A moment that the person kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    pub number: u32,
    pub at: u64,
}

/// A file as it was when it was read. Read again when it is another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub size: u64,
    pub changed: u64,
    /// The game in it, by what it is made of: the same wherever the file is and whatever it is called. None: no game.
    pub id: Option<String>,
    /// It is for the GBA, whose picture is wider.
    pub gba: bool,
    /// What it says of itself, when it is for the GBA. None as well when it was read before that was looked at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub make: Option<Make>,
}

/// One of the pictures of a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Face {
    Cover,
    /// Where it was left.
    Left,
    Spot(u32),
}

impl Face {
    fn file(self) -> String {
        match self {
            Face::Cover => "cover.png".into(),
            Face::Left => "left.png".into(),
            Face::Spot(n) => format!("spot-{n}.png"),
        }
    }
}

/// What says of which picture a cover was made.
const COVER_OF: &str = "cover-of.txt";

/// What tells a picture from every other one, and from itself before it was changed.
pub fn mark(art: &Path) -> Option<String> {
    let about = fs::metadata(art).ok()?;
    let times = (about.modified().ok()?, about.created().ok()?);
    Some(format!("{}\n{} {times:?}", art.display(), about.len()))
}

/// The places have a file of their own, because two change it: the panel, and the settings in FinalTools' window.
const PLACES: &str = "places.json";
/// What the panel shows, for the same reason in a file of its own.
const FRONT: &str = "front.json";
/// The emulators that the person showed.
const EMULATORS: &str = "shown.json";
const MOVES: &str = "moves.json";
const COPIES: &str = "copies.json";
/// Of one game.
const AGREED: &str = "agreed.json";

/// What the panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Front {
    /// The wall of covers.
    #[default]
    Wall,
    /// The person's ES-DE.
    EsDe,
}

/// When they could not be changed, for the person.
pub const CANNOT: Text = Text::new(
    "没能记住这次的改动，磁盘可能满了或不能写入",
    "Couldn’t save this change. The disk may be full or read-only",
);

/// One after the other.
static CHANGES: Mutex<()> = Mutex::new(());

/// The plug-in's folder.
/// An emulator that the person showed: what ES-DE's lists call it, as several have a program of the same name, and where it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub name: String,
    pub program: PathBuf,
}

#[derive(Clone, Debug)]
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(folder: &Path) -> Folder {
        Folder(folder.into())
    }

    /// What was kept. The one before it when the last was not written to its end.
    pub fn read(&self) -> Kept {
        let read = |name| serde_json::from_slice(&fs::read(self.0.join(name)).ok()?).ok();
        read("kept.json")
            .or_else(|| read("kept-before.json"))
            .unwrap_or_default()
    }

    pub fn write(&self, kept: &Kept) -> io::Result<()> {
        let all = serde_json::to_vec(kept).map_err(io::Error::other)?;
        let path = self.0.join("kept.json");
        if fs::read(&path).is_ok_and(|old| serde_json::from_slice::<Kept>(&old).is_ok()) {
            let _ = fs::copy(&path, self.0.join("kept-before.json"));
        }
        put(&path, &all)
    }

    /// Folders and files with games that the person gave, as they are now.
    pub fn places(&self) -> Vec<PathBuf> {
        self.read_places().unwrap_or_default()
    }

    /// An error is a file that is there and cannot be read now: to write another one would lose what is in it.
    fn read_places(&self) -> io::Result<Vec<PathBuf>> {
        match fs::read(self.0.join(PLACES)) {
            Ok(all) => serde_json::from_slice(&all)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(self.read().places),
            Err(e) => Err(e),
        }
    }

    pub fn add_places(&self, new: &[PathBuf]) -> io::Result<()> {
        self.change_places(|places| append_places(places, new))
    }

    pub fn forget_place(&self, place: &Path) -> io::Result<()> {
        self.change_places(|places| places.retain(|p| p != place))
    }

    /// Has `new` read in the place of another.
    pub fn change_place(&self, place: &Path, new: &Path) -> io::Result<()> {
        self.change_places(|places| {
            let is_there = places.iter().any(|p| p == new);
            match places.iter_mut().find(|p| *p == place) {
                Some(_) if is_there && place == new => {}
                Some(_) if is_there => places.retain(|p| p != place),
                Some(at) => *at = new.into(),
                None if is_there => {}
                None => places.push(new.into()),
            }
        })
    }

    fn change_places(&self, change: impl FnOnce(&mut Vec<PathBuf>)) -> io::Result<()> {
        let _one = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut places = self.read_places()?;
        change(&mut places);
        let all = serde_json::to_vec(&places).map_err(io::Error::other)?;
        put(&self.0.join(PLACES), &all)
    }

    pub fn front(&self) -> Front {
        let read = |all: Vec<u8>| serde_json::from_slice(&all).ok();
        let kept = fs::read(self.0.join(FRONT)).ok().and_then(read);
        kept.unwrap_or_default()
    }

    pub fn set_front(&self, front: Front) -> io::Result<()> {
        let all = serde_json::to_vec(&front).map_err(io::Error::other)?;
        put(&self.0.join(FRONT), &all)
    }

    /// What the person's ES-DE looked like when the panel showed it last.
    pub fn es_de_file(&self) -> PathBuf {
        self.0.join("es-de.png")
    }

    /// The home that the person's ES-DE is given when it comes sooner from there.
    pub fn es_de_home(&self) -> PathBuf {
        self.0.join("es-de")
    }

    /// No larger than it is shown anywhere.
    pub fn put_es_de(&self, picture: &image::RgbaImage) -> io::Result<()> {
        const WIDE: u32 = 1280;
        let (wide, high) = picture.dimensions();
        let small = (wide > WIDE)
            .then(|| image::imageops::thumbnail(picture, WIDE, (high * WIDE / wide).max(1)));
        let mut all = io::Cursor::new(Vec::new());
        let picture = small.as_ref().unwrap_or(picture);
        let done = picture.write_to(&mut all, image::ImageFormat::Png);
        done.map_err(io::Error::other)?;
        put(&self.es_de_file(), all.get_ref())
    }

    /// The last one first.
    pub fn emulators(&self) -> Vec<Shown> {
        self.read_emulators().unwrap_or_default()
    }

    /// An error is as with the places.
    fn read_emulators(&self) -> io::Result<Vec<Shown>> {
        match fs::read(self.0.join(EMULATORS)) {
            Ok(all) => serde_json::from_slice(&all)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    pub fn add_emulator(&self, new: Shown) -> io::Result<()> {
        let _one = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = self.read_emulators()?;
        all.retain(|s| *s != new);
        all.insert(0, new);
        all.truncate(50);
        let all = serde_json::to_vec(&all).map_err(io::Error::other)?;
        put(&self.0.join(EMULATORS), &all)
    }

    /// What was found of large games that may be copies. It is read again when it is lost.
    pub fn copies(&self) -> Copies {
        let read = |all: Vec<u8>| serde_json::from_slice(&all).ok();
        let kept = fs::read(self.0.join(COPIES)).ok().and_then(read);
        kept.unwrap_or_default()
    }

    pub fn put_copies(&self, tells: String, same: bool) -> io::Result<()> {
        let _one = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = self.copies();
        all.insert(tells, same);
        let all = serde_json::to_vec(&all).map_err(io::Error::other)?;
        put(&self.0.join(COPIES), &all)
    }

    /// Forgets all but these.
    pub fn keep_copies(&self, used: &BTreeSet<String>) -> io::Result<()> {
        let _one = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = self.copies();
        let was = all.len();
        all.retain(|tells, _| used.contains(tells));
        if all.len() == was {
            return Ok(());
        }
        let all = serde_json::to_vec(&all).map_err(io::Error::other)?;
        put(&self.0.join(COPIES), &all)
    }

    /// Writes down that the files of a game go to other places, before the first of them does. One file is always whole.
    pub fn begin_move(&self, files: &[Pair]) -> io::Result<()> {
        self.change_moves(|moves| {
            if files.len() > 1 {
                moves.push(files.into());
            }
        })
    }

    /// All of them are where they were, or where they were to be.
    pub fn end_move(&self, files: &[Pair]) -> io::Result<()> {
        self.change_moves(|moves| moves.retain(|m| m != files))
    }

    /// Files that went to another place without the others of their game, which are still where they were.
    pub fn apart(&self) -> Vec<PathBuf> {
        let mut apart = Vec::new();
        let _ = self.change_moves(|moves| {
            moves.retain(|files| {
                // It is over when all of it is in one place. What is on a drive that is not there now may still be apart.
                let is_whole = files.iter().all(|(from, _)| from.is_file())
                    || files.iter().all(|(_, to)| to.is_file());
                let is_old = |(from, to): &Pair| from.is_file() && !to.exists();
                let is_new = |(from, to): &&Pair| to.is_file() && !from.exists();
                let new = files.iter().filter(is_new).map(|(_, to)| to.clone());
                let new: Vec<_> = new.collect();
                if files.iter().any(is_old) {
                    apart.extend(new);
                }
                !is_whole
            });
        });
        apart
    }

    fn change_moves(&self, change: impl FnOnce(&mut Vec<Vec<Pair>>)) -> io::Result<()> {
        let _one = CHANGES.lock().unwrap_or_else(PoisonError::into_inner);
        let path = self.0.join(MOVES);
        let was: Vec<Vec<Pair>> = match fs::read(&path) {
            Ok(all) => serde_json::from_slice(&all).unwrap_or_default(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let mut moves = was.clone();
        change(&mut moves);
        match moves.is_empty() {
            _ if moves == was => Ok(()),
            true => gone(&path),
            false => put(
                &path,
                &serde_json::to_vec(&moves).map_err(io::Error::other)?,
            ),
        }
    }

    fn game(&self, id: &str) -> PathBuf {
        self.0.join("games").join(id)
    }

    pub fn face_file(&self, id: &str, face: Face) -> PathBuf {
        self.game(id).join(face.file())
    }

    pub fn face(&self, id: &str, face: Face) -> Option<Picture> {
        Picture::from_png(&fs::read(self.face_file(id, face)).ok()?)
    }

    /// `most` of these games, without those that have no cover: the one that was played last first.
    pub fn covers(&self, games: BTreeSet<String>, most: usize) -> Vec<String> {
        let kept = self.read().games;
        let about = |id: String| (kept.get(&id).cloned().unwrap_or_default(), id);
        let all = games.into_iter().map(about).filter(|(g, _)| !g.hidden);
        let mut all: Vec<_> = all.map(|(g, id)| (Reverse(g.played), id)).collect();
        all.sort();
        let ids = all.into_iter().map(|(_, id)| id);
        ids.filter(|id| self.has_cover(id)).take(most).collect()
    }

    pub fn has_cover(&self, id: &str) -> bool {
        self.game(id).join(Face::Cover.file()).is_file()
    }

    /// Whether the cover was made of this picture, by its [`mark`].
    pub fn has_cover_of(&self, id: &str, mark: &str) -> bool {
        let of = fs::read(self.game(id).join(COVER_OF));
        self.has_cover(id) && of.is_ok_and(|of| of == mark.as_bytes())
    }

    pub fn put_cover_of(&self, id: &str, mark: &str, picture: &Picture) -> io::Result<()> {
        let of = self.game(id).join(COVER_OF);
        // When it ends in between, it is made again.
        gone(&of)?;
        self.put_face(id, Face::Cover, picture)?;
        put(&of, mark.as_bytes())
    }

    pub fn forget_cover(&self, id: &str) -> io::Result<()> {
        gone(&self.game(id).join(COVER_OF))?;
        gone(&self.game(id).join(Face::Cover.file()))
    }

    pub fn put_face(&self, id: &str, face: Face, picture: &Picture) -> io::Result<()> {
        let png = picture
            .to_png()
            .ok_or_else(|| io::Error::other("no picture"))?;
        put(&self.game(id).join(face.file()), &png)
    }

    /// What the game saved by itself. An error is a save that is there and cannot be read: to go on without it would lose it.
    pub fn save(&self, id: &str) -> io::Result<Vec<u8>> {
        match fs::read(self.save_file(id)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            read => read,
        }
    }

    pub fn put_save(&self, id: &str, save: &[u8]) -> io::Result<()> {
        put(&self.save_file(id), save)
    }

    /// One of another emulator, which is as old as it was there.
    pub fn put_save_at(&self, id: &str, save: &[u8], changed: SystemTime) -> io::Result<()> {
        put_at(&self.save_file(id), save, changed)
    }

    pub fn save_file(&self, id: &str) -> PathBuf {
        self.game(id).join("game.sav")
    }

    /// The saves once more, called as the games are, for the person to look at, copy and replace.
    pub fn saves(&self) -> PathBuf {
        self.0.join("saves")
    }

    /// Saves that others were written over.
    pub fn backups(&self) -> PathBuf {
        self.0.join("backups")
    }

    /// What was in the files of other emulators when both had the same, by [`crate::share`]. Without it the person is asked.
    pub fn agreed(&self, id: &str) -> BTreeMap<PathBuf, String> {
        let read = |all: Vec<u8>| serde_json::from_slice(&all).ok();
        let kept = fs::read(self.game(id).join(AGREED)).ok().and_then(read);
        kept.unwrap_or_default()
    }

    pub fn put_agreed(&self, id: &str, agreed: &BTreeMap<PathBuf, String>) -> io::Result<()> {
        let all = serde_json::to_vec(agreed).map_err(io::Error::other)?;
        put(&self.game(id).join(AGREED), &all)
    }

    /// Keeps the save as it is now beside it, for whoever has to help when a game broke its own.
    pub fn copy_save(&self, id: &str) -> io::Result<()> {
        match self.save(id)? {
            none if none.is_empty() => Ok(()),
            save => put(&self.game(id).join("game-before.sav"), &save),
        }
    }

    /// Where the game was left. None when it never was. An error is a moment that is there and cannot be read, of the kind
    /// `InvalidData` when what is in the file is no moment.
    pub fn left(&self, id: &str) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.game(id).join("left.moment")) {
            Ok(packed) => match unpack(&packed) {
                Some(moment) => Ok(Some(moment)),
                None => Err(io::ErrorKind::InvalidData.into()),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Puts a moment that cannot be gone to out of the way, and does not throw it away, nor one from before.
    pub fn put_left_aside(&self, id: &str) -> io::Result<()> {
        let game = self.game(id);
        let names = (1..).map(|n| game.join(format!("left-broken-{n}.moment")));
        let mut free = names.filter(|p| !p.exists());
        let aside = free.next().ok_or(io::ErrorKind::AlreadyExists)?;
        fs::rename(game.join("left.moment"), aside)
    }

    /// The game goes on from a newer save. To go back to that moment by mistake would lose it again.
    pub fn forget_left(&self, id: &str) -> io::Result<()> {
        gone(&self.game(id).join("left.moment"))
    }

    pub fn put_left(&self, id: &str, moment: &[u8], picture: &Picture) -> io::Result<()> {
        put(&self.game(id).join("left.moment"), &pack(moment))?;
        self.put_face(id, Face::Left, picture)
    }

    pub fn spot(&self, id: &str, number: u32) -> Option<Vec<u8>> {
        unpack(&fs::read(self.game(id).join(format!("spot-{number}.moment"))).ok()?)
    }

    /// All of it, or nothing stays.
    pub fn put_spot(
        &self,
        id: &str,
        number: u32,
        moment: &[u8],
        picture: &Picture,
    ) -> io::Result<()> {
        let path = self.game(id).join(format!("spot-{number}.moment"));
        let done = self
            .put_face(id, Face::Spot(number), picture)
            .and_then(|()| put(&path, &pack(moment)));
        if done.is_err() {
            self.forget_spot(id, number);
        }
        done
    }

    pub fn forget_spot(&self, id: &str, number: u32) {
        let game = self.game(id);
        let _ = fs::remove_file(game.join(format!("spot-{number}.moment")));
        let _ = fs::remove_file(game.join(Face::Spot(number).file()));
    }
}

fn append_places(places: &mut Vec<PathBuf>, new: &[PathBuf]) {
    // A few paths are cheaper to check directly.
    if new.len() <= 4 {
        for place in new {
            if !places.contains(place) {
                places.push(place.clone());
            }
        }
        return;
    }

    // Equal drive-relative paths like C:one and C:./one can hash differently on Windows.
    // Index only the selection, then take each remaining path at its first occurrence.
    let mut pending: BTreeSet<_> = new.iter().collect();
    for place in places.iter() {
        pending.remove(place);
        if pending.is_empty() {
            return;
        }
    }
    places.extend(new.iter().filter(|p| pending.remove(*p)).cloned());
}

/// Takes a file away. It is no error when there is none.
fn gone(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Writes a file whole or not at all: what was there stays until the new one is on the disk.
fn put(path: &Path, all: &[u8]) -> io::Result<()> {
    write_whole(path, all, None)
}

/// The same for one that was last changed at another time.
pub fn put_at(path: &Path, all: &[u8], changed: SystemTime) -> io::Result<()> {
    write_whole(path, all, Some(changed))
}

fn write_whole(path: &Path, all: &[u8], changed: Option<SystemTime>) -> io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    // In the folder of another program it has a name that nobody else gives.
    let beside = match changed {
        None => path.with_extension("new"),
        Some(_) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            path.with_file_name(format!("{name}.ft-new"))
        }
    };
    let write = || {
        let mut file = fs::File::create(&beside)?;
        file.write_all(all)?;
        if let Some(changed) = changed {
            file.set_modified(changed)?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&beside, path)
    };
    let done = write();
    if done.is_err() {
        let _ = fs::remove_file(&beside);
    }
    done
}

impl Kept {
    pub fn game(&mut self, id: &str) -> &mut Game {
        self.games.entry(id.into()).or_default()
    }
}

impl Game {
    /// A number for one more spot, which is not among the others before it is on the disk.
    pub fn new_spot(&mut self, at: u64) -> Spot {
        let most = self.spots.iter().map(|s| s.number).max().unwrap_or(0);
        self.last_spot = self.last_spot.max(most) + 1;
        Spot {
            number: self.last_spot,
            at,
        }
    }

    /// Puts it with the others, by its number: one may be told of after a later one. The one that is to go for it.
    pub fn add_spot(&mut self, spot: Spot) -> Option<u32> {
        let at = self.spots.partition_point(|s| s.number < spot.number);
        self.spots.insert(at, spot);
        (self.spots.len() > SPOTS).then(|| self.spots.remove(0).number)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::picture::dusk;

    /// A folder that goes with the test.
    pub struct Temporary(pub PathBuf);

    impl Temporary {
        pub fn new() -> Temporary {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let own = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("ft-retro-{}-{own}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir_all(&folder).unwrap();
            Temporary(folder)
        }
    }

    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The file, for nobody else to read. Its cover may still be made from it, so it is tried for a while.
    pub fn held(file: &Path) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARED: i32 = 32;
        let began = std::time::Instant::now();
        loop {
            match fs::File::options().read(true).share_mode(0).open(file) {
                Err(e) if e.raw_os_error() == Some(SHARED) && began.elapsed().as_secs() < 10 => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                held => return held.unwrap(),
            }
        }
    }

    #[test]
    fn what_is_kept_is_there_again() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        assert_eq!(folder.read(), Kept::default());
        let mut kept = Kept::default();
        kept.game("abc").seconds = 12;
        folder.write(&kept).unwrap();
        assert_eq!(folder.read(), kept);

        // Broken by something else: the one before it is as good as there is.
        kept.game("abc").seconds = 13;
        folder.write(&kept).unwrap();
        fs::write(own.0.join("kept.json"), b"{\"places\": [").unwrap();
        assert_eq!(folder.read().games["abc"].seconds, 12);
        folder.write(&kept).unwrap();
        assert_eq!(folder.read(), kept);
    }

    #[test]
    fn adding_places_keeps_old_duplicates_and_the_first_spelling_in_order() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        fs::write(own.0.join("kept.json"), r#"{"places":["games","games/"]}"#).unwrap();
        let paths = [
            "z/./one.gb",
            "games",
            "a.gb",
            "z/one.gb",
            "a.gb",
            "games/two.gb",
        ]
        .map(PathBuf::from);
        folder.add_places(&paths).unwrap();
        folder.add_places(&paths).unwrap();
        let places = folder.places();
        let names: Vec<_> = places.iter().map(|p| p.as_os_str()).collect();
        assert_eq!(
            names,
            ["games", "games/", "z/./one.gb", "a.gb", "games/two.gb"]
        );
    }

    #[cfg(windows)]
    #[test]
    fn adding_places_uses_windows_path_equality_even_without_unicode() {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;

        let unusual = |unit| PathBuf::from(OsString::from_wide(&[unit]));
        let paths = [
            PathBuf::from(r"\\server\share\one.gb"),
            PathBuf::from(r"\\server\share\.\one.gb"),
            PathBuf::from(r"C:\games\A.gb"),
            PathBuf::from("c:/games/A.gb"),
            PathBuf::from("C:/games/a.gb"),
            PathBuf::from("C:one"),
            PathBuf::from("C:./one"),
            unusual(0xd800),
            unusual(0xd801),
            unusual(0xd800),
        ];
        let mut places = Vec::new();
        append_places(&mut places, &paths);
        assert_eq!(places, [0, 2, 4, 5, 7, 8].map(|i| paths[i].clone()));

        // A path that JSON cannot represent must not overwrite an existing list.
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        folder.add_places(&paths[..1]).unwrap();
        assert!(folder.add_places(&paths).is_err());
        assert_eq!(folder.places(), paths[..1]);
    }

    #[test]
    fn folders_from_before_they_had_a_file_stay() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        assert!(folder.places().is_empty());
        fs::write(own.0.join("kept.json"), r#"{ "places": ["C:/games"] }"#).unwrap();
        // Written again for something else, they are still there.
        folder.write(&folder.read()).unwrap();
        assert_eq!(folder.places(), [Path::new("C:/games")]);
        let more = ["D:/more".into(), "C:/games".into()];
        folder.add_places(&more).unwrap();
        folder.forget_place(Path::new("C:/games")).unwrap();
        // It does not come back out of the old file.
        folder.write(&folder.read()).unwrap();
        assert_eq!(folder.places(), [Path::new("D:/more")]);
        folder.forget_place(Path::new("D:/more")).unwrap();
        assert!(folder.places().is_empty());
        // What is there and cannot be read is not written over.
        fs::write(own.0.join(PLACES), "[\"C:/ga").unwrap();
        assert!(folder.places().is_empty() && folder.add_places(&more).is_err());
        assert_eq!(fs::read(own.0.join(PLACES)).unwrap(), b"[\"C:/ga");
        fs::remove_file(own.0.join(PLACES)).unwrap();
        fs::create_dir(own.0.join(PLACES)).unwrap();
        assert!(folder.add_places(&more).is_err());
        assert!(own.0.join(PLACES).is_dir());
    }

    #[test]
    fn a_game_in_two_places_is_told_of_until_it_is_together() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0.join("own"));
        let files = ["A.cue", "A.bin"].map(|n| (own.0.join(n), own.0.join("psx").join(n)));
        fs::create_dir(own.0.join("psx")).unwrap();
        for (from, _) in &files {
            fs::write(from, "x").unwrap();
        }
        folder.begin_move(&files).unwrap();
        // It ends here, after the first of them.
        fs::rename(&files[0].0, &files[0].1).unwrap();
        for _ in 0..2 {
            assert_eq!(folder.apart(), [files[0].1.clone()]);
        }
        // The drive is taken out, and comes again.
        let (out, aside) = (own.0.join("psx"), own.0.join("aside"));
        fs::create_dir(&aside).unwrap();
        for (one, other) in [(0, 1), (1, 0)] {
            let of = |n| match n {
                0 => [out.join("A.cue"), files[1].0.clone()],
                _ => ["A.cue", "A.bin"].map(|f| aside.join(f)),
            };
            for (from, to) in of(one).iter().zip(of(other)) {
                fs::rename(from, to).unwrap();
            }
            assert_eq!(folder.apart().len(), one, "{one}");
        }
        fs::rename(&files[0].1, &files[0].0).unwrap();
        assert!(folder.apart().is_empty() && !own.0.join("own").join(MOVES).exists());
        folder.begin_move(&files).unwrap();
        folder.end_move(&files).unwrap();
        assert!(!own.0.join("own").join(MOVES).exists());
        // One that is there as a whole is as good.
        folder.begin_move(&files).unwrap();
        for (from, to) in &files {
            fs::rename(from, to).unwrap();
        }
        assert!(folder.apart().is_empty());
    }

    #[test]
    fn emulators_that_were_shown_are_kept() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        assert!(folder.emulators().is_empty());
        let shown = |name: &str| Shown {
            name: name.into(),
            program: "C:/a.exe".into(),
        };
        for one in ["A", "B", "A"] {
            folder.add_emulator(shown(one)).unwrap();
        }
        assert_eq!(folder.emulators(), ["A", "B"].map(shown));
        // What cannot be read now is not written over.
        fs::write(own.0.join(EMULATORS), "[{").unwrap();
        assert!(folder.add_emulator(shown("C")).is_err());
        assert_eq!(fs::read(own.0.join(EMULATORS)).unwrap(), b"[{");
    }

    #[test]
    fn what_was_said_before_there_were_more_handhelds_counts() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        let says = |text: &str| {
            fs::write(own.0.join("kept.json"), text).unwrap();
            // Written again for something else, it is still there.
            folder.write(&folder.read()).unwrap();
            folder.read().case()
        };
        assert_eq!(says("{}"), Case::Drawn);
        assert_eq!(says(r#"{ "bare": false }"#), Case::Drawn);
        assert_eq!(says(r#"{ "bare": true }"#), Case::Bare);
        assert_eq!(says(r#"{ "bare": true, "case": "photo" }"#), Case::Photo);
        assert_eq!(says(r#"{ "case": "bare" }"#), Case::Bare);
    }

    #[test]
    fn a_game_has_its_own_things() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        assert!(folder.save("a").unwrap().is_empty());
        assert!(!folder.has_cover("a"));
        folder.put_save("a", b"save").unwrap();
        folder.put_left("a", b"moment", &dusk()).unwrap();
        folder.put_spot("a", 1, b"spot", &dusk()).unwrap();
        assert_eq!(folder.save("a").unwrap(), b"save");
        assert_eq!(folder.left("a").unwrap().unwrap(), b"moment");
        assert_eq!(folder.spot("a", 1).unwrap(), b"spot");
        assert_eq!(folder.face("a", Face::Left), Some(dusk()));
        assert_eq!(folder.face("a", Face::Spot(1)), Some(dusk()));
        assert!(folder.save("b").unwrap().is_empty());
        assert_eq!(folder.left("b").unwrap(), None);
        // One that is broken is not the same as none.
        fs::write(own.0.join("games/a/left.moment"), b"no moment").unwrap();
        let broken = folder.left("a").unwrap_err();
        assert_eq!(broken.kind(), io::ErrorKind::InvalidData);
        folder.put_left_aside("a").unwrap();
        assert_eq!(folder.left("a").unwrap(), None);
        // Nor is the one that was put aside before thrown away.
        fs::write(own.0.join("games/a/left.moment"), b"another").unwrap();
        folder.put_left_aside("a").unwrap();
        let aside = |n| fs::read(own.0.join(format!("games/a/left-broken-{n}.moment")));
        assert_eq!(aside(1).unwrap(), b"no moment");
        assert_eq!(aside(2).unwrap(), b"another");
        folder.forget_spot("a", 1);
        assert_eq!(folder.spot("a", 1), None);
        // Of one that could not be written nothing stays.
        fs::create_dir_all(own.0.join("games/e/spot-1.moment/in the way")).unwrap();
        assert!(folder.put_spot("e", 1, b"spot", &dusk()).is_err());
        assert_eq!(fs::read_dir(own.0.join("games/e")).unwrap().count(), 1);
        // A folder where the save should be: it is there, and cannot be read.
        fs::create_dir_all(own.0.join("games/c/game.sav")).unwrap();
        assert!(folder.save("c").is_err() && folder.copy_save("c").is_err());
        fs::create_dir_all(own.0.join("games/d/left.moment")).unwrap();
        let there = folder.left("d").unwrap_err();
        assert_ne!(there.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn the_oldest_spot_gives_way() {
        let mut game = Game::default();
        for n in 1..=SPOTS as u32 {
            let spot = game.new_spot(n.into());
            assert_eq!((spot.number, game.add_spot(spot)), (n, None));
        }
        let spot = game.new_spot(99);
        // Until it is written the oldest is still there.
        assert_eq!((game.spots.len(), game.spots[0].number), (SPOTS, 1));
        assert_eq!(game.add_spot(spot), Some(1));
        assert_eq!((game.spots.len(), game.spots[0].number), (SPOTS, 2));
        // The number of one that went is not given again.
        game.spots.pop();
        let early = game.new_spot(99);
        assert_eq!(early.number, SPOTS as u32 + 2);
        // A later one is there first. All the same it is the later one.
        let late = game.new_spot(98);
        assert_eq!(game.add_spot(late), None);
        assert_eq!(game.add_spot(early), Some(2));
        let last: Vec<_> = game.spots.iter().rev().take(2).copied().collect();
        assert_eq!(last, [late, early]);
    }
}
