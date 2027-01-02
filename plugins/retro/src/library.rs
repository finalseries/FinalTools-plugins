//! The games there are. Files are looked for and read on a thread of its own, which then has a picture made of every game that
//! has none: it is played by nobody for some seconds, and the liveliest moment of it is the cover.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use mgba_core::{button, Game};

use crate::edition::Make;
use crate::esde::{self, Away};
use crate::find::{self, File};
use crate::kept::{mark, Face, Folder, Known, Spot};
use crate::mail::Mail;
use crate::picture::{art_shape, Picture};
use crate::setup::Setup;
use crate::win::{go_last, is_far};

/// A game that there is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    /// How wide and how high its cover is, one for the other.
    pub shape: (u32, u32),
    /// It is for another console, and its emulator plays it.
    pub away: Option<Away>,
}

pub struct NewSpot {
    pub id: Arc<str>,
    pub spot: Spot,
    pub picture: Arc<Picture>,
}

/// What a cover is like when there is none.
const NO_ART: (u32, u32) = (4, 3);

pub enum News {
    /// The games, by their names, and what is known of all files now. `all`: every file was read.
    Games {
        games: Vec<Found>,
        known: BTreeMap<PathBuf, Known>,
        all: bool,
        /// The search was given up. Another one is later, and may have told its own before this came.
        old: Arc<AtomicBool>,
    },
    /// A cover was made, or there is none any more.
    Cover(String, Option<Picture>),
    /// The game with this id was handed to its emulator, or why it was not.
    Started(Arc<str>, Result<(), esde::Trouble>),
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

/// Where games are looked for: in what the person gave, and in the folders of EmuDeck and ES-DE.
pub fn places(mut given: Vec<PathBuf>, setup: &Setup) -> Vec<PathBuf> {
    let deck = setup.deck.as_ref().map(|d| d.games.clone());
    // Mostly those of ES-DE are the same.
    let roms = esde::roms(setup).filter(|r| deck.as_ref() != Some(r));
    let games = deck.into_iter().chain(roms);
    given.extend(games.flat_map(|g| find::places(&g)));
    given
}

/// The games that there are now, as far as their files were read before. Nothing waits for the network: what was there the last
/// time is taken to be there still, and of other consoles there are none.
pub fn ids(folder: &Folder, setup: &Setup) -> BTreeSet<String> {
    let places = places(folder.places(), setup).into_iter();
    let (far, near): (Vec<_>, Vec<_>) = places.partition(|p| is_far(p));
    let files = find::all(&near).into_iter();
    let files: BTreeMap<_, _> = files.map(|f| (f.path, (f.size, f.changed))).collect();
    // Another game may be called the same by now.
    let is_there = |path: &PathBuf, known: &Known| {
        files.get(path) == Some(&(known.size, known.changed))
            || far.iter().any(|f| path.starts_with(f))
    };
    let known = folder.read().known.into_iter();
    let own = known.filter(|(path, known)| is_there(path, known));
    let away = esde::games(setup, true, &folder.copies())
        .into_iter()
        .map(|g| g.id);
    own.filter_map(|(_, k)| k.id).chain(away).collect()
}

pub fn search(
    places: Vec<PathBuf>,
    setup: Setup,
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
        run(&places, &setup, known, &folder, (&goes, &ends), &news);
    });
    search
}

