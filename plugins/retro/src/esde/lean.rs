//! What makes ES-DE come sooner. EmuDeck makes a folder for each of some 190 consoles, and for every one that has anything in it
//! ES-DE reads the whole theme, before it sees that there is no game: that is most of the time it takes to start.
//!
//! So it is given a place of its own, where its list has only the consoles that have games. All the rest in there are links to
//! the person's own folders: what ES-DE writes, it writes where it always does. Nothing of the person's is changed.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::SystemTime;

use super::*;
use crate::win;

/// Fewer consoles without games than this are not worth it.
const IDLE: usize = 20;
/// At how many files of one console is looked before it is taken for one with games.
const LOOKS: usize = 2000;
/// What ES-DE makes in its place when it is not there. Made there, it would not be where the person's is.
const HAS: [&str; 7] = [
    "collections",
    "controllers",
    "gamelists",
    "screensavers",
    "scripts",
    "settings",
    "themes",
];
const MEDIA: &str = "downloaded_media";
const CUSTOM: &str = "custom_systems";
const LOGS: &str = "logs";
const SYSTEMS: &str = "es_systems.xml";

/// A place from which ES-DE starts sooner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lean {
    /// What is to be its home.
    pub home: PathBuf,
}

impl Lean {
    /// Makes it in `home`, as the person's own is now. None when that would be another ES-DE than theirs, or no faster.
    pub fn make(program: &Path, home: &Path) -> Option<Lean> {
        let own = program.parent()?;
        // Only one that has everything beside it: for another, home is where the person's other things are as well.
        let beside = fs::read_to_string(own.join("portable.txt")).ok()?;
        if !beside.trim().is_empty() {
            return None;
        }
        let data = own.join("ES-DE");
        let settings = read(&data.join("settings/es_settings.xml"))?;
        // Home by its short name, and games that are not looked for.
        let other = settings.contains("value=\"~")
            || settings.contains("name=\"ParseGamelistOnly\" value=\"true\"");
        let games = PathBuf::from(setting(&settings, "ROMDirectory")?);
        let media = setting(&settings, "MediaDirectory").is_none();
        let mut has = HAS.iter().chain(media.then_some(&MEDIA));
        if other
            || !home.is_absolute()
            || !games.is_absolute()
            || !has.all(|name| data.join(name).is_dir())
        {
            return None;
        }
        let list = shortened(own, &data, &games)?;
        let to = home.join("ES-DE");
        lay(&data, &to, &list).ok()?;
        Some(Lean { home: home.into() })
    }

    /// Whether it has read everything and shows it. It says so in its log, which is a new one each time.
    pub fn is_ready(&self) -> bool {
        let log = self.home.join("ES-DE").join(LOGS).join("es_log.txt");
        read(&log).is_some_and(|log| log.contains("Application startup time"))
    }
}

/// The list with only the consoles that may have games, as ES-DE's own are written. None when it is not worth it.
fn shortened(own: &Path, data: &Path, games: &Path) -> Option<String> {
    let theirs = data.join(CUSTOM);
    let custom = match theirs.join(SYSTEMS) {
        file if file.is_file() => read(&file)?,
        _ => String::new(),
    };
    let more = fs::read_dir(&theirs).into_iter().flatten().flatten();
    let short = more.filter_map(|one| read(&one.path()));
    // Who has only some consoles in it already knows better.
    if custom.contains("loadExclusive") || short.into_iter().any(|file| file.contains('~')) {
        return None;
    }
    let all = read(&own.join("resources/systems/windows").join(SYSTEMS))?;
    let mut list = String::from("<?xml version=\"1.0\"?>\n<loadExclusive/>\n<systemList>\n");
    let (mut full, mut idle) = (0, 0);
    for file in [&custom, &all].into_iter().filter(|f| !f.is_empty()) {
        let file = without_remarks(file);
        let file = roxmltree::Document::parse(&file).ok()?;
        for one in file.descendants().filter(|n| n.has_tag_name("system")) {
            if may_have_games(one, games) {
                list += &file.input_text()[one.range()];
                list.push('\n');
                full += 1;
            } else {
                idle += 1;
            }
        }
    }
    list += "</systemList>\n";
    (full > 0 && idle >= IDLE).then_some(list)
}

/// EmuDeck's list has remarks with two lines in them, which ES-DE takes and a strict reader does not.
fn without_remarks(mut file: &str) -> String {
    let mut all = String::new();
    while let Some((before, rest)) = file.split_once("<!--") {
        all += before;
        file = rest.split_once("-->").map_or("", |(_, after)| after);
    }
    all + file
}

