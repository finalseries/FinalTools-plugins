//! The settings' page in FinalTools: the words, the strip, the hotkeys, and how the source is played. What the person does while
//! they listen stays in the panel: the source, the speaker, who is signed in, the TV.
//!
//! It works without a player as well: with none, what is set goes to the record and the file ([`crate::Engine::set`]).

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Group, Kind, Page, Trouble, Value};

use lang::{tr, trf, Text};

use crate::ext::SourceSummary;
use crate::kept::{Kept, Look, Source};
use crate::keys::{Combo, Keys, Press};
use crate::lyrics::Sites;

/// The rows with keys, and what each is for.
const KEYS: [(Press, &str, Text); 3] = [
    (
        Press::Play,
        "key.play",
        Text::new("播放 / 暂停", "Play / Pause"),
    ),
    (
        Press::Previous,
        "key.previous",
        Text::new("上一首", "Previous"),
    ),
    (Press::Next, "key.next", Text::new("下一首", "Next")),
];
pub const FILL: &str = "keys-fill";
pub const COMPAT: &str = "compat";
pub const FORGET: &str = "forget";
pub const EXT_PYTHON: &str = "ext.python";
pub const EXT_RELOAD: &str = "ext.reload";
pub const EXT_STATUS: &str = "ext.status";
pub const EXT_ACTION_PREFIX: &str = "ext.action.";
const STRIPS: [(&str, Text); 2] = [
    ("words", Text::new("三行歌词", "Three lines")),
    ("classic", Text::new("经典", "Classic")),
];

/// State for the active external music source shown on the settings page.
#[derive(Clone, Debug, Default)]
pub struct ExtPage<'a> {
    pub active: Option<&'a SourceSummary>,
    pub python: &'a str,
    pub status: Option<(bool, &'a str)>,
}

/// `taken` are the hotkeys that another program has.
pub fn page(kept: &Kept, taken: &[Press], ext: ExtPage<'_>) -> Page {
    let look = &kept.look;
    let sites = Sites {
        library: look.library,
        amll: look.amll,
        lrclib: look.lrclib,
    };
    let of = match (look.lyrics, sites.any()) {
        (false, _) => String::new(),
        (true, true) => sites.names(),
        (true, false) => tr!("没有来源", "No sources").into(),
    };
    let words = Group::titled(tr!("歌词", "Lyrics"))
        .toggle("lyrics", tr!("显示歌词", "Show lyrics"), look.lyrics)
        .detail(&sites.told())
        .link(
            "sites",
            tr!("来源、翻译和特效", "Sources, translation, and effects"),
            "words",
            &of,
        );
    let strip = Group::titled(tr!("输入框上方的长条", "Strip above the input box")).segments(
        "strip",
        tr!("样子", "Style"),
        &STRIPS,
        if look.classic { "classic" } else { "words" },
    );
    let mut page = Page::new()
        .group(words)
        .group(strip)
        .group(keys(&kept.keys))
        .group(source(kept, &ext));
    if kept.source != Source::External {
        if let Some(active) = ext.active {
            page = page
                .group(Group::titled(tr!("外部音源", "External Sources")).link(
                    "ext-link",
                    active.display_name(),
                    "external",
                    "",
                ))
                .page(
                    "external",
                    active.display_name(),
                    vec![external_group(&ext)],
                );
        }
    }
    page = page.page(
        "words",
        tr!("来源、翻译和特效", "Sources, translation, and effects"),
        self::words(look),
    );
    let taken = KEYS.iter().find(|k| taken.contains(&k.0));
    page.trouble = taken.map(|(_, row, name)| Trouble {
        row: (*row).into(),
        text: trf!(
            "「{name}」的快捷键别的程序已经在用，换一个",
            "Another app is using the shortcut for “{name}”. Choose a different one."
        ),
    });
    page
}

