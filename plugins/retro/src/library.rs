//! The games there are. Files are looked for and read on a thread of its own, which then has a picture made of every game that
//! has none: it is played by nobody for some seconds, and the liveliest moment of it is the cover.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use mgba_core::{button, Game};

use crate::find::{self, File};
use crate::kept::{Face, Folder, Known, Spot};
use crate::mail::Mail;
use crate::picture::Picture;
use crate::win::go_last;

/// A game that there is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub gba: bool,
}

pub struct NewSpot {
    pub id: Arc<str>,
    pub spot: Spot,
    pub picture: Arc<Picture>,
}

pub enum News {
    /// The games, by their names, and what is known of all files now. `all`: every file was read.
    Games {
        games: Vec<Found>,
        known: BTreeMap<PathBuf, Known>,
        all: bool,
    },
    /// A cover was made.
    Cover(String, Picture),
    /// A moment that the person wanted to keep was written down, or could not be.
    Spot(NewSpot, bool),
}

/// Goes on until it is dropped.
pub struct Search {
    ends: Arc<AtomicBool>,
    /// A game is played: that comes first.
    waits: Arc<AtomicBool>,
}

impl Search {
    pub fn wait(&self, on: bool) {
        self.waits.store(on, Ordering::Relaxed);
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::Relaxed);
    }
}

pub fn search(
    places: Vec<PathBuf>,
    known: BTreeMap<PathBuf, Known>,
    folder: Folder,
    waits: bool,
    news: Mail<News>,
) -> Search {
    let search = Search {
        ends: Arc::default(),
        waits: Arc::new(AtomicBool::new(waits)),
    };
    let (ends, waits) = (search.ends.clone(), search.waits.clone());
    std::thread::spawn(move || {
        go_last();
        let goes = || {
            while waits.load(Ordering::Relaxed) && !ends.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(200));
            }
            !ends.load(Ordering::Relaxed)
        };
        run(&places, known, &folder, &goes, &news);
    });
    search
}

fn run(
    places: &[PathBuf],
    mut known: BTreeMap<PathBuf, Known>,
    folder: &Folder,
    goes: &dyn Fn() -> bool,
    news: &Mail<News>,
) {
    let files = find::all(places);
    let is_known = |known: &BTreeMap<PathBuf, Known>, f: &File| {
        let known = known.get(&f.path);
        known.is_some_and(|k| (k.size, k.changed) == (f.size, f.changed))
    };
    let tell = |known: &BTreeMap<PathBuf, Known>, all| {
        let games = games(&files, known);
        news.send(News::Games {
            games: games.clone(),
            known: known.clone(),
            all,
        });
        games
    };
    known.retain(|path, _| files.binary_search_by(|f| f.path.cmp(path)).is_ok());
    let new: Vec<_> = files.iter().filter(|f| !is_known(&known, f)).collect();
    if !new.is_empty() && !known.is_empty() {
        // Those of the last time, at once.
        tell(&known, false);
    }
    for (count, file) in new.into_iter().enumerate() {
        if !goes() {
            return;
        }
        let Ok(rom) = find::read(&file.path) else {
            // Another program may have it just now: it is read the next time.
            known.remove(&file.path);
            continue;
        };
        let gba = rom.as_deref().and_then(find::is_gba);
        known.insert(
            file.path.clone(),
            Known {
                size: file.size,
                changed: file.changed,
                id: rom.filter(|_| gba.is_some()).map(|rom| find::id(&rom)),
                gba: gba.unwrap_or(false),
            },
        );
        if count % 24 == 23 {
            tell(&known, false);
        }
    }
    for game in tell(&known, true) {
        if folder.has_cover(&game.id) {
            continue;
        }
        if !goes() {
            return;
        }
        let rom = find::read(&game.path).ok().flatten();
        let cover = rom.and_then(|rom| cover(rom, goes));
        let Some(cover) = cover else { continue };
        // Made again the next time when it cannot be written.
        let _ = folder.put_face(&game.id, Face::Cover, &cover);
        news.send(News::Cover(game.id, cover));
    }
}

/// Each game once, however many files it is in, by their names.
fn games(files: &[File], known: &BTreeMap<PathBuf, Known>) -> Vec<Found> {
    let mut games: BTreeMap<&str, Found> = BTreeMap::new();
    for file in files {
        let Some(known) = known.get(&file.path) else {
            continue;
        };
        if let Some(id) = &known.id {
            let found = Found {
                id: id.clone(),
                name: find::name(&file.path),
                path: file.path.clone(),
                gba: known.gba,
            };
            // The shortest name has nothing in it that tells copies apart.
            let short = |f: &Found| f.name.chars().count();
            match games.get(id.as_str()) {
                Some(other) if short(other) <= short(&found) => {}
                _ => drop(games.insert(id, found)),
            }
        }
    }
    let mut games: Vec<_> = games.into_values().collect();
    games.sort_by_cached_key(|g| (g.name.to_lowercase(), g.id.clone()));
    games
}

