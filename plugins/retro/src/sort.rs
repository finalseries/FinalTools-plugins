//! Which console the files are for that the person gives, so that nobody has to know what the folders are called. Some tell it
//! by their names and some by what is in them. Of the rest the person is asked.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use lang::Text;

use crate::esde::{self, Home};
use crate::find;
use crate::setup::Setup;

/// The consoles that people have games of, by ES-DE's names and as they are called here, the most common ones first. The files that
/// are for nothing else are called so.
pub const CONSOLES: [(&str, Text, &[&str]); 21] = [
    ("psp", Text::same("PSP"), &["cso"]),
    ("ps2", Text::same("PS2"), &[]),
    ("psx", Text::same("PS1"), &[]),
    ("nds", Text::same("NDS"), &["nds"]),
    ("n3ds", Text::same("3DS"), &["cci"]),
    ("gc", Text::same("GameCube"), &[]),
    ("wii", Text::same("Wii"), &["wbfs"]),
    ("wiiu", Text::same("Wii U"), &["wua", "wux"]),
    ("n64", Text::same("N64"), &["n64", "z64", "v64"]),
    ("snes", Text::new("超级任天堂", "SNES"), &["sfc", "smc"]),
    ("nes", Text::new("红白机", "NES"), &["nes"]),
    ("megadrive", Text::new("世嘉 MD", "Mega Drive"), &["smd"]),
    ("dreamcast", Text::same("Dreamcast"), &["gdi", "cdi"]),
    ("saturn", Text::new("世嘉土星", "Sega Saturn"), &[]),
    ("megacd", Text::same("Mega-CD"), &[]),
    ("mastersystem", Text::same("Master System"), &["sms"]),
    ("gamegear", Text::same("Game Gear"), &["gg"]),
    ("pcengine", Text::same("PC Engine"), &["pce"]),
    ("arcade", Text::new("街机", "Arcade"), &[]),
    ("xbox", Text::same("Xbox"), &[]),
    ("ps3", Text::same("PS3"), &[]),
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
    pub called: Text,
    pub folder: PathBuf,
}

/// A game: the file that is opened, and all it is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Load {
    pub main: PathBuf,
    /// The folder that all of it is in: from there on each keeps its way.
    root: PathBuf,
    pub files: Vec<PathBuf>,
    pub size: u64,
}

impl Load {
    /// Where each of its files is, and where it is to be.
    pub fn way(&self, folder: &Path) -> Vec<(PathBuf, PathBuf)> {
        let one = |f: &PathBuf| (f.clone(), self.to(folder, f));
        self.files.iter().map(one).collect()
    }

    /// Where one of its files is to be.
    pub fn to(&self, folder: &Path, file: &Path) -> PathBuf {
        folder.join(file.strip_prefix(&self.root).unwrap_or(file))
    }

