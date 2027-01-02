//! The games of the other consoles, as ES-DE knows them: EmuDeck sets it up, and it says in files of its own which consoles there
//! are, what a game is called, where its pictures are, and which emulator plays it. They are only read. Whoever has no ES-DE has
//! the same folders, and its own lists are here for them (`esde/README.md`). Neither of the two has to be there: then the games are
//! in the person's folders, and the emulators are those that they installed themselves.
//!
//! These games are played in a window of their emulator. Where EmuDeck has a script that starts it, that one is used: it brings
//! the saves from the person's cloud first, and takes them there afterwards.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use ft_plugin_guest::outlive;
use lang::Text;
use sha2::{Digest, Sha256};

use crate::find::{self, EmuDeck};
use crate::kept::{Folder, Shown};
use crate::setup::{self, Setup};
use crate::win;

mod lean;
pub use lean::{written, Lean, Shelves};

/// ES-DE's own lists, for who does not have it, and where EmuDeck has what those look for elsewhere.
const LISTS: &str = include_str!("esde/es_systems.xml");
const RULES: &str = include_str!("esde/es_find_rules_portable.xml");
const MORE_RULES: &str = include_str!("esde/emudeck.xml");
/// What is played in the panel. Of these only what it cannot open is for an emulator.
const OWN: [&str; 3] = ["gba", "gb", "gbc"];
const OTHERS: &str = "7z";
/// Consoles of ES-DE's that are none.
const NONE: [&str; 2] = ["emulators", "desktop"];
/// What is not taken for a console in the person's own folders: a folder that is called so has programs in it, or is anything.
const APART: [&str; 8] = [
    "windows",
    "windows3x",
    "windows9x",
    "dos",
    "pc",
    "ports",
    "doom",
    "quake",
];
/// Programs that are called like an emulator and may be anything. They are only taken from the place where it is known to be.
const COMMON: [&str; 5] = [
    "play.exe",
    "player.exe",
    "emulator.exe",
    "fuse.exe",
    "steam.exe",
];
/// What Windows opens by itself.
const LINKS: [&str; 4] = ["lnk", "url", "bat", "cmd"];
/// How deep in a console's folder is looked, how many games are taken at most, and how large a file of ES-DE's may be.
const DEEP: usize = 6;
/// The folder that EmuDeck has ES-DE in.
const THEIRS: &str = "EmulationStation-DE";
/// Of how many files a game may be for another one to be a copy of it, and how large when it is read at once to see that.
const PARTS: usize = 200;
const READ: u64 = if cfg!(test) { 4 << 20 } else { 64 << 20 };
const MANY: usize = 5000;
/// How many files of one console are looked at. A disc may be in a hundred of them.
const FILES: usize = 50_000;
const LARGEST: u64 = 64 << 20;
/// The folders with pictures of a game, the best first. The second is EmuDeck's.
const PICTURES: [&str; 7] = [
    "covers",
    "box2dfront",
    "screenshots",
    "titlescreens",
    "miximages",
    "3dboxes",
    "fanart",
];

/// A game that is played elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Away {
    /// The console, by ES-DE's short name and by the one that people know.
    pub system: String,
    pub console: String,
    /// A picture of it.
    pub art: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub away: Away,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct System {
    name: String,
    full: String,
    path: String,
    /// Without the point, in small letters.
    kinds: Vec<String>,
    /// The label and the command. The first is the usual one.
    commands: Vec<(String, String)>,
}

/// What ES-DE's list says of a game.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Listed {
    name: String,
    hidden: bool,
    /// The label of the command that the person chose.
    with: Option<String>,
    image: Option<PathBuf>,
}

#[derive(Default)]
struct List {
    games: BTreeMap<String, Listed>,
    /// The label of the command that the person chose for the whole console.
    with: Option<String>,
}

/// Where ES-DE has what, or would have it.
struct Desk {
    is_there: bool,
    program: PathBuf,
    data: PathBuf,
    /// The folder for games that it, or EmuDeck, has.
    games: Option<PathBuf>,
    /// EmuDeck's, when it is another ES-DE that is there.
    also: Option<PathBuf>,
    /// The first, or the one of the person's that is laid out like it.
    home: Option<PathBuf>,
    media: PathBuf,
    shown: Vec<Shown>,
    wide: bool,
    /// All programs there are, once they were looked for.
    around: OnceCell<Vec<PathBuf>>,
}

impl Desk {
    fn of(setup: &Setup) -> Desk {
        let theirs = setup.deck.as_ref().map(|d| (d, d.own.join(THEIRS)));
        // The one that is opened in the panel, as `program` has it.
        let has = |own: &Path| own.join("ES-DE.exe").is_file();
        let alone = setup.alone.as_ref();
        let alone = alone.filter(|_| !theirs.as_ref().is_some_and(|(_, own)| has(own)));
        let mut also = None;
        let (program, data, usual) = match (theirs, alone) {
            (deck, Some(alone)) => {
                // Where it has them when it was not told otherwise.
                let usual = alone.data.parent().map(|p| p.join("ROMs"));
                also = deck.map(|(d, _)| d.games.clone());
                let usual = usual.filter(|u| also.is_none() || u.is_dir());
                let usual = usual.or_else(|| also.clone());
                (alone.program.clone(), alone.data.clone(), usual)
            }
            (Some((deck, program)), None) => {
                // EmuDeck's stands with all it has in one folder.
                let data = program.join("ES-DE");
                (program, data, Some(deck.games.clone()))
            }
            (None, None) => Default::default(),
        };
        // What it wrote stays when it is removed.
        let own = program.join("resources/systems/windows/es_systems.xml");
        let is_there = data.is_dir() && own.is_file();
        let settings = data.join("settings/es_settings.xml");
        let settings = is_there.then(|| read(&settings)).flatten();
        let settings = settings.unwrap_or_default();
        let set = |name| setting(&settings, name).map(PathBuf::from);
        let media = set("MediaDirectory").filter(|p| p.is_absolute());
        let games = set("ROMDirectory").filter(|p| p.is_absolute()).or(usual);
        Desk {
            is_there,
            home: games.clone().or_else(|| setup.laid_out()),
            games,
            also,
            media: media.unwrap_or_else(|| data.join("downloaded_media")),
            shown: setup.shown.clone(),
            wide: setup.wide,
            around: OnceCell::new(),
            program,
            data,
        }
    }

    fn systems(&self) -> Vec<System> {
        let [own, all] = self.files("es_systems.xml").map(Option::unwrap_or_default);
        let all = if self.is_there {
            all.into()
        } else {
            Cow::Borrowed(LISTS)
        };
        // What the person or EmuDeck wrote takes the place of ES-DE's.
        let mut systems = systems(&own);
        let known: BTreeSet<String> = systems.iter().map(|s| s.name.clone()).collect();
        let others = self::systems(&all).into_iter();
        systems.extend(others.filter(|s| !known.contains(&s.name)));
        systems.retain(|s| !NONE.contains(&s.name.as_str()));
        systems
    }

    /// What the person or EmuDeck wrote, and what came with ES-DE.
    fn files(&self, name: &str) -> [Option<String>; 2] {
        let own = self.data.join("custom_systems");
        let all = self.program.join("resources/systems/windows");
        [own, all].map(|f| self.is_there.then(|| read(&f.join(name))).flatten())
    }

    /// The folder that ES-DE has for a console.
    fn folder(&self, system: &System) -> Option<PathBuf> {
        Some(system.within(self.games.as_ref()?))
    }

    /// All folders with games of a console: that one, and those in the person's own.
    fn folders(&self, system: &System, own: &[PathBuf]) -> Vec<PathBuf> {
        let mut folders: Vec<_> = self.folder(system).into_iter().collect();
        // One that stands somewhere else is there once.
        let moves = system.path.contains("%ROMPATH%");
        folders.extend(self.also.iter().filter(|_| moves).map(|g| system.within(g)));
        for place in own.iter().filter(|_| moves && system.is_console()) {
            // It may be the folder of this console itself.
            let beside = place.parent().map(|p| system.within(p));
            let is_it = beside.filter(|b| known_by(b) == known_by(place));
            folders.push(is_it.unwrap_or_else(|| system.within(place)));
        }
        let mut seen = BTreeSet::new();
        folders.retain(|f| seen.insert(known_by(f)));
        folders
    }

    fn list(&self, system: &System, folder: &Path) -> List {
        let file = Path::new("gamelists")
            .join(&system.name)
            .join("gamelist.xml");
        // It is about that one folder. What is left of one that was removed says nothing any more.
        let own = self.is_there && self.folder(system).as_deref() == Some(folder);
        let own = own.then(|| read(&self.data.join(file))).flatten();
        let mut list = own.map_or_else(List::default, |l| list(&l, folder));
        // What other programs leave beside the games fills in what is missing.
        let beside = read(&folder.join("gamelist.xml"));
        for (path, other) in beside
            .map(|l| self::list(&l, folder).games)
            .unwrap_or_default()
        {
            let game = list.games.entry(path).or_default();
            game.image = game.image.take().or(other.image);
            if game.name.is_empty() {
                game.name = other.name;
            }
        }
        list
    }

    /// The program that a name in a command stands for: the one that the person showed, the one that the lists know of, or any that
    /// is called so on this computer.
    fn emulator(&self, name: &str) -> Option<PathBuf> {
        let mut shown = self.shown.iter().filter(|s| s.name == name);
        let shown = shown.find(|s| s.program.is_file());
        let rules = self.rules("emulator");
        let is_it = |path: &&PathBuf| is_its(&rules, name, path);
        let listed = || {
            let mut entries = rules.iter().filter(|(of, _)| of == name);
            entries.find_map(|(_, entry)| {
                let program = self.program(entry)?;
                // In the place that the lists have for it, it is this one.
                let sure = entry.contains(['\\', '/']);
                (sure || is_it(&&program)).then_some(program)
            })
        };
        let around = || {
            let look = || self.wide.then(setup::programs).unwrap_or_default();
            let all = self.around.get_or_init(look);
            let mut all = all.iter().filter(|p| !COMMON.contains(&called(p).as_str()));
            all.find(is_it).cloned()
        };
        let shown = shown.map(|s| s.program.clone());
        shown.or_else(listed).or_else(around)
    }

    fn program(&self, entry: &str) -> Option<PathBuf> {
        if !entry.contains(['\\', '/']) {
            // One that Windows finds by itself.
            let all = std::env::var_os("PATH")?;
            return std::env::split_paths(&all)
                .map(|p| p.join(entry))
                .find(|p| p.is_file());
        }
        let place = filled(entry, &|name, _| self.place(name))?;
        one(&tidy(Path::new(&place)))
    }

    /// A part of an emulator, as `RETROARCH` and `\\name_libretro.dll`: in the first of the places for them where it is.
    fn core(&self, name: &str, file: &str, emulator: &Path) -> Option<PathBuf> {
        let home = emulator.parent()?;
        self.entries("core", name).iter().find_map(|entry| {
            let place = filled(entry, &|name, _| match name {
                "EMUPATH" => Some(text(home)),
                name => self.place(name),
            })?;
            Some(tidy(Path::new(&(place + file)))).filter(|p| p.is_file())
        })
    }

