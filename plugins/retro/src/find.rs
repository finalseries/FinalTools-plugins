//! Finds the person's games: in what they gave, and in EmuDeck's folders when that is on the computer. Files are only read.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Cursor, Read};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};

use crate::win::has_drive;

/// What the files are called.
const GAMES: [&str; 8] = ["gba", "agb", "gb", "gbc", "cgb", "sgb", "dmg", "zip"];
/// How deep in a folder is looked, and how many files are taken at most.
const DEEP: usize = 6;
const MANY: usize = 5000;
/// An archive is no larger than a game and a few words about it.
const LARGEST: u64 = mgba_core::LARGEST as u64 + (4 << 20);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct File {
    pub path: PathBuf,
    pub size: u64,
    /// In nanoseconds since 1970: two of one size may come within a second.
    pub changed: u64,
}

pub fn is_game(path: &Path) -> bool {
    let kind = path.extension().and_then(|e| e.to_str());
    kind.is_some_and(|kind| GAMES.iter().any(|g| kind.eq_ignore_ascii_case(g)))
}

/// The files with games in all `places`, each once.
pub fn all(places: &[PathBuf]) -> Vec<File> {
    let mut found = BTreeSet::new();
    for place in places {
        if look(place, 0, &mut found).is_break() {
            break;
        }
    }
    found.into_iter().collect()
}

fn look(place: &Path, deep: usize, found: &mut BTreeSet<File>) -> ControlFlow<()> {
    let Ok(about) = fs::metadata(place) else {
        return ControlFlow::Continue(());
    };
    if about.is_dir() {
        // A link that leads back to where it is ends here as well.
        if deep >= DEEP {
            return ControlFlow::Continue(());
        }
        let Ok(inside) = fs::read_dir(place) else {
            return ControlFlow::Continue(());
        };
        for one in inside.flatten() {
            let path = one.path();
            let folder = one.file_type().is_ok_and(|t| !t.is_file());
            if folder || is_game(&path) {
                look(&path, deep + 1, found)?;
            }
        }
    } else if is_game(place) && (1..=LARGEST).contains(&about.len()) {
        let changed = about.modified().ok();
        let changed = changed.and_then(|c| c.duration_since(UNIX_EPOCH).ok());
        found.insert(File {
            path: place.into(),
            size: about.len(),
            changed: changed.map_or(0, |c| c.as_nanos() as u64),
        });
        if found.len() >= MANY {
            return ControlFlow::Break(());
        }
    }
    ControlFlow::Continue(())
}

/// The game in a file, out of its archive. None when there is none in it, an error when it cannot be read now.
pub fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut all = Vec::new();
    let file = fs::File::open(path)?;
    file.take(LARGEST + 1).read_to_end(&mut all)?;
    if all.starts_with(b"PK\x03\x04") {
        return Ok(unpacked(all));
    }
    Ok((all.len() <= mgba_core::LARGEST).then_some(all))
}

fn unpacked(all: Vec<u8>) -> Option<Vec<u8>> {
    if all.len() as u64 > LARGEST {
        return None;
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(all)).ok()?;
    let one = (0..archive.len()).find(|n| {
        let inside = archive.by_index_raw(*n).ok();
        inside.is_some_and(|f| {
            let name = f.name().unwrap_or_default().to_lowercase();
            f.is_file() && is_game(Path::new(&name)) && !name.ends_with(".zip")
        })
    })?;
    let mut game = Vec::new();
    let most = mgba_core::LARGEST as u64;
    let inside = archive.by_index(one).ok()?;
    inside.take(most + 1).read_to_end(&mut game).ok()?;
    (game.len() as u64 <= most).then_some(game)
}

/// Which console a game is for, by what every one of its cartridges has to have: true for the GBA. None when it is no game.
pub fn is_gba(rom: &[u8]) -> Option<bool> {
    // The beginning of what a GB paints when it is switched on.
    let gb = rom.get(0x104..0x108) == Some(&[0xce, 0xed, 0x66, 0x66]);
    let gba = rom.get(0xb2) == Some(&0x96);
    (gb || gba).then_some(!gb)
}