fn run(
    places: &[PathBuf],
    setup: &Setup,
    mut known: BTreeMap<PathBuf, Known>,
    folder: &Folder,
    (goes, ends): (&dyn Fn() -> bool, &Arc<AtomicBool>),
    news: &Mail<News>,
) {
    let files = find::all(places);
    let others = away(setup, folder);
    let is_same = |known: &BTreeMap<PathBuf, Known>, f: &File| {
        let known = known.get(&f.path);
        known.is_some_and(|k| (k.size, k.changed) == (f.size, f.changed))
    };
    // One that was read before it was looked what it says of itself is read once more.
    let is_known = |known: &BTreeMap<PathBuf, Known>, f: &File| {
        is_same(known, f)
            && known
                .get(&f.path)
                .is_some_and(|k| !k.gba || k.make.is_some())
    };
    let tell = |known: &BTreeMap<PathBuf, Known>, others: &[Found], all| {
        let mut games = games(&files, known);
        games.extend_from_slice(others);
        games.sort_by_cached_key(|g| (g.name.to_lowercase(), g.id.clone()));
        news.send(News::Games {
            games: games.clone(),
            known: known.clone(),
            all,
            old: ends.clone(),
        });
        games
    };
    known.retain(|path, _| files.binary_search_by(|f| f.path.cmp(path)).is_ok());
    let new: Vec<_> = files.iter().filter(|f| !is_known(&known, f)).collect();
    if !new.is_empty() && !(known.is_empty() && others.is_empty()) {
        // Those of the last time, at once.
        tell(&known, &others, false);
    }
    for (count, file) in new.into_iter().enumerate() {
        if !goes() {
            return;
        }
        let Ok(rom) = find::read(&file.path) else {
            // Another program may have it just now: it is read the next time.
            if !is_same(&known, file) {
                known.remove(&file.path);
            }
            continue;
        };
        let gba = rom.as_deref().and_then(find::is_gba);
        let make = rom.as_deref().filter(|_| gba == Some(true)).map(Make::of);
        known.insert(
            file.path.clone(),
            Known {
                size: file.size,
                changed: file.changed,
                id: rom.filter(|_| gba.is_some()).map(|rom| find::id(&rom)),
                gba: gba.unwrap_or(false),
                make,
            },
        );
        if count % 24 == 23 {
            tell(&known, &others, false);
        }
    }
    let mut games = tell(&known, &others, true);
    // Those that have a picture already are quick.
    games.sort_by_key(|g| g.away.is_none());
    for game in games {
        if let Some(away) = &game.away {
            let art = away.art.as_deref();
            let Some((art, mark)) = art.and_then(|a| Some((a, mark(a)?))) else {
                if folder.has_cover(&game.id) && folder.forget_cover(&game.id).is_ok() {
                    news.send(News::Cover(game.id, None));
                }
                continue;
            };
            if folder.has_cover_of(&game.id, &mark) {
                continue;
            }
            if !goes() {
                return;
            }
            if let Some(cover) = Picture::from_art(art) {
                // Made again the next time when it cannot be written.
                let _ = folder.put_cover_of(&game.id, &mark, &cover);
                news.send(News::Cover(game.id, Some(cover)));
            }
            continue;
        }
        if folder.has_cover(&game.id) {
            continue;
        }
        if !goes() {
            return;
        }
        let rom = find::read(&game.path).ok().flatten();
        if let Some(cover) = rom.and_then(|rom| cover(rom, goes)) {
            let _ = folder.put_face(&game.id, Face::Cover, &cover);
            news.send(News::Cover(game.id, Some(cover)));
        }
    }
    // It may take long, and until then such a game is there twice.
    if esde::read_copies(setup, folder, goes) && goes() {
        tell(&known, &away(setup, folder), true);
    }
}

fn away(setup: &Setup, folder: &Folder) -> Vec<Found> {
    let games = esde::games(setup, false, &folder.copies()).into_iter();
    let found = |mut game: esde::Game| {
        // One that is no picture is as good as none.
        let shape = game.away.art.as_deref().and_then(art_shape);
        game.away.art = game.away.art.filter(|_| shape.is_some());
        Found {
            id: game.id,
            name: game.name,
            path: game.path,
            shape: shape.unwrap_or(NO_ART),
            away: Some(game.away),
        }
    };
    games.map(found).collect()
}

