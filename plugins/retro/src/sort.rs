//! Which console the files are for that the person gives, so that nobody has to know what EmuDeck's folders are called. Some tell it
//! by their names and some by what is in them. Of the rest the person is asked.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use crate::esde::{self, Home};
use crate::find::{self, EmuDeck};

/// The consoles that people have games of, by ES-DE's names and as they are called here, the most common ones first. The files that
/// are for nothing else are called so.
const CONSOLES: [(&str, &str, &[&str]); 21] = [
    ("psp", "PSP", &["cso"]),
    ("ps2", "PS2", &[]),
    ("psx", "PS1", &[]),
    ("nds", "NDS", &["nds"]),
    ("n3ds", "3DS", &["cci"]),
    ("gc", "GameCube", &[]),
    ("wii", "Wii", &["wbfs"]),
    ("wiiu", "Wii U", &["wua", "wux"]),
    ("n64", "N64", &["n64", "z64", "v64"]),
    ("snes", "超级任天堂", &["sfc", "smc"]),
    ("nes", "红白机", &["nes"]),
    ("megadrive", "世嘉 MD", &["smd"]),
    ("dreamcast", "Dreamcast", &["gdi", "cdi"]),
    ("saturn", "世嘉土星", &[]),
    ("megacd", "Mega-CD", &[]),
    ("mastersystem", "Master System", &["sms"]),
    ("gamegear", "Game Gear", &["gg"]),
    ("pcengine", "PC Engine", &["pce"]),
    ("arcade", "街机", &[]),
    ("xbox", "Xbox", &[]),
    ("ps3", "PS3", &[]),
];
/// Files that only what is in them tells of. Whatever else it is, it is no game.
const READ: [&str; 4] = ["3ds", "gen", "md", "gcm"];
/// Files that are always of a game, but of which console is not to be seen, and those that may be something else altogether. Of
/// these the person is only asked when they gave the file itself.
const GAMES: [&str; 5] = ["chd", "pbp", "gcz", "rvz", "wia"];
const MAYBE: [&str; 10] = [
    "iso", "cue", "bin", "img", "ccd", "mds", "m3u", "toc", "zip", "7z",
];
/// What has cartridges is not asked about a disc.
const CARTRIDGES: [&str; 6] = [
    "n64",
    "snes",
    "nes",
    "megadrive",
    "mastersystem",
    "gamegear",
];
const DISCS: [&str; 7] = ["iso", "cue", "chd", "ccd", "mds", "m3u", "toc"];
/// How many files of an archive are looked at.
const INSIDE: usize = 4000;

/// A console that a game can go to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Console {
    pub system: String,
    pub called: &'static str,
    pub folder: PathBuf,
}

/// A game: the file that is opened, and all it is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Load {
    pub main: PathBuf,
    pub files: Vec<PathBuf>,
    pub size: u64,
}

impl Load {
    /// Where each of its files is, and where it is to be.
    pub fn way(&self, folder: &Path) -> Vec<(PathBuf, PathBuf)> {
        let from = self.main.parent().unwrap_or(Path::new(""));
        let to = |file: &PathBuf| folder.join(file.strip_prefix(from).unwrap_or(file));
        self.files.iter().map(|f| (f.clone(), to(f))).collect()
    }
}

/// Games that are asked about together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    /// Which of the consoles it is, when that can be told.
    pub guess: Option<usize>,
    pub consoles: Vec<Console>,
    pub loads: Vec<Load>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sorted {
    /// What is played here, and stays where it is.
    pub own: Vec<PathBuf>,
    pub batches: Vec<Batch>,
    /// Games that are in EmuDeck's folders already.
    pub there: Vec<PathBuf>,
    /// There are games of other consoles, and no EmuDeck to play them: what the first is for, if that is known.
    pub needs: Option<Option<&'static str>>,
}