/// Whether ES-DE may find a game for a console. What cannot be told is for ES-DE to see.
fn may_have_games(system: roxmltree::Node, games: &Path) -> bool {
    let (Some(path), Some(kinds)) = (child(system, "path"), child(system, "extension")) else {
        return true;
    };
    let folder = PathBuf::from(path.replace("%ROMPATH%", &games.to_string_lossy()));
    let kinds: BTreeSet<_> = kinds
        .split_whitespace()
        .map(|k| k.trim_start_matches('.').to_lowercase())
        .collect();
    if !folder.is_absolute() || path.replace("%ROMPATH%", "").contains('%') {
        return true;
    }
    let mut left = LOOKS;
    let mut folders = vec![folder];
    while let Some(folder) = folders.pop() {
        let inside = match fs::read_dir(&folder) {
            Ok(inside) => inside,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return true,
        };
        for one in inside {
            let Some((one, what)) = one.ok().and_then(|o| Some((o.path(), o.file_type().ok()?)))
            else {
                return true;
            };
            let is_folder = what.is_dir() || what.is_symlink() && one.is_dir();
            let end = kind(&one);
            // A point alone is for files without an end.
            let fits = kinds.contains(&end) && !(is_folder && end.is_empty());
            left -= 1;
            if left == 0 || fits {
                return true;
            }
            // EmuDeck's folders have a link to their pictures, and ES-DE looks there too. One that leads back here has no end, and
            // is given up above.
            if is_folder {
                folders.push(one);
            }
        }
    }
    false
}

/// Everything in `data` is in `to` as well, but for the list and what ES-DE says of how it runs.
fn lay(data: &Path, to: &Path, list: &str) -> io::Result<()> {
    let is_link = |path: &Path| fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink());
    fs::create_dir_all(to)?;
    let mut linked = BTreeSet::new();
    for one in fs::read_dir(data)? {
        let one = one?;
        let name = one.file_name();
        let known = name.to_string_lossy().to_lowercase();
        if known == CUSTOM || known == LOGS || !one.path().is_dir() {
            continue;
        }
        let (there, link) = (one.path(), to.join(&name));
        if !(is_link(&link) && fs::read_link(&link).is_ok_and(|t| known_by(&t) == known_by(&there)))
        {
            if is_link(&link) {
                fs::remove_dir(&link)?;
            }
            win::link(&link, &there)?;
        }
        linked.insert(known);
    }
    for one in fs::read_dir(to)? {
        let one = one?;
        let known = one.file_name().to_string_lossy().to_lowercase();
        if is_link(&one.path()) && !linked.contains(&known) {
            fs::remove_dir(one.path())?;
        }
    }
    let (own, theirs) = (to.join(CUSTOM), data.join(CUSTOM));
    for folder in [&own, &to.join(LOGS)] {
        match fs::remove_dir_all(folder) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => fs::create_dir(folder)?,
        }
    }
    for one in fs::read_dir(theirs).into_iter().flatten().flatten() {
        if one.path().is_file() {
            fs::copy(one.path(), own.join(one.file_name()))?;
        }
    }
    fs::write(own.join(SYSTEMS), list)
}

/// At how many folders is looked for what is new.
const MOST: usize = 10_000;

/// When something was last changed, and how large it is. None when it is not there.
type State = Option<(SystemTime, u64)>;

fn state(path: &Path) -> State {
    let about = fs::metadata(path).ok()?;
    Some((about.modified().ok()?, about.len()))
}

/// The folders in one, and whether each is there itself and not a link.
fn folders(path: &Path) -> Vec<(PathBuf, bool)> {
    let inside = fs::read_dir(path).into_iter().flatten().flatten();
    let about = inside.filter_map(|one| Some((one.path(), one.file_type().ok()?)));
    let folders = about.filter(|(_, what)| !what.is_file());
    let mut folders: Vec<_> = folders.map(|(path, what)| (path, what.is_dir())).collect();
    folders.sort();
    folders
}

/// Another one when a list or a setting is another one. ES-DE writes these itself: only while it stands still does that tell
/// that somebody else did.
pub fn written(program: &Path) -> u64 {
    let mut all = DefaultHasher::new();
    let Some(data) = data(program) else {
        return 0;
    };
    let mut add = |path: PathBuf| (state(&path), path).hash(&mut all);
    add(data.join("settings/es_settings.xml"));
    for file in [SYSTEMS, "es_find_rules.xml", "es_systems_sorting.xml"] {
        add(data.join(CUSTOM).join(file));
    }
    // One that ran by itself in the meantime may have changed anything.
    add(data.join(LOGS).join("es_log.txt"));
    add(data.join("themes"));
    add(data.join("collections"));
    for (console, _) in folders(&data.join("gamelists")) {
        add(console.join("gamelist.xml"));
    }
    all.finish()
}

