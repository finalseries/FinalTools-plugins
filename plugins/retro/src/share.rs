//! What a game saved goes along with the person from one emulator to another. RetroArch, also EmuDeck's, and mGBA keep the same
//! bytes as this plug-in does, each under a name of its own, so what one of them saved is what the others begin with. Only what
//! the game saves by itself: a moment that was kept is the inside of one emulator, which no other one can read.
//!
//! For each of their files it is written down what was in it when both had the same. From that it is known who went on since. When
//! both did, the person is asked. Nothing is written over before it is put aside.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use lang::Text;
use sha2::{Digest, Sha256};

use crate::esde;
use crate::kept::{put_at, Folder, Known};
use crate::setup::Setup;
use crate::when;
use crate::win;

/// How large what a cartridge keeps may be. After it there may be a clock, which is smaller than any of these.
const SIZES: [usize; 6] = [0x200, 0x800, 0x2000, 0x8000, 0x10000, 0x20000];
const CLOCK: usize = 48;
/// How many that were written over are kept of one game. Those that the person did not choose are not among them, and all stay.
const BACKUPS: usize = 20;
const NOT_CHOSEN: Text = Text::new("没选的", "not chosen");

/// Whose a save is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Who {
    Here,
    RetroArch,
    Mgba,
    /// Beside the game's file, where more than one emulator puts it.
    Beside,
    /// The folder that the person can open, where the saves are called as the games are.
    Folder,
}

impl Who {
    pub fn name(self) -> &'static str {
        let name = match self {
            Who::Here => Text::new("这里", "Retro Games"),
            Who::RetroArch => Text::same("RetroArch"),
            Who::Mgba => Text::same("mGBA"),
            Who::Beside => Text::new("游戏文件旁边", "Next to the game file"),
            Who::Folder => Text::new("存档文件夹", "Saves folder"),
        };
        name.s()
    }

    /// Said when the game goes on from it.
    pub fn taken(self) -> Text {
        match self {
            Who::RetroArch => Text::new(
                "接上了 RetroArch 里的进度",
                "Continuing with your save from RetroArch",
            ),
            Who::Mgba => Text::new(
                "接上了 mGBA 里的进度",
                "Continuing with your save from mGBA",
            ),
            Who::Here | Who::Beside => Text::new(
                "接上了游戏文件旁边的存档",
                "Continuing with the save next to the game file",
            ),
            Who::Folder => Text::new(
                "接上了存档文件夹里的存档",
                "Continuing with the save in the saves folder",
            ),
        }
    }

    /// What its program is called while it runs.
    fn program(self) -> Option<&'static str> {
        match self {
            Who::RetroArch => Some("retroarch.exe"),
            Who::Mgba => Some("mgba.exe"),
            _ => None,
        }
    }
}

/// How RetroArch was told to call its saves.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RetroArch {
    saves: PathBuf,
    /// Beside the game instead.
    beside: bool,
    by_folder: bool,
    by_core: bool,
    /// Where its cores are, if it is known.
    cores: Option<PathBuf>,
}

impl RetroArch {
    /// `data`: where Windows has programs keep their things. RetroArch looks for its file beside itself and then right there, in no
    /// folder of its own (`open_default_config_file` in its `configuration.c`). One that never ran has none, and does as it is made.
    fn of(program: &Path, data: Option<&Path>) -> RetroArch {
        let own = program.parent().unwrap_or(Path::new(""));
        let files = [Some(own), data].into_iter().flatten();
        let mut files = files.map(|f| f.join("retroarch.cfg"));
        let told = files.find_map(|f| fs::read(f).ok()).unwrap_or_default();
        let told = String::from_utf8_lossy(&told);
        // Only these are looked at: there are passwords for other things in that file.
        let set = |wanted: &str| {
            told.lines().find_map(|line| {
                let (name, value) = line.split_once('=')?;
                (name.trim() == wanted).then(|| value.trim().trim_matches('"'))
            })
        };
        let is = |wanted: &str, usual: bool| set(wanted).map_or(usual, |v| v == "true" || v == "1");
        let saves = set("savefile_directory").and_then(|saves| {
            let path = match (saves.strip_prefix(':'), saves.strip_prefix('~')) {
                (Some(rest), _) => own.join(rest.trim_start_matches(['\\', '/'])),
                (_, Some(rest)) => {
                    let home = std::env::var_os("USERPROFILE")?;
                    Path::new(&home).join(rest.trim_start_matches(['\\', '/']))
                }
                _ => PathBuf::from(saves),
            };
            (path.is_absolute() && path.is_dir()).then_some(path)
        });
        RetroArch {
            saves: saves.unwrap_or_else(|| own.join("saves")),
            beside: is("savefiles_in_content_dir", false),
            by_folder: is("sort_savefiles_by_content_enable", false),
            by_core: is("sort_savefiles_enable", true),
            cores: Some(own.join("cores")),
        }
    }

    /// Where EmuDeck has RetroArch put them, all in one folder.
    fn deck(saves: PathBuf) -> RetroArch {
        RetroArch {
            saves,
            beside: false,
            by_folder: false,
            by_core: false,
            cores: None,
        }
    }

