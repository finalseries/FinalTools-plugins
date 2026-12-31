//! The page of 我的扩展: which folders the games are read from. The panel may be open beside it, so nothing of it is held here: what
//! is shown is what is on the disk.

use std::path::{Path, PathBuf};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Choice, Confirm, Group, Kind, Page, Row, Value};
use sha2::{Digest, Sha256};

use crate::esde;
use crate::find::EmuDeck;
use crate::kept::{Folder, Front, CANNOT};
use crate::win;

/// The folder that is made for whoever has none, in the person's documents, and what is in it.
const MADE: &str = "复古游戏";
const CONSOLES: [&str; 3] = ["gba", "gb", "gbc"];
/// How many folders are shown at a time. Each has a page of its own, of which FinalTools takes 32.
const SHOWN: usize = 30;

/// What a row asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    Add,
    Make,
    Open(PathBuf),
    Forget(PathBuf),
    /// The next of the folders, where there are more than are shown at a time.
    Next,
}

/// The folder for whoever has none. None when Windows does not say where the documents are.
pub fn made(documents: Option<&Path>) -> Option<PathBuf> {
    documents.map(|d| d.join(MADE))
}

/// Makes that folder, or finds it there, and has it read from now on.
pub fn make(folder: &Folder, documents: Option<&Path>) -> Result<PathBuf, String> {
    let made = made(documents).ok_or("找不到「文档」文件夹，请用「添加文件夹」选一个")?;
    let make = || {
        for console in CONSOLES {
            std::fs::create_dir_all(made.join(console))?;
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

const WALL: &str = "wall";
const ES_DE: &str = "es-de";

/// What is not in the folder.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    /// The person has ES-DE.
    pub es_de: bool,
    /// A window to choose a folder in is open.
    pub asks: bool,
    /// How often the person asked for the next folders.
    pub turned: usize,
}

pub fn page(folder: &Folder, deck: Option<&EmuDeck>, now: &Now) -> Page {
    let mut page = Page::new();
    if now.es_de {
        let choice = |id: &str, title: &str| Choice {
            id: id.into(),
            title: title.into(),
        };
        let kind = Kind::Segments {
            options: vec![choice(WALL, "照片墙"), choice(ES_DE, "ES-DE")],
            chosen: match folder.front() {
                Front::Wall => WALL,
                Front::EsDe => ES_DE,
            }
            .into(),
        };
        page.groups.push(Group {
            title: "界面".into(),
            rows: vec![row("front".into(), "打开时显示", "", kind)],
            note: "照片墙是这个扩展自己的。ES-DE 是你电脑上的那一个，在面板里打开，主题、游戏和设置都照你原来的；游戏由它自己的模拟器打开，不在面板里玩。"
                .into(),
            ..Group::default()
        });
    }
    let mut rows = Vec::new();
    if let Some(deck) = deck {
        let roms = esde::roms(deck);
        let words = "EmuDeck（自动找到）";
        let open = button("打开");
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
        let link = Kind::Link {
            page: format!("place-{mark}"),
            value: if gone { "找不到" } else { "" }.into(),
            level: if gone { Level::Warning } else { Level::Info },
        };
        rows.push(row(format!("place-{mark}"), &name, &path, link));
        let id = format!("open-{mark}");
        let mut open = row(id, "在资源管理器中打开", &path, button("打开"));
        open.off = gone;
        let words =
            "文件、存档和进度都不会删除，再添加就回来了。别的文件夹里也有的游戏，会继续留在游戏库。";
        let forget = Kind::Button {
            label: String::new(),
            danger: true,
            busy: false,
            confirm: Some(Confirm {
                text: words.into(),
                action: "不再读取".into(),
            }),
        };
        let forget = row(format!("forget-{mark}"), "不再读取这个文件夹", "", forget);
        let group = |row| Group {
            rows: vec![row],
            ..Group::default()
        };
        page = page.page(
            &format!("place-{mark}"),
            &line(&name, 80),
            vec![group(open), group(forget)],
        );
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
    if deck.is_none() && folders.is_empty() {
        let words = "在「文档」里建好「复古游戏」，里面分 gba、gb、gbc，把游戏放进去就行";
        rows.push(row(
            "make".into(),
            "还没有游戏文件夹？",
            words,
            button("建一个"),
        ));
    }
    let mut note =
        String::from("只读取，不复制，也不改动里面的文件。新放进去的游戏，下次打开就会出现。");
    if !files.is_empty() {
        note += &format!("另外还读取单独加入的 {} 个游戏文件。", files.len());
    }
    if deck.is_none() {
        note += "装了 EmuDeck 会自动找到它的文件夹，PSP、PS2 等其他主机的游戏也会一起出现。";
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
pub fn wish(id: &str, folder: &Folder, deck: Option<&EmuDeck>) -> Option<Wish> {
    let place = |of: &str| folder.places().into_iter().find(|p| mark(p) == of);
    match id.split_once('-') {
        Some(("open", of)) => place(of).map(Wish::Open),
        Some(("forget", of)) => place(of).map(Wish::Forget),
        _ => match id {
            "emudeck" => deck.map(|d| Wish::Open(esde::roms(d))),
            "add" => Some(Wish::Add),
            "make" => Some(Wish::Make),
            "next" => Some(Wish::Next),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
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
        let shown = page(&folder, None, &Now::default());
        assert_eq!(shown.check(0), Ok(()));
        assert_eq!(titles(&shown), ["添加文件夹", "还没有游戏文件夹？"]);
        assert_eq!(wish("make", &folder, None), Some(Wish::Make));
        assert!(make(&folder, None).is_err() && folder.places().is_empty());

        let documents = own.0.join("Documents");
        let place = make(&folder, Some(&documents)).unwrap();
        assert!(place.starts_with(&documents) && place.join("gbc").is_dir());
        // Once more is the same one.
        std::fs::write(place.join("gba/mine.gba"), b"x").unwrap();
        assert_eq!(make(&folder, Some(&documents)), Ok(place.clone()));
        assert!(place.join("gba/mine.gba").is_file());
        assert_eq!(folder.places(), [place]);
        assert_eq!(
            titles(&page(&folder, None, &Now::default())),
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
            Some(&deck),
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
        assert!(shown.groups[0].note.contains("1 个游戏文件"));
        assert!(!shown.takes("add", &ft_plugin_guest::core::settings::Value::Pressed));
        let level = |n: usize| match &shown.groups[0].rows[n].kind {
            Kind::Link { level, .. } => *level,
            other => panic!("{other:?}"),
        };
        assert_eq!((level(1), level(2)), (Level::Info, Level::Warning));

        let asks =
            |what: &str, place: &Path| wish(&format!("{what}-{}", mark(place)), &folder, None);
        assert_eq!(asks("open", &one), Some(Wish::Open(one.clone())));
        assert_eq!(asks("forget", &two), Some(Wish::Forget(two.clone())));
        folder.forget_place(&two).unwrap();
        assert_eq!(asks("forget", &two), None);
        assert_eq!(folder.places(), [one, file]);
        assert_eq!(
            wish("emudeck", &folder, Some(&deck)),
            Some(Wish::Open(deck.games.clone()))
        );
        assert_eq!(wish("emudeck", &folder, None), None);
    }

    #[test]
    fn every_folder_has_its_page_however_many_there_are() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        let all: Vec<_> = (0..401).map(|n| own.0.join(n.to_string())).collect();
        folder.add_places(&all).unwrap();
        let deck = crate::esde::tests::deck(&own);
        let mut seen = 0;
        for turned in 0..14 {
            let shown = page(
                &folder,
                Some(&deck),
                &Now {
                    turned,
                    ..Now::default()
                },
            );
            assert_eq!(shown.check(0), Ok(()));
            for place in all.iter().skip(turned * SHOWN).take(SHOWN) {
                let pressed = ft_plugin_guest::core::settings::Value::Pressed;
                assert!(shown.takes(&format!("forget-{}", mark(place)), &pressed));
                let page = format!("place-{}", mark(place));
                assert!(shown.pages.iter().any(|p| p.id == page));
                seen += 1;
            }
        }
        assert_eq!(seen, all.len());
        let titled = |turned| {
            titles(&page(
                &folder,
                None,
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
        assert_eq!(wish("next", &folder, None), Some(Wish::Next));
        for place in &all[SHOWN..] {
            folder.forget_place(place).unwrap();
        }
        assert!(!titled(3).contains("一共"));
    }

    #[test]
    fn what_the_panel_shows_is_asked_of_whoever_has_es_de() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        assert_eq!(titles(&page(&folder, None, &Now::default())).len(), 2);
        let has = Now {
            es_de: true,
            ..Now::default()
        };
        let chosen = || {
            let shown = page(&folder, None, &has);
            assert_eq!(shown.check(0), Ok(()));
            match &shown.groups[0].rows[0].kind {
                Kind::Segments { chosen, .. } => chosen.clone(),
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