/// The folders with games, as they are at one time.
#[derive(Debug, PartialEq, Eq)]
pub struct Shelves(BTreeMap<PathBuf, State>);

impl Shelves {
    /// It is not looked into files. A drive may take long to answer.
    pub fn read(program: &Path) -> Shelves {
        let mut all = BTreeMap::new();
        let Some(data) = data(program) else {
            return Shelves(all);
        };
        let mut add = |path: &Path| {
            all.insert(path.to_path_buf(), state(path));
        };
        let games = read(&data.join("settings/es_settings.xml"));
        let games = games.and_then(|s| setting(&s, "ROMDirectory"));
        // With home by its short name, and where ES-DE itself is, as it reads them.
        let long = |games: String| {
            let games = games.replace("%ESPATH%", &program.parent()?.to_string_lossy());
            let games = match games.strip_prefix('~') {
                Some(rest) => data.parent()?.join(rest.trim_start_matches(['/', '\\'])),
                None => PathBuf::from(games),
            };
            Some(games).filter(|g| g.is_absolute())
        };
        let usual = || Some(data.parent()?.join("ROMs"));
        let mut next = VecDeque::new();
        if let Some(games) = games.and_then(long).or_else(usual) {
            add(&games);
            // A console's folder may be a link to where there is more room.
            next.extend(folders(&games).into_iter().map(|(console, _)| console));
        }
        // A console of the person's own may be anywhere.
        let own = without_remarks(&read(&data.join(CUSTOM).join(SYSTEMS)).unwrap_or_default());
        let paths = own.split("<path>").skip(1);
        let paths = paths.filter_map(|rest| Some(rest.split_once("</path>")?.0.trim()));
        let apart = paths.filter(|path| !path.contains("%ROMPATH%"));
        next.extend(apart.filter_map(|path| long(path.replace("&amp;", "&"))));
        for _ in 0..MOST {
            let Some(folder) = next.pop_front() else {
                break;
            };
            add(&folder);
            for (one, is_itself) in folders(&folder) {
                match is_itself {
                    true => next.push_back(one),
                    // It may lead back here.
                    false => add(&one),
                }
            }
        }
        Shelves(all)
    }