    fn save(&self, rom: &Path, gba: bool) -> Option<PathBuf> {
        let parent = rom.parent()?;
        let mut folder = match self.beside {
            true => parent.into(),
            false => self.saves.clone(),
        };
        if self.by_folder {
            folder.push(parent.file_name()?);
        }
        let name = called(rom, "srm")?;
        if !self.by_core {
            return Some(folder.join(name));
        }
        // By RetroArch's names and its files'. Those that keep a save as it is in the cartridge, the usual one first.
        const GBA: &[(&str, &str)] = &[("mGBA", "mgba")];
        const GB: &[(&str, &str)] = &[
            ("Gambatte", "gambatte"),
            ("mGBA", "mgba"),
            ("SameBoy", "sameboy"),
        ];
        let all = if gba { GBA } else { GB };
        let of = |core: &str| folder.join(core).join(&name);
        let has = |file: &str| {
            let cores = self.cores.as_ref();
            cores.is_some_and(|c| c.join(format!("{file}_libretro.dll")).is_file())
        };
        let used = all.iter().find(|(core, _)| of(core).is_file());
        let used = used.or_else(|| all.iter().find(|(_, file)| has(file)));
        Some(of(used.unwrap_or(&all[0]).0))
    }
}

/// The name of a game's file with another end. Not `with_extension`'s, whose dots may be of the name.
fn called(rom: &Path, end: &str) -> Option<String> {
    Some(format!("{}.{end}", rom.file_stem()?.to_string_lossy()))
}

/// The emulators of this computer that saves are shared with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    retroarch: Option<RetroArch>,
    /// An mGBA with a window of its own, and the folder it was told to save in, if it was.
    mgba: Option<Option<PathBuf>>,
}

impl Found {
    fn of(setup: &Setup) -> Found {
        let [retroarch, mgba] = esde::emulators(setup, ["RETROARCH", "MGBA"]);
        // Not in a test, where nothing of this computer counts.
        let data = setup.wide.then(|| std::env::var_os("APPDATA")).flatten();
        let data = data.map(PathBuf::from);
        let deck = setup.deck.as_ref().and_then(|d| d.saves.as_ref());
        let deck = deck.map(|s| s.join("retroarch").join("saves"));
        let deck = deck.filter(|s| s.is_dir()).map(RetroArch::deck);
        Found {
            retroarch: retroarch
                .map(|program| RetroArch::of(&program, data.as_deref()))
                .or(deck),
            mgba: mgba.map(|program| mgba_saves(&program, data.as_deref())),
        }
    }

    /// The folder with RetroArch's saves, when there is one for all of them. One that never saved anything has none yet.
    pub fn retroarch(&self) -> Option<&Path> {
        let retroarch = self.retroarch.as_ref()?;
        (!retroarch.beside && retroarch.saves.is_dir()).then_some(&retroarch.saves)
    }

    pub fn mgba(&self) -> Option<&Path> {
        self.mgba.as_ref()?.as_deref()
    }

    /// Where the others have what this game saved.
    fn saves(&self, rom: &Path, gba: bool) -> Vec<Place> {
        let mut all = Vec::new();
        let retroarch = self.retroarch.as_ref().and_then(|r| r.save(rom, gba));
        all.extend(retroarch.map(|path| Place {
            path,
            who: Who::RetroArch,
            may: true,
        }));
        let Some(name) = called(rom, "sav") else {
            return all;
        };
        let apart = self.mgba().map(|folder| folder.join(&name));
        // Only mGBA is known to look there. What another program put there is read all the same.
        let here = self.mgba == Some(None);
        all.push(Place {
            path: rom.with_file_name(&name),
            who: if here { Who::Mgba } else { Who::Beside },
            may: here,
        });
        all.extend(apart.map(|path| Place {
            path,
            who: Who::Mgba,
            may: true,
        }));
        all
    }
}

fn mgba_saves(program: &Path, data: Option<&Path>) -> Option<PathBuf> {
    let own = program.parent()?;
    let folder = match own.join("portable.ini").is_file() {
        true => own.into(),
        false => data?.join("mGBA"),
    };
    let told = fs::read(folder.join("config.ini")).ok()?;
    let told = String::from_utf8_lossy(&told);
    let path = told.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == "savegamePath").then(|| PathBuf::from(value.trim()))
    })?;
    (path.is_absolute() && path.is_dir()).then_some(path)
}

/// The same, looked for once: on all of the computer it may take a moment.
#[derive(Debug, Default)]
pub struct Others {
    setup: Setup,
    found: OnceLock<Found>,
}

impl Others {
    pub fn of(setup: Setup) -> Arc<Others> {
        Arc::new(Others {
            setup,
            found: OnceLock::new(),
        })
    }

    pub fn found(&self) -> &Found {
        self.found.get_or_init(|| Found::of(&self.setup))
    }
}

/// A file of another emulator, and whether it is written to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    path: PathBuf,
    who: Who,
    may: bool,
}

/// What a game saved.
#[derive(Clone, Debug)]
struct Save {
    all: Vec<u8>,
    /// How much of it is the cartridge's. The rest is the clock.
    long: usize,
    mark: String,
    changed: SystemTime,
}