/// What a game is known by.
pub fn id(rom: &[u8]) -> String {
    let all = Sha256::digest(rom);
    all.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// The game's name out of its file's: without where it was sold and what else collectors write there.
pub fn name(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let end = stem
        .char_indices()
        .find(|(at, c)| *at > 0 && matches!(c, '(' | '[' | '（' | '【'))
        .map_or(stem.len(), |(at, _)| at);
    let name = stem[..end].replace('_', " ");
    let name = name.trim();
    // As in "Legend of Zelda, The - Oracle of Seasons".
    let (first, rest) = name.split_once(" - ").unwrap_or((name, ""));
    let first = match first.strip_suffix(", The") {
        Some(first) => format!("The {first}"),
        None => first.into(),
    };
    match (first.as_str(), rest) {
        ("", _) => stem.into(),
        (_, "") => first,
        _ => format!("{first} - {rest}"),
    }
}

/// Where EmuDeck has what, if it is on the computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmuDeck {
    /// Its own folder.
    pub own: PathBuf,
    pub games: PathBuf,
    /// With the scripts that start the emulators.
    pub tools: Option<PathBuf>,
}

impl EmuDeck {
    /// The one of this computer. EmuDeck is in the same place on every one; where its games are, it says itself.
    pub fn here() -> Option<EmuDeck> {
        EmuDeck::find(|name| std::env::var_os(name).map(Into::into))
    }

    /// The program that installs and removes emulators, where its installer puts it.
    pub fn app() -> Option<PathBuf> {
        let programs = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs");
        Some(programs.join("EmuDeck/EmuDeck.exe")).filter(|p| p.is_file())
    }

    /// `variable` is an environment variable by its name.
    pub fn find(variable: impl Fn(&str) -> Option<PathBuf>) -> Option<EmuDeck> {
        let new = variable("APPDATA").map(|p| p.join("EmuDeck"));
        let old = variable("USERPROFILE").map(|p| p.join("emudeck"));
        let read = |own: PathBuf| {
            let settings = fs::read(own.join("settings.ps1")).ok()?;
            EmuDeck::read(own, &script(&settings), &has_drive)
        };
        [new, old].into_iter().flatten().find_map(read)
    }

    /// Only these lines are looked at: there are passwords for other things in that file.
    fn read(own: PathBuf, settings: &str, is_there: &dyn Fn(char) -> bool) -> Option<EmuDeck> {
        let set = |wanted: &str| {
            // It is a script: what is said last counts.
            settings.lines().rev().find_map(|line| {
                let (name, value) = line.trim().split_once('=')?;
                let ours = name.trim().eq_ignore_ascii_case(wanted);
                ours.then(|| value.trim())
            })
        };
        // On a drive of the network it says `$testdrive.ToString() + ":\Emulation\roms"`, and which letter that is elsewhere. The
        // letter may be one of that script's alone, and then what it stands for is taken.
        let marks = ['"', '\''];
        let letter = set("$testdrive").and_then(|drive| {
            let (_, name) = drive.split_once("-Name")?;
            let name = name.trim_start().trim_start_matches(marks);
            name.chars().next()
        });
        let drive = match letter.filter(|l| is_there(*l)) {
            Some(letter) => Some(format!("{letter}:")),
            None => set("$VolName").map(|v| v.trim_matches(marks).into()),
        };
        let place = |wanted: &str| {
            let value = set(wanted)?;
            let path = match value.strip_prefix("$testdrive.ToString()") {
                Some(rest) => {
                    let rest = rest.trim_start().strip_prefix('+')?.trim();
                    let rest = rest.trim_matches(marks).strip_prefix(':')?;
                    format!("{}{rest}", drive.as_ref()?)
                }
                None => value.trim_matches(marks).into(),
            };
            Some(PathBuf::from(path)).filter(|p| p.is_absolute())
        };
        Some(EmuDeck {
            games: place("$romsPath")?,
            tools: place("$toolsPath"),
            own,
        })
    }
}

