//! What games of other consoles are played with. EmuDeck brings all of it at once, and nobody has to have it: a folder of the
//! person's own does for the games, and so do the emulators that they installed themselves, wherever those are.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use lang::Text;

use crate::find::{self, EmuDeck};
use crate::kept::{Folder, Shown};
use crate::sort::CONSOLES;
use crate::{esde, settings, win};

/// What is played in the panel, by ES-DE's names.
const PLAYED_HERE: [(&str, Text); 3] = [
    ("gba", Text::same("Game Boy Advance")),
    ("gb", Text::same("Game Boy")),
    ("gbc", Text::same("Game Boy Color")),
];

/// The folders in one that is laid out by consoles, and what each is for. By ES-DE's names, so that it is the same one that every
/// other program of this kind knows.
pub fn folders() -> impl Iterator<Item = (&'static str, Text)> {
    let others = CONSOLES
        .iter()
        .map(|(folder, called, _)| (*folder, *called));
    PLAYED_HERE.into_iter().chain(others)
}

/// An emulator that is known to do well for a console and is free, for whoever has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Emulator {
    pub called: &'static str,
    /// Its own page.
    pub page: &'static str,
    /// By ES-DE's name.
    pub name: &'static str,
    /// It asks for what was in the console itself.
    pub bios: bool,
}

const fn emulator(
    called: &'static str,
    page: &'static str,
    name: &'static str,
    bios: bool,
) -> Emulator {
    Emulator {
        called,
        page,
        name,
        bios,
    }
}

const DOLPHIN: Emulator = emulator("Dolphin", "https://dolphin-emu.org/", "DOLPHIN", false);
/// One for many, and it needs no parts that are downloaded afterwards.
const ARES: Emulator = emulator("ares", "https://ares-emu.net/", "ARES", false);
const EMULATORS: [(&str, Emulator); 21] = [
    (
        "psp",
        emulator("PPSSPP", "https://www.ppsspp.org/", "PPSSPP", false),
    ),
    (
        "ps2",
        emulator("PCSX2", "https://pcsx2.net/", "PCSX2", true),
    ),
    (
        "psx",
        emulator(
            "DuckStation",
            "https://github.com/stenzek/duckstation",
            "DUCKSTATION",
            true,
        ),
    ),
    (
        "nds",
        emulator("melonDS", "https://melonds.kuribo64.net/", "MELONDS", false),
    ),
    (
        "n3ds",
        emulator("Azahar", "https://azahar-emu.org/", "AZAHAR", false),
    ),
    ("gc", DOLPHIN),
    ("wii", DOLPHIN),
    (
        "wiiu",
        emulator("Cemu", "https://cemu.info/", "CEMU", false),
    ),
    ("n64", ARES),
    ("snes", ARES),
    ("nes", ARES),
    ("megadrive", ARES),
    (
        "dreamcast",
        emulator(
            "Flycast",
            "https://github.com/flyinghead/flycast",
            "FLYCAST",
            false,
        ),
    ),
    (
        "saturn",
        emulator("Ymir", "https://github.com/StrikerX3/Ymir", "YMIR", true),
    ),
    ("megacd", Emulator { bios: true, ..ARES }),
    ("mastersystem", ARES),
    ("gamegear", ARES),
    ("pcengine", ARES),
    (
        "arcade",
        emulator("MAME", "https://www.mamedev.org/", "MAME", false),
    ),
    ("xbox", emulator("xemu", "https://xemu.app/", "XEMU", true)),
    (
        "ps3",
        emulator("RPCS3", "https://rpcs3.net/", "RPCS3", true),
    ),
];

/// The one to install for a console, by ES-DE's name for it.
pub fn emulator_for(system: &str) -> Option<Emulator> {
    let one = EMULATORS.iter().find(|(s, _)| *s == system);
    one.map(|(_, e)| *e)
}

/// ES-DE where its own installer puts it, and what it keeps for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alone {
    pub program: PathBuf,
    pub data: PathBuf,
}

impl Alone {
    fn here() -> Option<Alone> {
        let of = |name| std::env::var_os(name).map(PathBuf::from);
        let program = of("ProgramFiles")?.join("ES-DE");
        let data = of("USERPROFILE")?.join("ES-DE");
        program
            .join("ES-DE.exe")
            .is_file()
            .then_some(Alone { program, data })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    pub deck: Option<EmuDeck>,
    pub alone: Option<Alone>,
    /// The folders that the person gave.
    pub own: Vec<PathBuf>,
    /// The one that is made for whoever has none.
    pub made: Option<PathBuf>,
    /// Emulators that the person showed, the last one first.
    pub shown: Vec<Shown>,
    /// Emulators are looked for on all of this computer.
    pub wide: bool,
}

impl Setup {
    pub fn here(folder: &Folder) -> Setup {
        Setup {
            deck: EmuDeck::here(),
            alone: Alone::here(),
            made: settings::made(win::documents().as_deref()),
            wide: true,
            ..Setup::default()
        }
        .with(folder)
    }