impl Save {
    /// None when nothing was saved in it. An error of the kind `InvalidData` when it is not as it has to be.
    fn of(all: Vec<u8>, changed: SystemTime) -> io::Result<Option<Save>> {
        let clock = all.len() % 0x100;
        let long = all.len() - clock;
        if all.is_empty() {
            return Ok(None);
        }
        if clock > CLOCK || !SIZES.contains(&long) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let own = &all[..long];
        if own.iter().all(|b| *b == 0xff) || own.iter().all(|b| *b == 0) {
            return Ok(None);
        }
        // Some write down more of an empty cartridge than others.
        let end = own.iter().rposition(|b| *b != 0xff).map_or(0, |at| at + 1);
        let sum = Sha256::digest(&own[..end]);
        Ok(Some(Save {
            mark: sum.iter().take(16).map(|b| format!("{b:02x}")).collect(),
            all,
            long,
            changed,
        }))
    }

    fn read(path: &Path) -> io::Result<Option<Save>> {
        let about = match fs::metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            about => about?,
        };
        let most = SIZES[SIZES.len() - 1] + CLOCK;
        if !about.is_file() || about.len() > most as u64 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Save::of(fs::read(path)?, about.modified()?)
    }

    fn at(&self) -> u64 {
        let since = self.changed.duration_since(UNIX_EPOCH);
        since.map_or(0, |s| s.as_secs())
    }
}

/// One of the others' that may be newer than the one that is here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theirs {
    pub who: Who,
    /// When it was saved, in seconds since 1970.
    pub at: u64,
    path: PathBuf,
    mark: String,
}

/// Somebody else went on with the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newer {
    /// When it was saved here last, if it was.
    pub ours: Option<u64>,
    /// Each that is another one, and at least one.
    pub theirs: Vec<Theirs>,
    /// The only one is newer for certain: here nobody played since.
    pub sure: bool,
}

/// A game, as far as its saves are concerned.
#[derive(Clone, Debug)]
pub struct One {
    pub path: PathBuf,
    pub id: String,
    pub folder: Folder,
    pub others: Arc<Others>,
}

/// One after the other: what is written down about a game is read, and written again.
static ONE: Mutex<()> = Mutex::new(());

type Files = BTreeMap<PathBuf, Known>;

impl One {
    /// Looks whether the game went on elsewhere. An error is a save that is the only one and cannot be read.
    pub fn newer(&self) -> io::Result<Option<Newer>> {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(ours) = self.ours()? else {
            return Ok(None);
        };
        let agreed = self.folder.agreed(&self.id);
        let (mut theirs, mut sure) = (Vec::<Theirs>::new(), true);
        for place in self.places(&self.folder.read().known) {
            let save = match Save::read(&place.path) {
                Ok(Some(save)) => save,
                Ok(None) => continue,
                Err(e) if e.kind() == io::ErrorKind::InvalidData => continue,
                // To begin without it would have the person think that it is lost.
                Err(e) if ours.is_none() => return Err(e),
                Err(_) => continue,
            };
            let before = agreed.get(&place.path);
            match &ours {
                Some(ours) if ours.mark == save.mark || before == Some(&save.mark) => continue,
                Some(ours) => sure &= before == Some(&ours.mark),
                None => {}
            }
            if theirs.iter().all(|t| t.mark != save.mark) {
                theirs.push(Theirs {
                    who: place.who,
                    at: save.at(),
                    path: place.path,
                    mark: save.mark,
                });
            }
        }
        Ok((!theirs.is_empty()).then(|| Newer {
            ours: ours.map(|o| o.at()),
            sure: sure && theirs.len() == 1,
            theirs,
        }))
    }

    /// The game goes on with this one of the newer. What was here is put aside.
    pub fn take(&self, newer: &Newer, theirs: &Theirs) -> io::Result<()> {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let new = Save::read(&theirs.path)?.ok_or(io::ErrorKind::NotFound)?;
        let known = self.folder.read().known;
        let ours = self.ours()?.ok_or(io::ErrorKind::InvalidData)?;
        let mut all = new.all.clone();
        if let Some(ours) = &ours {
            if ours.mark != new.mark {
                self.put_aside(ours, Who::Here, "sav", &known, !newer.sure)?;
            }
            // RetroArch has the clock elsewhere. The one that was here goes on as well as any.
            if all.len() == new.long && ours.long == new.long {
                all.extend(&ours.all[ours.long..]);
            }
        }
        let others = newer.theirs.iter().filter(|t| *t != theirs);
        self.put_aside_all(others, &known)?;
        self.folder.put_save_at(&self.id, &all, new.changed)?;
        // Not what came while the person was asked: nobody saw that, and it is not put aside.
        let seen = newer.theirs.iter().map(|t| &t.mark);
        let seen = seen.chain(ours.as_ref().map(|o| &o.mark));
        let seen: BTreeSet<_> = seen.chain([&new.mark]).collect();
        self.agree(&known, |mark| seen.iter().any(|s| *s == mark))
    }

    /// The game goes on with the one that is here. The others' are put aside, and are not newer any more.
    pub fn stay(&self, newer: &Newer) -> io::Result<()> {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let known = self.folder.read().known;
        self.put_aside_all(newer.theirs.iter(), &known)?;
        self.agree(&known, |mark| newer.theirs.iter().any(|t| t.mark == mark))
    }