    fn place(&self, name: &str) -> Option<String> {
        match name {
            "ESPATH" => Some(text(&self.program)).filter(|p| !p.is_empty()),
            "ROMPATH" => self.home.as_deref().map(text),
            _ => None,
        }
    }

    /// Where the lists say that an emulator, or its parts, may be.
    fn entries(&self, kind: &str, name: &str) -> Vec<String> {
        let rules = self.rules(kind).into_iter();
        rules.filter(|(of, _)| of == name).map(|(_, e)| e).collect()
    }

    /// The same of all of them, each with its name.
    fn rules(&self, kind: &str) -> Vec<(String, String)> {
        let own = self.files("es_find_rules.xml").into_iter().flatten();
        let ours = (!self.is_there).then_some(RULES).into_iter();
        let ours = ours.chain([MORE_RULES]).map(Cow::Borrowed);
        let mut entries = Vec::new();
        for file in own.map(Cow::Owned).chain(ours) {
            let Ok(rules) = roxmltree::Document::parse(&file) else {
                continue;
            };
            // What is in the registry is of programs that were installed. Those are found all the same.
            let there = |r: &roxmltree::Node| {
                matches!(
                    r.attribute("type"),
                    Some("staticpath" | "systempath" | "corepath")
                )
            };
            let mut seen = BTreeSet::new();
            for one in rules.descendants().filter(|n| n.has_tag_name(kind)) {
                let Some(name) = one.attribute("name").filter(|n| seen.insert(*n)) else {
                    continue;
                };
                let rules = one.children().filter(there);
                let all = rules.flat_map(|r| r.children().filter(|e| e.has_tag_name("entry")));
                let all = all.filter_map(|e| Some(e.text()?.trim().to_string()));
                entries.extend(all.map(|e| (name.to_string(), e)));
            }
        }
        entries
    }
}

impl System {
    /// Its folder in one for games.
    fn within(&self, games: &Path) -> PathBuf {
        let games = games.to_string_lossy();
        tidy(Path::new(&self.path.replace("%ROMPATH%", &games)))
    }

    /// Not a computer whose programs would be opened by themselves.
    fn is_console(&self) -> bool {
        let opens = |(_, command): &(String, String)| command.contains("%EMULATOR_OS-SHELL%");
        !APART.contains(&self.name.as_str()) && !self.commands.iter().all(opens)
    }
}

/// A file's name, in small letters.
fn called(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().to_lowercase()
}

/// Whether a file is called so. There may be a star in `name`, which is in small letters.
fn fits(called: &str, name: &str) -> bool {
    let called = called.to_lowercase();
    match name.split_once('*') {
        None => called == name,
        Some((begins, ends)) => {
            called.len() >= begins.len() + ends.len()
                && called.starts_with(begins)
                && called.ends_with(ends)
        }
    }
}

/// The emulators whose programs are called like this one.
fn named_so<'a>(rules: &'a [(String, String)], program: &Path) -> BTreeSet<&'a str> {
    let called = called(program);
    let is_it = |entry: &str| {
        let name = entry.rsplit(['\\', '/']).next().unwrap_or_default();
        fits(&called, &name.to_lowercase())
    };
    let all = rules.iter().filter(|(_, entry)| is_it(entry));
    all.map(|(name, _)| name.as_str()).collect()
}

/// Whether a program is that of an emulator. Where several are called the same it is the one that its folders are called after.
/// When they say nothing it is none of them: then the person shows which one it is.
fn is_its(rules: &[(String, String)], name: &str, program: &Path) -> bool {
    let names = named_so(rules, program);
    if names.len() < 2 {
        return names.contains(name);
    }
    let bare = |words: &str| {
        let words = words.to_lowercase();
        words
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    let folders = bare(&program.parent().unwrap_or(program).to_string_lossy());
    let by_folder = names.iter().filter(|n| folders.contains(&bare(n)));
    let by_folder = by_folder.max_by_key(|n| n.len());
    by_folder == Some(&name)
}

/// Whether one is in a folder, or is it, however the two are written.
pub fn is_in(path: &Path, folder: &Path) -> bool {
    Path::new(&known_by(path)).starts_with(known_by(folder))
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// With what the names between two `%` stand for. None when one is not known. It is all done in one go: what is filled in may have
/// such a sign itself. What comes after a name may belong to it, and is taken away then.
fn filled(words: &str, stands_for: &dyn Fn(&str, &mut &str) -> Option<String>) -> Option<String> {
    let (mut filled, mut rest) = (String::new(), words);
    while let Some((before, after)) = rest.split_once('%') {
        let (name, after) = after.split_once('%')?;
        rest = after;
        filled += before;
        filled += &stands_for(name, &mut rest)?;
    }
    Some(filled + rest)
}

/// A file with a picture that a list names, when it is on the drive where the games are. A list comes with games from anywhere, and
/// to look for a file on another computer already tells that one who is looking; a letter may stand for one as well.
fn near(image: &str, folder: &Path) -> Option<PathBuf> {
    let image = tidy(&folder.join(image));
    let on = |path: &Path| match path.components().next()? {
        Component::Prefix(on) => Some(known_by(Path::new(on.as_os_str())).replace('/', "\\")),
        _ => None,
    };
    (on(&image)? == on(folder)?).then_some(image)
}

/// A file as text. ES-DE's have been through many hands: what is no text in it is not worth the whole file.
fn read(path: &Path) -> Option<String> {
    let about = fs::metadata(path).ok()?;
    let all = (about.len() <= LARGEST).then(|| fs::read(path).ok())??;
    let mut text = String::from_utf8_lossy(&all).into_owned();
    text.retain(|c| matches!(c, '\n' | '\r' | '\t') || !c.is_control());
    Some(text.trim_start_matches('\u{feff}').into())
}

/// One of ES-DE's settings. Only its line is looked at: there may be a password in another.
fn setting(settings: &str, name: &str) -> Option<String> {
    let begins = format!("name=\"{name}\" value=\"");
    let (_, rest) = settings.split_once(&begins)?;
    let (value, _) = rest.split_once('"')?;
    let value = value.replace("&apos;", "'").replace("&amp;", "&");
    (!value.is_empty()).then_some(value)
}

fn child<'a>(of: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    let one = of.children().find(|c| c.has_tag_name(name))?;
    one.text().map(str::trim).filter(|t| !t.is_empty())
}

fn systems(file: &str) -> Vec<System> {
    let Ok(file) = roxmltree::Document::parse(file) else {
        return Vec::new();
    };
    let all = file.descendants().filter(|n| n.has_tag_name("system"));
    let read = |n: roxmltree::Node| {
        let name = child(n, "name")?;
        let kinds = child(n, "extension")?.split_whitespace();
        let kinds: BTreeSet<_> = kinds
            .map(|k| k.trim_start_matches('.').to_lowercase())
            .collect();
        let commands = n.children().filter(|c| c.has_tag_name("command"));
        Some(System {
            name: name.into(),
            full: child(n, "fullname").unwrap_or(name).into(),
            path: child(n, "path")?.into(),
            kinds: kinds.into_iter().filter(|k| !k.is_empty()).collect(),
            commands: commands
                .filter_map(|c| {
                    let label = c.attribute("label").unwrap_or_default();
                    Some((label.into(), c.text()?.trim().into()))
                })
                .collect(),
        })
    };
    all.filter_map(read).collect()
}

/// Paths are the same whichever way their letters and lines are.
pub fn known_by(path: &Path) -> String {
    tidy(path).to_string_lossy().to_lowercase()
}

/// Without the steps back in it, and with the lines of Windows.
fn tidy(path: &Path) -> PathBuf {
    let mut tidy = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(tidy.pop()),
            part => tidy.push(part),
        }
    }
    tidy
}

fn list(file: &str, folder: &Path) -> List {
    // It has two things side by side, which is more than one file of this kind may have.
    let body = match file.trim_start().strip_prefix("<?") {
        Some(rest) => rest.split_once("?>").map_or("", |(_, body)| body),
        None => file,
    };
    let whole = format!("<all>{body}</all>");
    let Ok(file) = roxmltree::Document::parse(&whole) else {
        return List::default();
    };
    let mut list = List::default();
    for one in file.descendants() {
        if one.has_tag_name("alternativeEmulator") {
            list.with = child(one, "label").map(Into::into);
        }
        let Some(path) = child(one, "path").filter(|_| one.has_tag_name("game")) else {
            continue;
        };
        let game = Listed {
            name: child(one, "name").unwrap_or_default().into(),
            hidden: child(one, "hidden") == Some("true"),
            with: child(one, "altemulator").map(Into::into),
            image: child(one, "image").and_then(|i| near(i, folder)),
        };
        list.games.insert(known_by(&folder.join(path)), game);
    }
    list
}

/// What a file is called at its end, in small letters.
pub fn kind(path: &Path) -> String {
    let kind = path.extension().unwrap_or_default();
    kind.to_string_lossy().to_lowercase()
}

/// The games in a console's folder, without the files that others are made of.
fn look_in(folder: &Path, kinds: &[String]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    look(folder, kinds, 0, &mut found);
    // The discs of a game may be in a folder of their own.
    let parts = parts(&found);
    found.retain(|g| !parts.contains(&known_by(g)));
    found.truncate(MANY);
    found
}

/// What is called like a game in a folder. A folder may be one as well, when it is called like one.
pub fn look(place: &Path, kinds: &[String], deep: usize, found: &mut Vec<PathBuf>) {
    if place.join("noload.txt").exists() {
        return;
    }
    let Ok(inside) = fs::read_dir(place) else {
        return;
    };
    let (mut games, mut folders) = (Vec::new(), Vec::new());
    for one in inside.flatten() {
        let path = one.path();
        if kinds.contains(&kind(&path)) {
            games.push(path);
        } else if one.file_type().is_ok_and(|t| !t.is_file()) && path.is_dir() {
            folders.push(path);
        }
    }
    games.sort();
    let room = FILES.saturating_sub(found.len());
    found.extend(games.into_iter().take(room));
    folders.sort();
    for folder in folders.iter().filter(|_| deep < DEEP) {
        look(folder, kinds, deep + 1, found);
    }
}

/// What others of the files are made of: a disc is a sheet and what the sheet names, and a game of several discs is a list of them.
fn parts(games: &[PathBuf]) -> BTreeSet<String> {
    let mut parts = BTreeSet::new();
    let mut copies = BTreeSet::new();
    let bare = |path: &Path| known_by(&path.with_extension(""));
    // What a sheet names may be anything, and only what is there counts.
    let all: BTreeSet<_> = games.iter().map(|g| known_by(g)).collect();
    for sheet in games {
        let kind = kind(sheet);
        if matches!(kind.as_str(), "ccd" | "mds") {
            // These name nothing: what belongs to them is called the same.
            copies.insert(bare(sheet));
        }
        let own = known_by(sheet);
        let named = names(sheet).into_iter().map(|p| known_by(&p));
        parts.extend(named.filter(|n| *n != own && all.contains(n)));
    }
    let same = games
        .iter()
        .filter(|g| OF_COPY.contains(&kind(g).as_str()) && copies.contains(&bare(g)));
    parts.extend(same.map(|g| known_by(g)));
    parts
}

/// What belongs to a copy of a disc, beside the file that says how it was made.
const OF_COPY: [&str; 6] = ["img", "sub", "cue", "bin", "iso", "mdf"];