    /// Takes one in that has some of the same files. The one with more of them says what the game is.
    fn join(&mut self, other: Load) {
        if other.files.len() > self.files.len() {
            self.main = other.main;
        }
        while !other.root.starts_with(&self.root) {
            self.root.pop();
        }
        let all: BTreeSet<_> = self.files.drain(..).chain(other.files).collect();
        self.files = all.into_iter().collect();
        self.size = size(&self.files);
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
    /// What is read from where it is: games that are played here, and folders that have one for every console.
    pub own: Vec<PathBuf>,
    pub batches: Vec<Batch>,
    /// Games that are in their console's folder already.
    pub there: Vec<PathBuf>,
}

pub fn sort(setup: &Setup, given: &[PathBuf]) -> Sorted {
    let homes = esde::homes(setup);
    let there = esde::all_homes(setup);
    // EmuDeck and ES-DE have a place for every game. Without them a folder that is laid out like theirs is as good as one.
    let mut with = Setup::default();
    if esde::roms(setup).is_none() {
        with.own = given.iter().filter(|g| g.is_dir()).cloned().collect();
    }
    let laid_out = esde::all_homes(&with);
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
    let mut batches: BTreeMap<(usize, String), Batch> = BTreeMap::new();
    for (load, asked) in whole(found) {
        let kind = esde::kind(&load.main);
        let is_home =
            |home: &Home| home.kinds.contains(&kind) && esde::is_in(&load.main, &home.folder);
        if there.iter().any(is_home) {
            sorted.there.push(load.main);
            continue;
        }
        if laid_out.iter().any(is_home) {
            let of = with.own.iter().find(|g| esde::is_in(&load.main, g));
            sorted.own.extend(of.cloned());
            continue;
        }
        // One of ours may be in it, and is played from there.
        if kind == "zip" && inside(&load.main).any(|k| is_own(&k)) {
            continue;
        }
        let told = tell(&load);
        let is_game = GAMES.contains(&kind.as_str()) || asked && MAYBE.contains(&kind.as_str());
        if told.is_none() && !is_game {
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
    let mut seen = BTreeSet::new();
    sorted.own.retain(|o| seen.insert(o.clone()));
    sorted
}

/// The games that these files are of, each once and whole, and whether the person gave some of it by itself.
fn whole(found: Vec<(PathBuf, bool)>) -> Vec<(Load, bool)> {
    let mut given: BTreeMap<PathBuf, bool> = BTreeMap::new();
    for (path, asked) in found {
        *given.entry(path).or_default() |= asked;
    }
    let mut sheets = Sheets::new();
    let mut all: Vec<Option<(Load, bool)>> = Vec::new();
    // What a game is made of that cannot be taken. It stays with it, whatever else has a part in it.
    let mut stays = BTreeSet::new();
    // Which of them a file is in.
    let mut of: BTreeMap<PathBuf, usize> = BTreeMap::new();
    for (path, asked) in given {
        if !path.is_file() {
            continue;
        }
        let (mut load, mut asked) = match load(&path, &mut sheets) {
            Ok(load) => (load, asked),
            Err(parts) => {
                stays.extend(parts);
                continue;
            }
        };
        let same: BTreeSet<_> = load
            .files
            .iter()
            .filter_map(|f| of.get(f))
            .copied()
            .collect();
        for n in same {
            if let Some((other, was)) = all[n].take() {
                load.join(other);
                asked |= was;
            }
        }
        of.extend(load.files.iter().map(|f| (f.clone(), all.len())));
        all.push(Some((load, asked)));
    }
    let goes = |(load, _): &(Load, bool)| {
        let mut files = load.files.iter();
        !files.any(|f| stays.contains(&esde::known_by(f)))
    };
    all.into_iter().flatten().filter(goes).collect()
}

fn size(files: &[PathBuf]) -> u64 {
    let long = |f: &PathBuf| fs::metadata(f).map_or(0, |a| a.len());
    files.iter().map(long).sum()
}

fn is_own(kind: &str) -> bool {
    kind != "zip" && find::is_game(Path::new(&format!("x.{kind}")))
}

/// The consoles that take such a file.
fn consoles(homes: &[Home], kind: &str) -> Vec<Console> {
    let is_disc = DISCS.contains(&kind);
    let of = |(system, called, _): &(&str, Text, _)| {
        if is_disc && CARTRIDGES.contains(system) {
            return None;
        }
        let home = homes.iter().find(|h| h.system == *system)?;
        home.kinds.iter().any(|k| k == kind).then(|| Console {
            system: home.system.clone(),
            called: *called,
            folder: home.folder.clone(),
        })
    };
    CONSOLES.iter().filter_map(of).collect()
}

/// The sheets in a folder, each with what it names, all of them as they are known. None for one that cannot be looked into.
type Sheets = BTreeMap<PathBuf, Option<Vec<BTreeMap<String, PathBuf>>>>;

fn is_sheet(path: &Path) -> bool {
    let kind = esde::kind(path);
    ["cue", "gdi", "m3u", "toc", "ccd", "mds"].contains(&kind.as_str())
}

/// The game that a file is of, with everything beside it that belongs to it. An error when some of it is somewhere else: it would
/// not be whole any more. Then it is what all of it is known by.
fn load(path: &Path, sheets: &mut Sheets) -> Result<Load, BTreeSet<String>> {
    let known = |p: PathBuf| (esde::known_by(&p), p);
    let alone = || BTreeSet::from([esde::known_by(path)]);
    let root = path.parent().ok_or_else(alone)?;
    let mut all = BTreeMap::from([known(path.into())]);
    if is_sheet(path) || ["bin", "img", "iso", "chd"].contains(&esde::kind(path).as_str()) {
        // Another file beside it may say that this one is a part of it.
        let beside = sheets.entry(root.into()).or_insert_with(|| {
            let inside: Result<Vec<_>, _> = fs::read_dir(root).ok()?.collect();
            let sheets = inside
                .ok()?
                .into_iter()
                .map(|e| e.path())
                .filter(|p| is_sheet(p));
            let whole = |p: PathBuf| {
                let parts = esde::made_of(&p).into_iter();
                parts.chain([p]).map(known).collect()
            };
            Some(sheets.map(whole).collect())
        });
        // What belongs to it cannot be told then.
        let beside = beside.as_ref().ok_or_else(alone)?;
        loop {
            let before = all.len();
            for sheet in beside.iter() {
                if sheet.keys().any(|k| all.contains_key(k)) {
                    all.extend(sheet.iter().map(|(k, p)| (k.clone(), p.clone())));
                }
            }
            // A list of discs may name sheets that are in a folder of their own.
            let sheets = all
                .values()
                .filter(|p| is_sheet(p) && p.parent() != Some(root));
            let deeper: Vec<_> = sheets.flat_map(|p| esde::made_of(p)).collect();
            all.extend(deeper.into_iter().map(known));
            if all.len() == before {
                break;
            }
        }
    }
    let is_inside = |f: &PathBuf| {
        let rest = f.strip_prefix(root).ok();
        rest.is_some_and(|r| r.components().all(|c| matches!(c, Component::Normal(_))))
    };
    // A link is no file that could be taken.
    let is_file = |f: &PathBuf| fs::symlink_metadata(f).is_ok_and(|a| a.is_file());
    if !all.values().all(|f| is_inside(f) && is_file(f)) {
        return Err(all.into_keys().collect());
    }
    let sheets = all.values().filter(|p| is_sheet(p));
    let parts: BTreeSet<_> = sheets
        .flat_map(|f| esde::made_of(f))
        .map(|p| esde::known_by(&p))
        .collect();
    let main = all.iter().find(|(k, _)| !parts.contains(*k));
    let main = main.map_or_else(|| path.into(), |(_, p)| p.clone());
    let files: Vec<_> = all.into_values().collect();
    Ok(Load {
        size: size(&files),
        root: root.into(),
        files,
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
/// How many sectors of a disc's own folder are looked at.
const FOLDER: u32 = 256;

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

    /// The first sector of the file, or the folder, that is called so in the disc's own folder.
    fn first_of(
        &mut self,
        volume: &[u8; SECTOR],
        name: &[u8],
        is_folder: bool,
    ) -> Option<[u8; SECTOR]> {
        let number = |four: &[u8]| Some(u32::from_le_bytes(four.try_into().ok()?));
        let (begins, long) = (number(&volume[158..162])?, number(&volume[166..170])?);
        for n in 0..long.div_ceil(SECTOR as u32).clamp(1, FOLDER) {
            let folder = self.sector(begins.checked_add(n)?)?;
            let mut rest = &folder[..];
            // None goes over the end of a sector: what is left of it is nought.
            while let Some(long) = rest.first().map(|l| usize::from(*l)).filter(|l| *l >= 34) {
                let Some(one) = rest.get(..long) else { break };
                let Some(called) = one.get(33..33 + usize::from(one[32])) else {
                    break;
                };
                // Its version may follow.
                let bare = called.split(|c| *c == b';').next().unwrap_or_default();
                let bare = bare.strip_suffix(b".").unwrap_or(bare);
                if bare.eq_ignore_ascii_case(name) && (one[25] & 2 != 0) == is_folder {
                    return self.sector(number(&one[2..6])?);
                }
                rest = &rest[long..];
            }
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
    // Such a disc says at the same place as a cartridge what it is for, and it begins with this.
    if [0, 16, 24].iter().any(|n| at(*n, b"SEGADISCSYSTEM")) {
        return Some("megacd");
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
    if disc.first_of(&volume, b"PS3_GAME", true).is_some() {
        return Some("ps3");
    }
    // Both begin with what this says.
    let begins = disc.first_of(&volume, b"SYSTEM.CNF", false)?;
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
        put(20, 93, &[if name == b"PS3_GAME" { 2 } else { 0 }]);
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
        // What it is told by comes in the second sector of its folder.
        let mut second = disc(b"PLAYSTATION", b"SYSTEM.CNF;1", b"BOOT2 = cdrom0:x");
        second.copy_within(21 * SECTOR..22 * SECTOR, 30 * SECTOR);
        second.copy_within(20 * SECTOR..21 * SECTOR, 21 * SECTOR);
        second[21 * SECTOR + 70..][..4].copy_from_slice(&30u32.to_le_bytes());
        second[20 * SECTOR + 68..21 * SECTOR].fill(0);
        second[16 * SECTOR + 166..][..4].copy_from_slice(&(2 * SECTOR as u32).to_le_bytes());
        let mut packed = begins(0x58 + 0x1c, &[0xc2, 0x33, 0x9f, 0x3d]);
        packed[..4].copy_from_slice(b"RVZ\x01");
        let mut both = begins(0x100, b"SEGA MEGA DRIVE");
        both[..14].copy_from_slice(b"SEGADISCSYSTEM");
        for (all, system) in [
            (disc(b"PSP GAME", b"x", b""), Some("psp")),
            (two.clone(), Some("ps2")),
            (raw(&two), Some("ps2")),
            (raw(&one), Some("psx")),
            (disc(b"", b"PS3_GAME", b""), Some("ps3")),
            (disc(b"", b"PS3_GAMES", b""), None),
            (disc(b"", b"PS3_GAME;1", b""), None),
            (disc(b"", b"SYSTEM.CNFX;1", b"BOOT2"), None),
            (second.clone(), Some("ps2")),
            (raw(&second), Some("ps2")),
            (disc(b"Win32", b"setup.exe", b""), None),
            (box_, Some("xbox")),
            (raw(&begins(0, b"SEGA SEGASATURN ")), Some("saturn")),
            (begins(0, b"SEGA SEGAKATANA "), Some("dreamcast")),
            (begins(0x18, &[0x5d, 0x1c, 0x9e, 0xa3]), Some("wii")),
            (packed, Some("gc")),
            (begins(0x100, b"SEGA MEGA DRIVE"), Some("megadrive")),
            (begins(0x100, b"SEGA 32X"), None),
            (both.clone(), Some("megacd")),
            (raw(&both), Some("megacd")),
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
        let sorted = sort(&(&deck).into(), &given);
        assert_eq!(sorted.own, [mine.clone(), packed]);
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
        assert_eq!(
            (psp.called.s(), &psp.folder),
            ("PSP", &deck.games.join("psp"))
        );
        let asks = |s: &str| sorted.batches[2].consoles.iter().any(|c| c.system == s);
        assert!(asks("ps2") && !asks("gamegear"));

        // Of a whole folder only what is sure is asked about: there may be anything in it.
        let folder = own.0.join("mine");
        let sorted = sort(&(&deck).into(), std::slice::from_ref(&folder));
        assert_eq!(sorted.own, [folder]);
        let loads: usize = sorted.batches.iter().map(|b| b.loads.len()).sum();
        assert_eq!(
            (loads, sorted.batches.iter().all(|b| b.guess.is_some())),
            (4, true)
        );
        assert!(photos.is_file());

        // What is given by itself as well is asked about, and one with ours in it stays where it is.
        let mixed = put(&own, "mixed.zip", &zipped(&["Mine.gba", "Mine.nds"]));
        let folder = own.0.join("mine");
        let what = own.0.join("mine/What.iso");
        for given in [[folder.clone(), what.clone()], [what.clone(), folder]] {
            let sorted = sort(&(&deck).into(), &given);
            let mut mains = sorted
                .batches
                .iter()
                .flat_map(|b| b.loads.iter().map(|l| &l.main));
            assert!(mains.clone().any(|m| *m == what) && !mains.any(|m| *m == mixed));
        }

        // Without EmuDeck they go to the folder that is made for it, or to the one that the person has.
        let (made, laid) = (own.0.join("made"), own.0.join("laid"));
        let mut setup = Setup {
            made: Some(made.clone()),
            ..Setup::default()
        };
        let goes = |setup: &Setup| {
            let sorted = sort(setup, &[mine.clone(), two.clone()]);
            assert_eq!(sorted.own, std::slice::from_ref(&mine));
            sorted.batches[0].consoles[0].folder.clone()
        };
        assert_eq!(goes(&setup), made.join("psp"));
        // One that has a folder for every console is read as it is, and so is such a folder by itself.
        fs::create_dir_all(laid.join("PSP")).unwrap();
        fs::write(laid.join("PSP/Here.cso"), b"x").unwrap();
        for folder in [laid.clone(), laid.join("PSP")] {
            let sorted = sort(&setup, std::slice::from_ref(&folder));
            assert_eq!((sorted.own, sorted.batches), (vec![folder], vec![]));
        }
        setup.own = vec![laid.clone()];
        assert_eq!(goes(&setup), laid.join("psp"));
        let here = laid.join("PSP/Here.cso");
        assert_eq!(sort(&setup, std::slice::from_ref(&here)).there, [here]);

        // One that is in its place stays there.
        fs::create_dir_all(deck.games.join("psp")).unwrap();
        let there = deck.games.join("psp/There.cso");
        fs::write(&there, b"x").unwrap();
        assert_eq!(
            sort(&(&deck).into(), std::slice::from_ref(&there)).there,
            [there]
        );
    }

    /// The one beside it could be taken, but then the other would have lost a part.
    #[test]
    fn what_another_game_needs_where_it_is_stays_there() {
        let own = Temporary::new();
        let deck = crate::esde::tests::bare_deck(&own);
        let bin = disc(b"PLAYSTATION", b"SYSTEM.CNF;1", b"BOOT = cdrom:x");
        let bin = put(&own, "aside/D.bin", &bin);
        let near = put(&own, "aside/C.cue", b"FILE \"D.bin\" BINARY");
        let far = put(&own, "here/D.cue", b"FILE \"../aside/D.bin\" BINARY");
        let both = sort(&(&deck).into(), &[near.clone(), far]);
        assert!(both.batches.is_empty());
        let one = sort(&(&deck).into(), &[near]);
        assert!(one.batches[0].loads[0].files.contains(&bin));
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
            let sorted = sort(&(&deck).into(), &given);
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
        let sorted = sort(&(&deck).into(), &[list]);
        let load = &sorted.batches[0].loads[0];
        assert_eq!(load.files.len(), 3);
        let way = load.way(Path::new("X:\\psx"));
        assert!(way.contains(&(two, "X:\\psx\\two\\C.cue".into())));
        // Also when the disc is given beside it, in either order; and two lists of one disc go together.
        let more = put(&own, "C again.m3u", b"two/C.cue");
        let (list, two) = (own.0.join("mine/C.m3u"), own.0.join("mine/two/C.cue"));
        for given in [[two.clone(), list.clone()], [list.clone(), two.clone()]] {
            let sorted = sort(&(&deck).into(), &given);
            let loads = &sorted.batches[0].loads;
            assert_eq!((sorted.batches.len(), loads.len()), (1, 1));
            assert_eq!(loads[0].files.len(), 4);
            assert!(loads[0].files.contains(&more) && loads[0].files.contains(&list));
            let way = loads[0].way(Path::new("X:\\psx"));
            assert!(way.contains(&(two.clone(), "X:\\psx\\two\\C.cue".into())));
        }
        // One that would leave a part behind stays.
        put(&own, "aside/D.bin", b"x");
        let far = put(&own, "here/D.cue", b"FILE \"..\\aside\\D.bin\" BINARY");
        assert!(sort(&(&deck).into(), &[far]).batches.is_empty());
    }
}