    /// Those that the person did not choose.
    fn put_aside_all<'a>(
        &self,
        all: impl Iterator<Item = &'a Theirs>,
        known: &Files,
    ) -> io::Result<()> {
        for theirs in all {
            // One that changed since is not known, and is asked about the next time.
            if let Some(save) = Save::read(&theirs.path)?.filter(|s| s.mark == theirs.mark) {
                self.put_aside(&save, theirs.who, &esde::kind(&theirs.path), known, true)?;
            }
        }
        Ok(())
    }

    /// Writes down what is in the others' files as what is known here.
    fn agree(&self, known: &Files, which: impl Fn(&str) -> bool) -> io::Result<()> {
        let mut agreed = self.folder.agreed(&self.id);
        for place in self.places(known) {
            if let Ok(Some(save)) = Save::read(&place.path) {
                if which(&save.mark) {
                    agreed.insert(place.path, save.mark);
                }
            }
        }
        self.folder.put_agreed(&self.id, &agreed)
    }

    /// Puts what was saved here where the others look for it, but not over what they have that is not known here.
    pub fn give(&self) -> io::Result<()> {
        self.give_among(&self.folder.read().known)
    }

    fn give_among(&self, known: &Files) -> io::Result<()> {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(Some(ours)) = self.ours()? else {
            return Ok(());
        };
        let before = self.folder.agreed(&self.id);
        let mut agreed = before.clone();
        let mut done = Ok(());
        for place in self.places(known) {
            match self.give_to(&place, &ours, before.get(&place.path), known) {
                Ok(true) => drop(agreed.insert(place.path, ours.mark.clone())),
                Ok(false) => {}
                Err(e) => done = done.and(Err(e)),
            }
        }
        if agreed != before {
            self.folder.put_agreed(&self.id, &agreed)?;
        }
        done
    }

    /// Whether it has the same now.
    fn give_to(
        &self,
        place: &Place,
        ours: &Save,
        before: Option<&String>,
        known: &Files,
    ) -> io::Result<bool> {
        let theirs = match Save::read(&place.path) {
            // Whatever that is, it is not ours to change.
            Err(e) if e.kind() == io::ErrorKind::InvalidData => return Ok(false),
            theirs => theirs?,
        };
        if theirs.as_ref().is_some_and(|t| t.mark == ours.mark) {
            return Ok(true);
        }
        if !place.may || theirs.as_ref().is_some_and(|t| before != Some(&t.mark)) {
            return Ok(false);
        }
        // It would write its own over this when it ends. The next time the panel is opened this is done.
        if place.who.program().is_some_and(win::runs) {
            return Ok(false);
        }
        // It is as old as it is: whoever brings saves from another computer takes the newest. One that is written over has to stay
        // that way.
        let mut changed = ours.changed;
        if let Some(theirs) = &theirs {
            self.put_aside(theirs, place.who, &esde::kind(&place.path), known, false)?;
            if theirs.changed >= changed {
                changed = SystemTime::now();
            }
        }
        // RetroArch wants the cartridge alone.
        let all = match place.who {
            Who::RetroArch => &ours.all[..ours.long],
            _ => &ours.all,
        };
        put_at(&place.path, all, changed).map(|()| true)
    }

    /// None when it is of a kind that no other emulator is known to have: that one is left alone.
    fn ours(&self) -> io::Result<Option<Option<Save>>> {
        match Save::read(&self.folder.save_file(&self.id)) {
            Err(e) if e.kind() == io::ErrorKind::InvalidData => Ok(None),
            read => read.map(Some),
        }
    }

    /// Where else the saves of this game are: for each file that it is in. Not where another game has its own.
    fn places(&self, known: &Files) -> Vec<Place> {
        let found = self.others.found();
        let gba = |path: &Path| known.get(path).map_or_else(|| !is_gb(path), |k| k.gba);
        let own = known
            .iter()
            .filter(|(_, k)| k.id.as_ref() == Some(&self.id));
        let own: BTreeSet<_> = own.map(|(path, _)| path).chain([&self.path]).collect();
        let is_other = |k: &Known| k.id.as_ref().is_some_and(|id| *id != self.id);
        let others = known.iter().filter(|(_, k)| is_other(k));
        let names: BTreeSet<_> = own.iter().filter_map(|path| stem(path)).collect();
        let others = others.filter(|(path, _)| stem(path).is_some_and(|s| names.contains(&s)));
        let others = others.flat_map(|(path, k)| found.saves(path, k.gba));
        let taken: BTreeSet<_> = others.map(|p| esde::known_by(&p.path)).collect();
        let mut seen = BTreeSet::new();
        let all = own.iter().flat_map(|path| found.saves(path, gba(path)));
        let mut all: Vec<_> = all
            .filter(|place| {
                let name = esde::known_by(&place.path);
                !taken.contains(&name) && seen.insert(name)
            })
            .collect();
        let name = format!("{}.sav", self.name(known));
        all.push(Place {
            path: self.folder.saves().join(name),
            who: Who::Folder,
            may: true,
        });
        all
    }

    /// What this game's files are called in the folders of the plug-in: as its own file is, and no other game's.
    fn name(&self, known: &Files) -> String {
        let is_own = |k: &Known| k.id.as_ref() == Some(&self.id);
        let first = known.iter().find(|(_, k)| is_own(k));
        let path = first.map_or(&*self.path, |(path, _)| path);
        let name = stem(path);
        let mut others = known.iter().filter(|(_, k)| k.id.is_some() && !is_own(k));
        let called = path.file_stem().unwrap_or_default().to_string_lossy();
        match others.any(|(path, _)| stem(path) == name) {
            true => format!("{called} ({})", &self.id[..self.id.len().min(6)]),
            false => called.into(),
        }
    }

    /// Keeps what is about to be written over. `lost`: the person chose another one.
    fn put_aside(
        &self,
        save: &Save,
        who: Who,
        end: &str,
        known: &Files,
        lost: bool,
    ) -> io::Result<()> {
        let folder = self.folder.backups().join(self.name(known));
        let files = fs::read_dir(&folder).into_iter().flatten().flatten();
        let all = files.filter_map(|f| {
            let name = f.file_name().to_string_lossy().into_owned();
            let save = Save::read(&f.path()).ok().flatten()?;
            let lost = NOT_CHOSEN.both().iter().any(|n| name.contains(n));
            // Nothing else that may be there is counted, or goes.
            name.starts_with("20").then(|| (save, f.path(), lost))
        });
        let all: Vec<_> = all.collect();
        let is_there = |(there, _, stays): &(Save, PathBuf, bool)| {
            there.mark == save.mark && (*stays || !lost)
        };
        if all.iter().any(is_there) {
            return Ok(());
        }
        let at = when::clock(save.at());
        let whose = match lost {
            true => format!("{}, {}", who.name(), NOT_CHOSEN.s()),
            false => who.name().into(),
        };
        let name = format!(
            "{}-{:02}-{:02} {:02}.{:02} ({whose})",
            at.year, at.month, at.date, at.hour, at.minute,
        );
        let names = (1..).map(|n| match n {
            1 => folder.join(format!("{name}.{end}")),
            n => folder.join(format!("{name} {n}.{end}")),
        });
        let mut free = names.filter(|path| !path.exists());
        let path = free.next().ok_or(io::ErrorKind::AlreadyExists)?;
        put_at(&path, &save.all, save.changed)?;
        let mut all: Vec<_> = all.into_iter().filter(|(.., lost)| !lost).collect();
        all.sort_by_key(|(save, ..)| save.changed);
        let many = (all.len() + 1).saturating_sub(BACKUPS);
        for (_, old, _) in all.iter().take(many).filter(|_| !lost) {
            let _ = fs::remove_file(old);
        }
        Ok(())
    }
}

