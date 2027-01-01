//! The settings' page in FinalTools: the words, the strip, the hotkeys, and how the source is played. What the person does while
//! they listen stays in the panel: the source, the speaker, who is signed in, the TV.
//!
//! It works without a player as well: with none, what is set goes to the record and the file ([`crate::Engine::set`]).

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Group, Kind, Page, Trouble, Value};

use crate::kept::{Kept, Look, Source};
use crate::keys::{Combo, Keys, Press};
use crate::lyrics::Sites;

/// The rows with keys, and what each is for.
const KEYS: [(Press, &str, &str); 3] = [
    (Press::Play, "key.play", "播放 / 暂停"),
    (Press::Previous, "key.previous", "上一首"),
    (Press::Next, "key.next", "下一首"),
];
pub const FILL: &str = "keys-fill";
pub const COMPAT: &str = "compat";
pub const FORGET: &str = "forget";
const STRIPS: [(&str, &str); 2] = [("words", "三行歌词"), ("classic", "经典")];

/// `taken` are the hotkeys that another program has.
pub fn page(kept: &Kept, taken: &[Press]) -> Page {
    let look = &kept.look;
    let sites = Sites {
        library: look.library,
        amll: look.amll,
        lrclib: look.lrclib,
    };
    let of = match (look.lyrics, sites.any()) {
        (false, _) => String::new(),
        (true, true) => sites.names(),
        (true, false) => "没有来源".into(),
    };
    let words = Group::titled("歌词")
        .toggle("lyrics", "显示歌词", look.lyrics)
        .detail(&sites.told())
        .link("sites", "来源、翻译和特效", "words", &of);
    let strip = Group::titled("输入框上方的长条").segments(
        "strip",
        "样子",
        &STRIPS,
        if look.classic { "classic" } else { "words" },
    );
    let mut page = Page::new()
        .group(words)
        .group(strip)
        .group(keys(&kept.keys))
        .group(source(kept));
    page = page.page("words", "来源、翻译和特效", self::words(look));
    let taken = KEYS.iter().find(|k| taken.contains(&k.0));
    page.trouble = taken.map(|(_, row, name)| Trouble {
        row: (*row).into(),
        text: format!("「{name}」的快捷键别的程序已经在用，换一个"),
    });
    page
}

fn words(look: &Look) -> Vec<Group> {
    let from = Group::titled("来源")
        .toggle("library", "FinalLyrics", look.library)
        .detail("最先查，有就不再问别的。翻译和注音多半由 AI 补上。歌名、歌手、专辑和时长会发给它")
        .toggle("amll", "AMLL", look.amll)
        .detail("逐字时间和翻译。在本机的清单里找，只下载这首歌的歌词")
        .toggle("lrclib", "lrclib", look.lrclib)
        .detail("歌曲最多。歌名、歌手、专辑和时长会发给 lrclib.net")
        .note("歌词只留在这台电脑。按了翻译，才会交给你的 Claude。");
    let under = Group::titled("外语歌")
        .toggle("meaning", "显示翻译", look.meaning)
        .detail("中文意思放在歌词下面")
        .toggle("ruby", "显示注音", look.ruby)
        .toggle("roman", "显示罗马拼音", look.roman)
        .toggle("under_first", "电视上用中文大字", look.under_first)
        .detail("有翻译时，中文是大字，原文在下面")
        .enabled(look.meaning)
        .note("注音和罗马拼音只有部分歌词有，长条上不显示。");
    let sung = Group::titled("唱的样子")
        .toggle("duet", "对唱分左右", look.duet)
        .detail("只有部分歌词有，长条上不显示")
        .toggle("effects", "歌词特效", look.effects)
        .detail("长音发光、每位歌手一种颜色、和声浮出，按歌词里写的来");
    vec![from, under, sung]
}

fn keys(keys: &Keys) -> Group {
    let rows = KEYS.iter().fold(
        Group::titled("全局快捷键"),
        |group, (press, id, name)| {
            let combo = Combo::read(keys.of(*press));
            let held = combo.map(|c| c.to_string().to_lowercase());
            group.hotkey(id, name, &held.unwrap_or_default())
        },
    );
    let rows = match keys.filled() == *keys {
        true => rows,
        false => rows.button(FILL, "使用推荐按键"),
    };
    rows.note(
        "在别的程序里也能用，要有 Ctrl、Alt、Shift、Win 里的至少两个。控制的是最后显示的播放区域。\
        键盘和耳机上的媒体键不用设置，在这台电脑上放歌时就能用。",
    )
}