/// Where the games that are played here are in such a folder.
pub fn places(games: &Path) -> [PathBuf; 3] {
    ["gba", "gb", "gbc"].map(|folder| games.join(folder))
}

/// A script as text. PowerShell writes them in two ways, and EmuDeck's settings are in the other one while it writes them.
fn script(all: &[u8]) -> String {
    let text = match all.strip_prefix(b"\xff\xfe") {
        Some(all) => {
            let (all, _) = all.as_chunks();
            let all: Vec<_> = all.iter().map(|c| u16::from_le_bytes(*c)).collect();
            String::from_utf16_lossy(&all)
        }
        None => String::from_utf8_lossy(all).into_owned(),
    };
    text.trim_start_matches('\u{feff}').into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::Temporary;
    use std::io::Write;

    fn put(folder: &Path, name: &str, all: &[u8]) -> PathBuf {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, all).unwrap();
        path
    }

    #[test]
    fn games_are_found_and_nothing_else() {
        let own = Temporary::new();
        let gba = put(&own.0, "a/Game.GBA", b"1");
        let gb = put(&own.0, "a/b/c/old.gb", b"22");
        put(&own.0, "a/systeminfo.txt", b"3");
        put(&own.0, "a/empty.gba", b"");
        let last = put(&own.0, "1/2/3/4/5/6/last.gb", b"4");
        put(&own.0, "1/2/3/4/5/6/7/deep.gba", b"4");
        let single = put(&own.0, "single.gbc", b"5");
        let places = [own.0.join("a"), single.clone(), gba.clone()];
        let found: Vec<_> = all(&places).into_iter().map(|f| f.path).collect();
        assert_eq!(found, [gba, gb, single]);
        assert_eq!(all(&[own.0.join("nowhere")]), []);
        let found = all(&[own.0.join("1")]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, last);
    }

    #[test]
    fn the_last_game_stops_the_search_in_every_parent_folder() {
        let own = Temporary::new();
        let last = put(&own.0, "a/b/last.gb", b"1");
        let mut found = (1..MANY)
            .map(|i| File {
                path: format!("{i}.gb").into(),
                size: 1,
                changed: 0,
            })
            .collect();
        assert!(look(&own.0, 0, &mut found).is_break());
        assert_eq!(found.len(), MANY);
        assert!(found.iter().any(|file| file.path == last));
    }

    #[test]
    fn a_game_is_taken_out_of_its_archive() {
        let own = Temporary::new();
        let zipped = |files: &[(&str, &[u8])]| {
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for (name, all) in files {
                let how = zip::write::SimpleFileOptions::default();
                zip.start_file(*name, how).unwrap();
                zip.write_all(all).unwrap();
            }
            zip.finish().unwrap().into_inner()
        };
        let game = put(
            &own.0,
            "game.zip",
            &zipped(&[("read me.txt", b"no"), ("in/Game.gba", b"game")]),
        );
        let none = put(&own.0, "none.zip", &zipped(&[("read me.txt", b"no")]));
        let broken = put(&own.0, "broken.zip", b"PK\x03\x04 and no more");
        assert_eq!(read(&game).unwrap().unwrap(), b"game");
        assert_eq!(read(&none).unwrap(), None);
        assert_eq!(read(&broken).unwrap(), None);
        assert!(read(&own.0.join("nowhere.gba")).is_err());
        let plain = put(&own.0, "plain.gb", b"plain");
        assert_eq!(read(&plain).unwrap().unwrap(), b"plain");
        // An archive may be a little larger than a game, and a game may not.
        let large = put(&own.0, "large.gba", &vec![1; mgba_core::LARGEST + 1]);
        assert_eq!(read(&large).unwrap(), None);
    }

    #[test]
    fn a_name_is_what_people_call_it() {
        for (file, is) in [
            ("Skyland.gba", "Skyland"),
            (
                "Tobu Tobu Girl Deluxe (World) (v1.2) [!].gbc",
                "Tobu Tobu Girl Deluxe",
            ),
            ("some_home_brew.gb", "some home brew"),
            (
                "Tale of Hills, The - Second Part (Europe).gba",
                "The Tale of Hills - Second Part",
            ),
            ("(untitled).gb", "(untitled)"),
            ("口袋故事（汉化版）.gba", "口袋故事"),
            ("v1.2 final.gba", "v1.2 final"),
        ] {
            assert_eq!(name(Path::new(file)), is);
        }
    }

    #[test]
    fn an_id_is_of_what_is_in_it() {
        assert_eq!(id(b"a").len(), 24);
        assert_eq!(id(b"a"), id(b"a"));
        assert_ne!(id(b"a"), id(b"b"));
    }

    #[test]
    fn emudeck_says_where_its_games_are() {
        let own = Temporary::new();
        let settings =
            "$mode=\"expert\"\r\n$romsPath=\"C:\\Emulation\\roms\"\r\n$toolsPath=\"C:\\x\"";
        put(&own.0, "EmuDeck/settings.ps1", settings.as_bytes());
        let variable = |name: &str| (name == "APPDATA").then(|| own.0.clone());
        let emudeck = EmuDeck::find(variable).unwrap();
        assert_eq!(
            places(&emudeck.games)[0],
            Path::new("C:\\Emulation\\roms\\gba")
        );
        assert_eq!(emudeck.tools.as_deref(), Some(Path::new("C:\\x")));
        assert_eq!(emudeck.own, own.0.join("EmuDeck"));
        // One that says nothing is not in the way of the older one, and both ways of writing are read.
        let two = |name: &str| match name {
            "APPDATA" => Some(own.0.join("new")),
            _ => Some(own.0.join("old")),
        };
        let words = |games: &str| format!("\u{feff}$romsPath=\"{games}\"\r\n");
        put(&own.0, "new/EmuDeck/settings.ps1", b"$mode=\"\"");
        put(
            &own.0,
            "old/emudeck/settings.ps1",
            words("D:\\old").as_bytes(),
        );
        assert_eq!(EmuDeck::find(two).unwrap().games, Path::new("D:\\old"));
        let wide: Vec<u8> = words("D:\\新")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        put(&own.0, "new/EmuDeck/settings.ps1", &wide);
        assert_eq!(EmuDeck::find(two).unwrap().games, Path::new("D:\\新"));
        let read = |settings| EmuDeck::read("C:\\deck".into(), settings, &|_| true);
        assert_eq!(EmuDeck::find(|_| None), None);
        assert_eq!(read("$romsPath=\"\""), None);
        assert_eq!(read("$romsPath=\"$env:USERPROFILE\\roms\""), None);
        assert_eq!(read("$emulationPath=\"C:\\\""), None);
        let last = read("$romsPath=\"C:\\a\"\n$romsPath='D:\\b'").unwrap();
        assert_eq!(last.games, Path::new("D:\\b"));
        // As it writes it for a drive of the network.
        let far = r#"$VolName="\\nas\games"
$testdrive=New-PSDrive -Name "Z" -PSProvider FileSystem -Root "$VolName"
$romsPath=$testdrive.ToString() + ":\Emulation\roms"
$toolsPath=$testdrive.ToString() + ":\Emulation\tools""#;
        let far_away = read(far).unwrap();
        assert_eq!(far_away.games, Path::new("Z:\\Emulation\\roms"));
        assert_eq!(far_away.tools.unwrap(), Path::new("Z:\\Emulation\\tools"));
        // Without the letter the other computer is asked itself.
        let far_away = EmuDeck::read("C:\\deck".into(), far, &|_| false).unwrap();
        assert_eq!(far_away.games, Path::new("\\\\nas\\games\\Emulation\\roms"));
        let nowhere = far.split_once('\n').unwrap().1;
        assert_eq!(EmuDeck::read("C:\\deck".into(), nowhere, &|_| false), None);
    }
}