/// The files that a sheet names, whether they are there or not.
fn names(sheet: &Path) -> Vec<PathBuf> {
    let kind = kind(sheet);
    if !matches!(kind.as_str(), "cue" | "gdi" | "m3u" | "toc") {
        return Vec::new();
    }
    let small = fs::metadata(sheet).is_ok_and(|a| a.is_file() && a.len() < 1 << 16);
    let text = small.then(|| read(sheet)).flatten().unwrap_or_default();
    let beside = sheet.parent().unwrap_or(Path::new(""));
    let named = text.lines().filter_map(|line| named(&kind, line.trim()));
    named.map(|name| tidy(&beside.join(name))).collect()
}

/// The files that belong to one, and are there.
pub fn made_of(sheet: &Path) -> Vec<PathBuf> {
    let mut parts = names(sheet);
    if matches!(kind(sheet).as_str(), "ccd" | "mds") {
        parts.extend(OF_COPY.map(|kind| sheet.with_extension(kind)));
    }
    let own = known_by(sheet);
    parts.retain(|p| known_by(p) != own && p.is_file());
    parts
}

/// The file that a line of a sheet names, by the kind of the sheet.
fn named(kind: &str, line: &str) -> Option<String> {
    if kind == "m3u" {
        // A name for the disc may follow.
        let name = line.split('|').next()?.trim();
        return (!name.is_empty() && !name.starts_with('#')).then(|| name.into());
    }
    let words = words(line);
    let name = match kind {
        // Its number, where it begins, what it is and how long its parts are; then the name, and one number more.
        "gdi" => words.get(4..words.len().checked_sub(1)?)?,
        "cue" if words.first()?.eq_ignore_ascii_case("FILE") => {
            words.get(1..words.len().checked_sub(1)?)?
        }
        "toc" if matches!(words.first()?.as_str(), "FILE" | "AUDIOFILE" | "DATAFILE") => {
            words.get(1..2)?
        }
        _ => return None,
    };
    // One with spaces in it may stand there without marks.
    (!name.is_empty()).then(|| name.join(" "))
}

struct PictureFolder {
    path: PathBuf,
    // Checked only if a game needs this folder.
    missing: Option<bool>,
}

fn picture_folders(media: &Path, games: usize) -> [PictureFolder; PICTURES.len()] {
    PICTURES.map(|name| PictureFolder {
        path: media.join(name),
        // With just one game there is no later search to save a folder check for.
        missing: (games == 1).then_some(false),
    })
}

// A folder may allow access to individual files even if we cannot inspect the folder itself.
fn missing(path: &Path) -> bool {
    matches!(path.try_exists(), Ok(false))
}

fn art(folders: &mut [PictureFolder], path: &Path, source: &Path) -> Option<PathBuf> {
    let within = path.strip_prefix(source).unwrap_or(path);
    let stem = if path.is_dir() {
        within.to_path_buf()
    } else {
        within.with_extension("")
    };
    // An absolute path or a step back need not stay under the folder when joined.
    let inside = stem.components().all(|c| matches!(c, Component::Normal(_)));
    folders.iter_mut().find_map(|folder| {
        if inside && *folder.missing.get_or_insert_with(|| missing(&folder.path)) {
            return None;
        }
        let place = folder.path.join(&stem);
        // Not `with_extension`: there may be a point in the name.
        let with = |kind: &str| {
            let mut name = place.clone().into_os_string();
            name.push(kind);
            PathBuf::from(name)
        };
        [".png", ".jpg", ".jpeg"]
            .into_iter()
            .map(with)
            .find(|p| p.is_file())
    })
}

/// ES-DE may have added a folder during the scan. Retry in the original order, even for
/// games with a lower-priority picture or one from the list.
fn recheck_art(pictures: &mut [PictureFolder], sources: &[&Path], games: &mut [Game]) {
    if !pictures
        .iter()
        .any(|p| p.missing == Some(true) && !missing(&p.path))
    {
        return;
    }
    for p in pictures.iter_mut() {
        p.missing = Some(false);
    }
    for (game, folder) in games.iter_mut().zip(sources) {
        if let Some(picture) = art(pictures, &game.path, folder) {
            game.away.art = Some(picture);
        }
    }
}

/// Where EmuDeck or ES-DE has the games: the person may have told ES-DE another folder than EmuDeck's.
pub fn roms(setup: &Setup) -> Option<PathBuf> {
    Desk::of(setup).games.map(|g| tidy(&g))
}

/// The folder that has one for every console, when there is any.
pub fn home(setup: &Setup) -> Option<PathBuf> {
    Desk::of(setup).home.map(|h| tidy(&h))
}

/// A console's folder for games, whether it is there yet or not.
pub struct Home {
    /// By ES-DE's short name.
    pub system: String,
    pub folder: PathBuf,
    pub kinds: Vec<String>,
}

/// Where games are to go. For whoever has no folder for them it is the one that is made then.
pub fn homes(setup: &Setup) -> Vec<Home> {
    let desk = Desk::of(setup);
    let Some(games) = desk.home.clone().or_else(|| setup.made.clone()) else {
        return Vec::new();
    };
    let home = |system: System| Home {
        folder: system.within(&games),
        system: system.name,
        kinds: system.kinds,
    };
    desk.systems().into_iter().map(home).collect()
}

/// All folders that games of other consoles are read from.
pub fn all_homes(setup: &Setup) -> Vec<Home> {
    let desk = Desk::of(setup);
    let homes = |system: System| {
        let folders = desk.folders(&system, &setup.own).into_iter();
        let home = move |folder| Home {
            folder,
            system: system.name.clone(),
            kinds: system.kinds.clone(),
        };
        folders.map(home).collect::<Vec<_>>()
    };
    desk.systems().into_iter().flat_map(homes).collect()
}

/// Where these emulators are on this computer, by what ES-DE's lists call them.
pub fn emulators<const N: usize>(setup: &Setup, names: [&str; N]) -> [Option<PathBuf>; N] {
    let desk = Desk::of(setup);
    names.map(|name| desk.emulator(name))
}

/// Whether there is an emulator for a game, which may not be in its place yet.
pub fn can_play(setup: &Setup, system: &str, rom: &Path) -> bool {
    let desk = Desk::of(setup);
    let system = desk.systems().into_iter().find(|s| s.name == system);
    system.is_some_and(|s| choose(&desk, &s, rom).is_some())
}

/// The emulator that this program is, when the game can be played with it.
pub fn shown(setup: &Setup, system: &str, rom: &Path, program: &Path) -> Option<Shown> {
    let mut desk = Desk::of(setup);
    let system = desk.systems().into_iter().find(|s| s.name == system)?;
    let rules = desk.rules("emulator");
    let known = named_so(&rules, program);
    let of = |(_, command): &(String, String)| {
        let (_, rest) = command.split_once("%EMULATOR_")?;
        Some(rest.split_once('%')?.0.to_string())
    };
    let mut names: Vec<_> = system.commands.iter().filter_map(of).collect();
    names.retain(|n| known.contains(n.as_str()));
    // The person means this one for this game, whatever its folder is called.
    names.sort_by_key(|n| !is_its(&rules, n, program));
    names.into_iter().find_map(|name| {
        let shown = Shown {
            name,
            program: program.into(),
        };
        desk.shown = vec![shown.clone()];
        let own = |c: &&(String, String)| of(c).as_ref() == Some(&shown.name);
        let mut commands = system.commands.iter().filter(own);
        let plays = |c: &(String, String)| match plan(&desk, &c.1, rom) {
            Some(Start::Run { program: p, .. }) => p == program,
            _ => false,
        };
        commands.any(plays).then_some(shown)
    })
}

/// What was found of large games that may be one: by what tells the two, whether they are.
pub type Copies = BTreeMap<String, bool>;

/// Two that have the same place in two folders.
enum Alike {
    /// A disc with all of its files is the same in both.
    Copies,
    Not,
    /// It takes long to see. What tells the two as they are now, and their files.
    Maybe(String, [Vec<PathBuf>; 2]),
}

/// A game with all of its files. None when there are too many, or when one cannot be asked for.
fn whole(path: &Path) -> Option<Vec<PathBuf>> {
    let mut all = vec![path.to_path_buf()];
    let mut at = 0;
    while let Some(path) = all.get(at).cloned() {
        let more = match path.is_dir() {
            true => {
                let inside: io::Result<Vec<_>> = fs::read_dir(&path).ok()?.collect();
                let mut inside: Vec<_> = inside.ok()?.iter().map(|e| e.path()).collect();
                inside.sort();
                inside
            }
            false => made_of(&path),
        };
        for path in more {
            if !all.contains(&path) {
                all.push(path);
            }
        }
        if all.len() > PARTS {
            return None;
        }
        at += 1;
    }
    Some(all)
}

/// Only what was read to its end is taken for a copy: one that is there twice does less harm than one that is not to be seen.
/// `used` is given what it was told by.
fn alike(one: &Path, other: &Path, copies: &Copies, used: &mut BTreeSet<String>) -> Alike {
    let long = |p: &PathBuf| {
        let about = fs::metadata(p).ok()?;
        Some(if about.is_dir() { 0 } else { about.len() })
    };
    let (Some(one), Some(other)) = (whole(one), whole(other)) else {
        return Alike::Not;
    };
    if one.len() != other.len() {
        return Alike::Not;
    }
    let mut all = 0;
    for (one, other) in one.iter().zip(&other) {
        let (Some(a), Some(b)) = (long(one), long(other)) else {
            return Alike::Not;
        };
        if a != b || called(one) != called(other) {
            return Alike::Not;
        }
        all += a;
    }
    if all <= READ {
        return match is_same(&one, &other, &|| true) {
            Ok(true) => Alike::Copies,
            _ => Alike::Not,
        };
    }
    let tells = |path: &PathBuf| match path.is_dir() {
        true => Some(known_by(path)),
        false => Some(format!("{}\n{}", known_by(path), win::mark(path).ok()?)),
    };
    let tells: Option<Vec<_>> = one.iter().chain(&other).map(tells).collect();
    let Some(tells) = tells.map(|t| id(&t.join("\n"))) else {
        return Alike::Not;
    };
    used.insert(tells.clone());
    match copies.get(&tells) {
        Some(true) => Alike::Copies,
        Some(false) => Alike::Not,
        None => Alike::Maybe(tells, [one, other]),
    }
}

/// Whether the files of two games have the same in them. An error when one cannot be read, or when it is not wanted any more.
fn is_same(one: &[PathBuf], other: &[PathBuf], goes: &dyn Fn() -> bool) -> io::Result<bool> {
    let open = |path| fs::File::open(path).map(|f| BufReader::with_capacity(1 << 20, f));
    for (one, other) in one.iter().zip(other) {
        if one.is_dir() || other.is_dir() {
            if one.is_dir() && other.is_dir() {
                continue;
            }
            return Ok(false);
        }
        let (mut one, mut other) = (open(one)?, open(other)?);
        loop {
            if !goes() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let (a, b) = (one.fill_buf()?, other.fill_buf()?);
            let long = a.len().min(b.len());
            if a[..long] != b[..long] || a.is_empty() != b.is_empty() {
                return Ok(false);
            }
            if long == 0 {
                break;
            }
            one.consume(long);
            other.consume(long);
        }
    }
    Ok(true)
}