pub fn sort(deck: Option<&EmuDeck>, given: &[PathBuf]) -> Sorted {
    let homes = esde::homes(deck);
    let roms = deck.map(esde::roms);
    let mut sorted = Sorted::default();
    let kinds: Vec<String> = CONSOLES
        .iter()
        .flat_map(|c| c.2)
        .chain(&READ)
        .chain(&GAMES)
        .chain(&MAYBE)
        .map(|k| (*k).into())
        .collect();
    let mut found = Vec::new();
    for path in given {
        let kind = esde::kind(path);
        if path.is_dir() {
            if !find::all(std::slice::from_ref(path)).is_empty() {
                sorted.own.push(path.clone());
            }
            let mut inside = Vec::new();
            esde::look(path, &kinds, 0, &mut inside);
            found.extend(inside.into_iter().map(|p| (p, false)));
        } else if find::is_game(path) && (kind != "zip" || inside(path).any(|k| is_own(&k))) {
            sorted.own.push(path.clone());
        } else if kinds.contains(&kind) {
            found.push((path.clone(), true));
        }
    }
    let mut seen = BTreeSet::new();
    let mut batches: BTreeMap<(usize, String), Batch> = BTreeMap::new();
    for (path, asked) in found {
        if seen.contains(&path) || !path.is_file() {
            continue;
        }
        let Some(load) = load(&path) else { continue };
        let is_new = !load.files.iter().any(|f| seen.contains(f));
        seen.extend(load.files.iter().cloned());
        if !is_new {
            continue;
        }
        if roms.as_ref().is_some_and(|r| load.main.starts_with(r)) {
            sorted.there.push(load.main);
            continue;
        }
        let kind = esde::kind(&load.main);
        let told = tell(&load);
        let is_game = GAMES.contains(&kind.as_str()) || asked && MAYBE.contains(&kind.as_str());
        if told.is_none() && (!is_game || kind == "zip" && inside(&path).any(|k| is_own(&k))) {
            continue;
        }
        if deck.is_none() {
            let called = told.and_then(|t| CONSOLES.iter().find(|c| c.0 == t));
            let needs = sorted.needs.get_or_insert(None);
            *needs = needs.or(called.map(|c| c.1));
            continue;
        }
        let consoles = consoles(&homes, &kind);
        if consoles.is_empty() {
            continue;
        }
        let told = told.filter(|t| consoles.iter().any(|c| c.system == *t));
        // Those that are known first, in the order of the consoles; the others by what they are.
        let place = told.and_then(|t| CONSOLES.iter().position(|c| c.0 == t));
        let key = match place {
            Some(place) => (place, String::new()),
            None => (usize::MAX, kind),
        };
        let batch = batches.entry(key).or_insert_with(|| Batch {
            guess: None,
            consoles: consoles.clone(),
            loads: Vec::new(),
        });
        // Another console has to take all of them.
        batch.consoles.retain(|c| consoles.contains(c));
        batch.guess = told.and_then(|t| batch.consoles.iter().position(|c| c.system == t));
        batch.loads.push(load);
    }
    sorted.batches = batches.into_values().collect();
    sorted
}

fn is_own(kind: &str) -> bool {
    kind != "zip" && find::is_game(Path::new(&format!("x.{kind}")))
}

/// The consoles that take such a file.
fn consoles(homes: &[Home], kind: &str) -> Vec<Console> {
    let is_disc = DISCS.contains(&kind);
    let of = |(system, called, _): &(&str, &'static str, _)| {
        if is_disc && CARTRIDGES.contains(system) {
            return None;
        }
        let home = homes.iter().find(|h| h.system == *system)?;
        home.kinds.iter().any(|k| k == kind).then(|| Console {
            system: home.system.clone(),
            called,
            folder: home.folder.clone(),
        })
    };
    CONSOLES.iter().filter_map(of).collect()
}