fn words(look: &Look) -> Vec<Group> {
    let from = Group::titled(tr!("来源", "Sources"))
        .toggle("library", "FinalLyrics", look.library)
        .detail(tr!("最先查，有就不再问别的。翻译和注音多半由 AI 补上。歌名、歌手、专辑和时长会发给它", "Checked first; if it has the lyrics, nothing else is asked. Most translations and phonetic guides are added by AI. It receives the title, artist, album, and length."))
        .toggle("amll", "AMLL", look.amll)
        .detail(tr!("逐字时间和翻译。在本机的清单里找，只下载这首歌的歌词", "Word-by-word timing and translations. Songs are looked up in a list on this PC, and only this song’s lyrics are downloaded."))
        .toggle("lrclib", "lrclib", look.lrclib)
        .detail(tr!("歌曲最多。歌名、歌手、专辑和时长会发给 lrclib.net", "Has the most songs. lrclib.net receives the title, artist, album, and length."))
        .note(tr!("歌词只留在这台电脑。按了翻译，才会交给你的 Claude。", "Lyrics are kept only on this PC. They go to your Claude only when you choose to translate them."));
    let under = Group::titled(tr!("外语歌", "Songs in other languages"))
        .toggle("meaning", tr!("显示翻译", "Show translation"), look.meaning)
        .detail(tr!(
            "中文意思放在歌词下面",
            "Puts the meaning in Chinese under the lyrics"
        ))
        .toggle("ruby", tr!("显示注音", "Show phonetic guides"), look.ruby)
        .toggle(
            "roman",
            tr!("显示罗马拼音", "Show romanization"),
            look.roman,
        )
        .toggle(
            "under_first",
            tr!("电视上用中文大字", "Large Chinese text on TV"),
            look.under_first,
        )
        .detail(tr!(
            "有翻译时，中文是大字，原文在下面",
            "When there is a translation, the Chinese is large and the original is under it"
        ))
        .enabled(look.meaning)
        .note(tr!(
            "注音和罗马拼音只有部分歌词有，长条上不显示。",
            "Only some lyrics have phonetic guides and romanization. The strip doesn’t show them."
        ));
    let sung = Group::titled(tr!("唱的样子", "Singing"))
        .toggle("duet", tr!("对唱分左右", "Place duets left and right"), look.duet)
        .detail(tr!("只有部分歌词有，长条上不显示", "Only some lyrics have this. The strip doesn’t show it."))
        .toggle("effects", tr!("歌词特效", "Lyrics effects"), look.effects)
        .detail(tr!("长音发光、每位歌手一种颜色、和声浮出，按歌词里写的来", "Held notes glow, each singer has a color, and backing vocals float in, as written in the lyrics"));
    vec![from, under, sung]
}

fn keys(keys: &Keys) -> Group {
    let rows = KEYS.iter().fold(
        Group::titled(tr!("全局快捷键", "Global shortcuts")),
        |group, (press, id, name)| {
            let combo = Combo::read(keys.of(*press));
            let held = combo.map(|c| c.to_string().to_lowercase());
            group.hotkey(id, name, &held.unwrap_or_default())
        },
    );
    let rows = match keys.filled() == *keys {
        true => rows,
        false => rows.button(FILL, tr!("使用推荐按键", "Use Suggested Shortcuts")),
    };
    rows.note(
        tr!("在别的程序里也能用，要有 Ctrl、Alt、Shift、Win 里的至少两个。控制的是最后显示的播放区域。\
        键盘和耳机上的媒体键不用设置，在这台电脑上放歌时就能用。", "These work in other apps too and need at least two of Ctrl, Alt, Shift, and Win. They control the zone shown last. Media keys on keyboards and headphones need no setup and work while this PC plays music."),
    )
}

fn source(kept: &Kept, ext: &ExtPage<'_>) -> Group {
    match kept.source {
        Source::Roon => Group::titled("Roon")
            .toggle("afar", tr!("媒体键也管别处的音箱", "Media keys control other speakers too"), kept.look.afar)
            .detail(tr!("平常只管这台电脑上放的", "Normally, they control only what plays on this PC")),
        Source::YouTube => Group::titled("YouTube")
            .toggle(COMPAT, tr!("兼容播放模式", "Compatibility mode"), kept.tube.compat)
            .detail(tr!("用看不见的网页播放，可能有广告。默认方式放不了时再打开", "Plays through a hidden webpage and may have ads. Turn it on only if songs won’t play the usual way."))
            .danger(
                FORGET,
                tr!("清空听歌记录…", "Clear Listening History…"),
                tr!("会删掉这台电脑上记住的听过的歌、喜欢和不再推荐，推荐从头开始。YouTube 上的歌单不受影响。", "This deletes the songs you’ve played, your favorites, and the songs you don’t want recommended from this PC. Recommendations start over. Your playlists on YouTube aren’t affected."),
                tr!("清空", "Clear"),
            )
            .detail(tr!("推荐靠它来猜，只留在这台电脑", "Recommendations are based on it. It’s kept only on this PC.")),
        Source::External => external_group(ext),
    }
}