/// Reads the large games that may be one, as long as it `goes`, and writes down what was found. Whether some are. Those on the
/// network are not read: that would take it up for long.
pub fn read_copies(setup: &Setup, folder: &Folder, goes: &dyn Fn() -> bool) -> bool {
    let (mut found, mut tried) = (false, BTreeSet::new());
    loop {
        let (_, seen) = all(setup, true, &folder.copies());
        let is_near = |files: &Vec<PathBuf>| files.iter().all(|f| !win::is_far(f));
        let maybe = seen.maybe.into_iter();
        let maybe: Vec<_> = maybe
            .filter(|(tells, files)| files.iter().all(is_near) && tried.insert(tells.clone()))
            .collect();
        if maybe.is_empty() {
            // What was found of files that are not there any more, or are others now, is of no use.
            let _ = folder.keep_copies(&seen.used);
            return found;
        }
        for (tells, [one, other]) in maybe {
            let same = is_same(&one, &other, goes);
            if !goes() {
                return found;
            }
            // One that another program has just now is looked at the next time.
            let Ok(same) = same else { continue };
            found |= folder.put_copies(tells, same).is_ok() && same;
        }
    }
}

/// All games in those folders that are not played in the panel. `near`: without those on the network.
pub fn games(setup: &Setup, near: bool, copies: &Copies) -> Vec<Game> {
    all(setup, near, copies).0
}

fn all(setup: &Setup, near: bool, copies: &Copies) -> (Vec<Game>, Seen) {
    let desk = Desk::of(setup);
    let mut all: Vec<Game> = Vec::new();
    let mut seen = Seen::default();
    for mut system in desk.systems() {
        if OWN.contains(&system.name.as_str()) {
            system.kinds.retain(|k| k == OTHERS);
        }
        let folders = desk.folders(&system, &setup.own);
        let first = all.len();
        let mut sources = Vec::new();
        for folder in folders.iter().filter(|f| !(near && win::is_far(f))) {
            add(&desk, &system, folder, copies, &mut all, &mut seen);
            // The picture folders are shared, but each game is named relative to its own source.
            sources.resize(all.len() - first, folder.as_path());
        }
        let games = &mut all[first..];
        if games.is_empty() {
            continue;
        }
        let mut pictures = desk
            .is_there
            .then(|| picture_folders(&desk.media.join(&system.name), games.len()));
        for (game, folder) in games.iter_mut().zip(&sources) {
            let listed = game.away.art.take();
            game.away.art = pictures
                .as_mut()
                .and_then(|p| art(p, &game.path, folder))
                .or_else(|| listed.filter(|i| i.is_file()));
        }
        if let Some(mut pictures) = pictures {
            recheck_art(&mut pictures, &sources, games);
        }
    }
    (all, seen)
}

fn id(of: &str) -> String {
    let id = Sha256::digest(of.as_bytes());
    id.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

#[derive(Default)]
struct Seen {
    files: BTreeSet<String>,
    /// By what they are called in their folder. Two that are called the same may be two games.
    games: BTreeMap<String, Vec<PathBuf>>,
    /// Those of which it is not known yet whether they are copies.
    maybe: Vec<(String, [Vec<PathBuf>; 2])>,
    /// What those that were asked for, and are known, are told by, and these.
    used: BTreeSet<String>,
}

/// The games of one console that are in this folder. Each is there once, wherever it is as well.
fn add(
    desk: &Desk,
    system: &System,
    folder: &Path,
    copies: &Copies,
    all: &mut Vec<Game>,
    seen: &mut Seen,
) {
    let found = look_in(folder, &system.kinds);
    if found.is_empty() {
        return;
    }
    let mut list = desk.list(system, folder);
    let main = desk.also.as_ref().or(desk.games.as_ref());
    let is_main = main.is_some_and(|m| known_by(&system.within(m)) == known_by(folder));
    for path in found {
        let by = known_by(&path);
        // Two consoles may be in one folder.
        if all.len() >= MANY || !seen.files.insert(by.clone()) {
            continue;
        }
        let listed = list.games.remove(&by).unwrap_or_default();
        if listed.hidden {
            continue;
        }
        let within = path.strip_prefix(folder).unwrap_or(&path);
        let named = format!(
            "{}\n{}",
            system.name,
            within.to_string_lossy().to_lowercase()
        );
        let same = seen.games.entry(named.clone()).or_default();
        // A copy in another folder is the same game.
        let (maybe, used) = (&mut seen.maybe, &mut seen.used);
        let mut is_copy = |other: &PathBuf| match alike(other, &path, copies, used) {
            Alike::Copies => true,
            Alike::Not => false,
            Alike::Maybe(tells, files) => {
                maybe.push((tells, files));
                false
            }
        };
        if same.iter().any(&mut is_copy) {
            continue;
        }
        // One in the person's own folders is known by its whole place: whatever else is there or goes, it stays the same one.
        let id = match is_main {
            true => id(&named),
            false => id(&format!("{named}\n{by}")),
        };
        same.push(path.clone());
        all.push(Game {
            id,
            name: match listed.name.is_empty() {
                true => find::name(&path),
                false => listed.name,
            },
            away: Away {
                system: system.name.clone(),
                console: system.full.clone(),
                art: listed.image,
            },
            path,
        });
    }
}

/// ES-DE itself, when it is on this computer: EmuDeck's, or one that was installed without it.
pub fn program(deck: Option<&EmuDeck>) -> Option<PathBuf> {
    let theirs = deck.map(|d| d.own.join(THEIRS));
    let alone = std::env::var_os("ProgramFiles").map(|p| Path::new(&p).join("ES-DE"));
    let all = theirs.into_iter().chain(alone);
    all.map(|f| f.join("ES-DE.exe")).find(|p| p.is_file())
}

/// Where this ES-DE has what it writes.
fn data(program: &Path) -> Option<PathBuf> {
    let own = program.parent()?;
    // With nothing in it, it is for the folder that it is in, or else for the one that it names from there.
    let named = fs::read_to_string(own.join("portable.txt")).ok();
    let named = named.map(|n| match n.lines().next().unwrap_or_default() {
        "" => own.into(),
        name => PathBuf::from(format!("{}/{name}", own.display())),
    });
    let home = match named.filter(|home| home.is_dir()) {
        Some(home) => home,
        None => std::env::var_os("USERPROFILE")?.into(),
    };
    Some(home.join("ES-DE"))
}

/// A picture of this ES-DE as it looks with the theme that the person chose: those who made the themes have one of each in the
/// list that ES-DE gets them from. None when it never got that.
pub fn theme(program: &Path) -> Option<PathBuf> {
    let data = data(program)?;
    let settings = read(&data.join("settings/es_settings.xml"))?;
    let set = |name| setting(&settings, name).unwrap_or_default();
    let all = data.join("themes/themes-list");
    let list = read(&all.join("themes.json"))?;
    let images = pictured(&list, &set("Theme"), &set("ThemeColorScheme"));
    // It is one of that list, and no other computer is asked for it.
    let inside = |image: &String| {
        let mut parts = Path::new(image).components();
        parts.all(|c| matches!(c, Component::Normal(_)))
    };
    let images = images.into_iter().filter(inside).map(|i| all.join(i));
    images.into_iter().find(|i| i.is_file())
}

/// The theme's pictures, the best first: with all consoles, and in the person's colours.
fn pictured(list: &str, theme: &str, colours: &str) -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct List {
        themes: Vec<Theme>,
    }
    #[derive(serde::Deserialize)]
    #[serde(default)]
    #[derive(Default)]
    struct Theme {
        reponame: String,
        screenshots: Vec<Shot>,
    }
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct Shot {
        image: String,
        caption: String,
    }
    let list = serde_json::from_str(list).map_or_else(|_| Vec::new(), |l: List| l.themes);
    let theme = list.into_iter().find(|t| t.reponame == theme);
    let mut shots = theme.unwrap_or_default().screenshots;
    let colours = colours.to_lowercase();
    let colours = colours.split('-').next().filter(|c| !c.is_empty());
    let worse = |shot: &Shot| {
        let says = shot.caption.to_lowercase();
        let has = |word: &str| {
            says.split(|c: char| !c.is_alphanumeric())
                .any(|w| w == word)
        };
        (!has("system"), !colours.is_some_and(has))
    };
    shots.sort_by_key(worse);
    shots.into_iter().map(|s| s.image).collect()
}

/// What is to be done for a game to be played.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Start {
    /// It opens by itself.
    Open(PathBuf),
    Run {
        program: PathBuf,
        with: Vec<String>,
        folder: PathBuf,
    },
}

/// The file that is a path's: in a place that is a folder and called like a game there may be one that is called the same.
fn file(path: &Path) -> PathBuf {
    let inside = path.file_name().map(|name| path.join(name));
    inside
        .filter(|i| i.is_file())
        .unwrap_or_else(|| path.into())
}

/// A path with a star in its last part, as `pcsx2-qt*.exe`: the first that there is.
fn one(path: &Path) -> Option<PathBuf> {
    let name = called(path);
    if !name.contains('*') {
        return path.is_file().then(|| path.into());
    }
    let fits = |p: &PathBuf| fits(&called(p), &name) && p.is_file();
    let all = fs::read_dir(path.parent()?).ok()?;
    let mut all: Vec<_> = all.flatten().map(|e| e.path()).filter(fits).collect();
    all.sort();
    all.into_iter().next()
}