/// The game that a file is of, with everything beside it that belongs to it. None when some of it is somewhere else: it would not
/// be whole any more.
fn load(path: &Path) -> Option<Load> {
    let own = path.parent()?;
    let sheet = |p: &Path| {
        matches!(
            esde::kind(p).as_str(),
            "cue" | "gdi" | "m3u" | "toc" | "ccd" | "mds"
        )
    };
    let mut all = BTreeSet::from([path.to_path_buf()]);
    let kind = esde::kind(path);
    if sheet(path) || matches!(kind.as_str(), "bin" | "img" | "iso" | "chd") {
        // Another file beside it may say that this one is a part of it.
        let beside = fs::read_dir(own).ok()?.flatten().map(|e| e.path());
        let sheets: Vec<_> = beside
            .filter(|p| sheet(p))
            .map(|p| (esde::made_of(&p), p))
            .collect();
        let is = |a: &Path, b: &Path| esde::known_by(a) == esde::known_by(b);
        loop {
            let before = all.len();
            for (parts, sheet) in &sheets {
                let whole = all.iter().any(|a| is(a, sheet));
                if whole || parts.iter().any(|p| all.iter().any(|a| is(a, p))) {
                    let new = [sheet].into_iter().chain(parts);
                    let new: Vec<_> = new.filter(|n| !all.iter().any(|a| is(a, n))).collect();
                    all.extend(new.into_iter().cloned());
                }
            }
            // A list of discs may name sheets that are in a folder of their own.
            let deeper: Vec<_> = all
                .iter()
                .filter(|a| sheet(a))
                .flat_map(|a| esde::made_of(a))
                .collect();
            for new in deeper {
                if !all.iter().any(|a| is(a, &new)) {
                    all.insert(new);
                }
            }
            if all.len() == before {
                break;
            }
        }
    }
    let inside = |f: &PathBuf| {
        let rest = f.strip_prefix(own).ok();
        rest.is_some_and(|r| r.components().all(|c| matches!(c, Component::Normal(_))))
    };
    if !all.iter().all(inside) {
        return None;
    }
    let is_part: BTreeSet<_> = all
        .iter()
        .flat_map(|f| esde::made_of(f))
        .map(|p| esde::known_by(&p))
        .collect();
    let main = all.iter().find(|f| !is_part.contains(&esde::known_by(f)));
    let main = main.cloned().unwrap_or_else(|| path.into());
    // The way of each starts at the folder of the first.
    if main.parent() != Some(own) {
        return None;
    }
    let long = |f: &PathBuf| fs::metadata(f).map_or(0, |a| a.len());
    Some(Load {
        size: all.iter().map(long).sum(),
        files: all.into_iter().collect(),
        main,
    })
}

/// ES-DE's name for the console that a game is for, when that can be told.
fn tell(load: &Load) -> Option<&'static str> {
    let by_name = |kind: &str| CONSOLES.iter().find(|c| c.2.contains(&kind)).map(|c| c.0);
    if let Some(system) = by_name(&esde::kind(&load.main)) {
        return Some(system);
    }
    if esde::kind(&load.main) == "zip" {
        // All of it is for one console, or it is not told.
        let told: BTreeSet<_> = inside(&load.main).filter_map(|k| by_name(&k)).collect();
        return told.first().copied().filter(|_| told.len() == 1);
    }
    load.files.iter().find_map(|f| read(f))
}

/// What the files in an archive are called at their ends.
fn inside(path: &Path) -> impl Iterator<Item = String> {
    let archive = File::open(path).ok();
    let archive = archive.and_then(|f| zip::ZipArchive::new(std::io::BufReader::new(f)).ok());
    let names: Vec<String> = archive.map_or_else(Vec::new, |a| {
        let names = a.file_names().take(INSIDE);
        names
            .flatten()
            .map(|n| esde::kind(Path::new(&*n)))
            .collect()
    });
    names.into_iter()
}

/// A disc, by its sectors. In some files there is something before and after what is in each.
struct Disc {
    file: File,
    before: u64,
    each: u64,
}

const SECTOR: usize = 2048;

impl Disc {
    fn open(mut file: File) -> Option<Disc> {
        let mut head = [0; 16];
        file.seek(SeekFrom::Start(0)).ok()?;
        file.read_exact(&mut head).ok()?;
        let raw = head[0] == 0 && head[1..11] == [0xff; 10] && head[11] == 0;
        let (before, each) = match raw {
            true if head[15] == 1 => (16, 2352),
            true => (24, 2352),
            false => (0, SECTOR as u64),
        };
        Some(Disc { file, before, each })
    }