fn external_group(ext: &ExtPage<'_>) -> Group {
    let title = ext
        .active
        .map(SourceSummary::display_name)
        .unwrap_or_else(|| tr!("外部音源", "External Source"));
    let mut group = Group::titled(title);
    if let Some(active) = ext.active {
        if let Some(detail) = active.display_detail() {
            group = group.note(detail);
        }
        if active.python {
            group = group.text(
                EXT_PYTHON,
                tr!("Python 解释器或文件夹", "Python executable or folder"),
                ext.python,
                tr!(
                    "留空自动查找；可填 python.exe、py.exe 或它们所在的文件夹路径",
                    "Leave empty to auto-detect, or enter a python.exe, py.exe, or folder path"
                ),
            );
        }
        for action in &active.actions {
            let row_id = format!("{EXT_ACTION_PREFIX}{}", action.id);
            group = group.button(&row_id, action.display_label());
            if let Some(detail) = action.display_detail() {
                group = group.detail(detail);
            }
        }
    }
    group = group
        .button(
            EXT_RELOAD,
            tr!("重新加载外部音源", "Reload External Sources"),
        )
        .detail(tr!(
            "重新扫描本地外部音源目录并刷新配置",
            "Rescan the local external sources folder and refresh settings"
        ));
    if let Some((wrong, text)) = ext.status {
        group = group.row(
            EXT_STATUS,
            tr!("状态", "Status"),
            Kind::Info {
                value: text.into(),
                level: if wrong { Level::Warning } else { Level::Info },
            },
        );
    }
    group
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
        return Some(Err(tr!(
            "要有 Ctrl、Alt、Shift、Win 里的至少两个",
            "Use at least two of Ctrl, Alt, Shift, and Win."
        )
        .into()));
    }
    let Some(combo) = Combo::read(typed) else {
        return Some(Err(tr!(
            "这个键不能用，换一个",
            "This key can’t be used. Choose a different one."
        )
        .into()));
    };
    let others = KEYS.iter().filter(|k| k.0 != press);
    let same = |k: &&(Press, &str, Text)| Combo::read(keys.of(k.0)) == Some(combo);
    if let Some((.., name)) = others.into_iter().find(same) {
        return Some(Err(trf!(
            "这个已经用在「{name}」上了",
            "“{name}” already uses this shortcut."
        )));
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
    Page::new().group(Group::new().row(
        "unknown",
        tr!(
            "现在读不到设置，请关掉这一页再打开",
            "Couldn’t read the settings. Close this page and open it again."
        ),
        kind,
    ))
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
                let page = page(&kept, &[Press::Next], ExtPage::default());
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
            ExtPage::default(),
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

    #[test]
    fn all_of_it_is_in_english_too() {
        lang::with(lang::Lang::En, || {
            for source in [Source::Roon, Source::YouTube] {
                let mut kept = Kept {
                    source,
                    ..Kept::default()
                };
                (kept.look.lyrics, kept.look.lrclib) = (true, true);
                let page = page(&kept, &[Press::Next], ExtPage::default());
                assert_eq!(page.check(0), Ok(()));
                let all = format!("{page:?}");
                assert!(!lang::has_chinese(&all), "{all}");
                assert!(all.contains("Use Suggested Shortcuts"));
                let trouble = page.trouble.unwrap().text;
                assert!(trouble.contains("“Next”"), "{trouble}");
            }
            let keys = Keys::default().filled();
            let wrong = |typed: &str| {
                let typed = Value::Text(typed.into());
                combos(&keys, "key.next", &typed).unwrap().unwrap_err()
            };
            let same = wrong(&keys.play.to_lowercase());
            assert_eq!(same, "“Play / Pause” already uses this shortcut.");
            for why in [wrong("ctrl+a"), wrong("ctrl+alt+nothing")] {
                assert!(!lang::has_chinese(&why), "{why}");
            }
            assert!(!lang::has_chinese(&format!("{:?}", unknown())));

            let sample = crate::ext::SourceSummary {
                id: "local".into(),
                name: "本地曲库".into(),
                en: Some("Local Library".into()),
                detail: Some("说明".into()),
                detail_en: Some("Local library adapter".into()),
                python: true,
                actions: vec![crate::ext::ActionSummary {
                    id: "check".into(),
                    label: "测试".into(),
                    en: Some("Test".into()),
                    detail: Some("检查连接".into()),
                    detail_en: Some("Check connection".into()),
                    terminal: false,
                }],
            };
            let ext_kept = Kept {
                source: Source::External,
                ..Kept::default()
            };
            let ext_page = page(
                &ext_kept,
                &[],
                ExtPage {
                    active: Some(&sample),
                    python: r"C:\Python\python.exe",
                    status: Some((false, "Ready")),
                },
            );
            assert_eq!(ext_page.check(0), Ok(()));
            assert!(ext_page.row(EXT_PYTHON).is_some());
            assert!(ext_page.row(EXT_RELOAD).is_some());
            assert!(ext_page.row("ext.action.check").is_some());
            let ext_all = format!("{ext_page:?}");
            assert!(!lang::has_chinese(&ext_all), "{ext_all}");
        });
    }
}