/// The words of a command. What stands between two marks is one, whatever is in it.
fn words(command: &str) -> Vec<String> {
    let (mut words, mut word, mut marked, mut any) = (Vec::new(), String::new(), false, false);
    for c in command.chars() {
        match c {
            '"' => (marked, any) = (!marked, true),
            c if c.is_whitespace() && !marked => {
                if any {
                    words.push(std::mem::take(&mut word));
                }
                any = false;
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    words
}

/// What a command of ES-DE's does with a game. None when its emulator is not on this computer, or when it wants something that
/// is not known here.
fn plan(desk: &Desk, command: &str, rom: &Path) -> Option<Start> {
    let rom = file(rom);
    let own = rom.parent()?;
    let mut words = words(command).into_iter().peekable();
    let mut from = None;
    while let Some(word) = words.peek() {
        if let Some(place) = word.strip_prefix("%STARTDIR%=") {
            from = Some(place.to_string());
        } else if !matches!(
            word.as_str(),
            "%HIDEWINDOW%" | "%ESCAPESPECIALS%" | "%RUNINBACKGROUND%"
        ) {
            break;
        }
        words.next();
    }
    let emulator = words.next()?;
    let emulator = emulator.strip_prefix("%EMULATOR_")?.strip_suffix('%')?;
    let is_link = LINKS.contains(&kind(&rom).as_str());
    if emulator == "OS-SHELL" {
        // As if it were clicked. Whatever else would be opened by some other program.
        return (is_link && words.eq(["/C", "%ROM%"])).then_some(Start::Open(rom));
    }
    if is_link {
        return None;
    }
    let program = desk.emulator(emulator)?;
    let home = program.parent()?;
    let stem = text(Path::new(rom.file_stem()?));
    let fill = |word: &str| {
        filled(word, &|name, rest| match name {
            "ROM" | "ROMRAW" => Some(text(&rom)),
            "BASENAME" => Some(stem.clone()),
            "FILENAME" => Some(text(Path::new(rom.file_name()?))),
            "GAMEDIR" | "GAMEDIRRAW" => Some(text(own)),
            "EMUDIR" | "EMUPATH" => Some(text(home)),
            name => match name.strip_prefix("CORE_") {
                // A part of RetroArch, which may not have been downloaded.
                Some(name) => Some(text(&desk.core(name, std::mem::take(rest), &program)?)),
                None => desk.place(name),
            },
        })
    };
    let mut with = Vec::new();
    for word in words {
        if let Some(name) = word.strip_prefix("%INJECT%=") {
            // More words, from a file that may be beside the game.
            let more = fs::metadata(own.join(fill(name)?))
                .ok()
                .filter(|a| a.len() <= 4096);
            let more = more.and_then(|_| read(&own.join(fill(name)?)));
            with.extend(self::words(&more.unwrap_or_default()));
            continue;
        }
        with.push(fill(&word)?);
    }
    let folder = from.map_or_else(|| Some(text(home)), |f| fill(&f))?;
    Some(Start::Run {
        folder: folder.into(),
        program,
        with,
    })
}

/// EmuDeck's own way to start a program, by which the saves come from the person's cloud and go there again.
fn script(deck: &EmuDeck, program: &Path) -> Option<PathBuf> {
    let home = deck.own.parent()?.to_string_lossy();
    let all = fs::read_dir(deck.tools.as_ref()?.join("launchers")).ok()?;
    let scripts = all.flatten().map(|e| e.path());
    let mut scripts = scripts.filter(|p| kind(p) == "ps1");
    scripts.find(|path| {
        let text = read(path).unwrap_or_default();
        let starts = text.lines().find_map(|line| {
            let (name, value) = line.trim().split_once('=')?;
            let ours = name.trim().eq_ignore_ascii_case("$emulatorFile");
            ours.then(|| value.trim().trim_matches(['"', '\'']))
        });
        starts.is_some_and(|s| {
            let s = s.replace("$env:APPDATA", &home);
            known_by(Path::new(&s)) == known_by(program)
        })
    })
}

/// How the game of a console is started here: as the person chose in ES-DE, or else with the first emulator that there is.
fn choose(desk: &Desk, system: &System, rom: &Path) -> Option<Start> {
    let folder = desk.folder(system);
    let list = folder.map_or_else(List::default, |f| desk.list(system, &f));
    let own = list.games.get(&known_by(rom)).and_then(|g| g.with.clone());
    let chosen = [own, list.with].into_iter().flatten();
    let chosen = chosen.flat_map(|label| system.commands.iter().filter(move |c| c.0 == label));
    chosen
        .chain(&system.commands)
        .find_map(|(_, command)| plan(desk, command, rom))
}

/// Why a game was not started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// There is nothing on this computer that plays it.
    NoEmulator,
    /// What to say to the person.
    Words(Text),
}

impl From<Text> for Trouble {
    fn from(words: Text) -> Trouble {
        Trouble::Words(words)
    }
}

/// What starts a game in its emulator.
pub fn ready(setup: &Setup, system: &str, rom: &Path) -> Result<Command, Trouble> {
    let desk = Desk::of(setup);
    if !rom.exists() {
        return Err(Text::new(
            "找不到这个游戏的文件，它可能被移走了",
            "Couldn’t find this game’s file. It may have been moved",
        )
        .into());
    }
    let system = desk.systems().into_iter().find(|s| s.name == system);
    let system = system.ok_or(Text::new(
        "现在认不出这台主机了，请重新打开复古游戏",
        "This console isn’t recognized anymore. Close Retro Games and open it again",
    ))?;
    let start = choose(&desk, &system, rom).ok_or(Trouble::NoEmulator)?;
    Ok(command(setup.deck.as_ref(), start))
}

pub fn start(setup: &Setup, system: &str, rom: &Path) -> Result<(), Trouble> {
    let mut command = ready(setup, system, rom)?;
    let done = outlive(&mut command, NO_WINDOW).spawn();
    done.map(drop)
        .map_err(|_| Text::new("没能打开模拟器", "Couldn’t open the emulator").into())
}

/// No black window for what has only words to say. A program with a window of its own has it all the same.
const NO_WINDOW: u32 = 0x0800_0000;

/// Opens a folder, or a page in the browser, as if it were clicked.
pub fn open(what: &str) -> bool {
    outlive(&mut click(what), NO_WINDOW).spawn().is_ok()
}

fn windows() -> PathBuf {
    std::env::var_os("SystemRoot").unwrap_or_default().into()
}

fn click(what: &str) -> Command {
    let mut command = Command::new(windows().join("explorer.exe"));
    // It takes what is after a comma for something else, but not between two marks.
    command.raw_arg(format!("\"{what}\""));
    command
}

fn command(deck: Option<&EmuDeck>, start: Start) -> Command {
    match start {
        Start::Open(path) => click(&text(&path)),
        Start::Run {
            program,
            with,
            folder,
        } => {
            let mut command = match deck.and_then(|d| script(d, &program)) {
                Some(script) => {
                    let shell = r"System32\WindowsPowerShell\v1.0\powershell.exe";
                    let mut command = Command::new(windows().join(shell));
                    // As EmuDeck's own links do; it is for this one script.
                    command.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]);
                    command.arg(script);
                    command
                }
                None => Command::new(&program),
            };
            command.args(with).current_dir(folder);
            command
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::kept::tests::Temporary;

    const SYSTEMS: &str = r#"<?xml version="1.0"?>
<systemList>
  <system><name>gba</name><fullname>Game Boy Advance</fullname><path>%ROMPATH%\gba</path>
    <extension>.gba .GBA .7z .7Z</extension><command label="A">%EMULATOR_ONE% %ROM%</command></system>
  <system><name>psp</name><fullname>Sony PlayStation Portable</fullname><path>%ROMPATH%\psp</path>
    <extension>.iso .ISO .cso .CSO</extension>
    <command label="Core">%EMULATOR_MANY% -L %CORE_MANY%\psp.dll %ROM%</command>
    <command label="One">%EMULATOR_ONE% %ROM%</command>
    <command label="Two">%HIDEWINDOW% %STARTDIR%=%EMUDIR% %EMULATOR_TWO% -name "a b" -f=%BASENAME% %INJECT%=%BASENAME%.words %ROM%</command>
  </system>
  <system><name>psx</name><fullname>Sony PlayStation</fullname><path>%ROMPATH%\psx</path>
    <extension>.bin .cue .m3u</extension><command>%EMULATOR_GONE% %ROM%</command></system>
  <system><name>ps3</name><fullname>theirs</fullname><path>%ROMPATH%\ps3</path>
    <extension>.none</extension></system>
  <system><name>emulators</name><path>%ROMPATH%\emulators</path><extension>.iso</extension></system>
</systemList>"#;
    const CUSTOM: &str = r#"<systemList>
  <system><name>ps3</name><fullname>Sony PlayStation 3</fullname><path>%ROMPATH%\ps3</path>
    <extension>.ps3 .lnk</extension>
    <command>%EMULATOR_ONE% %RPCS3_GAMEID%:x</command>
    <command>%EMULATOR_ONE% --no-gui %ROM%</command>
    <command>%HIDEWINDOW% %ESCAPESPECIALS% %EMULATOR_OS-SHELL% /C %ROM%</command></system>
</systemList>"#;
    const OWN_RULES: &str = r#"<?xml version="1.0"?><ruleList>
  <emulator name="ONE"><rule type="winregistryvalue"><entry>SOFTWARE\x</entry></rule>
    <rule type="staticpath"><entry>%ESPATH%\Emulators\one\one.exe</entry>
    <entry>%ESPATH%\..\Emulators\one\one.exe</entry></rule></emulator>
  <emulator name="TWO"><rule type="staticpath"><entry>%ESPATH%\..\Emulators\two\two-qt*.exe</entry></rule></emulator>
  <emulator name="MANY"><rule type="staticpath"><entry>%ESPATH%\..\Emulators\many\many.exe</entry></rule></emulator>
  <core name="MANY"><rule type="corepath"><entry>%EMUPATH%\cores</entry></rule></core>
  <emulator name="GONE"><rule type="staticpath"><entry>%ESPATH%\gone.exe</entry></rule></emulator>
</ruleList>"#;
    const LIST: &str = r#"<?xml version="1.0"?>
<alternativeEmulator><label>One</label></alternativeEmulator>
<gameList>
  <game><path>./Tower &amp; Sea.iso</path><name>Tower &amp; Sea: 塔</name></game>
  <game><path>./hidden.iso</path><hidden>true</hidden></game>
  <game><path>./more/second.cso</path><altemulator>Two</altemulator></game>
</gameList>"#;

    impl From<&EmuDeck> for Setup {
        fn from(deck: &EmuDeck) -> Setup {
            Setup {
                deck: Some(deck.clone()),
                ..Setup::default()
            }
        }
    }

    fn games(deck: &EmuDeck) -> Vec<Game> {
        super::games(&deck.into(), false, &Copies::new())
    }

    fn roms(deck: &EmuDeck) -> PathBuf {
        super::roms(&deck.into()).unwrap()
    }

    /// Whether the lists that are here have this emulator for a console, and know what it is called.
    pub fn plays(system: &str, emulator: &str) -> bool {
        let desk = Desk::of(&Setup::default());
        let systems = desk.systems();
        let system = systems.iter().find(|s| s.name == system).unwrap();
        let name = format!("%EMULATOR_{emulator}%");
        let mut commands = system.commands.iter();
        commands.any(|c| c.1.contains(&name)) && !desk.entries("emulator", emulator).is_empty()
    }

    /// Where it is on this computer.
    pub fn finds(emulator: &str) -> Option<PathBuf> {
        let setup = Setup {
            wide: true,
            ..Setup::default()
        };
        Desk::of(&setup).emulator(emulator)
    }

    /// An EmuDeck that has nothing yet, and no ES-DE.
    pub fn bare_deck(own: &Temporary) -> EmuDeck {
        EmuDeck {
            own: own.0.join("bare/EmuDeck"),
            games: own.0.join("roms"),
            tools: None,
            saves: None,
        }
    }

    /// An EmuDeck with ES-DE, a few games, and emulators that are none.
    pub fn deck(own: &Temporary) -> EmuDeck {
        let put = |path: &str, what: &[u8]| {
            let path = own.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, what).unwrap();
        };
        let games = own.0.join("roms");
        let settings = format!(
            "<?xml version=\"1.0\"?>\n<string name=\"ScraperPassword\" value=\"no\" />\n\
             <string name=\"MediaDirectory\" value=\"{}/media\" />\n\
             <string name=\"ROMDirectory\" value=\"\" />\n",
            own.0.display()
        );
        let home = "deck/EmuDeck/EmulationStation-DE";
        let there = format!("{home}/resources/systems/windows");
        put(&format!("{there}/es_systems.xml"), SYSTEMS.as_bytes());
        put(&format!("{there}/es_find_rules.xml"), OWN_RULES.as_bytes());
        put(
            &format!("{home}/ES-DE/custom_systems/es_systems.xml"),
            CUSTOM.as_bytes(),
        );
        put(
            &format!("{home}/ES-DE/settings/es_settings.xml"),
            settings.as_bytes(),
        );
        put(
            &format!("{home}/ES-DE/gamelists/psp/gamelist.xml"),
            LIST.as_bytes(),
        );
        for emulator in ["one/one.exe", "two/two-qtx64.exe", "many/many.exe"] {
            put(&format!("deck/EmuDeck/Emulators/{emulator}"), b"");
        }
        for game in [
            "gba/Mine.gba",
            "gba/Packed.7z",
            "psp/Tower & Sea.iso",
            "psp/hidden.iso",
            "psp/more/second.cso",
            "psp/more/second.txt",
            "psp/not/noload.txt",
            "psp/not/seen.iso",
            "psx/Disc (Track 1).bin",
            "psx/Disc (Track 2).bin",
            "psx/alone.bin",
            "ps3/Folder.ps3/file",
            "ps3/Link.lnk",
            "emulators/one.iso",
        ] {
            put(&format!("roms/{game}"), b"x");
        }
        let sheet = b"FILE \"Disc (Track 1).bin\" BINARY\nFILE \"disc (track 2).bin\" BINARY";
        put("roms/psx/Disc.cue", sheet);
        put("roms/psx/Disc.m3u", b"Disc.cue\n");
        let art = image::RgbImage::from_pixel(60, 100, image::Rgb([200, 40, 10]));
        for place in ["media/psp/covers", "media/psp/screenshots/more"] {
            fs::create_dir_all(own.0.join(place)).unwrap();
        }
        art.save(own.0.join("media/psp/covers/Tower & Sea.png"))
            .unwrap();
        art.save(own.0.join("media/psp/screenshots/more/second.jpg"))
            .unwrap();
        EmuDeck {
            own: own.0.join("deck/EmuDeck"),
            games,
            tools: Some(own.0.join("tools")),
            saves: Some(own.0.join("saves")),
        }
    }

    #[test]
    fn the_games_of_all_consoles_are_found_as_es_de_knows_them() {
        let own = Temporary::new();
        let deck = deck(&own);
        let games = games(&deck);
        let about: Vec<_> = games
            .iter()
            .map(|g| {
                (
                    g.away.system.as_str(),
                    g.name.as_str(),
                    g.away.art.is_some(),
                )
            })
            .collect();
        assert_eq!(
            about,
            [
                ("ps3", "Folder", false),
                ("ps3", "Link", false),
                ("gba", "Packed", false),
                ("psp", "Tower & Sea: 塔", true),
                ("psp", "second", true),
                ("psx", "Disc", false),
                ("psx", "alone", false),
            ]
        );
        assert_eq!(games[0].away.console, "Sony PlayStation 3");
        assert_eq!(games[5].path, deck.games.join("psx\\Disc.m3u"));
        let ids: BTreeSet<_> = games.iter().map(|g| &g.id).collect();
        assert_eq!(ids.len(), games.len());
    }

    /// With EmuDeck alone: the same folders by ES-DE's own lists, and its emulators where EmuDeck puts them.
    #[test]
    fn without_es_de_the_games_are_there_all_the_same() {
        let own = Temporary::new();
        let deck = deck(&own);
        let esde = deck.own.join("EmulationStation-DE");
        let of = |system: &str| {
            let games = games(&deck).into_iter();
            let games = games.filter(|g| g.away.system == system);
            games.map(|g| (g.name, g.away.console)).collect::<Vec<_>>()
        };
        let cpc = deck.games.join("amstradcpc");
        fs::create_dir_all(&cpc).unwrap();
        fs::write(cpc.join("All.tar"), b"x").unwrap();
        fs::write(cpc.join("One.tap"), b"x").unwrap();
        // What was hidden there, and called something else, and its covers.
        let lists = esde.join("ES-DE/gamelists/psp");
        fs::create_dir_all(&lists).unwrap();
        let hidden = "<gameList><game><path>./Tower &amp; Sea.iso</path><name>Old</name><hidden>true</hidden></game></gameList>";
        fs::write(lists.join("gamelist.xml"), hidden).unwrap();
        let covers = esde.join("ES-DE/downloaded_media/psp/covers");
        fs::create_dir_all(&covers).unwrap();
        fs::write(covers.join("Tower & Sea.png"), b"x").unwrap();
        for gone in [esde.join("resources"), esde.clone()] {
            fs::remove_dir_all(gone).unwrap();
            assert_eq!(of("amstradcpc").len(), 1);
            let away = games(&deck).into_iter().filter(|g| g.away.system == "psp");
            assert!(away.into_iter().all(|g| g.away.art.is_none()));
            assert_eq!(roms(&deck), deck.games);
            let psp = of("psp").into_iter().map(|g| g.0).collect::<BTreeSet<_>>();
            assert!(psp.contains("second") && psp.iter().any(|n| n.starts_with("Tower & Sea")));
            assert_eq!(of("psx")[0], ("Disc".into(), "Sony PlayStation".into()));
        }
        // It has none of the emulators yet.
        let sea = deck.games.join("psp/Tower & Sea.iso");
        let said = start(&(&deck).into(), "psp", &sea).unwrap_err();
        assert_eq!(said, Trouble::NoEmulator);
        for (system, game, emulator) in [
            ("psp", "Tower & Sea.iso", "PPSSPP/PPSSPPWindows64.exe"),
            ("switch", "One.nsp", "eden-windows-msvc/eden.exe"),
            ("xbox360", "One.iso", "xenia/xenia_canary.exe"),
            ("ps2", "One.chd", "PCSX2-Qt/pcsx2-qtx64.exe"),
        ] {
            let program = deck.own.join("Emulators").join(emulator);
            fs::create_dir_all(program.parent().unwrap()).unwrap();
            fs::write(&program, b"").unwrap();
            let rom = deck.games.join(system).join(game);
            fs::create_dir_all(rom.parent().unwrap()).unwrap();
            fs::write(&rom, b"x").unwrap();
            let Some(Start::Run { program: found, .. }) = starts(&deck, system, game) else {
                panic!("{system}")
            };
            assert_eq!(known_by(&found), known_by(&program));
        }
    }

    /// Without EmuDeck and ES-DE: the person's own folders, and an emulator from wherever it is.
    #[test]
    fn a_folder_of_ones_own_does_as_well() {
        let own = Temporary::new();
        let put = |path: &str| {
            let path = own.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"x").unwrap();
            path
        };
        let tower = put("mine/PSP/Tower.cso");
        for other in [
            "more/psp/Tower.cso",
            "more/psp/Another.cso",
            "apart/ps2/One.iso",
            "apart/psp/Not.cso",
            "mine/gba/Mine.gba",
            "mine/windows/setup.lnk",
            "mine/doom/setup.bat",
            "mine/What.iso",
        ] {
            put(other);
        }
        let mut setup = Setup {
            own: ["mine", "more", "apart/ps2"].map(|p| own.0.join(p)).into(),
            ..Setup::default()
        };
        let games = super::games(&setup, false, &Copies::new());
        let about = games
            .iter()
            .map(|g| (g.away.system.as_str(), g.name.as_str()));
        let about: BTreeSet<_> = about.collect();
        // A copy is the same game, and a folder of one console is not one for all.
        let all = [("ps2", "One"), ("psp", "Another"), ("psp", "Tower")];
        assert_eq!((games.len(), about), (3, all.into()));
        assert!(games.iter().any(|g| is_in(&g.path, &tower)));
        assert_eq!(super::roms(&setup), None);
        assert_eq!(home(&setup), Some(own.0.join("mine")));

        assert!(!can_play(&setup, "psp", &tower));
        assert_eq!(start(&setup, "psp", &tower), Err(Trouble::NoEmulator));
        // One that is not for it does not count, and one that is gone neither.
        let program = put("anywhere/PPSSPPWindows64.exe");
        let other = put("anywhere/pcsx2-qt.exe");
        assert_eq!(shown(&setup, "psp", &tower, &other), None);
        let gone = own.0.join("PPSSPPWindows64.exe");
        assert_eq!(shown(&setup, "psp", &tower, &gone), None);
        let one = own.0.join("apart/ps2/One.iso");
        let of = |name: &str, program: &Path| Shown {
            name: name.into(),
            program: program.into(),
        };
        setup.shown = vec![
            shown(&setup, "ps2", &one, &other).unwrap(),
            of("PPSSPP", &gone),
        ];
        assert_eq!(setup.shown[0], of("PCSX2", &other));
        assert!(!can_play(&setup, "psp", &tower));
        setup
            .shown
            .push(shown(&setup, "psp", &tower, &program).unwrap());
        let desk = Desk::of(&setup);
        let systems = desk.systems();
        let psp = systems.iter().find(|s| s.name == "psp").unwrap();
        let Some(Start::Run {
            program: found,
            with,
            ..
        }) = choose(&desk, psp, &tower)
        else {
            panic!()
        };
        assert_eq!((found, with), (program, vec![text(&tower)]));
        assert!(can_play(&setup, "ps2", &one));
    }

    #[test]
    fn two_games_of_one_name_are_both_there() {
        let own = Temporary::new();
        let put = |name: &str, all: &[u8]| {
            let path = own.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, all).unwrap();
            path
        };
        let mut large = vec![7; 3 << 20];
        put("one/psp/Disc.iso", &large);
        put("two/psp/Disc.iso", &large);
        large[131_072] = 8;
        put("three/psp/Disc.iso", &large);
        put("four/psp/Disc.iso", &large[1..]);
        put("five/psp/Disc.iso", &large);
        // Their sheets are the same, and what is on the discs is not.
        for (folder, bin) in [("one", "a"), ("two", "b"), ("three", "a")] {
            let sheet = b"FILE \"Race.bin\" BINARY";
            put(&format!("{folder}/psx/Race.cue"), sheet);
            put(&format!("{folder}/psx/Race.bin"), bin.as_bytes());
        }
        let all = ["one", "two", "three", "four", "five"];
        let setup = Setup {
            own: all.map(|f| own.0.join(f)).into(),
            ..Setup::default()
        };
        let games = super::games(&setup, false, &Copies::new());
        let of = |system: &str| -> Vec<_> {
            let of = games.iter().filter(|g| g.away.system == system);
            let folder = |g: &Game| {
                g.path
                    .parent()?
                    .parent()?
                    .file_name()?
                    .to_str()
                    .map(String::from)
            };
            of.map(|g| folder(g).unwrap()).collect()
        };
        assert_eq!(of("psp"), ["one", "three", "four"]);
        assert_eq!(of("psx"), ["one", "two"]);
        let ids: BTreeSet<_> = games.iter().map(|g| &g.id).collect();
        assert_eq!(ids.len(), 5);
        // Each stays the same one when another goes.
        let setup = Setup {
            own: vec![own.0.join("two"), own.0.join("three")],
            ..Setup::default()
        };
        let left = super::games(&setup, false, &Copies::new());
        let of = |games: &[Game], folder: &str| {
            let mut all = games.iter().filter(|g| is_in(&g.path, &own.0.join(folder)));
            all.find(|g| g.away.system == "psx" || folder == "three")
                .map(|g| g.id.clone())
        };
        for folder in ["two", "three"] {
            assert!(of(&left, folder).is_some());
            assert_eq!(of(&left, folder), of(&games, folder), "{folder}");
        }

        // One of many files is a copy only when all of them are the same.
        for (folder, last) in [("a", "1"), ("b", "1"), ("c", "2")] {
            for n in 0..120 {
                put(
                    &format!("{folder}/Game/{n:03}"),
                    if n == 119 { last } else { "x" }.as_bytes(),
                );
            }
        }
        let is = |one: &str, other: &str| {
            let of = |folder: &str| own.0.join(folder).join("Game");
            let is = alike(&of(one), &of(other), &Copies::new(), &mut BTreeSet::new());
            matches!(is, Alike::Copies)
        };
        assert!(is("a", "b") && !is("a", "c"));
    }

    /// They are both there until they were read, which is done once.
    #[test]
    fn large_copies_are_one_game_once_they_were_read() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0.join("own"));
        for (name, last) in [("one", 1), ("two", 1), ("three", 2)] {
            let path = own.0.join(name).join("psp/Disc.iso");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut all = vec![0; READ as usize + 9];
            *all.last_mut().unwrap() = last;
            fs::write(path, all).unwrap();
        }
        let setup = Setup {
            own: ["one", "two", "three"].map(|f| own.0.join(f)).into(),
            ..Setup::default()
        };
        let count = || super::games(&setup, false, &folder.copies()).len();
        assert_eq!(count(), 3);
        // It is given up when something else comes first, and nothing is taken for known.
        assert!(!read_copies(&setup, &folder, &|| false));
        assert_eq!((count(), folder.copies().len()), (3, 0));
        assert!(read_copies(&setup, &folder, &|| true));
        assert_eq!(count(), 2);
        assert!(!read_copies(&setup, &folder, &|| panic!()));
        let known = folder.copies();
        // Another one in its place is looked at again, also when it says that it is as old.
        let two = own.0.join("two/psp/Disc.iso");
        let at = fs::metadata(&two).unwrap().modified().unwrap();
        fs::write(&two, vec![3; READ as usize + 9]).unwrap();
        let file = fs::File::options().write(true).open(&two).unwrap();
        file.set_modified(at).unwrap();
        drop(file);
        assert_eq!(count(), 3);
        // What is known of the old one goes, and what is still so stays.
        assert!(!read_copies(&setup, &folder, &|| true));
        let now = folder.copies();
        assert_eq!((known.len(), now.len()), (2, 3));
        assert_eq!(now.keys().filter(|k| known.contains_key(*k)).count(), 1);
    }

    #[test]
    fn emulators_of_one_name_are_told_apart() {
        let desk = Desk::of(&Setup::default());
        let rules = desk.rules("emulator");
        for (path, name) in [
            ("C:/Dolphin-x64/Dolphin.exe", "DOLPHIN"),
            ("D:/PrimeHack/Dolphin.exe", "PRIMEHACK"),
            ("D:/PrimeHack/Dolphin-x64/Dolphin.exe", "PRIMEHACK"),
            ("D:/flycast/flycast.exe", "FLYCAST"),
            ("D:/flycast-dojo-6/flycast.exe", "FLYCAST-DOJO"),
        ] {
            let path = Path::new(path);
            let all: Vec<_> = named_so(&rules, path).into_iter().collect();
            let its: Vec<_> = all.iter().filter(|n| is_its(&rules, n, path)).collect();
            assert_eq!((all.len(), its), (2, vec![&name]), "{path:?}");
        }

        let other = Path::new("D:/x/Dolphin.exe");
        assert!(!["DOLPHIN", "PRIMEHACK"]
            .iter()
            .any(|n| is_its(&rules, n, other)));

        // The one that was shown for the one is not taken for the other, and the other may be shown as well.
        let own = Temporary::new();
        let program = own.0.join("PrimeHack/Dolphin.exe");
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, "").unwrap();
        let rom = own.0.join("One.rvz");
        fs::write(&rom, "").unwrap();
        let mut setup = Setup::default();
        let one = shown(&setup, "gc", &rom, &program).unwrap();
        setup.shown = vec![one.clone()];
        let desk = Desk::of(&setup);
        assert_eq!(desk.emulator(&one.name), Some(program));
        let other = ["DOLPHIN", "PRIMEHACK"]
            .into_iter()
            .find(|n| *n != one.name);
        assert_eq!(desk.emulator(other.unwrap()), None);
    }

    /// EmuDeck without its ES-DE, and one that was installed by itself: that is the one that opens, and its settings are read.
    #[test]
    fn the_es_de_that_is_there_says_where_the_games_are() {
        let own = Temporary::new();
        let deck = bare_deck(&own);
        let put = |name: &str, text: &str| {
            let path = own.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        put("roms/psp/Theirs.cso", "x");
        put("other/psp/Mine.cso", "y");
        put("me/ES-DE/es.log", "");
        put("program/resources/systems/windows/es_systems.xml", LISTS);
        let setup = Setup {
            alone: Some(setup::Alone {
                program: own.0.join("program"),
                data: own.0.join("me/ES-DE"),
            }),
            ..(&deck).into()
        };
        let names = |setup: &Setup| -> Vec<_> {
            let games = super::games(setup, false, &Copies::new()).into_iter();
            games.map(|g| g.name).collect()
        };
        // It was not told of a folder, and has none of its own.
        assert_eq!(super::roms(&setup), Some(deck.games.clone()));
        assert_eq!(names(&setup), ["Theirs"]);
        let other = tidy(&own.0.join("other"));
        let says = format!(r#"<string name="ROMDirectory" value="{}" />"#, text(&other));
        put("me/ES-DE/settings/es_settings.xml", &says);
        assert_eq!(super::roms(&setup), Some(other));
        assert_eq!(names(&setup), ["Mine", "Theirs"]);
        // EmuDeck's own comes first.
        put("bare/EmuDeck/EmulationStation-DE/ES-DE.exe", "");
        assert_eq!(super::roms(&setup), Some(deck.games.clone()));
    }

    #[test]
    fn a_program_is_known_by_its_name() {
        assert!(fits("PCSX2-QTx64.exe", "pcsx2-qt*.exe"));
        assert!(fits("ares.EXE", "ares.exe"));
        for other in ["pcsx2.exe", "ares.exe.lnk", "my ares.exe"] {
            assert!(!fits(other, "ares.exe") && !fits(other, "pcsx2-qt*.exe"));
        }
    }

    #[test]
    fn automatic_pictures_take_precedence_when_a_folder_appears() {
        let own = Temporary::new();
        let deck = deck(&own);
        let folder = deck.games.join("psx");
        let listed = folder.join("listed.png");
        fs::write(&listed, []).unwrap();
        fs::write(
            folder.join("gamelist.xml"),
            "<game><path>./alone.bin</path><image>./listed.png</image></game>",
        )
        .unwrap();
        let alone = || {
            games(&deck)
                .into_iter()
                .find(|g| g.name == "alone")
                .unwrap()
        };
        let mut game = alone();
        assert_eq!(game.away.art, Some(listed));

        let media = own.0.join("media/psx");
        let mut pictures = picture_folders(&media, 2);
        assert_eq!(art(&mut pictures, &game.path, &folder), None);
        assert!(pictures.iter().all(|p| p.missing == Some(true)));
        let second = media.join("box2dfront/alone.png");
        fs::create_dir_all(second.parent().unwrap()).unwrap();
        fs::write(&second, []).unwrap();
        recheck_art(&mut pictures, &[&folder], std::slice::from_mut(&mut game));
        assert_eq!(game.away.art, Some(second));

        // A fresh scan must see the higher-priority folder and prefer jpg to jpeg.
        let cover = media.join("covers/alone.jpg");
        fs::create_dir_all(cover.parent().unwrap()).unwrap();
        fs::write(cover.with_extension("jpeg"), []).unwrap();
        fs::write(&cover, []).unwrap();
        assert_eq!(alone().away.art, Some(cover));
    }

    #[test]
    fn picture_names_are_relative_to_each_source_after_removing_copies() {
        let own = Temporary::new();
        let deck = deck(&own);
        let mut setup = Setup::from(&deck);
        let more = own.0.join("more/ps3");
        setup.own.push(more.clone());
        // A copy of the first folder game, then a different one in a subfolder.
        for game in ["Folder.ps3", "inside/Another.ps3"] {
            let path = more.join(game);
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("file"), b"x").unwrap();
        }
        let cover = own.0.join("media/ps3/covers/inside/Another.ps3.png");
        fs::create_dir_all(cover.parent().unwrap()).unwrap();
        fs::write(&cover, []).unwrap();
        let games = super::games(&setup, false, &Copies::new());
        let ps3: Vec<_> = games.iter().filter(|g| g.away.system == "ps3").collect();
        assert_eq!(ps3.len(), 3);
        assert_eq!(ps3[2].path, more.join("inside/Another.ps3"));
        assert_eq!(ps3[2].away.art, Some(cover));
    }

    #[test]
    fn es_de_may_have_another_folder_for_the_games() {
        let own = Temporary::new();
        let deck = deck(&own);
        assert_eq!(roms(&deck), deck.games);
        let settings = deck
            .own
            .join("EmulationStation-DE/ES-DE/settings/es_settings.xml");
        let other = r#"<string name="ROMDirectory" value="D:/more/roms" />"#;
        fs::write(settings, other).unwrap();
        assert_eq!(roms(&deck), Path::new("D:\\more\\roms"));
        // What it wrote stays when it is removed, and says nothing then.
        fs::remove_dir_all(deck.own.join("EmulationStation-DE/resources")).unwrap();
        assert_eq!(roms(&deck), deck.games);
    }

    fn starts(deck: &EmuDeck, system: &str, game: &str) -> Option<Start> {
        let desk = Desk::of(&deck.into());
        let systems = desk.systems();
        let system = systems.iter().find(|s| s.name == system).unwrap();
        choose(&desk, system, &deck.games.join(&system.name).join(game))
    }

    #[test]
    fn a_game_is_started_as_the_person_chose_in_es_de() {
        let own = Temporary::new();
        let deck = deck(&own);
        let at = |path: &str| own.0.join(path);
        let run = |start: Option<Start>| match start {
            Some(Start::Run {
                program,
                with,
                folder,
            }) => {
                let name = program.file_name().unwrap().to_string_lossy().into_owned();
                assert_eq!(program.parent(), Some(folder.as_path()));
                (name, with)
            }
            other => panic!("{other:?}"),
        };
        let text = |path: PathBuf| text(&path);
        // For the whole console, for one game, and with more words from a file.
        let sea = "Tower & Sea.iso";
        let whole = text(at("roms\\psp\\Tower & Sea.iso"));
        assert_eq!(
            run(starts(&deck, "psp", sea)),
            ("one.exe".into(), vec![whole.clone()])
        );
        fs::write(at("roms/psp/more/second.words"), "--more \"c d\"\n").unwrap();
        let second = text(at("roms\\psp\\more\\second.cso"));
        let words = ["-name", "a b", "-f=second", "--more", "c d", &second];
        assert_eq!(
            run(starts(&deck, "psp", "more\\second.cso")),
            ("two-qtx64.exe".into(), words.map(String::from).to_vec())
        );
        // Without the one that was chosen, the next that there is; a part of it that is not there counts as well.
        fs::remove_file(at("deck/EmuDeck/Emulators/one/one.exe")).unwrap();
        assert_eq!(run(starts(&deck, "psp", sea)).0, "two-qtx64.exe");
        let core = at("deck\\EmuDeck\\Emulators\\many\\cores\\psp.dll");
        fs::create_dir_all(core.parent().unwrap()).unwrap();
        fs::write(&core, b"").unwrap();
        let words = vec!["-L".into(), text(core), whole];
        assert_eq!(run(starts(&deck, "psp", sea)), ("many.exe".into(), words));
        // What needs something that is not known here is passed over, and a link opens by itself.
        assert_eq!(starts(&deck, "ps3", "Folder.ps3"), None);
        fs::write(at("deck/EmuDeck/Emulators/one/one.exe"), b"").unwrap();
        let folder = text(at("roms\\ps3\\Folder.ps3"));
        let words = vec!["--no-gui".into(), folder];
        assert_eq!(
            run(starts(&deck, "ps3", "Folder.ps3")),
            ("one.exe".into(), words)
        );
        let link = at("roms\\ps3\\Link.lnk");
        assert_eq!(starts(&deck, "ps3", "Link.lnk"), Some(Start::Open(link)));
        // No emulator at all.
        let said = start(&(&deck).into(), "psx", &at("roms/psx/alone.bin")).unwrap_err();
        assert_eq!(said, Trouble::NoEmulator);
        let said = start(&(&deck).into(), "psx", &at("roms/psx/gone.bin")).unwrap_err();
        assert!(matches!(said, Trouble::Words(w) if w.contains("移走")));
    }

    /// The signs of a command may be in the name of a folder, and a part of an emulator in the second place for them.
    #[test]
    fn parts_and_programs_are_found_wherever_they_are() {
        let own = Temporary::new();
        let here = Temporary(own.0.join("100% of %ROM% it"));
        let deck = deck(&here);
        let at = |path: &str| here.0.join(path);
        let rules = at("deck/EmuDeck/EmulationStation-DE/ES-DE/custom_systems/es_find_rules.xml");
        let two = r#"<ruleList><core name="MANY"><rule type="corepath"><entry>%EMUPATH%\cores</entry>
            <entry>%WHAT%\cores</entry><entry>%ESPATH%\more</entry></rule></core></ruleList>"#;
        fs::write(rules, two).unwrap();
        fs::remove_file(at("deck/EmuDeck/Emulators/one/one.exe")).unwrap();
        fs::remove_file(at("deck/EmuDeck/Emulators/two/two-qtx64.exe")).unwrap();
        fs::create_dir_all(at("deck/EmuDeck/Emulators/many/cores")).unwrap();
        let sea = "Tower & Sea.iso";
        assert_eq!(starts(&deck, "psp", sea), None);
        let more = at("deck\\EmuDeck\\EmulationStation-DE\\more");
        fs::create_dir_all(&more).unwrap();
        fs::write(more.join("psp.dll"), b"").unwrap();
        let Some(Start::Run { with, .. }) = starts(&deck, "psp", sea) else {
            panic!()
        };
        let game = deck.games.join("psp").join(sea);
        let core = text(&more.join("psp.dll"));
        assert_eq!(with, ["-L".into(), core.clone(), text(&game)]);
        // There may be something before it in the same word.
        let desk = Desk::of(&(&deck).into());
        let command =
            r"%EMULATOR_MANY% --in=%BASENAME%CORE_%CORE_MANY%\psp.dll %BASENAME%CORE_a.cfg";
        let Some(Start::Run { with, .. }) = plan(&desk, command, &game) else {
            panic!()
        };
        let words = [
            format!("--in=Tower & SeaCORE_{core}"),
            "Tower & SeaCORE_a.cfg".into(),
        ];
        assert_eq!(with, words);
    }

    #[test]
    fn a_game_of_several_files_is_there_once() {
        let own = Temporary::new();
        let put = |name: &str, what: &str| {
            let path = own.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, what).unwrap();
        };
        // What it names is in a folder of its own; one that is called like the end of another is a game.
        put(
            "Many.m3u",
            "# Game.cue\ndiscs/One.cue|Disc 1\r\n.\\discs\\two.CUE\n",
        );
        put(
            "discs/One.cue",
            "REM FILE \"alone.bin\"\nFILE \"One.bin\" BINARY\n  TRACK 01",
        );
        put("discs/One.bin", "");
        put("discs/Two.cue", "file Two of it.bin BINARY");
        put("discs/Two of it.bin", "");
        put("discs/alone.bin", "");
        put("Game.cue", "");
        put("My.m3u", "MyGame.cue");
        put("MyGame.cue", "");
        put(
            "Dream.gdi",
            "2\n1 0 4 2352 a b.bin 0\n2 9 0 2352 \"c d.bin\" 0\n",
        );
        put("a b.bin", "");
        put("c d.bin", "");
        put("Copy.ccd", "");
        put("Copy.img", "");
        put("Copied.m3u", "Copied.mds");
        put("Copied.mds", "");
        put("Copied.mdf", "");
        let kinds = ["m3u", "cue", "bin", "gdi", "ccd", "img", "mds", "mdf"].map(String::from);
        put("Gone.m3u", "nowhere.cue\nC:/nowhere/else.cue");
        let found = look_in(&own.0, &kinds);
        let names = found.iter().map(|p| p.strip_prefix(&own.0).unwrap());
        let names: BTreeSet<_> = names.map(text).collect();
        let games = [
            "Copied.m3u",
            "Copy.ccd",
            "Dream.gdi",
            "Game.cue",
            "Gone.m3u",
            "Many.m3u",
            "My.m3u",
            "discs\\alone.bin",
        ];
        assert_eq!(names, games.map(String::from).into());
    }

    #[test]
    fn es_de_is_shown_with_the_theme_it_has() {
        let own = Temporary::new();
        let program = own.0.join("ES-DE.exe");
        let data = own.0.join("ES-DE");
        let all = data.join("themes/themes-list");
        fs::create_dir_all(data.join("settings")).unwrap();
        fs::create_dir_all(all.join("shots")).unwrap();
        fs::write(own.0.join("portable.txt"), "").unwrap();
        for name in ["one.jpg", "two.jpg", "three.jpg"] {
            fs::write(all.join("shots").join(name), "").unwrap();
        }
        let chosen = |theme: &str, colours: &str| {
            let text = format!(
                r#"<string name="Theme" value="{theme}" /><string name="ThemeColorScheme" value="{colours}" />"#
            );
            fs::write(data.join("settings/es_settings.xml"), text).unwrap();
            let picture = super::theme(&program)?;
            Some(picture.file_name()?.to_string_lossy().into_owned())
        };
        assert_eq!(chosen("x-es-de", "light"), None);
        let list = r#"{"themes": [{"reponame": "x-es-de", "screenshots": [
            {"image": "shots/one.jpg", "caption": "Gamelist view, PS5 color scheme"},
            {"image": "shots/two.jpg", "caption": "System view, PS5 color scheme"},
            {"image": "shots/three.jpg", "caption": "System view, PS4 color scheme"}]},
            {"reponame": "none-es-de"},
            {"reponame": "far-es-de", "screenshots": [{"image": "../../x.jpg"}]}]}"#;
        fs::write(all.join("themes.json"), list).unwrap();
        fs::write(data.join("x.jpg"), "").unwrap();
        assert_eq!(chosen("x-es-de", "ps4-custom").unwrap(), "three.jpg");
        assert_eq!(chosen("x-es-de", "ps5").unwrap(), "two.jpg");
        assert_eq!(chosen("x-es-de", "").unwrap(), "two.jpg");
        // When it is not there the next one will do.
        fs::remove_file(all.join("shots/three.jpg")).unwrap();
        assert_eq!(chosen("x-es-de", "ps4").unwrap(), "two.jpg");
        for theme in ["none-es-de", "far-es-de", "other", ""] {
            assert_eq!(chosen(theme, "ps4"), None, "{theme}");
        }
    }

    #[test]
    fn a_list_cannot_have_other_computers_asked() {
        let here = Path::new("C:\\roms\\psp");
        let near = |image| near(image, here);
        assert_eq!(near("./a/../b.png"), Some("C:\\roms\\psp\\b.png".into()));
        assert_eq!(near("c:/b.png"), Some("c:\\b.png".into()));
        for far in [
            "Z:/b.png",
            "\\\\far\\share\\b.png",
            "//far/share/b.png",
            "\\\\?\\UNC\\far\\share\\b.png",
            "\\\\.\\pipe\\b.png",
            "//./UNC/far/share/b.png",
        ] {
            assert_eq!(near(far), None, "{far}");
        }
        // The games themselves may be on one.
        let there = Path::new("\\\\nas\\roms\\psp");
        let image = there.join("b.png");
        assert_eq!(super::near("./b.png", there), Some(image));
        assert!(super::near("//NAS/roms/b.png", there).is_some());
        assert_eq!(super::near("\\\\far\\roms\\b.png", there), None);
    }

    /// Whatever is in the game's name comes to EmuDeck's script as it is.
    #[test]
    fn emudecks_script_gets_the_game() {
        let own = Temporary::new();
        let deck = deck(&own);
        let launchers = own.0.join("tools/launchers");
        fs::create_dir_all(&launchers).unwrap();
        fs::write(
            launchers.join("other.ps1"),
            "$emulatorFile = \"C:/other.exe\"",
        )
        .unwrap();
        let script = "$emulatorFile = \"$env:APPDATA/emudeck/Emulators/one/one.exe\"\r\n\
            [IO.File]::WriteAllLines(\"$PSScriptRoot\\said.txt\", [string[]]$args)\r\n";
        fs::write(launchers.join("One.ps1"), script).unwrap();
        let name = "Tower's 100% & [塔] $home (a, b) ^; `x`.iso";
        let game = deck.games.join("psp").join(name);
        fs::write(&game, b"x").unwrap();
        let Some(Start::Run {
            program, folder, ..
        }) = starts(&deck, "psp", name)
        else {
            panic!()
        };
        let game = game.to_string_lossy().into_owned();
        let with = vec!["-L".into(), "a b".into(), "-batch".into(), game];
        let start = Start::Run {
            program,
            with: with.clone(),
            folder,
        };
        let done = command(Some(&deck), start)
            .creation_flags(NO_WINDOW)
            .output();
        let done = done.unwrap();
        let said = fs::read_to_string(launchers.join("said.txt"));
        let said = said.unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&done.stderr)));
        assert_eq!(said.lines().collect::<Vec<_>>(), with);
    }

    /// What there is on this computer, for looking at it. Nothing is started.
    #[test]
    #[ignore = "looks at the EmuDeck of this computer"]
    fn mine() {
        let deck = EmuDeck::here().unwrap();
        let desk = Desk::of(&(&deck).into());
        println!("{} consoles", desk.systems().len());
        for game in games(&deck) {
            let systems = desk.systems();
            let system = systems.iter().find(|s| s.name == game.away.system).unwrap();
            let start = choose(&desk, system, &game.path);
            println!("{game:#?}\n{start:#?}");
            if let Some(Start::Run { program, .. }) = &start {
                println!("{:?}", script(&deck, program));
            }
        }
    }
}