/// Each game once, however many files it is in.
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
                shape: if known.gba { (240, 160) } else { (160, 144) },
                away: None,
            };
            // The shortest name has nothing in it that tells copies apart.
            let short = |f: &Found| f.name.chars().count();
            match games.get(id.as_str()) {
                Some(other) if short(other) <= short(&found) => {}
                _ => drop(games.insert(id, found)),
            }
        }
    }
    games.into_values().collect()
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
        let all = all_news(mail);
        assert_eq!(all.len(), count);
        all
    }

    fn all_news(mail: &Mail<News>) -> Vec<News> {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        let mut cx = Context::from_waker(Waker::noop());
        let mut all = Vec::new();
        while let Poll::Ready(one) = Box::pin(mail.next()).as_mut().poll(&mut cx) {
            all.push(one);
        }
        all
    }

    #[test]
    fn only_games_that_are_there_now_are_told() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0.join("own"));
        let (one, two) = (own.0.join("one"), own.0.join("two"));
        for (place, rom) in [(&one, tiny::gb(1)), (&two, tiny::gb(2))] {
            fs::create_dir_all(place).unwrap();
            fs::write(place.join("game.gb"), rom).unwrap();
        }
        folder.add_places(&[one.clone(), two.clone()]).unwrap();
        // None is known before the files were read.
        assert!(ids(&folder, &Setup::default()).is_empty());
        let mail = Mail::default();
        let places = places(folder.places(), &Setup::default());
        let goes = || true;
        let ends = Arc::default();
        run(
            &places,
            &Setup::default(),
            BTreeMap::new(),
            &folder,
            (&goes, &ends),
            &mail,
        );
        let mut kept = folder.read();
        for one in news(&mail, 3) {
            if let News::Games { known, .. } = one {
                kept.known = known;
            }
        }
        let of = |place: &PathBuf| kept.known[&place.join("game.gb")].id.clone().unwrap();
        let (first, second) = (of(&one), of(&two));
        kept.game(&second).played = 5;
        folder.write(&kept).unwrap();
        let all = ids(&folder, &Setup::default());
        assert_eq!(all, [first.clone(), second.clone()].into());
        assert_eq!(folder.covers(all, 9), [second.clone(), first.clone()]);
        // Another game is called like one of them now, and was not read yet.
        let old = fs::read(two.join("game.gb")).unwrap();
        fs::write(two.join("game.gb"), [tiny::gb(3), vec![0; 9]].concat()).unwrap();
        assert_eq!(ids(&folder, &Setup::default()), [first.clone()].into());
        let about = kept.known.get_mut(&two.join("game.gb")).unwrap();
        fs::write(two.join("game.gb"), old).unwrap();
        about.changed = find::all(std::slice::from_ref(&two))[0].changed;
        // That of a far one is taken to be as it was.
        let far = PathBuf::from(r"\\far\games");
        let of = kept.known[&one.join("game.gb")].clone();
        let other = Known {
            id: Some("far".into()),
            ..of
        };
        kept.known.insert(far.join("game.gb"), other);
        folder.write(&kept).unwrap();
        assert_eq!(ids(&folder, &Setup::default()).len(), 2);
        folder.add_places(std::slice::from_ref(&far)).unwrap();
        assert!(ids(&folder, &Setup::default()).contains("far"));
        folder.forget_place(&far).unwrap();
        // Its cover stays, and is not shown.
        folder.forget_place(&two).unwrap();
        assert_eq!(
            folder.covers(ids(&folder, &Setup::default()), 9).concat(),
            first
        );
        assert!(folder.has_cover(&second));
        kept.game(&first).hidden = true;
        folder.write(&kept).unwrap();
        assert!(folder.covers(ids(&folder, &Setup::default()), 9).is_empty());
    }

    #[test]
    fn what_a_game_says_of_itself_is_looked_up_later_too() {
        use std::os::windows::fs::OpenOptionsExt;

        let own = Temporary::new();
        let folder = Folder::new(&own.0.join("own"));
        let places = [own.0.join("games")];
        fs::create_dir_all(&places[0]).unwrap();
        let (gba, gb) = (places[0].join("a.gba"), places[0].join("b.gb"));
        fs::write(&gba, tiny::gba()).unwrap();
        fs::write(&gb, tiny::gb(1)).unwrap();
        let look = |known| {
            let mail = Mail::default();
            let (setup, ends) = (Setup::default(), Arc::default());
            run(&places, &setup, known, &folder, (&|| true, &ends), &mail);
            let last = all_news(&mail).into_iter().rev().find_map(|one| match one {
                News::Games { known, .. } => Some(known),
                _ => None,
            });
            last.unwrap()
        };
        let whole = look(BTreeMap::new());
        assert_eq!(whole[&gba].make, Some(Make::default()));
        assert_eq!(whole[&gb].make, None);
        // As it was kept before.
        let mut old = whole.clone();
        old.get_mut(&gba).unwrap().make = None;
        let text = serde_json::to_string(&old[&gba]).unwrap();
        assert!(!text.contains("make"));
        assert_eq!(serde_json::from_str::<Known>(&text).unwrap(), old[&gba]);
        // While another program has it, it stays in the library.
        let held = fs::File::options().read(true).share_mode(0).open(&gba);
        assert_eq!(look(old.clone()), old);
        drop(held);
        assert_eq!(look(old), whole);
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
        run(
            &places,
            &Setup::default(),
            BTreeMap::new(),
            &folder,
            (&|| true, &Arc::default()),
            &mail,
        );
        let all = news(&mail, 3);
        let News::Games {
            games, known, all, ..
        } = &all[0]
        else {
            panic!()
        };
        let names: Vec<_> = games.iter().map(|g| (g.name.as_str(), g.shape.0)).collect();
        assert_eq!(names, [("alpha", 160), ("Beta", 240)]);
        assert!(all);
        assert_eq!(known.len(), 4);
        assert!(folder.has_cover(&games[0].id) && folder.has_cover(&games[1].id));

        // The next time nothing of it is done again. One more file is, and one that went is forgotten.
        fs::write(place.join("gamma.gb"), tiny::gb(3)).unwrap();
        fs::remove_file(place.join("alpha again.gb")).unwrap();
        run(
            &places,
            &Setup::default(),
            known.clone(),
            &folder,
            (&|| true, &Arc::default()),
            &mail,
        );
        let all = news(&mail, 3);
        let counts = all.iter().filter_map(|n| match n {
            News::Games {
                games, known, all, ..
            } => Some((games.len(), known.len(), *all)),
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
        run(
            &places,
            &Setup::default(),
            BTreeMap::new(),
            &folder,
            (&|| true, &Arc::default()),
            &mail,
        );
        let News::Games { games, known, .. } = &news(&mail, 1)[0] else {
            panic!()
        };
        assert_eq!((games.len(), known.len()), (2, 3));
        drop(held);
        run(
            &places,
            &Setup::default(),
            known.clone(),
            &folder,
            (&|| true, &Arc::default()),
            &mail,
        );
        let News::Games { games, .. } = &news(&mail, 2)[1] else {
            panic!()
        };
        assert_eq!(games.len(), 3);

        let asked = Cell::new(0);
        let goes = || asked.replace(asked.get() + 1) < 1;
        run(
            &places,
            &Setup::default(),
            BTreeMap::new(),
            &folder,
            (&goes, &Arc::default()),
            &mail,
        );
        news(&mail, 0);
    }

    #[test]
    fn games_of_es_de_get_the_cover_that_is_there() {
        let own = Temporary::new();
        let deck = crate::esde::tests::deck(&own);
        let folder = Folder::new(&own.0.join("own"));
        let mail = Mail::default();
        let look = || {
            run(
                &[],
                &(&deck).into(),
                BTreeMap::new(),
                &folder,
                (&|| true, &Arc::default()),
                &mail,
            )
        };
        look();
        let all = news(&mail, 3);
        let News::Games { games, all, .. } = &all[0] else {
            panic!()
        };
        assert!(all);
        let sea = games.iter().find(|g| g.name.starts_with("Tower")).unwrap();
        assert_eq!(sea.shape, (60, 100));
        let cover = folder.face(&sea.id, Face::Cover).unwrap();
        assert_eq!((cover.width, cover.height), (264, 440));
        assert_eq!(cover.points[0], 0x0a_28c8);
        // The next time it is there. Another picture in the same place is taken again.
        look();
        news(&mail, 1);
        let art = sea.away.as_ref().unwrap().art.clone().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&art, b"no picture any more").unwrap();
        look();
        let all = news(&mail, 2);
        let News::Games { games, .. } = &all[0] else {
            panic!()
        };
        assert!(matches!(&all[1], News::Cover(id, None) if *id == sea.id));
        assert!(!folder.has_cover(&sea.id));
        let sea = games.iter().find(|g| g.name.starts_with("Tower")).unwrap();
        assert_eq!(sea.shape, NO_ART);
        let new = image::RgbImage::from_pixel(90, 30, image::Rgb([1, 2, 3]));
        new.save(&art).unwrap();
        look();
        assert!(
            matches!(&news(&mail, 2)[1], News::Cover(id, Some(c)) if *id == sea.id && c.width == 807)
        );
        // Without it there is another one, which was there long before.
        let old = own.0.join("media/psp/screenshots/Tower & Sea.png");
        fs::rename(&art, own.0.join("aside.png")).unwrap();
        let new = image::RgbImage::from_pixel(50, 50, image::Rgb([1, 2, 3]));
        new.save(&old).unwrap();
        let long_ago = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1 << 30);
        let file = fs::File::options().write(true).open(&old).unwrap();
        file.set_modified(long_ago).unwrap();
        drop(file);
        look();
        assert!(
            matches!(&news(&mail, 2)[1], News::Cover(id, Some(c)) if *id == sea.id && c.width == 440)
        );
        look();
        news(&mail, 1);
    }
}
