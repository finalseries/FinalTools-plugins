//! The page of 我的扩展: which folders the games are read from. The panel may be open beside it, so nothing of it is held here: what
//! is shown is what is on the disk.

use std::path::{Path, PathBuf};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Confirm, Group, Kind, Page, Row};
use sha2::{Digest, Sha256};

use crate::esde;
use crate::find::EmuDeck;
use crate::kept::{why, Folder, MOST_FOLDERS};
use crate::win;

/// The folder that is made for whoever has none, in the person's documents, and what is in it.
const MADE: &str = "复古游戏";
const CONSOLES: [&str; 3] = ["gba", "gb", "gbc"];
/// How many folders have a page of their own. FinalTools takes 32; the others have what would be in it among the rows.
const PAGES: usize = 30;
/// How many are shown at all: a page has 500 rows. There may be more than [`MOST_FOLDERS`] of a time without a limit, and those
/// without a page then have only the row that lets them go.
const SHOWN: usize = 400;

/// What a row asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    Add,
    Make,
    Open(PathBuf),
    Forget(PathBuf),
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
    make().map_err(why)?;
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

/// `asks`: a window to choose a folder in is open.
pub fn page(folder: &Folder, deck: Option<&EmuDeck>, asks: bool) -> Page {
    let mut page = Page::new();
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
    for (number, place) in folders.iter().take(SHOWN).enumerate() {
        let (mark, path) = (mark(place), place.to_string_lossy());
        let name = place.file_name().map(|n| n.to_string_lossy());
        let name = name.unwrap_or_else(|| path.clone());
        let forget = |label: &str| {
            Kind::Button {
            label: label.into(),
            danger: true,
            busy: false,
            confirm: Some(Confirm {
                text: "文件、存档和进度都不会删除，再添加就回来了。别的文件夹里也有的游戏，会继续留在游戏库。"
                    .into(),
                action: "不再读取".into(),
            }),
        }
        };
        let gone = win::is_gone(place);
        let open = |title: &str| {
            let mut row = row(format!("open-{mark}"), title, &path, button("打开"));
            row.off = gone;
            row
        };
        if number >= PAGES {
            let title = format!("{}{name}", if gone { "找不到：" } else { "" });
            let (id, forget) = (format!("forget-{mark}"), forget("不再读取"));
            if folders.len() > MOST_FOLDERS {
                rows.push(row(id, &title, &path, forget));
            } else {
                rows.push(open(&title));
                rows.push(row(id, &format!("不再读取「{name}」"), "", forget));
            }
            continue;
        }
        let link = Kind::Link {
            page: format!("place-{mark}"),
            value: if gone { "找不到" } else { "" }.into(),
            level: if gone { Level::Warning } else { Level::Info },
        };
        rows.push(row(format!("place-{mark}"), &name, &path, link));
        let open = open("在资源管理器中打开");
        let forget = row(
            format!("forget-{mark}"),
            "不再读取这个文件夹",
            "",
            forget(""),
        );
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
    if let Some(more) = folders.len().checked_sub(SHOWN).filter(|n| *n > 0) {
        let title = format!("还有 {more} 个文件夹");
        let words = "也在读取。去掉上面几个，它们就会出现在这里";
        rows.push(row(
            "more".into(),
            &title,
            words,
            Kind::Info {
                value: String::new(),
                level: Level::Info,
            },
        ));
    }
    let add = Kind::Button {
        label: "添加…".into(),
        danger: false,
        busy: asks,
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
        let shown = page(&folder, None, false);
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
            titles(&page(&folder, None, false)),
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
        let shown = page(&folder, Some(&deck), true);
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
    fn every_folder_has_a_row_however_many_there_are() {
        let own = Temporary::new();
        let folder = Folder::new(&own.0);
        let all: Vec<_> = (0..MOST_FOLDERS)
            .map(|n| own.0.join(n.to_string()))
            .collect();
        folder.add_places(&all).unwrap();
        assert!(folder.add_places(&[own.0.join("more")]).is_err());
        let deck = crate::esde::tests::deck(&own);
        let shown = page(&folder, Some(&deck), false);
        assert_eq!(shown.check(0), Ok(()));
        for place in &all {
            let id = format!("forget-{}", mark(place));
            assert!(shown.takes(&id, &ft_plugin_guest::core::settings::Value::Pressed));
            let rows = shown.groups[0].rows.iter();
            let rows = rows.chain(
                shown
                    .pages
                    .iter()
                    .flat_map(|p| p.groups.iter().flat_map(|g| &g.rows)),
            );
            let id = format!("open-{}", mark(place));
            assert!(rows.into_iter().any(|r| r.id == id && r.off));
        }
        // More of them, of a time without a limit.
        let more: Vec<_> = (0..SHOWN + 1).map(|n| own.0.join(n.to_string())).collect();
        let before = Folder::new(&own.0.join("before"));
        std::fs::create_dir_all(own.0.join("before")).unwrap();
        let kept = serde_json::json!({ "places": more }).to_string();
        std::fs::write(own.0.join("before/kept.json"), kept).unwrap();
        let shown = page(&before, Some(&deck), false);
        assert_eq!(shown.check(0), Ok(()));
        assert!(titles(&shown).contains(&"还有 1 个文件夹"));
        for place in &more[..SHOWN] {
            let id = format!("forget-{}", mark(place));
            assert!(shown.takes(&id, &ft_plugin_guest::core::settings::Value::Pressed));
        }
        // Games that are given one by one are none of them.
        let games: Vec<_> = (0..500).map(|n| own.0.join(format!("{n}.gba"))).collect();
        folder.add_places(&games).unwrap();
        folder.forget_place(&all[0]).unwrap();
        folder.add_places(&all).unwrap();
    }

    #[test]
    fn a_long_path_keeps_its_end() {
        assert_eq!(line("abcdef", 6), "abcdef");
        assert_eq!(line("abcdef\n", 4), "…def");
    }
}
