//! The page of 我的扩展: which folders the games are read from. The panel may be open beside it, so nothing of it is held here: what
//! is shown is what is on the disk.

use std::path::{Path, PathBuf};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Confirm, Group, Kind, Page, Preview, Row, Style, Value};
use lang::{tr, trf, Text};
use sha2::{Digest, Sha256};

use crate::esde;
use crate::kept::{Folder, Front, CANNOT};
use crate::looks::Looks;
use crate::setup::{self, Setup};
use crate::share::Found;
use crate::win;

/// The folder that is made for whoever has none, in the person's documents, and what is in it.
const MADE: Text = Text::new("复古游戏", "Retro Games");
/// What says there which folder is for what: their names are those of every other program, and not of people.
const ABOUT: Text = Text::new(
    "哪个文件夹放哪台主机.txt",
    "Which folder is for which console.txt",
);
/// How many folders are shown at a time.
const SHOWN: usize = 30;
/// What it means that a folder is not read any more.
const FORGET: Text = Text::new("不再读取", "Stop Reading");
const FORGETS: Text =
    Text::new(
        "文件、存档和进度都不会删除，再添加就回来了。别的文件夹里也有的游戏，会继续留在游戏库。",
        "Your files, saves, and progress aren’t deleted. To bring the games back, add the folder again. Games that are also in another folder stay in the library."
    );

const OPEN: Text = Text::new("打开", "Open");

/// What a row asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    Add,
    Make,
    Open(PathBuf),
    /// Another folder in place of this one.
    Change(PathBuf),
    Forget(PathBuf),
    /// The folder with what is saved here, and the one with what was written over. Each may not be there yet.
    Saves(PathBuf),
    /// The next of the folders, where there are more than are shown at a time.
    Next,
}

/// The folder for whoever has none. None when Windows does not say where the documents are.
pub fn made(documents: Option<&Path>) -> Option<PathBuf> {
    documents.map(|d| {
        // One that was made in another language is the person's all the same.
        let made = MADE.both().map(|name| d.join(name));
        let there = made.into_iter().find(|m| m.is_dir());
        there.unwrap_or_else(|| d.join(MADE.s()))
    })
}

/// Makes that folder, or finds it there, and has it read from now on.
pub fn make(folder: &Folder, made: Option<PathBuf>) -> Result<PathBuf, Text> {
    let made = made.ok_or(Text::new(
        "找不到「文档」文件夹，请用「添加文件夹」选一个",
        "Couldn’t find your Documents folder. Use Add Folder to choose one",
    ))?;
    // For every program that shows it: with the mark in front, and lines as Windows has them.
    let mut about = String::from(tr!(
        "\u{feff}把游戏放进对应的文件夹，打开复古游戏就会出现。\r\n\r\n",
        "\u{feff}Put each game in the folder for its console. It shows up when you open Retro Games.\r\n\r\n"
    ));
    let make = || {
        for (console, called) in setup::folders() {
            std::fs::create_dir_all(made.join(console))?;
            about += &format!("{console}\t{called}\r\n");
        }
        if !ABOUT.both().iter().any(|name| made.join(name).exists()) {
            std::fs::write(made.join(ABOUT.s()), about)?;
        }
        folder.add_places(std::slice::from_ref(&made))
    };
    make().map_err(|_| CANNOT)?;
    Ok(made)
}

