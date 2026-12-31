//! What File Explorer's right-click menu shows for each kind of file, and to whom it tells what was chosen.

use std::path::PathBuf;

use convert_core::{extensions, Kind, To, BARE, SMALLER};
use file_menu::{Group, Item, Menu, Owner};

use crate::work::{into as said, label, number};

pub const TITLE: &str = "FinalTools";
/// Beside it, for what has too many formats to have all below one entry.
const INTO: &str = "FinalTools 转换";
const KEY: &str = "FinalTools.Files";
const CLASS: u128 = 0x7c3e9d52_41b8_4f0a_9a6d_d2b05e8f1c34;

/// For as long as the plug-in runs, and this is there.
pub fn start(chosen: impl Fn(Vec<PathBuf>, u8) + Send + 'static) -> std::io::Result<Menu> {
    let program = std::env::current_exe()?;
    let owner = Owner {
        key: KEY,
        class: CLASS,
        title: TITLE.into(),
        icon: Some(format!("\"{}\",0", program.display())),
    };
    Menu::start(owner, groups(), move |files, number| {
        if let Ok(number) = u8::try_from(number) {
            chosen(files, number);
        }
    })
}

fn item(to: To) -> Item {
    Item::new(label(to), number(to).into())
}

/// Where nothing above it says what is done.
fn whole(to: To) -> Item {
    Item::new(said(to), number(to).into())
}

/// Not for what is one already.
fn other(to: To, is: &[&'static str]) -> Item {
    item(to).not(is)
}

fn into(items: Vec<Item>) -> Item {
    Item::more("转换", items)
}

fn groups() -> Vec<Group> {
    use Kind::*;
    const JPG: &[&str] = &["jpg", "jpeg", "jpe", "jfif"];
    let pictures = || {
        vec![
            other(To::Jpg, JPG),
            other(To::Png, &["png"]),
            other(To::Webp, &["webp"]),
            other(To::Avif, &["avif"]),
            other(To::Heic, &["heic", "heif"]),
            item(To::Ico),
            other(To::GifPicture, &["gif"]),
            other(To::Bmp, &["bmp", "dib"]),
            item(To::Svg),
            item(To::Pdf).line(),
            item(To::OnePdf),
        ]
    };
    let changes = || {
        let sizes = vec![item(To::Scaled(50)), item(To::Scaled(25))];
        let turns = [90, 270, 180, 45].map(|n| item(To::Turned(n)));
        [
            Item::more("调整尺寸", sizes),
            Item::more("旋转", turns.into()),
        ]
    };
    let smaller = || {
        let limits = [10, 5, 3, 1].map(|n| item(To::Smaller(Some(n))).over(u64::from(n) << 20));
        let mut all = vec![item(To::Smaller(None))];
        all.extend(limits);
        // There is none of these for most.
        all[1].line = true;
        Item::more("压缩", all)
    };
    let sounds = |is_film: bool| {
        let own = |own: &'static [&'static str]| if is_film { &[] } else { own };
        vec![
            other(To::Mp3, own(&["mp3"])),
            other(To::M4a, own(&["m4a"])),
            other(To::Wav, own(&["wav"])),
            other(To::Flac, own(&["flac"])),
        ]
    };
    let group = |name, kind, items| Group {
        name,
        title: None,
        extensions: extensions(kind).to_vec(),
        items,
    };

    // Three kinds of pictures: a few can do less than others.
    let rest = |of: &[&'static str], not: &[&str]| -> Vec<&'static str> {
        of.iter().filter(|e| !not.contains(e)).copied().collect()
    };
    let bare = || item(To::Bare).line();
    let mut full = vec![smaller()];
    full.extend(changes());
    full.push(bare());
    let mut noted = Vec::from(changes());
    noted.push(bare());

    vec![
        Group {
            name: "Into",
            title: Some(INTO.into()),
            extensions: extensions(Picture).to_vec(),
            items: pictures(),
        },
        Group {
            name: "Picture",
            title: None,
            extensions: SMALLER.to_vec(),
            items: full,
        },
        Group {
            name: "Photo",
            title: None,
            extensions: rest(&BARE, &SMALLER),
            items: noted,
        },
        Group {
            name: "Plain",
            title: None,
            extensions: rest(extensions(Picture), &BARE),
            items: changes().into(),
        },
        group(
            "Pdf",
            Pdf,
            vec![
                item(To::OnePdf),
                item(To::Pages),
                whole(To::Jpg).line(),
                whole(To::Png),
            ],
        ),
        group(
            "Film",
            Video,
            vec![
                into(vec![
                    other(To::Mp4, &["mp4"]),
                    other(To::Webm, &["webm"]),
                    item(To::Gif),
                ]),
                Item::more("提取音频", sounds(true)),
            ],
        ),
        group("Sound", Sound, vec![into(sounds(false))]),
        group(
            "Word",
            Word,
            vec![into(vec![
                item(To::Markdown),
                item(To::Html),
                item(To::Text),
            ])],
        ),
        group(
            "Markdown",
            Markdown,
            vec![into(vec![item(To::Word), item(To::Html), item(To::Text)])],
        ),
        group(
            "Text",
            Text,
            vec![into(vec![item(To::Word), item(To::Html)])],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use file_menu::{What, MOST};

    use super::*;
    use crate::work::numbered;

    fn count(items: &[Item]) -> usize {
        assert!(!items.is_empty());
        let each = |i: &Item| match &i.what {
            What::Do(n) => {
                assert!(numbered(*n as u8)
                    .is_some_and(|to| [label(to), &said(to)].contains(&i.label.as_str())));
                1
            }
            What::More(items) => count(items),
        };
        items.iter().map(each).sum()
    }

    #[test]
    fn every_kind_of_file_has_a_menu_and_each_entry_does_what_it_says() {
        let groups = groups();
        let main = groups.iter().filter(|g| g.title.is_none());
        let mut all: Vec<_> = main.flat_map(|g| g.extensions.clone()).collect();
        let had = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), had);
        for kind in [
            Kind::Picture,
            Kind::Pdf,
            Kind::Video,
            Kind::Sound,
            Kind::Word,
            Kind::Markdown,
            Kind::Text,
        ] {
            assert!(extensions(kind).iter().all(|e| all.contains(e)), "{kind:?}");
        }
        for group in &groups {
            let most = group.extensions.iter().map(|e| group.count(e)).max();
            println!("{}: {} {most:?}", group.name, count(&group.items));
            // Explorer says nothing of the rest.
            assert!(most.is_some_and(|m| m <= MOST), "{}", group.name);
        }
    }
}