fn stem(path: &Path) -> Option<String> {
    Some(path.file_stem()?.to_string_lossy().to_lowercase())
}

fn is_gb(path: &Path) -> bool {
    let kind = esde::kind(path);
    matches!(&*kind, "gb" | "gbc" | "cgb" | "sgb" | "dmg")
}

/// Gives the saves of all games to those who do not have them: an emulator may have come since, or had its own open.
pub fn give_all(folder: &Folder, others: &Arc<Others>) {
    let known = folder.read().known;
    let mut done = BTreeSet::new();
    for (path, about) in &known {
        let Some(id) = &about.id else { continue };
        if done.contains(id) || !folder.save_file(id).is_file() {
            continue;
        }
        done.insert(id);
        let one = One {
            path: path.clone(),
            id: id.clone(),
            folder: folder.clone(),
            others: others.clone(),
        };
        // Said when the game itself is played.
        let _ = one.give_among(&known);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::find::EmuDeck;
    use crate::kept::tests::Temporary;
    use std::time::Duration;

    /// A RetroArch that has all saves in one folder, as EmuDeck's does.
    pub fn found(own: &Path) -> Found {
        let saves = own.join("theirs");
        fs::create_dir_all(&saves).unwrap();
        Found {
            retroarch: Some(RetroArch::deck(saves)),
            mgba: None,
        }
    }

    /// This one, as it was told to do.
    pub fn retroarch(program: &Path) -> Arc<Others> {
        others(Found {
            retroarch: Some(RetroArch::of(program, None)),
            mgba: None,
        })
    }

    /// One of RetroArch's that is not known to be newer.
    pub fn newer(ours: u64, theirs: u64) -> Newer {
        let theirs = Theirs {
            who: Who::RetroArch,
            at: theirs,
            path: PathBuf::new(),
            mark: String::new(),
        };
        Newer {
            ours: Some(ours),
            theirs: vec![theirs],
            sure: false,
        }
    }

    pub fn others(found: Found) -> Arc<Others> {
        let others = Others::default();
        others.found.set(found).unwrap();
        Arc::new(others)
    }

    struct Test {
        own: Temporary,
        one: One,
    }

    const LONG: usize = 0x8000;

    fn save(byte: u8) -> Vec<u8> {
        let mut all = vec![0xff; LONG];
        all[0] = byte;
        all
    }

    impl Test {
        fn new() -> Test {
            let own = Temporary::new();
            let one = One {
                path: own.0.join("roms/Game (World) v1.1.gba"),
                id: "0123456789".into(),
                folder: Folder::new(&own.0.join("own")),
                others: others(found(&own.0)),
            };
            let test = Test { own, one };
            test.known(&[(&test.one.path, &test.one.id)]);
            test
        }

        fn known(&self, all: &[(&Path, &str)]) {
            let mut kept = self.one.folder.read();
            for (path, id) in all {
                let known = Known {
                    size: 1,
                    changed: 1,
                    id: Some((*id).into()),
                    gba: !is_gb(path),
                    make: None,
                };
                kept.known.insert((*path).into(), known);
            }
            self.one.folder.write(&kept).unwrap();
        }

        fn theirs(&self) -> PathBuf {
            self.own.0.join("theirs/Game (World) v1.1.srm")
        }

        fn open(&self) -> PathBuf {
            self.own.0.join("own/saves/Game (World) v1.1.sav")
        }

        /// `ago`: minutes.
        fn put(&self, path: &Path, all: &[u8], ago: u64) {
            put_at(path, all, before(ago)).unwrap();
        }

        fn ours(&self, all: &[u8], ago: u64) {
            self.put(&self.one.folder.save_file(&self.one.id), all, ago);
        }

        fn own(&self) -> Vec<u8> {
            self.one.folder.save(&self.one.id).unwrap()
        }

        fn backups(&self) -> Vec<String> {
            let folder = self.one.folder.backups().join("Game (World) v1.1");
            let all = fs::read_dir(folder).into_iter().flatten().flatten();
            let names = all.map(|f| f.file_name().into_string().unwrap());
            let mut names: Vec<_> = names.collect();
            names.sort();
            names
        }
    }

    fn before(minutes: u64) -> SystemTime {
        SystemTime::now() - Duration::from_secs(minutes * 60)
    }

    #[test]
    fn a_game_goes_on_there_and_back_here() {
        let test = Test::new();
        assert_eq!(test.one.newer().unwrap(), None);
        // Nothing was saved yet, here or there.
        test.ours(&vec![0xff; LONG], 9);
        test.one.give().unwrap();
        assert!(!test.theirs().exists() && !test.open().exists());

        test.ours(&save(1), 8);
        test.one.give().unwrap();
        assert_eq!(fs::read(test.theirs()).unwrap(), save(1));
        assert_eq!(fs::read(test.open()).unwrap(), save(1));
        // It is as old there as it is here: who brings them from another computer takes the newest.
        let changed = fs::metadata(test.theirs()).unwrap().modified().unwrap();
        assert!(changed < before(7));
        assert_eq!(test.one.newer().unwrap(), None);

        // They went on.
        test.put(&test.theirs(), &save(2), 5);
        let newer = test.one.newer().unwrap().unwrap();
        assert!(newer.sure && newer.theirs.len() == 1);
        assert_eq!(newer.theirs[0].who, Who::RetroArch);
        // Until it is taken nothing of it is changed.
        test.one.give().unwrap();
        assert_eq!(fs::read(test.theirs()).unwrap(), save(2));
        test.one.take(&newer, &newer.theirs[0]).unwrap();
        assert_eq!(test.own(), save(2));
        assert_eq!(test.one.newer().unwrap(), None);
        assert_eq!(test.backups().len(), 1);
        assert!(test.backups()[0].ends_with("(这里).sav"));
        test.one.give().unwrap();
        assert_eq!(fs::read(test.open()).unwrap(), save(2));

        // And here it goes on again.
        test.ours(&save(3), 1);
        assert_eq!(test.one.newer().unwrap(), None);
        test.one.give().unwrap();
        assert_eq!(fs::read(test.theirs()).unwrap(), save(3));
        let all = test.backups();
        assert!(
            all.iter().any(|n| n.ends_with("(RetroArch).srm")),
            "{all:?}"
        );
    }

    #[test]
    fn when_both_went_on_the_person_says_which() {
        for theirs_it_is in [false, true] {
            let test = Test::new();
            // Not one of them is known to have come from the other.
            test.ours(&save(1), 5);
            test.put(&test.theirs(), &save(2), 3);
            let newer = test.one.newer().unwrap().unwrap();
            assert!(!newer.sure && newer.ours.unwrap() < newer.theirs[0].at);
            // Nothing is written over before that is said.
            test.one.give().unwrap();
            assert_eq!(fs::read(test.theirs()).unwrap(), save(2));
            assert_eq!(test.one.newer().unwrap(), Some(newer.clone()));

            let stays = match theirs_it_is {
                true => {
                    test.one.take(&newer, &newer.theirs[0]).unwrap();
                    save(2)
                }
                false => {
                    test.one.stay(&newer).unwrap();
                    save(1)
                }
            };
            assert_eq!(test.one.newer().unwrap(), None);
            test.one.give().unwrap();
            assert_eq!(test.own(), stays);
            assert_eq!(fs::read(test.theirs()).unwrap(), stays);
            if !theirs_it_is {
                // Older than what it takes the place of, and it still has to win over that.
                let changed = fs::metadata(test.theirs()).unwrap().modified().unwrap();
                assert!(changed > before(1));
            }
            // The other one is kept, and never goes for others.
            let others = test.backups();
            assert!(
                others.len() == 1 && others[0].contains("没选的"),
                "{others:?}"
            );
            for n in 10..BACKUPS as u8 + 15 {
                test.ours(&save(n), 0);
                test.one.give().unwrap();
            }
            assert!(test.backups().contains(&others[0]));
        }
    }

    #[test]
    fn two_others_that_went_on_are_both_asked_about() {
        let test = Test::new();
        test.ours(&save(1), 9);
        test.one.give().unwrap();
        test.put(&test.theirs(), &save(2), 3);
        test.put(&test.open(), &save(3), 2);
        let newer = test.one.newer().unwrap().unwrap();
        assert!(!newer.sure && newer.theirs.len() == 2);
        test.one.take(&newer, &newer.theirs[1]).unwrap();
        test.one.give().unwrap();
        assert_eq!(fs::read(test.theirs()).unwrap(), save(3));
        let lost = test
            .backups()
            .iter()
            .filter(|n| n.contains("没选的"))
            .count();
        assert_eq!(lost, 2);
        // The same in both is one.
        test.put(&test.theirs(), &save(4), 1);
        test.put(&test.open(), &save(4), 1);
        assert!(test.one.newer().unwrap().unwrap().sure);
    }

    #[test]
    fn what_came_while_the_person_was_asked_is_asked_about_next() {
        let test = Test::new();
        test.ours(&save(1), 9);
        test.one.give().unwrap();
        test.put(&test.theirs(), &save(2), 3);
        test.put(&test.open(), &save(3), 2);
        let newer = test.one.newer().unwrap().unwrap();
        test.put(&test.theirs(), &save(4), 1);
        test.one.take(&newer, &newer.theirs[1]).unwrap();
        assert_eq!(test.own(), save(3));
        test.one.give().unwrap();
        assert_eq!(fs::read(test.theirs()).unwrap(), save(4));
        let newer = test.one.newer().unwrap().unwrap();
        assert!(!newer.sure && newer.theirs[0].who == Who::RetroArch);
    }

    #[test]
    fn what_is_no_save_is_left_alone() {
        let test = Test::new();
        test.ours(&save(1), 9);
        for strange in [vec![7; 100], vec![7; 0x22000], vec![7; LONG + 200]] {
            test.put(&test.theirs(), &strange, 1);
            assert_eq!(test.one.newer().unwrap(), None);
            test.one.give().unwrap();
            assert_eq!(fs::read(test.theirs()).unwrap(), strange);
        }
        // One that is empty is not missed.
        test.put(&test.theirs(), &[0; LONG], 1);
        test.one.give().unwrap();
        assert_eq!(fs::read(test.theirs()).unwrap(), save(1));
        assert!(test.backups().is_empty());
        // And what is here, of a kind that nobody else has, stays what it is.
        test.ours(&[7; 0x300], 1);
        test.put(&test.theirs(), &save(9), 0);
        assert_eq!(test.one.newer().unwrap(), None);
        test.one.give().unwrap();
        assert_eq!(fs::read(test.theirs()).unwrap(), save(9));
    }

    #[test]
    fn the_clock_stays_here() {
        let test = Test::new();
        let with = |byte: u8, clock: u8| [save(byte), vec![clock; 48]].concat();
        test.ours(&with(1, 5), 9);
        test.one.give().unwrap();
        assert_eq!(fs::read(test.theirs()).unwrap(), save(1));
        assert_eq!(fs::read(test.open()).unwrap(), with(1, 5));
        // A clock alone is no progress.
        test.ours(&with(1, 6), 8);
        assert_eq!(test.one.newer().unwrap(), None);
        test.put(&test.theirs(), &save(2), 3);
        let newer = test.one.newer().unwrap().unwrap();
        test.one.take(&newer, &newer.theirs[0]).unwrap();
        assert_eq!(test.own(), with(2, 6));
    }

    #[test]
    fn two_games_of_one_name_do_not_share_a_save() {
        let test = Test::new();
        let other = test.own.0.join("hacks/game (world) V1.1.gbc");
        test.known(&[(&other, "9876543210")]);
        test.ours(&save(1), 9);
        test.one.give().unwrap();
        assert!(!test.theirs().exists() && !test.open().exists());
        let own = test.own.0.join("own/saves/Game (World) v1.1 (012345).sav");
        assert_eq!(fs::read(own).unwrap(), save(1));
        // What RetroArch has of it may be the other's.
        test.put(&test.theirs(), &save(2), 1);
        assert_eq!(test.one.newer().unwrap(), None);
    }

    #[test]
    fn every_game_is_given_to_an_emulator_that_came_later() {
        let test = Test::new();
        let other = test.own.0.join("roms/Never Played.gba");
        test.known(&[(&other, "9876543210")]);
        test.ours(&save(1), 9);
        let none = others(Found::default());
        give_all(&test.one.folder, &none);
        assert!(test.open().exists() && !test.theirs().exists());
        give_all(&test.one.folder, &test.one.others);
        assert_eq!(fs::read(test.theirs()).unwrap(), save(1));
        assert_eq!(fs::read_dir(test.own.0.join("theirs")).unwrap().count(), 1);
    }

    #[test]
    fn not_more_are_kept_than_that() {
        let test = Test::new();
        for n in 0..BACKUPS as u8 + 5 {
            test.ours(&save(n), 100 - u64::from(n));
            test.one.give().unwrap();
        }
        let all = test.backups();
        assert_eq!(all.len(), BACKUPS);
        let folder = test.one.folder.backups().join("Game (World) v1.1");
        let kept = |n: u8| {
            all.iter()
                .any(|f| fs::read(folder.join(f)).unwrap()[0] == n)
        };
        assert!(!kept(0) && kept(BACKUPS as u8 + 3));
    }

    #[test]
    fn retroarch_says_where_its_saves_are() {
        let own = Temporary::new();
        let program = own.0.join("RetroArch/retroarch.exe");
        let put = |path: &str, all: &str| {
            let path = own.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, all).unwrap();
        };
        let save = |rom: &str, gba: bool| {
            let retroarch = RetroArch::of(&program, Some(&own.0.join("data")));
            let path = retroarch.save(&own.0.join(rom), gba).unwrap();
            let path = path.strip_prefix(&own.0).unwrap().to_string_lossy();
            path.replace('\\', "/")
        };
        let open = || {
            let retroarch = Some(RetroArch::of(&program, None));
            let found = Found {
                retroarch,
                mgba: None,
            };
            found.retroarch().is_some()
        };
        put("RetroArch/cores/sameboy_libretro.dll", "");
        assert!(!open());
        // As it is made.
        assert_eq!(
            save("roms/gba/A.b.gba", true),
            "RetroArch/saves/mGBA/A.b.srm"
        );
        assert_eq!(
            save("roms/gb/A.zip", false),
            "RetroArch/saves/SameBoy/A.srm"
        );
        put("RetroArch/saves/Gambatte/A.srm", "");
        assert!(open());
        assert_eq!(
            save("roms/gb/A.gb", false),
            "RetroArch/saves/Gambatte/A.srm"
        );
        put("data/retroarch.cfg", "sort_savefiles_enable = \"false\"\n");
        assert_eq!(save("roms/gb/A.gb", false), "RetroArch/saves/A.srm");
        let told = format!(
            "savefile_directory = \"{}\"\nsort_savefiles_by_content_enable = \"true\"\n",
            own.0.join("mine").display()
        );
        put("RetroArch/retroarch.cfg", &told);
        // It is not there.
        assert_eq!(
            save("roms/gba/A.gba", true),
            "RetroArch/saves/gba/mGBA/A.srm"
        );
        fs::create_dir_all(own.0.join("mine")).unwrap();
        assert_eq!(save("roms/gba/A.gba", true), "mine/gba/mGBA/A.srm");
        let told = "savefiles_in_content_dir = \"true\"\nsort_savefiles_enable = \"false\"";
        put("RetroArch/retroarch.cfg", told);
        assert_eq!(save("roms/gba/A.gba", true), "roms/gba/A.srm");
        fs::create_dir_all(own.0.join("RetroArch/states")).unwrap();
        let told = "savefile_directory = \":\\states\"\nsort_savefiles_enable = \"false\"";
        put("RetroArch/retroarch.cfg", told);
        assert_eq!(save("roms/gba/A.gba", true), "RetroArch/states/A.srm");
    }

    #[test]
    fn mgba_has_them_beside_the_game_or_where_it_was_told() {
        let own = Temporary::new();
        let program = own.0.join("mGBA/mGBA.exe");
        let rom = own.0.join("roms/A.gba");
        let found = || Found {
            retroarch: None,
            mgba: Some(mgba_saves(&program, Some(&own.0))),
        };
        let beside = |found: &Found| {
            let all = found.saves(&rom, true);
            all.into_iter().map(|p| (p.path, p.may)).collect::<Vec<_>>()
        };
        let here = own.0.join("roms/A.sav");
        assert_eq!(beside(&Found::default()), [(here.clone(), false)]);
        assert_eq!(beside(&found()), [(here.clone(), true)]);
        fs::create_dir_all(own.0.join("mGBA")).unwrap();
        let mine = own.0.join("mine");
        fs::create_dir_all(&mine).unwrap();
        let told = format!("[ports.qt]\nsavegamePath={}\n", mine.display());
        fs::write(own.0.join("mGBA/config.ini"), told).unwrap();
        let apart = [(here, false), (mine.join("A.sav"), true)];
        assert_eq!(beside(&found()), apart);
    }

    #[test]
    fn emudecks_folder_is_enough() {
        let own = Temporary::new();
        let saves = own.0.join("saves/retroarch/saves");
        let setup = Setup {
            deck: Some(EmuDeck {
                own: own.0.join("EmuDeck"),
                games: own.0.join("roms"),
                tools: None,
                saves: Some(own.0.join("saves")),
            }),
            ..Setup::default()
        };
        assert_eq!(Found::of(&setup).retroarch(), None);
        fs::create_dir_all(&saves).unwrap();
        assert_eq!(Found::of(&setup).retroarch(), Some(&*saves));
    }
}