    fn sector(&mut self, number: u32) -> Option<[u8; SECTOR]> {
        let at = u64::from(number) * self.each + self.before;
        let mut all = [0; SECTOR];
        self.file.seek(SeekFrom::Start(at)).ok()?;
        self.file.read_exact(&mut all).ok()?;
        Some(all)
    }

    /// The first sector of what is called so in the disc's own folder.
    fn first_of(&mut self, volume: &[u8; SECTOR], name: &[u8]) -> Option<[u8; SECTOR]> {
        let at = u32::from_le_bytes(volume[158..162].try_into().ok()?);
        let folder = self.sector(at)?;
        let mut rest = &folder[..];
        while let Some(long) = rest.first().map(|l| usize::from(*l)).filter(|l| *l >= 34) {
            let one = rest.get(..long)?;
            let called = one.get(33..33 + usize::from(one[32]))?;
            if called.starts_with(name) {
                return self.sector(u32::from_le_bytes(one[2..6].try_into().ok()?));
            }
            rest = &rest[long..];
        }
        None
    }
}

/// The console that a cartridge or a disc says it is for.
fn read(path: &Path) -> Option<&'static str> {
    let mut file = File::open(path).ok()?;
    let mut head = Vec::new();
    file.by_ref().take(0x200).read_to_end(&mut head).ok()?;
    let at = |place: usize, what: &[u8]| head.get(place..).is_some_and(|h| h.starts_with(what));
    if at(0x100, b"NCSD") {
        return Some("n3ds");
    }
    if (at(0x100, b"SEGA") || at(0x101, b"SEGA")) && !at(0x100, b"SEGA 32X") {
        return Some("megadrive");
    }
    // A packed one has the beginning of its disc behind its own.
    let packed = at(0, b"RVZ\x01") || at(0, b"WIA\x01");
    let begins = if packed { 0x58 } else { 0 };
    if at(begins + 0x18, &[0x5d, 0x1c, 0x9e, 0xa3]) {
        return Some("wii");
    }
    if at(begins + 0x1c, &[0xc2, 0x33, 0x9f, 0x3d]) {
        return Some("gc");
    }
    let mut disc = Disc::open(file)?;
    let first = disc.sector(0)?;
    for (words, system) in [
        (&b"SEGA SEGASATURN"[..], "saturn"),
        (b"SEGA SEGAKATANA", "dreamcast"),
        (b"SEGADISCSYSTEM", "megacd"),
    ] {
        if first.starts_with(words) {
            return Some(system);
        }
    }
    if disc
        .sector(32)
        .is_some_and(|s| s.starts_with(b"MICROSOFT*XBOX*MEDIA"))
    {
        return Some("xbox");
    }
    let volume = disc.sector(16)?;
    if !volume[1..].starts_with(b"CD001") {
        return None;
    }
    if volume[8..].starts_with(b"PSP GAME") {
        return Some("psp");
    }
    if disc.first_of(&volume, b"PS3_GAME").is_some() {
        return Some("ps3");
    }
    // Both begin with what this says.
    let begins = disc.first_of(&volume, b"SYSTEM.CNF")?;
    let says = |what: &[u8]| begins.windows(what.len()).any(|w| w == what);
    if says(b"BOOT2") {
        Some("ps2")
    } else {
        says(b"BOOT").then_some("psx")
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::kept::tests::Temporary;
    use crate::tiny;
    use std::io::Write;

    /// A disc whose own folder has one thing in it.
    pub fn disc(says: &[u8], name: &[u8], text: &[u8]) -> Vec<u8> {
        let mut all = vec![0; SECTOR * 40];
        let mut put = |sector: usize, at: usize, what: &[u8]| {
            all[sector * SECTOR + at..][..what.len()].copy_from_slice(what);
        };
        put(16, 0, b"\x01CD001");
        put(16, 8, says);
        put(16, 158, &20u32.to_le_bytes());
        // Itself and the one it is in come first.
        put(20, 0, &[34]);
        put(20, 32, &[1]);
        put(20, 34, &[34]);
        put(20, 66, &[1]);
        put(20, 68, &[33 + name.len() as u8 + 1]);
        put(20, 70, &21u32.to_le_bytes());
        put(20, 100, &[name.len() as u8]);
        put(20, 101, name);
        put(21, 0, text);
        all
    }

    /// The same as it is on a disc, with what is around each sector.
    fn raw(disc: &[u8]) -> Vec<u8> {
        let one = |sector: &[u8]| {
            let mut all = vec![0; 2352];
            all[1..11].fill(0xff);
            all[15] = 2;
            all[24..24 + SECTOR].copy_from_slice(sector);
            all
        };
        disc.chunks(SECTOR).flat_map(one).collect()
    }

    fn put(own: &Temporary, name: &str, all: &[u8]) -> PathBuf {
        let path = own.0.join("mine").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, all).unwrap();
        path
    }

    fn zipped(names: &[&str]) -> Vec<u8> {
        let mut all = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for name in names {
            let how = zip::write::SimpleFileOptions::default();
            all.start_file(*name, how).unwrap();
            all.write_all(b"x").unwrap();
        }
        all.finish().unwrap().into_inner()
    }

    #[test]
    fn a_disc_says_what_it_is_for() {
        let own = Temporary::new();
        let two = disc(b"PLAYSTATION", b"SYSTEM.CNF;1", b"BOOT2 = cdrom0:x");
        let one = disc(b"PLAYSTATION", b"SYSTEM.CNF;1", b"BOOT = cdrom:x");
        let mut box_ = vec![0; SECTOR * 40];
        box_[32 * SECTOR..][..20].copy_from_slice(b"MICROSOFT*XBOX*MEDIA");
        let begins = |at: usize, what: &[u8]| {
            let mut all = vec![0; 0x800];
            all[at..at + what.len()].copy_from_slice(what);
            all
        };
        let mut packed = begins(0x58 + 0x1c, &[0xc2, 0x33, 0x9f, 0x3d]);
        packed[..4].copy_from_slice(b"RVZ\x01");
        for (all, system) in [
            (disc(b"PSP GAME", b"x", b""), Some("psp")),
            (two.clone(), Some("ps2")),
            (raw(&two), Some("ps2")),
            (raw(&one), Some("psx")),
            (disc(b"", b"PS3_GAME", b""), Some("ps3")),
            (disc(b"Win32", b"setup.exe", b""), None),
            (box_, Some("xbox")),
            (raw(&begins(0, b"SEGA SEGASATURN ")), Some("saturn")),
            (begins(0, b"SEGA SEGAKATANA "), Some("dreamcast")),
            (begins(0x18, &[0x5d, 0x1c, 0x9e, 0xa3]), Some("wii")),
            (packed, Some("gc")),
            (begins(0x100, b"SEGA MEGA DRIVE"), Some("megadrive")),
            (begins(0x100, b"SEGA 32X"), None),
            (begins(0x100, b"NCSD"), Some("n3ds")),
            (b"short".to_vec(), None),
            (vec![0xff; 9000], None),
        ] {
            assert_eq!(read(&put(&own, "x", &all)), system);
        }
    }

    #[test]
    fn games_are_sorted_by_the_console_they_are_for() {
        let own = Temporary::new();
        let deck = crate::esde::tests::bare_deck(&own);
        let mine = put(&own, "Mine.gba", &tiny::gba());
        let one = put(&own, "One.iso", &disc(b"PSP GAME", b"x", b""));
        let two = put(&own, "Two.cso", b"x");
        let what = put(&own, "What.iso", b"x");
        let ds = put(&own, "ds.zip", &zipped(&["read me.txt", "Mine.nds"]));
        let packed = put(&own, "packed.zip", &zipped(&["Mine.gb"]));
        let photos = put(&own, "photos.zip", &zipped(&["1.jpg"]));
        put(&own, "notes.md", b"# Notes");
        put(&own, "more/Three.iso", &disc(b"PSP GAME", b"y", b""));

        let given = [&mine, &one, &two, &what, &ds, &packed].map(Clone::clone);
        let sorted = sort(Some(&deck), &given);
        assert_eq!(sorted.own, [mine.clone(), packed]);
        assert_eq!(sorted.needs, None);
        let told = |b: &Batch| b.guess.map(|g| b.consoles[g].system.clone());
        let of = |sorted: &Sorted| -> Vec<(Option<String>, Vec<PathBuf>)> {
            let loads = |b: &Batch| b.loads.iter().map(|l| l.main.clone()).collect();
            sorted.batches.iter().map(|b| (told(b), loads(b))).collect()
        };
        assert_eq!(
            of(&sorted),
            [
                (Some("psp".into()), vec![one.clone(), two.clone()]),
                (Some("nds".into()), vec![ds]),
                (None, vec![what]),
            ]
        );
        let psp = &sorted.batches[0].consoles[0];
        assert_eq!((psp.called, &psp.folder), ("PSP", &deck.games.join("psp")));
        let asks = |s: &str| sorted.batches[2].consoles.iter().any(|c| c.system == s);
        assert!(asks("ps2") && !asks("gamegear"));

        // Of a whole folder only what is sure is asked about: there may be anything in it.
        let folder = own.0.join("mine");
        let sorted = sort(Some(&deck), std::slice::from_ref(&folder));
        assert_eq!(sorted.own, [folder]);
        let loads: usize = sorted.batches.iter().map(|b| b.loads.len()).sum();
        assert_eq!(
            (loads, sorted.batches.iter().all(|b| b.guess.is_some())),
            (4, true)
        );
        assert!(photos.is_file());

        // Without EmuDeck there is no place for them.
        let sorted = sort(None, &[mine.clone(), two.clone()]);
        assert_eq!((sorted.own, sorted.needs), (vec![mine], Some(Some("PSP"))));
        assert!(sorted.batches.is_empty());

        // One that is in its place stays there.
        fs::create_dir_all(deck.games.join("psp")).unwrap();
        let there = deck.games.join("psp/There.cso");
        fs::write(&there, b"x").unwrap();
        assert_eq!(
            sort(Some(&deck), std::slice::from_ref(&there)).there,
            [there]
        );
    }

    #[test]
    fn a_disc_goes_with_all_of_its_files() {
        let own = Temporary::new();
        let deck = crate::esde::tests::bare_deck(&own);
        let one = disc(b"PLAYSTATION", b"SYSTEM.CNF;1", b"BOOT = cdrom:x");
        let first = put(&own, "A (1).bin", &raw(&one));
        let sound = put(&own, "A (2).bin", b"sound");
        let sheet =
            b"FILE \"A (1).bin\" BINARY\nFILE \"A (2).bin\" BINARY\nFILE \"gone.bin\" BINARY";
        let sheet = put(&own, "A.cue", sheet);
        put(&own, "B.bin", b"another");
        // Whichever of them is given.
        for given in [vec![&sheet], vec![&sound], vec![&first, &sheet, &sound]] {
            let given: Vec<_> = given.into_iter().cloned().collect();
            let sorted = sort(Some(&deck), &given);
            assert_eq!(sorted.batches.len(), 1);
            let batch = &sorted.batches[0];
            assert_eq!(batch.consoles[batch.guess.unwrap()].system, "psx");
            let load = &batch.loads[0];
            assert_eq!(load.main, sheet);
            assert_eq!(load.files, [first.clone(), sound.clone(), sheet.clone()]);
            assert_eq!(
                load.way(Path::new("X:\\psx"))[2].1,
                Path::new("X:\\psx\\A.cue")
            );
        }
        // A list with a disc in a folder keeps it in that folder.
        let two = put(&own, "two/C.cue", b"FILE \"C.bin\" BINARY");
        put(&own, "two/C.bin", b"x");
        let list = put(&own, "C.m3u", b"two/C.cue");
        let sorted = sort(Some(&deck), &[list]);
        let load = &sorted.batches[0].loads[0];
        assert_eq!(load.files.len(), 3);
        let way = load.way(Path::new("X:\\psx"));
        assert!(way.contains(&(two, "X:\\psx\\two\\C.cue".into())));
        // One that would leave a part behind stays.
        put(&own, "aside/D.bin", b"x");
        let far = put(&own, "here/D.cue", b"FILE \"..\\aside\\D.bin\" BINARY");
        assert!(sort(Some(&deck), &[far]).batches.is_empty());
    }
}