fn source(kept: &Kept) -> Group {
    match kept.source {
        Source::Roon => Group::titled("Roon")
            .toggle("afar", "媒体键也管别处的音箱", kept.look.afar)
            .detail("平常只管这台电脑上放的"),
        Source::YouTube => Group::titled("YouTube")
            .toggle(COMPAT, "兼容播放模式", kept.tube.compat)
            .detail("用看不见的网页播放，可能有广告。默认方式放不了时再打开")
            .danger(
                FORGET,
                "清空听歌记录…",
                "会删掉这台电脑上记住的听过的歌、喜欢和不再推荐，推荐从头开始。YouTube 上的歌单不受影响。",
                "清空",
            )
            .detail("推荐靠它来猜，只留在这台电脑"),
    }
}

/// Changes how it looks, if that is what this row is for.
pub fn look(look: &mut Look, id: &str, value: &Value) -> bool {
    let own = match id {
        "lyrics" => &mut look.lyrics,
        "library" => &mut look.library,
        "amll" => &mut look.amll,
        "lrclib" => &mut look.lrclib,
        "meaning" => &mut look.meaning,
        "ruby" => &mut look.ruby,
        "roman" => &mut look.roman,
        "under_first" => &mut look.under_first,
        "duet" => &mut look.duet,
        "effects" => &mut look.effects,
        "afar" => &mut look.afar,
        "strip" => {
            look.classic = matches!(value, Value::Chosen(id) if id == "classic");
            return true;
        }
        _ => return false,
    };
    *own = value.on() == Some(true);
    true
}

/// The hotkeys with this row as it is to be, or why it cannot be. None for a row that is about something else.
pub fn combos(keys: &Keys, id: &str, value: &Value) -> Option<Result<Keys, String>> {
    if id == FILL {
        return Some(Ok(keys.filled()));
    }
    let (press, ..) = *KEYS.iter().find(|k| k.1 == id)?;
    let typed = value.text().unwrap_or_default();
    let mut new = keys.clone();
    if typed.is_empty() {
        new.set(press, String::new());
        return Some(Ok(new));
    }
    if typed.split('+').count() < 3 {
        return Some(Err("要有 Ctrl、Alt、Shift、Win 里的至少两个".into()));
    }
    let Some(combo) = Combo::read(typed) else {
        return Some(Err("这个键不能用，换一个".into()));
    };
    let others = KEYS.iter().filter(|k| k.0 != press);
    let same = |k: &&(Press, &str, &str)| Combo::read(keys.of(k.0)) == Some(combo);
    if let Some((.., name)) = others.into_iter().find(same) {
        return Some(Err(format!("这个已经用在「{name}」上了")));
    }
    new.set(press, combo.to_string());
    Some(Ok(new))
}

/// What there is instead before anything is known.
pub fn unknown() -> Page {
    let kind = Kind::Info {
        value: String::new(),
        level: Level::Warning,
    };
    Page::new().group(Group::new().row("unknown", "现在读不到设置，请关掉这一页再打开", kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_is_one_the_host_takes() {
        for source in [Source::Roon, Source::YouTube] {
            for on in [true, false] {
                let mut kept = Kept {
                    source,
                    ..Kept::default()
                };
                let look_ = &mut kept.look;
                for id in ["lyrics", "library", "amll", "lrclib", "meaning", "effects"] {
                    assert!(look(look_, id, &Value::On(on)));
                }
                if on {
                    kept.keys = kept.keys.filled();
                }
                let page = page(&kept, &[Press::Next]);
                assert_eq!(page.check(0), Ok(()));
                assert_eq!(page.row(FILL).is_none(), on);
                assert_eq!(page.row(COMPAT).is_some(), source == Source::YouTube);
                assert!(page.trouble.unwrap().text.contains("下一首"));
            }
        }
        assert_eq!(unknown().check(0), Ok(()));
    }

    #[test]
    fn keys_are_read_from_the_host_and_written_for_it() {
        let set = |keys: &Keys, id: &str, typed: &str| {
            combos(keys, id, &Value::Text(typed.into())).unwrap()
        };
        let keys = set(&Keys::default(), "key.next", "ctrl+alt+right").unwrap();
        assert_eq!(keys.next, "Ctrl+Alt+Right");
        let row = page(
            &Kept {
                keys: keys.clone(),
                ..Kept::default()
            },
            &[],
        );
        let shown = Kind::Hotkey {
            value: "ctrl+alt+right".into(),
        };
        assert_eq!(row.row("key.next").unwrap().kind, shown);
        let wrong = |typed| set(&keys, "key.play", typed).unwrap_err();
        assert!(wrong("ctrl+p").contains("至少两个"));
        assert!(wrong("ctrl+alt+right").contains("下一首"));
        assert!(wrong("ctrl+alt+tab").contains("不能用"));
        // The one it has already is no other's.
        assert_eq!(set(&keys, "key.next", "ctrl+alt+right"), Ok(keys.clone()));
        assert_eq!(set(&keys, "key.next", ""), Ok(Keys::default()));
        assert!(combos(&keys, "lyrics", &Value::On(true)).is_none());
        let filled = combos(&keys, FILL, &Value::Pressed).unwrap().unwrap();
        assert_eq!(filled.combos().len(), 3);
    }
}
