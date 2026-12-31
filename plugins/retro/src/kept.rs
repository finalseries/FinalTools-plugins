//! What is kept, all of it in the plug-in's own folder: which games there are and when they were played, and for each game what it
//! saved, where it was left, and the spots that the person kept. The files of the games themselves are never written to.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::hands::Chosen;
use crate::picture::{pack, unpack, Picture};

/// How many spots of one game there are at most. One more takes the place of the oldest.
pub const SPOTS: usize = 12;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// Folders and files with games that the person gave.
    pub places: Vec<PathBuf>,
    /// By [`Known::id`].
    pub games: BTreeMap<String, Game>,
    /// What is in the files that were read before, by their path.
    pub known: BTreeMap<PathBuf, Known>,
    /// The keys and the buttons of a pad that the person chose.
    pub keys: Chosen,
    pub pad: Chosen,
    /// From 0 to 100. None is as loud as it comes.
    pub volume: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Game {
    /// When it was last played, in seconds since 1970. 0 is never.
    pub played: u64,
    /// For how long, all in all.
    pub seconds: u64,
    pub spots: Vec<Spot>,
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

/// The plug-in's folder.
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

    fn game(&self, id: &str) -> PathBuf {
        self.0.join("games").join(id)
    }

    pub fn face(&self, id: &str, face: Face) -> Option<Picture> {
        Picture::from_png(&fs::read(self.game(id).join(face.file())).ok()?)
    }

    pub fn has_cover(&self, id: &str) -> bool {
        self.game(id).join(Face::Cover.file()).is_file()
    }

    pub fn put_face(&self, id: &str, face: Face, picture: &Picture) -> io::Result<()> {
        let png = picture
            .to_png()
            .ok_or_else(|| io::Error::other("no picture"))?;
        put(&self.game(id).join(face.file()), &png)
    }

    /// What the game saved by itself. An error is a save that is there and cannot be read: to go on without it would lose it.
    pub fn save(&self, id: &str) -> io::Result<Vec<u8>> {
        match fs::read(self.game(id).join("game.sav")) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            read => read,
        }
    }

    pub fn put_save(&self, id: &str, save: &[u8]) -> io::Result<()> {
        put(&self.game(id).join("game.sav"), save)
    }

    /// Keeps the save as it is now beside it, for whoever has to help when a game broke its own.
    pub fn copy_save(&self, id: &str) {
        let game = self.game(id);
        let _ = fs::copy(game.join("game.sav"), game.join("game-before.sav"));
    }

    /// Where the game was left.
    pub fn left(&self, id: &str) -> Option<Vec<u8>> {
        unpack(&fs::read(self.game(id).join("left.moment")).ok()?)
    }

    pub fn put_left(&self, id: &str, moment: &[u8], picture: &Picture) -> io::Result<()> {
        put(&self.game(id).join("left.moment"), &pack(moment))?;
        self.put_face(id, Face::Left, picture)
    }

    pub fn spot(&self, id: &str, number: u32) -> Option<Vec<u8>> {
        unpack(&fs::read(self.game(id).join(format!("spot-{number}.moment"))).ok()?)
    }

    pub fn put_spot(
        &self,
        id: &str,
        number: u32,
        moment: &[u8],
        picture: &Picture,
    ) -> io::Result<()> {
        self.put_face(id, Face::Spot(number), picture)?;
        let path = self.game(id).join(format!("spot-{number}.moment"));
        put(&path, &pack(moment))
    }

    pub fn forget_spot(&self, id: &str, number: u32) {
        let game = self.game(id);
        let _ = fs::remove_file(game.join(format!("spot-{number}.moment")));
        let _ = fs::remove_file(game.join(Face::Spot(number).file()));
    }
}

/// Writes a file whole or not at all: what was there stays until the new one is on the disk.
fn put(path: &Path, all: &[u8]) -> io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let beside = path.with_extension("new");
    let mut file = fs::File::create(&beside)?;
    file.write_all(all)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&beside, path)
}

impl Kept {
    pub fn add(&mut self, place: PathBuf) {
        if !self.places.contains(&place) {
            self.places.push(place);
        }
    }

    pub fn game(&mut self, id: &str) -> &mut Game {
        self.games.entry(id.into()).or_default()
    }
}

impl Game {
    /// A place for one more spot, and the one that is to go for it.
    pub fn new_spot(&mut self, at: u64) -> (u32, Option<u32>) {
        let number = self.spots.iter().map(|s| s.number).max().unwrap_or(0) + 1;
        let gone = (self.spots.len() >= SPOTS).then(|| self.spots.remove(0).number);
        self.spots.push(Spot { number, at });
        (number, gone)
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

    #[test]
    fn what_is_kept_is_there_again() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        assert_eq!(folder.read(), Kept::default());
        let mut kept = Kept::default();
        kept.add("C:/games".into());
        kept.add("C:/games".into());
        kept.game("abc").seconds = 12;
        folder.write(&kept).unwrap();
        assert_eq!(folder.read(), kept);
        assert_eq!(kept.places.len(), 1);

        // Broken by something else: the one before it is as good as there is.
        kept.game("abc").seconds = 13;
        folder.write(&kept).unwrap();
        fs::write(own.0.join("kept.json"), b"{\"places\": [").unwrap();
        assert_eq!(folder.read().games["abc"].seconds, 12);
        folder.write(&kept).unwrap();
        assert_eq!(folder.read(), kept);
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
        assert_eq!(folder.left("a").unwrap(), b"moment");
        assert_eq!(folder.spot("a", 1).unwrap(), b"spot");
        assert_eq!(folder.face("a", Face::Left), Some(dusk()));
        assert_eq!(folder.face("a", Face::Spot(1)), Some(dusk()));
        assert!(folder.save("b").unwrap().is_empty());
        assert_eq!(folder.left("b"), None);
        folder.forget_spot("a", 1);
        assert_eq!(folder.spot("a", 1), None);
        // A folder where the save should be: it is there, and cannot be read.
        fs::create_dir_all(own.0.join("games/c/game.sav")).unwrap();
        assert!(folder.save("c").is_err());
    }

    #[test]
    fn the_oldest_spot_gives_way() {
        let mut game = Game::default();
        for n in 1..=SPOTS as u32 {
            assert_eq!(game.new_spot(n.into()), (n, None));
        }
        assert_eq!(game.new_spot(99), (SPOTS as u32 + 1, Some(1)));
        assert_eq!(game.spots.len(), SPOTS);
        assert_eq!(game.spots[0].number, 2);
    }
}