/// The liveliest moment of the first half minute, with a button pressed now and then for those that wait for one.
fn cover(rom: Vec<u8>, goes: &dyn Fn() -> bool) -> Option<Picture> {
    let mut game = Game::open(rom, &[])?;
    let mut best: Option<(usize, Picture)> = None;
    let mut sound = Vec::new();
    for frame in 0..1500 {
        let down = match frame {
            600..606 => button::START,
            900..906 | 1200..1206 => button::A,
            _ => 0,
        };
        game.frame(down);
        if frame % 30 != 29 {
            continue;
        }
        if !goes() {
            return None;
        }
        // It would keep it all.
        sound.clear();
        game.take_sound(&mut sound);
        let picture = Picture::of(&game);
        let lively = picture.liveliness();
        // What comes later has to be clearly better: a title says more about a game than its middle.
        if best.as_ref().is_none_or(|(b, _)| lively * 4 > b * 5) {
            best = Some((lively, picture));
        }
    }
    best.map(|(_, picture)| picture)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::Temporary;
    use crate::tiny;
    use std::cell::Cell;
    use std::fs;

    fn news(mail: &Mail<News>, count: usize) -> Vec<News> {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        let mut cx = Context::from_waker(Waker::noop());
        let mut all = Vec::new();
        while let Poll::Ready(one) = Box::pin(mail.next()).as_mut().poll(&mut cx) {
            all.push(one);
        }
        assert_eq!(all.len(), count);
        all
    }

    #[test]
    fn games_are_read_once_and_get_a_cover() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0.join("own"));
        let place = own.0.join("games");
        fs::create_dir_all(&place).unwrap();
        fs::write(place.join("Beta (World).gba"), tiny::gba()).unwrap();
        fs::write(place.join("alpha.gb"), tiny::gb(1)).unwrap();
        fs::write(place.join("alpha again.gb"), tiny::gb(1)).unwrap();
        fs::write(place.join("no game.gb"), b"nothing").unwrap();
        let mail = Mail::default();
        let places = [place.clone()];
        run(&places, BTreeMap::new(), &folder, &|| true, &mail);
        let all = news(&mail, 3);
        let News::Games { games, known, all } = &all[0] else {
            panic!()
        };
        let names: Vec<_> = games.iter().map(|g| (g.name.as_str(), g.gba)).collect();
        assert_eq!(names, [("alpha", false), ("Beta", true)]);
        assert!(all);
        assert_eq!(known.len(), 4);
        assert!(folder.has_cover(&games[0].id) && folder.has_cover(&games[1].id));

        // The next time nothing of it is done again. One more file is, and one that went is forgotten.
        fs::write(place.join("gamma.gb"), tiny::gb(3)).unwrap();
        fs::remove_file(place.join("alpha again.gb")).unwrap();
        run(&places, known.clone(), &folder, &|| true, &mail);
        let all = news(&mail, 3);
        let counts = all.iter().filter_map(|n| match n {
            News::Games { games, known, all } => Some((games.len(), known.len(), *all)),
            _ => None,
        });
        assert_eq!(counts.collect::<Vec<_>>(), [(2, 3, false), (3, 4, true)]);

        // One that another program has is not taken for no game: the next time it is read.
        let held = {
            use std::os::windows::fs::OpenOptionsExt;
            let mut how = fs::OpenOptions::new();
            how.read(true).share_mode(0);
            how.open(place.join("gamma.gb")).unwrap()
        };
        run(&places, BTreeMap::new(), &folder, &|| true, &mail);
        let News::Games { games, known, .. } = &news(&mail, 1)[0] else {
            panic!()
        };
        assert_eq!((games.len(), known.len()), (2, 3));
        drop(held);
        run(&places, known.clone(), &folder, &|| true, &mail);
        let News::Games { games, .. } = &news(&mail, 2)[1] else {
            panic!()
        };
        assert_eq!(games.len(), 3);

        let asked = Cell::new(0);
        let goes = || asked.replace(asked.get() + 1) < 1;
        run(&places, BTreeMap::new(), &folder, &goes, &mail);
        news(&mail, 0);
    }
}