/// A row's name for a folder: the same however many others come and go.
fn mark(place: &Path) -> String {
    let all = Sha256::digest(place.to_string_lossy().as_bytes());
    all.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// What fits into a line. The end of a path says more than its beginning.
fn line(text: &str, most: usize) -> String {
    let clean: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
    match clean.len() > most {
        true => {
            let rest = &clean[clean.len() + 1 - most..];
            std::iter::once('…').chain(rest.iter().copied()).collect()
        }
        false => clean.into_iter().collect(),
    }
}

fn button(label: &str) -> Kind {
    Kind::Button {
        label: label.into(),
        danger: false,
        busy: false,
        confirm: None,
    }
}

fn row(id: String, title: &str, detail: &str, kind: Kind) -> Row {
    Row {
        id,
        title: line(title, 80),
        detail: line(detail, 300),
        off: false,
        kind,
    }
}

const FRONT: Text = Text::new("打开时显示", "Show when opened");
const WALL: &str = "wall";
const ES_DE: &str = "es-de";

/// What is not in the folder.
#[derive(Clone, Debug, Default)]
pub struct Now {
    /// What the panel can show, for whoever has ES-DE.
    pub looks: Option<Looks>,
    /// The emulators that saves are shared with, once they were looked for.
    pub found: Found,
    /// A window to choose a folder in is open.
    pub asks: bool,
    /// How often the person asked for the next folders.
    pub turned: usize,
}

pub fn page(folder: &Folder, setup: &Setup, now: &Now) -> Page {
    let mut page = Page::new();
    if let Some(looks) = &now.looks {
        let [light, dark] = [0, 1].map(|n| page.picture(&looks.wall[n]));
        let es_de = page.picture(&looks.es_de);
        let style = |id: &str, title: &str, preview| Style {
            id: id.into(),
            title: title.into(),
            preview,
        };
        let kind = Kind::Styles {
            options: vec![
                style(
                    WALL,
                    tr!("照片墙", "Photo wall"),
                    Preview::picture(light, Some(dark)),
                ),
                style(ES_DE, "ES-DE", Preview::picture(es_de, None)),
            ],
            chosen: match folder.front() {
                Front::Wall => WALL,
                Front::EsDe => ES_DE,
            }
            .into(),
        };
        page.groups.push(Group {
            title: FRONT.into(),
            rows: vec![row("front".into(), FRONT.s(), "", kind)],
            note: tr!(
                "照片墙里的 GBA、GB、GBC 游戏直接在面板里玩。ES-DE 照你原来的主题和设置，游戏都由它自己的模拟器打开。",
                "On the photo wall, GBA, GB, and GBC games play right in the panel. ES-DE keeps your theme and settings, and opens every game in its own emulators."
            )
                .into(),
            ..Group::default()
        });
    }
    let mut rows = Vec::new();
    let roms = esde::roms(setup);
    if let Some(roms) = &roms {
        let words = match setup.deck {
            Some(_) => tr!("EmuDeck（自动找到）", "EmuDeck (found automatically)"),
            None => tr!("ES-DE（自动找到）", "ES-DE (found automatically)"),
        };
        let open = button(OPEN.s());
        rows.push(row("emudeck".into(), words, &roms.to_string_lossy(), open));
    }
    let (files, folders): (Vec<_>, Vec<_>) = folder
        .places()
        .into_iter()
        .partition(|p| crate::find::is_game(p));
    let parts = folders.len().div_ceil(SHOWN).max(1);
    let first = now.turned % parts * SHOWN;
    let mut each = Vec::new();
    for place in folders.iter().skip(first).take(SHOWN) {
        let (mark, path) = (mark(place), place.to_string_lossy());
        let name = place.file_name().map(|n| n.to_string_lossy());
        let name = name.unwrap_or_else(|| path.clone());
        let gone = win::is_gone(place);
        let (value, level) = match gone {
            true => (tr!("找不到", "Not found"), Level::Warning),
            false => ("", Level::Info),
        };
        let link = Kind::Link {
            page: format!("place-{mark}"),
            value: value.into(),
            level,
        };
        let link = row(format!("place-{mark}"), &name, &path, link);
        // One that is not there has to be looked after.
        rows.push(match gone {
            true => link.clone(),
            false => row(format!("open-{mark}"), &name, &path, button(OPEN.s())),
        });
        each.push(Row {
            id: format!("of-{mark}"),
            ..link
        });
        let change = Kind::Button {
            label: tr!("选择…", "Choose…").into(),
            danger: false,
            busy: now.asks,
            confirm: None,
        };
        let forget = Kind::Button {
            label: String::new(),
            danger: true,
            busy: false,
            confirm: Some(Confirm {
                text: FORGETS.into(),
                action: FORGET.into(),
            }),
        };
        let words = tr!(
            "游戏搬到别处了，或想改用另一个文件夹",
            "If you moved your games, or want to use a different folder"
        );
        let groups = [
            vec![row(
                format!("change-{mark}"),
                tr!("更换文件夹", "Change folder"),
                words,
                change,
            )],
            vec![row(format!("forget-{mark}"), FORGET.s(), "", forget)],
        ];
        let groups = groups.map(|rows| Group {
            rows,
            ..Group::default()
        });
        page = page.page(&format!("place-{mark}"), &line(&name, 80), groups.into());
    }
    if parts > 1 {
        let last = folders.len().min(first + SHOWN);
        let title = trf!(
            "第 {}–{last} 个，一共 {} 个",
            "Folders {}–{last} of {}",
            first + 1,
            folders.len()
        );
        rows.push(row(
            "next".into(),
            &title,
            "",
            button(tr!("看后面的", "Show Next")),
        ));
    }
    let add = Kind::Button {
        label: tr!("添加…", "Add…").into(),
        danger: false,
        busy: now.asks,
        confirm: None,
    };
    let words = tr!(
        "放在哪里、叫什么名字都可以，里面的文件夹也会一起找",
        "It can be anywhere and have any name. Folders inside it are searched, too"
    );
    rows.push(row(
        "add".into(),
        tr!("添加文件夹", "Add folder"),
        words,
        add,
    ));
    if !each.is_empty() {
        let title = tr!("更换或不再读取文件夹", "Change or stop reading folders");
        let link = Kind::Link {
            page: "folders".into(),
            value: String::new(),
            level: Level::Info,
        };
        rows.push(row("folders".into(), title, "", link));
        let all = Group {
            rows: each,
            ..Group::default()
        };
        page = page.page("folders", title, vec![all]);
    }
    if roms.is_none() && folders.is_empty() {
        // One that is there already may be called as in the other language.
        let name = setup.made.as_ref().and_then(|m| m.file_name());
        let name = name.map_or(MADE.s().into(), |n| n.to_string_lossy());
        let words = trf!(
            "在「文档」里建好「{name}」，里面每台主机一个文件夹，把游戏放进去就行",
            "Creates “{name}” in Documents, with a folder for each console. Then put your games in"
        );
        rows.push(row(
            "make".into(),
            tr!("还没有游戏文件夹？", "No games folder yet?"),
            &words,
            button(tr!("建一个", "Create")),
        ));
    }
    let mut note = vec![String::from(tr!(
        "新放进去的游戏，下次打开就会出现。",
        "New games show up the next time you open the panel."
    ))];
    if !files.is_empty() {
        note.push(trf!(
            zh: ("另外还读取单独加入的 {} 个游戏文件。", files.len()),
            en: (
                "{} you added one by one {} read, too.",
                lang::count(files.len(), "game file", "game files"),
                if files.len() == 1 { "is" } else { "are" }
            )
        ));
    }
    note.push(tr!(
        "PSP、PS2 等其他主机的游戏，拖进面板就会问你要不要移到对的文件夹。",
        "When you drag in games for PSP, PS2, and other consoles, you’re asked whether to move them to the right folder."
    ).into());
    if setup.deck.is_none() {
        let words = tr!(
            "它们用你电脑上的模拟器打开，还没装的会告诉你去哪里装。",
            "They open in the emulators on this PC. If one is missing, you’re told where to get it."
        );
        note.push(words.into());
    }
    let note = note.join(lang::gap());
    page.groups.push(Group {
        title: tr!("游戏文件夹", "Games folders").into(),
        rows,
        note,
        ..Group::default()
    });
    page.groups.push(saves(folder, &now.found));
    page
}

/// Where the saves are, and which of them go along to another emulator.
fn saves(folder: &Folder, found: &Found) -> Group {
    let opens = |id: &str, title: &str, place: &Path| {
        let path = place.to_string_lossy();
        row(id.into(), title, &path, button(OPEN.s()))
    };
    let mut rows = vec![opens(
        "saves",
        tr!("这里的存档", "Saves from here"),
        &folder.saves(),
    )];
    let others = [
        ("retroarch", "RetroArch", found.retroarch()),
        ("mgba", "mGBA", found.mgba()),
    ];
    for (id, name, place) in others {
        let title = trf!("{name} 的存档", "{name} saves");
        rows.extend(place.map(|place| opens(id, &title, place)));
    }
    let backups = folder.backups();
    if backups.is_dir() {
        let title = tr!("被换下来的存档", "Replaced saves");
        rows.push(opens("backups", title, &backups));
    }
    let note = [
        tr!(
            "在游戏里存的进度，和 RetroArch（包括 EmuDeck 里的）、mGBA 互相接着用，以后才装的也一样。两边都往下玩过时会问你用哪份，换下来的都会留着。",
            "Progress you save in a game carries over to and from RetroArch (including EmuDeck’s) and mGBA, even if you install them later. If you played in both places, you’re asked which save to use, and the replaced one is kept."
        ),
        tr!(
            "「存下这里」记的是模拟器自己那一刻的状态，别的模拟器读不了。想换过去接着玩，先在游戏里存一次。",
            "Moments you keep with the Save button while paused are the emulator’s own state, which others can’t read. To continue elsewhere, save in the game first."
        ),
    ];
    Group {
        title: tr!("存档", "Saves").into(),
        rows,
        note: note.join(lang::gap()),
        ..Group::default()
    }
}

/// What was chosen for the panel to show.
pub fn front(id: &str, value: &Value) -> Option<Front> {
    match value {
        Value::Chosen(which) if id == "front" => match which.as_str() {
            WALL => Some(Front::Wall),
            ES_DE => Some(Front::EsDe),
            _ => None,
        },
        _ => None,
    }
}

/// What the button `id` is for. None when its folder is not there any more.
pub fn wish(id: &str, folder: &Folder, setup: &Setup, found: &Found) -> Option<Wish> {
    let place = |of: &str| folder.places().into_iter().find(|p| mark(p) == of);
    match id.split_once('-') {
        Some(("open", of)) => place(of).map(Wish::Open),
        Some(("change", of)) => place(of).map(Wish::Change),
        Some(("forget", of)) => place(of).map(Wish::Forget),
        _ => match id {
            "emudeck" => esde::roms(setup).map(Wish::Open),
            "add" => Some(Wish::Add),
            "make" => Some(Wish::Make),
            "next" => Some(Wish::Next),
            "saves" => Some(Wish::Saves(folder.saves())),
            "backups" => Some(Wish::Saves(folder.backups())),
            "retroarch" => found.retroarch().map(|p| Wish::Open(p.into())),
            "mgba" => found.mgba().map(|p| Wish::Open(p.into())),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::kept::tests::Temporary;

    /// Where no other emulator is known of.
    fn wish(id: &str, folder: &Folder, setup: &Setup) -> Option<Wish> {
        super::wish(id, folder, setup, &Found::default())
    }

    fn titles(page: &Page) -> Vec<&str> {
        let rows = page.groups.iter().flat_map(|g| &g.rows);
        rows.map(|r| r.title.as_str()).collect()
    }

    #[test]
    fn whoever_has_no_folder_has_one_made() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0.join("own"));
        let shown = page(&folder, &Setup::default(), &Now::default());
        assert_eq!(shown.check(0), Ok(()));
        assert_eq!(
            titles(&shown),
            ["添加文件夹", "还没有游戏文件夹？", "这里的存档"]
        );
        assert_eq!(wish("make", &folder, &Setup::default()), Some(Wish::Make));
        assert!(make(&folder, None).is_err() && folder.places().is_empty());

        let documents = own.0.join("Documents");
        let place = make(&folder, made(Some(&documents))).unwrap();
        assert!(place.starts_with(&documents) && place.join("gbc").is_dir());
        let about = std::fs::read_to_string(place.join(ABOUT.s())).unwrap();
        assert!(place.join("psx").is_dir() && about.contains("psx\tPS1\r\n"));
        // Once more is the same one.
        std::fs::write(place.join("gba/mine.gba"), b"x").unwrap();
        assert_eq!(make(&folder, made(Some(&documents))), Ok(place.clone()));
        assert!(place.join("gba/mine.gba").is_file());
        assert_eq!(folder.places(), [place]);
        assert_eq!(
            titles(&page(&folder, &Setup::default(), &Now::default())),
            [
                "复古游戏",
                "添加文件夹",
                "更换或不再读取文件夹",
                "这里的存档"
            ]
        );
    }

    /// What was made in another language is used, and called what it is called.
    #[test]
    fn the_folder_that_is_made_is_the_one_that_is_named() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0.join("own"));
        let documents = own.0.join("Documents");
        let named = |lang| {
            lang::with(lang, || {
                let setup = Setup {
                    made: made(Some(&documents)),
                    ..Setup::default()
                };
                let page = page(&folder, &setup, &Now::default());
                page.row("make").unwrap().detail.clone()
            })
        };
        let (zh, en) = (lang::Lang::Zh, lang::Lang::En);
        assert!(named(zh).starts_with("在「文档」里建好「复古游戏」，"));
        assert!(named(en).starts_with("Creates “Retro Games” in"));
        for (there, other) in [("复古游戏", "Retro Games"), ("Retro Games", "复古游戏")] {
            std::fs::create_dir_all(documents.join(there)).unwrap();
            for lang in [zh, en] {
                let said = named(lang);
                assert!(said.contains(there) && !said.contains(other), "{said}");
            }
            std::fs::remove_dir(documents.join(there)).unwrap();
        }
    }

    #[test]
    fn folders_are_opened_and_forgotten_by_their_own_rows() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0.join("own"));
        let (one, two) = (own.0.join("one"), own.0.join("gone"));
        std::fs::create_dir_all(&one).unwrap();
        let file = own.0.join("Alone.gba");
        folder
            .add_places(&[one.clone(), two.clone(), file.clone(), one.clone()])
            .unwrap();
        let deck = crate::esde::tests::deck(&own);
        let shown = page(
            &folder,
            &(&deck).into(),
            &Now {
                asks: true,
                ..Now::default()
            },
        );
        assert_eq!(shown.check(0), Ok(()));
        assert_eq!(
            titles(&shown),
            [
                "EmuDeck（自动找到）",
                "one",
                "gone",
                "添加文件夹",
                "更换或不再读取文件夹",
                "这里的存档"
            ]
        );
        // Each has a page of its own.
        let all: Vec<_> = shown.pages.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(all, ["one", "gone", "更换或不再读取文件夹"]);
        let each = &shown.pages[2].groups[0].rows;
        assert_eq!(each.len(), 2);
        assert!(shown.groups[0].note.contains("1 个游戏文件"));
        assert!(!shown.takes("add", &ft_plugin_guest::core::settings::Value::Pressed));
        let pressed = Value::Pressed;
        let opens = |place: &Path| shown.takes(&format!("open-{}", mark(place)), &pressed);
        assert_eq!((opens(&one), opens(&two)), (true, false));
        // One window to choose a folder in is enough.
        let changes = |shown: &Page| shown.takes(&format!("change-{}", mark(&two)), &pressed);
        assert!(!changes(&shown) && changes(&page(&folder, &Setup::default(), &Now::default())));

        let asks = |what: &str, place: &Path| {
            wish(
                &format!("{what}-{}", mark(place)),
                &folder,
                &Setup::default(),
            )
        };
        assert_eq!(asks("open", &one), Some(Wish::Open(one.clone())));
        assert_eq!(asks("forget", &two), Some(Wish::Forget(two.clone())));
        assert_eq!(asks("change", &two), Some(Wish::Change(two.clone())));
        // Another one stands where it stood, also when that is there already.
        let other = own.0.join("other");
        folder.change_place(&two, &other).unwrap();
        assert_eq!(asks("change", &two), None);
        assert_eq!(folder.places(), [one.clone(), other.clone(), file.clone()]);
        folder.change_place(&other, &one).unwrap();
        assert_eq!(folder.places(), [one.clone(), file.clone()]);
        folder.change_place(&one, &one).unwrap();
        assert_eq!(folder.places(), [one.clone(), file.clone()]);
        folder.forget_place(&one).unwrap();
        assert_eq!(asks("forget", &one), None);
        assert_eq!(folder.places(), [file]);
        assert_eq!(
            wish("emudeck", &folder, &(&deck).into()),
            Some(Wish::Open(deck.games.clone()))
        );
        assert_eq!(wish("emudeck", &folder, &Setup::default()), None);
    }

    #[test]
    fn every_folder_can_be_forgotten_however_many_there_are() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        let all: Vec<_> = (0..401).map(|n| own.0.join(n.to_string())).collect();
        folder.add_places(&all).unwrap();
        let deck = crate::esde::tests::deck(&own);
        let mut seen = 0;
        for turned in 0..14 {
            let shown = page(
                &folder,
                &(&deck).into(),
                &Now {
                    turned,
                    ..Now::default()
                },
            );
            assert_eq!(shown.check(0), Ok(()));
            for place in all.iter().skip(turned * SHOWN).take(SHOWN) {
                let pressed = ft_plugin_guest::core::settings::Value::Pressed;
                assert!(shown.takes(&format!("forget-{}", mark(place)), &pressed));
                seen += 1;
            }
        }
        assert_eq!(seen, all.len());
        let titled = |turned| {
            titles(&page(
                &folder,
                &Setup::default(),
                &Now {
                    turned,
                    ..Now::default()
                },
            ))
            .join(" ")
        };
        assert!(titled(13).contains("第 391–401 个，一共 401 个"));
        // After the last come the first again, also when some went meanwhile.
        assert_eq!(titled(14), titled(0));
        assert_eq!(wish("next", &folder, &Setup::default()), Some(Wish::Next));
        for place in &all[SHOWN..] {
            folder.forget_place(place).unwrap();
        }
        assert!(!titled(3).contains("一共"));
    }

    #[test]
    fn what_the_panel_shows_is_asked_of_whoever_has_es_de() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        assert_eq!(
            titles(&page(&folder, &Setup::default(), &Now::default())).len(),
            3
        );
        let has = Now {
            looks: Some(Looks {
                wall: [vec![1], vec![2; 2]].map(Arc::new),
                es_de: Arc::new(vec![3; 3]),
            }),
            ..Now::default()
        };
        let chosen = || {
            let shown = page(&folder, &Setup::default(), &has);
            // As it is sent.
            let sizes = shown.pictures.iter().map(|p| p.len() as u32).collect();
            let sent = Page {
                images: sizes,
                ..shown.clone()
            };
            let all = shown.pictures.iter().map(Vec::len).sum();
            assert_eq!(sent.check(all), Ok(()));
            match &shown.groups[0].rows[0].kind {
                Kind::Styles { chosen, .. } => chosen.clone(),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(chosen(), WALL);
        let choose = |id: &str, which: &str| front(id, &Value::Chosen(which.into()));
        folder.set_front(choose("front", ES_DE).unwrap()).unwrap();
        assert_eq!((folder.front(), chosen().as_str()), (Front::EsDe, ES_DE));
        assert_eq!(choose("front", WALL), Some(Front::Wall));
        assert_eq!((choose("front", "x"), choose("add", WALL)), (None, None));
        // What cannot be read is the wall.
        std::fs::write(own.0.join("front.json"), "x").unwrap();
        assert_eq!(folder.front(), Front::Wall);
    }

    #[test]
    fn the_saves_are_opened_where_they_are() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        let setup = Setup::default();
        let found = crate::share::tests::found(&own.0);
        let now = Now {
            found: found.clone(),
            ..Now::default()
        };
        let saves = |now: &Now| {
            let page = page(&folder, &setup, now);
            assert_eq!(page.check(0), Ok(()));
            let group = page.groups.last().unwrap();
            assert!(group.note.contains("存下这里"));
            let ids = group.rows.iter().map(|r| r.id.clone());
            ids.collect::<Vec<_>>()
        };
        assert_eq!(saves(&Now::default()), ["saves"]);
        assert_eq!(saves(&now), ["saves", "retroarch"]);
        std::fs::create_dir_all(folder.backups()).unwrap();
        assert_eq!(saves(&now), ["saves", "retroarch", "backups"]);
        let wish = |id: &str| super::wish(id, &folder, &setup, &found);
        assert_eq!(wish("saves"), Some(Wish::Saves(own.0.join("saves"))));
        assert_eq!(wish("backups"), Some(Wish::Saves(own.0.join("backups"))));
        let theirs = found.retroarch().unwrap().to_path_buf();
        assert_eq!(wish("retroarch"), Some(Wish::Open(theirs)));
        assert_eq!(wish("mgba"), None);
    }

    #[test]
    fn a_long_path_keeps_its_end() {
        assert_eq!(line("abcdef", 6), "abcdef");
        assert_eq!(line("abcdef\n", 4), "…def");
    }

    #[test]
    fn the_page_and_the_folder_are_in_english_too() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0.join("own"));
        let documents = own.0.join("Documents");
        let said = |folder: &Folder, setup: &Setup, now: &Now| {
            let page = page(folder, setup, now);
            let sizes = page.pictures.iter().map(|p| p.len() as u32).collect();
            let all = page.pictures.iter().map(Vec::len).sum();
            let sent = Page {
                images: sizes,
                ..page
            };
            assert_eq!(sent.check(all), Ok(()));
            let said = format!("{sent:?}");
            // The folder the test is in may be called anything.
            let own = format!("{:?}", own.0);
            let ours = said.replace(own.trim_matches('"'), "");
            assert!(!lang::has_chinese(&ours), "{said}");
            said
        };
        let place = lang::with(lang::Lang::En, || {
            said(&folder, &Setup::default(), &Now::default());
            let place = make(&folder, made(Some(&documents))).unwrap();
            assert!(place.ends_with("Retro Games"));
            let about = std::fs::read_to_string(place.join(ABOUT.s())).unwrap();
            assert!(about.contains("snes\tSNES\r\n") && !lang::has_chinese(&about));
            let all: Vec<_> = (0..40).map(|n| own.0.join(n.to_string())).collect();
            folder.add_places(&all).unwrap();
            folder.add_places(&[own.0.join("Alone.gba")]).unwrap();
            let deck = crate::esde::tests::deck(&own);
            let has = Now {
                looks: Some(Looks {
                    wall: [vec![1], vec![2; 2]].map(Arc::new),
                    es_de: Arc::new(vec![3; 3]),
                }),
                found: crate::share::tests::found(&own.0),
                ..Now::default()
            };
            std::fs::create_dir_all(folder.backups()).unwrap();
            let words = said(&folder, &(&deck).into(), &has);
            assert!(words.contains("Folders 1–30 of 41"), "{words}");
            assert!(words.contains("1 game file you added one by one is read, too. When"));
            place
        });
        // In another language it is the same folder, with one file about it.
        assert_eq!(made(Some(&documents)), Some(place.clone()));
        make(&folder, made(Some(&documents))).unwrap();
        assert!(!place.join(ABOUT.both()[0]).exists());
    }
}
