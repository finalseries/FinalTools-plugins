//! The page of 我的扩展: which folders the games are read from. The panel may be open beside it, so nothing of it is held here: what
//! is shown is what is on the disk.

use std::path::{Path, PathBuf};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Confirm, Group, Kind, Page, Preview, Row, Style, Value};
use sha2::{Digest, Sha256};

use crate::esde;
use crate::kept::{Folder, Front, CANNOT};
use crate::looks::Looks;
use crate::setup::{self, Setup};
use crate::win;

/// The folder that is made for whoever has none, in the person's documents, and what is in it.
const MADE: &str = "复古游戏";
/// What says there which folder is for what: their names are those of every other program, and not of people.
const ABOUT: &str = "哪个文件夹放哪台主机.txt";
/// How many folders are shown at a time.
const SHOWN: usize = 30;
/// What it means that a folder is not read any more.
const FORGET: &str = "不再读取";
const FORGETS: &str =
    "文件、存档和进度都不会删除，再添加就回来了。别的文件夹里也有的游戏，会继续留在游戏库。";

/// What a row asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    Add,
    Make,
    Open(PathBuf),
    /// Another folder in place of this one.
    Change(PathBuf),
    Forget(PathBuf),
    /// The next of the folders, where there are more than are shown at a time.
    Next,
}

/// The folder for whoever has none. None when Windows does not say where the documents are.
pub fn made(documents: Option<&Path>) -> Option<PathBuf> {
    documents.map(|d| d.join(MADE))
}

