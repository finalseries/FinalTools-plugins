//! What File Explorer's right-click menu shows for each kind of file, and to whom it tells what was chosen.

use std::path::{Path, PathBuf};

use convert_core::{extensions, Kind, To, BARE, SMALLER};
use file_menu::{Group, Item, Menu, Owner, Told};
use lang::tr;

use crate::ask::Ask;
use crate::work::{does as said, label, number};

pub const TITLE: &str = "FinalTools";
/// Beside the program.
const DLL: &str = "file_menu_shell.dll";
const CLASS: u128 = 0x7c3e9d52_41b8_4f0a_9a6d_d2b05e8f1c34;

/// For as long as the plug-in runs, and this is there. `folder` is the plug-in's own.
pub fn start(
    folder: &Path,
    chosen: impl Fn(Vec<PathBuf>, u8) + Send + 'static,
) -> std::io::Result<Menu> {
    let program = std::env::current_exe()?;
    let owner = Owner {
        key: "FinalTools.Files",
        class: CLASS,
        dll: program.with_file_name(DLL),
        folder: folder.to_owned(),
    };
    let told = Told {
        title: TITLE.into(),
        icon: Some(program.display().to_string()),
        groups: groups(),
    };
    Menu::start(owner, told, move |files, number| {
        if let Ok(number) = u8::try_from(number) {
            chosen(files, number);
        }
    })
}

fn item(to: To) -> Item {
    Item::new(label(to), number(to).into())
}

/// Asks first.
fn asks(ask: Ask, label: &str) -> Item {
    Item::new(label, ask.number().into())
}

/// Where nothing above it says what is done.
fn whole(to: To) -> Item {
    Item::new(said(to), number(to).into())
}

/// Not for what is one already.
fn other(to: To, is: &[&str]) -> Item {
    item(to).not(is)
}

fn into(items: Vec<Item>) -> Item {
    Item::more(tr!("转换", "Convert"), items)
}

fn group(kind: Kind, items: Vec<Item>) -> Group {
    Group {
        extensions: extensions(kind).iter().map(|e| (*e).to_owned()).collect(),
        items,
    }
}

fn sizes() -> Item {
    let mut sizes = Vec::from([50, 25].map(|n| item(To::Scaled(n))));
    sizes.push(asks(Ask::Size, tr!("自定义…", "Custom…")).line());
    Item::more(tr!("调整尺寸", "Resize"), sizes)
}

/// In no more than so many megabytes.
fn smaller(most: [u32; 4]) -> Item {
    let limits = most.map(|n| {
        let limit = item(To::Smaller(Some(n << 10)));
        limit.over(u64::from(n) << 20)
    });
    let mut smaller = vec![item(To::Smaller(None))];
    smaller.extend(limits);
    smaller.push(asks(Ask::Bytes, tr!("自定义…", "Custom…")).line());
    smaller[1].line = true;
    Item::more(tr!("压缩", "Compress"), smaller)
}

fn turns() -> Item {
    let turns = [90, 270, 180, 45].map(|n| item(To::Turned(n)));
    Item::more(tr!("旋转", "Rotate"), turns.into())
}

/// In the order of Flect's.
fn pictures() -> Vec<Item> {
    let formats = vec![
        other(To::Jpg, &["jpg", "jpeg", "jpe", "jfif"]),
        other(To::Png, &["png"]),
        other(To::Webp, &["webp"]),
        other(To::Avif, &["avif"]),
        other(To::Heic, &["heic", "heif"]),
        item(To::Ico),
        other(To::GifPicture, &["gif"]),
        other(To::Bmp, &["bmp", "dib"]),
        item(To::Svg),
        item(To::Pdf).line(),
        item(To::OnePdf).several(),
    ];
    vec![
        sizes(),
        smaller([10, 5, 3, 1]).only(&SMALLER),
        turns(),
        into(formats),
        item(To::Read),
        item(To::Bare).only(&BARE),
        Item::more(
            tr!("去除纯色背景", "Remove Solid Background"),
            [false, true].map(|i| item(To::Cut(i))).into(),
        ),
        asks(Ask::Colour, tr!("取色器", "Color Picker")).single(),
    ]
}

fn groups() -> Vec<Group> {
    use Kind::*;
    let sounds = |is_film: bool| {
        let own = |own: &'static [&'static str]| if is_film { &[] } else { own };
        vec![
            other(To::Mp3, own(&["mp3"])),
            other(To::M4a, own(&["m4a"])),
            other(To::Wav, own(&["wav"])),
            other(To::Flac, own(&["flac"])),
            other(To::Aiff, own(&["aif", "aiff"])),
            other(To::Aac, own(&["aac"])),
            other(To::Ogg, own(&["ogg", "oga"])),
            other(To::Wma, own(&["wma"])),
        ]
    };
    vec![
        group(Picture, pictures()),
        group(
            Pdf,
            vec![
                item(To::OnePdf).several(),
                item(To::Pages),
                whole(To::Jpg).line(),
                whole(To::Png),
            ],
        ),
        group(
            Video,
            vec![
                sizes(),
                smaller([50, 25, 20, 5]),
                turns(),
                into(vec![
                    other(To::Mp4, &["mp4"]),
                    other(To::Mov, &["mov", "qt"]),
                    other(To::Mkv, &["mkv"]),
                    other(To::Webm, &["webm"]),
                    other(To::Avi, &["avi"]),
                    other(To::Flv, &["flv"]),
                    item(To::Gif),
                ]),
                Item::more(tr!("提取音频", "Extract Audio"), sounds(true)),
            ],
        ),
        group(Sound, vec![into(sounds(false))]),
        group(
            Word,
            vec![into(vec![
                item(To::Markdown),
                item(To::Html),
                item(To::Text),
            ])],
        ),
        group(
            Markdown,
            vec![into(vec![item(To::Word), item(To::Html), item(To::Text)])],
        ),
        group(Text, vec![into(vec![item(To::Word), item(To::Html)])]),
    ]
}

#[cfg(test)]
mod tests {
    use file_menu::What;

    use super::*;
    use crate::work::numbered;

    fn check(items: &[Item]) {
        assert!(!items.is_empty());
        for item in items {
            match &item.what {
                What::Do(n) if Ask::numbered(*n as u8).is_some() => {}
                What::Do(n) => {
                    let to = numbered(*n as u8).unwrap();
                    assert!([label(to), &said(to)].contains(&item.label.as_str()));
                }
                What::More(items) => check(items),
            }
        }
    }

    #[test]
    fn every_kind_of_file_has_a_menu_and_each_entry_does_what_it_says() {
        let groups = groups();
        let mut all: Vec<_> = groups.iter().flat_map(|g| &g.extensions).collect();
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
            let of = extensions(kind);
            assert!(of.iter().all(|e| all.iter().any(|a| a == e)), "{kind:?}");
        }
        groups.iter().for_each(|group| check(&group.items));
        lang::with(lang::Lang::En, || {
            let groups = self::groups();
            groups.iter().for_each(|group| check(&group.items));
            let all = format!("{groups:?}");
            assert!(!lang::has_chinese(&all), "{all}");
        });
    }
}