    /// Whether something was put there since `before` and not after `woke`: from then on, it is ES-DE and the games that do so.
    pub fn has_more_than(&self, before: &Shelves, woke: SystemTime) -> bool {
        let is_old = |state: &State| state.is_none_or(|(changed, _)| changed < woke);
        let mut old = self.0.iter().filter(|(_, state)| is_old(state));
        old.any(|(path, state)| before.0.get(path) != Some(state))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::Temporary;

    fn put(path: PathBuf, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn system(name: &str, kinds: &str) -> String {
        format!(
            "<system><name>{name}</name><path>%ROMPATH%\\{name}</path>\
             <extension>{kinds}</extension></system>"
        )
    }

    /// An ES-DE as EmuDeck has it: many consoles, each with a folder that has a word of EmuDeck's in it.
    fn es_de(own: &Path) -> PathBuf {
        let (program, games) = (own.join("program"), own.join("roms"));
        let mut all = String::new();
        for n in 0..30 {
            let name = format!("c{n}");
            put(games.join(&name).join("metadata.txt"), "x");
            put(games.join(&name).join("media/a.png"), "x");
            all += &system(&name, ".iso .ISO");
        }
        put(games.join("c3/deep/er/Game.Iso"), "x");
        put(own.join("media/c6/covers/a.png"), "x");
        win::link(&games.join("c6/link"), &own.join("media/c6")).unwrap();
        put(own.join("elsewhere/b.iso"), "x");
        win::link(&games.join("c7/link"), &own.join("elsewhere")).unwrap();
        win::link(&games.join("c8/link"), &games.join("c8")).unwrap();
        put(games.join("any/GAME"), "x");
        all += &system("any", ".iso .");
        put(games.join("none/media/a.png"), "x");
        all += &system("none", ".iso .");
        all += &system("gone", ".iso");
        let all = format!("<?xml version=\"1.0\"?><systemList>{all}</systemList>");
        put(
            program.join("resources/systems/windows/es_systems.xml"),
            &all,
        );
        let data = program.join("ES-DE");
        for name in HAS {
            fs::create_dir_all(data.join(name)).unwrap();
        }
        let folder = |name: &str, at: PathBuf| {
            format!("<string name=\"{name}\" value=\"{}\" />", at.display())
        };
        let settings = folder("ROMDirectory", games) + &folder("MediaDirectory", own.join("media"));
        put(data.join("settings/es_settings.xml"), &settings);
        let custom = system("c4", ".lnk").replace("<name>", "<name>own-");
        put(own.join("roms/c4/A.lnk"), "x");
        let custom = format!(
            "<systemList><!-- x --no {} -->{custom}</systemList>",
            system("no", ".x")
        );
        put(data.join("custom_systems/es_systems.xml"), &custom);
        put(data.join("custom_systems/es_find_rules.xml"), "<ruleList/>");
        put(data.join("themes/one/theme.xml"), "the person's");
        put(program.join("portable.txt"), "");
        put(program.join("ES-DE.exe"), "");
        program.join("ES-DE.exe")
    }

    #[test]
    fn only_consoles_with_games_are_in_the_list_and_all_else_is_the_persons() {
        let own = Temporary::new();
        let program = es_de(&own.0);
        let home = own.0.join("home");
        let lean = Lean::make(&program, &home).unwrap();
        let to = home.join("ES-DE");
        let list = fs::read_to_string(to.join("custom_systems/es_systems.xml")).unwrap();
        // What leads only to itself has nothing. ES-DE takes two things side by side, which is more than this reader does.
        let list = list.replace("<loadExclusive/>", "");
        let names: Vec<_> = systems(&list).into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["own-c4", "c3", "c7", "any"]);
        assert!(to.join("custom_systems/es_find_rules.xml").is_file());

        // What is written there is written where it always was.
        put(to.join("gamelists/c3/gamelist.xml"), "new");
        let data = program.parent().unwrap().join("ES-DE");
        let there = fs::read_to_string(data.join("gamelists/c3/gamelist.xml"));
        assert_eq!(there.unwrap(), "new");
        assert!(!data.join("logs").exists());

        // The log is a new one each time, and a folder that is no more is not there.
        assert!(!lean.is_ready());
        put(
            to.join("logs/es_log.txt"),
            "Info: Application startup time: 9 ms",
        );
        assert!(lean.is_ready());
        fs::create_dir(data.join("more")).unwrap();
        let again = Lean::make(&program, &home).unwrap();
        assert!(!again.is_ready() && to.join("more").is_dir());
        fs::remove_dir(data.join("more")).unwrap();
        Lean::make(&program, &home).unwrap();
        assert!(fs::symlink_metadata(to.join("more")).is_err());

        // The plug-in's folder goes when it is removed, and nothing of the person's with it.
        fs::remove_dir_all(&home).unwrap();
        let theme = fs::read_to_string(data.join("themes/one/theme.xml"));
        assert_eq!(theme.unwrap(), "the person's");
    }

    #[test]
    fn whatever_would_be_another_es_de_starts_as_it_is() {
        let other = |change: &dyn Fn(&Path)| {
            let own = Temporary::new();
            let program = es_de(&own.0);
            change(program.parent().unwrap());
            Lean::make(&program, &own.0.join("home")).is_none()
        };
        let settings = "ES-DE/settings/es_settings.xml";
        let set = |more: &'static str| {
            move |own: &Path| {
                let old = fs::read_to_string(own.join(settings)).unwrap();
                fs::write(own.join(settings), old + more).unwrap();
            }
        };
        assert!(!other(&|_| {}));
        assert!(other(
            &|own| fs::remove_file(own.join("portable.txt")).unwrap()
        ));
        assert!(other(
            &|own| fs::write(own.join("portable.txt"), "home").unwrap()
        ));
        assert!(other(&|own| fs::write(own.join(settings), "").unwrap()));
        assert!(other(&set(
            "<string name=\"UserThemeDirectory\" value=\"~/t\" />"
        )));
        assert!(other(&set(
            "<bool name=\"ParseGamelistOnly\" value=\"true\" />"
        )));
        assert!(other(
            &|own| fs::remove_dir(own.join("ES-DE/scripts")).unwrap()
        ));
        let list = "ES-DE/custom_systems/es_systems.xml";
        assert!(other(
            &|own| fs::write(own.join(list), "<loadExclusive/>").unwrap()
        ));
        assert!(other(&|own| fs::write(own.join(list), "<broken").unwrap()));
        let rules = "ES-DE/custom_systems/es_find_rules.xml";
        assert!(other(
            &|own| fs::write(own.join(rules), "~/emulator").unwrap()
        ));
        // Few without games.
        let few = |own: &Path| {
            for n in 5..30 {
                put(own.with_file_name("roms").join(format!("c{n}/a.iso")), "x");
            }
        };
        assert!(other(&few));
    }