/// Makes that folder, or finds it there, and has it read from now on.
pub fn make(folder: &Folder, made: Option<PathBuf>) -> Result<PathBuf, String> {
    let made = made.ok_or("找不到「文档」文件夹，请用「添加文件夹」选一个")?;
    // For every program that shows it: with the mark in front, and lines as Windows has them.
    let mut about = String::from("\u{feff}把游戏放进对应的文件夹，打开复古游戏就会出现。\r\n\r\n");
    let make = || {
        for (console, called) in setup::folders() {
            std::fs::create_dir_all(made.join(console))?;
            about += &format!("{console}\t{called}\r\n");
        }
        let file = made.join(ABOUT);
        if !file.exists() {
            std::fs::write(file, about)?;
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

const FRONT: &str = "打开时显示";
const WALL: &str = "wall";
const ES_DE: &str = "es-de";

/// What is not in the folder.
#[derive(Clone, Debug, Default)]
pub struct Now {
    /// What the panel can show, for whoever has ES-DE.
    pub looks: Option<Looks>,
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
                style(WALL, "照片墙", Preview::picture(light, Some(dark))),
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
            rows: vec![row("front".into(), FRONT, "", kind)],
            note: "照片墙里的 GBA、GB、GBC 游戏直接在面板里玩。ES-DE 照你原来的主题和设置，游戏都由它自己的模拟器打开。"
                .into(),
            ..Group::default()
        });
    }
    let mut rows = Vec::new();
    let roms = esde::roms(setup);
    if let Some(roms) = &roms {
        let words = match setup.deck {
            Some(_) => "EmuDeck（自动找到）",
            None => "ES-DE（自动找到）",
        };
        let open = button("打开文件夹");
        rows.push(row("emudeck".into(), words, &roms.to_string_lossy(), open));
    }
    let (files, folders): (Vec<_>, Vec<_>) = folder
        .places()
        .into_iter()
        .partition(|p| crate::find::is_game(p));
    let parts = folders.len().div_ceil(SHOWN).max(1);
    let first = now.turned % parts * SHOWN;
    for place in folders.iter().skip(first).take(SHOWN) {
        let (mark, path) = (mark(place), place.to_string_lossy());
        let name = place.file_name().map(|n| n.to_string_lossy());
        let name = name.unwrap_or_else(|| path.clone());
        let gone = win::is_gone(place);
        let (value, level) = match gone {
            true => ("找不到", Level::Warning),
            false => ("", Level::Info),
        };
        let link = Kind::Link {
            page: format!("place-{mark}"),
            value: value.into(),
            level,
        };
        rows.push(row(format!("place-{mark}"), &name, &path, link));
        let mut open = row(format!("open-{mark}"), "打开文件夹", &path, button("打开"));
        open.off = gone;
        let change = Kind::Button {
            label: "选择…".into(),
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
        let words = "游戏搬到别处了，或想改用另一个文件夹";
        let groups = [
            vec![
                open,
                row(format!("change-{mark}"), "更换文件夹", words, change),
            ],
            vec![row(format!("forget-{mark}"), FORGET, "", forget)],
        ];
        let groups = groups.map(|rows| Group {
            rows,
            ..Group::default()
        });
        page = page.page(&format!("place-{mark}"), &line(&name, 80), groups.into());
    }
    if parts > 1 {
        let last = folders.len().min(first + SHOWN);
        let title = format!("第 {}–{last} 个，一共 {} 个", first + 1, folders.len());
        rows.push(row("next".into(), &title, "", button("看后面的")));
    }
    let add = Kind::Button {
        label: "添加…".into(),
        danger: false,
        busy: now.asks,
        confirm: None,
    };
    let words = "放在哪里、叫什么名字都可以，里面的文件夹也会一起找";
    rows.push(row("add".into(), "添加文件夹", words, add));
    if roms.is_none() && folders.is_empty() {
        let words = "在「文档」里建好「复古游戏」，里面每台主机一个文件夹，把游戏放进去就行";
        rows.push(row(
            "make".into(),
            "还没有游戏文件夹？",
            words,
            button("建一个"),
        ));
    }
    let mut note = String::from("新放进去的游戏，下次打开就会出现。");
    if !files.is_empty() {
        note += &format!("另外还读取单独加入的 {} 个游戏文件。", files.len());
    }
    note += "PSP、PS2 等其他主机的游戏，拖进面板就会问你要不要移到对的文件夹。";
    if setup.deck.is_none() {
        note += "它们用你电脑上的模拟器打开，还没装的会告诉你去哪里装。";
    }
    page.groups.push(Group {
        title: "游戏文件夹".into(),
        rows,
        note,
        ..Group::default()
    });
    page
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
pub fn wish(id: &str, folder: &Folder, setup: &Setup) -> Option<Wish> {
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
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::kept::tests::Temporary;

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
        assert_eq!(titles(&shown), ["添加文件夹", "还没有游戏文件夹？"]);
        assert_eq!(wish("make", &folder, &Setup::default()), Some(Wish::Make));
        assert!(make(&folder, None).is_err() && folder.places().is_empty());

        let documents = own.0.join("Documents");
        let place = make(&folder, made(Some(&documents))).unwrap();
        assert!(place.starts_with(&documents) && place.join("gbc").is_dir());
        let about = std::fs::read_to_string(place.join(ABOUT)).unwrap();
        assert!(place.join("psx").is_dir() && about.contains("psx\tPS1\r\n"));
        // Once more is the same one.
        std::fs::write(place.join("gba/mine.gba"), b"x").unwrap();
        assert_eq!(make(&folder, made(Some(&documents))), Ok(place.clone()));
        assert!(place.join("gba/mine.gba").is_file());
        assert_eq!(folder.places(), [place]);
        assert_eq!(
            titles(&page(&folder, &Setup::default(), &Now::default())),
            ["复古游戏", "添加文件夹"]
        );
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
            ["EmuDeck（自动找到）", "one", "gone", "添加文件夹"]
        );
        // Each has a page of its own.
        let all: Vec<_> = shown.pages.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(all, ["one", "gone"]);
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
            2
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
    fn a_long_path_keeps_its_end() {
        assert_eq!(line("abcdef", 6), "abcdef");
        assert_eq!(line("abcdef\n", 4), "…def");
    }
}