    /// With what the person gave, as it is written down now.
    pub fn with(mut self, folder: &Folder) -> Setup {
        let places = folder.places().into_iter();
        self.own = places.filter(|p| !find::is_game(p)).collect();
        self.shown = folder.emulators();
        self
    }

    /// The first of the person's folders that is laid out by consoles. None of the network is asked.
    pub fn laid_out(&self) -> Option<PathBuf> {
        let has = |place: &&PathBuf| {
            !win::is_far(place) && folders().any(|(f, _)| place.join(f).is_dir())
        };
        self.own.iter().find(has).cloned()
    }
}

/// Where programs are mostly put, and what is in the folders there.
fn places() -> Vec<PathBuf> {
    let of = |name| std::env::var_os(name).map(PathBuf::from);
    let mut places: Vec<_> = ["ProgramFiles", "ProgramFiles(x86)", "APPDATA"]
        .into_iter()
        .filter_map(of)
        .collect();
    places.extend(of("LOCALAPPDATA").map(|p| p.join("Programs")));
    for letter in ('A'..='Z').filter(|l| win::is_fixed(*l)) {
        let root = PathBuf::from(format!("{letter}:\\"));
        places.extend(["", "Emulators", "Games"].map(|f| root.join(f)));
    }
    let steam = of("ProgramFiles(x86)").map(|p| p.join("Steam/steamapps/common"));
    places.extend(steam);
    // Windows may have some of a person's folders on the network.
    places.retain(|p| !win::is_far(p));
    places
}

fn is_program(path: &Path) -> bool {
    esde::kind(path) == "exe"
}

/// The programs on this computer: those that Windows' menu and the desktop have, and those in the usual places.
pub fn programs() -> Vec<PathBuf> {
    let of = |name| std::env::var_os(name).map(PathBuf::from);
    let menus = ["APPDATA", "ProgramData"]
        .into_iter()
        .filter_map(of)
        .map(|p| p.join("Microsoft/Windows/Start Menu/Programs"));
    let mut links = Vec::new();
    for menu in menus.chain(win::desktop()).filter(|m| !win::is_far(m)) {
        esde::look(&menu, &["lnk".into()], 3, &mut links);
    }
    let mut programs = win::lead_to(&links);
    programs.retain(|p| is_program(p) && !win::is_far(p) && p.is_file());

    let inside = |folder: &Path| {
        let all = std::fs::read_dir(folder).ok().into_iter().flatten();
        all.flatten().map(|e| e.path())
    };
    let folders: BTreeSet<_> = places().iter().flat_map(|p| inside(p)).collect();
    for folder in folders.iter().filter(|f| f.is_dir()) {
        programs.extend(inside(folder).filter(|p| is_program(p)));
    }
    programs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::Temporary;

    #[test]
    fn a_folder_by_consoles_is_known() {
        let own = Temporary::new();
        let [one, two] = ["one", "two"].map(|f| own.0.join(f));
        std::fs::create_dir_all(one.join("mine")).unwrap();
        std::fs::create_dir_all(two.join("PSP")).unwrap();
        let mut setup = Setup {
            own: vec![one.clone(), two.clone()],
            ..Setup::default()
        };
        assert_eq!(setup.laid_out(), Some(two));
        setup.own.pop();
        assert_eq!(setup.laid_out(), None);
    }

    /// Whatever is made or said to be installed is what the lists have.
    #[test]
    fn every_console_has_an_emulator_that_the_lists_know() {
        for (system, _) in folders() {
            let own = matches!(system, "gba" | "gb" | "gbc");
            let emulator = emulator_for(system);
            assert_eq!(emulator.is_none(), own, "{system}");
            if let Some(emulator) = emulator {
                assert!(esde::tests::plays(system, emulator.name), "{system}");
            }
        }
    }

    /// What there is on this computer, for looking at it.
    #[test]
    #[ignore = "looks at the programs of this computer"]
    fn mine() {
        let began = std::time::Instant::now();
        let all = programs();
        println!("{} programs in {:?}", all.len(), began.elapsed());
        for (_, emulator) in EMULATORS {
            let found = esde::tests::finds(emulator.name);
            println!("{}: {found:?}", emulator.called);
        }
    }
}