    fn stamp(program: &Path) -> (u64, Shelves) {
        (written(program), Shelves::read(program))
    }

    #[test]
    fn what_es_de_and_the_games_write_once_awake_is_not_new() {
        let own = Temporary::new();
        let program = es_de(&own.0);
        let a_while = || std::thread::sleep(std::time::Duration::from_millis(40));
        let list = program.with_file_name("ES-DE/gamelists/c3/gamelist.xml");
        let before = Shelves::read(&program);
        a_while();
        let woke = SystemTime::now();
        a_while();
        put(list, "liked");
        put(own.0.join("roms/c3/Game.srm"), "saved");
        put(own.0.join("roms/c3/states/Game.state"), "saved");
        let now = Shelves::read(&program);
        assert_ne!(now, before);
        assert!(!now.has_more_than(&before, woke));
        // And what was put there before that is, even when it is only seen now.
        assert!(now.has_more_than(&before, SystemTime::now()));
    }

    #[test]
    fn a_new_game_or_another_setting_is_seen() {
        let own = Temporary::new();
        let program = es_de(&own.0);
        let data = program.parent().unwrap().join("ES-DE");
        let apart = own.0.join("apart");
        fs::create_dir_all(apart.join("more")).unwrap();
        let custom = format!("<systemList><system><path>{}</path>", apart.display());
        put(data.join("custom_systems/es_systems.xml"), &custom);
        let mut last = stamp(&program);
        assert_eq!(stamp(&program), last);
        for file in [
            own.0.join("roms/c5/New.iso"),
            own.0.join("roms/c3/deep/New.iso"),
            own.0.join("roms/c3/deep/er/New.iso"),
            own.0.join("apart/more/New.iso"),
            data.join("gamelists/c5/gamelist.xml"),
            data.join("logs/es_log.txt"),
        ] {
            // Times are not told apart when they are too near.
            std::thread::sleep(std::time::Duration::from_millis(20));
            put(file, "x");
            let now = stamp(&program);
            assert_ne!(now, last);
            last = now;
        }
    }

    #[test]
    fn new_games_are_seen_however_their_folder_is_written() {
        let own = Temporary::new();
        let program = es_de(&own.0);
        let beside = program.parent().unwrap();
        for (n, written) in ["~/ROMs", "~\\ROMs", "%ESPATH%/ROMs", ""]
            .into_iter()
            .enumerate()
        {
            let set = format!("<string name=\"ROMDirectory\" value=\"{written}\" />");
            put(beside.join("ES-DE/settings/es_settings.xml"), &set);
            let last = stamp(&program);
            put(beside.join(format!("ROMs/new-{n}/a.iso")), "x");
            assert_ne!(stamp(&program), last, "{written}");
        }
    }

    #[test]
    fn what_is_new_is_seen_where_portable_txt_says() {
        let own = Temporary::new();
        let program = es_de(&own.0);
        let beside = program.parent().unwrap();
        fs::write(beside.join("portable.txt"), "../home\r\n").unwrap();
        let home = own.0.join("home");
        put(home.join("ES-DE/settings/es_settings.xml"), "x");
        for file in ["ES-DE/gamelists/c1/gamelist.xml", "ROMs/c1/a.iso"] {
            let last = stamp(&program);
            put(home.join(file), "x");
            assert_ne!(stamp(&program), last, "{file}");
        }
    }

    /// With the ES-DE in `FT_ES_DE`; nothing of it is changed.
    #[test]
    #[ignore = "reads the ES-DE in FT_ES_DE"]
    fn how_long_it_takes() {
        let program = PathBuf::from(std::env::var_os("FT_ES_DE").unwrap());
        let own = Temporary::new();
        for _ in 0..3 {
            let begun = std::time::Instant::now();
            let lean = Lean::make(&program, &own.0);
            let made = begun.elapsed();
            stamp(&program);
            println!(
                "{} in {made:?}, seen in {:?}",
                lean.is_some(),
                begun.elapsed() - made
            );
        }
    }
}
