//! What the panel shows: the settings, and in place of the window there is not yet, what became of the last file.

use std::hash::{DefaultHasher, Hash, Hasher};

use ft_plugin_guest::core::ui::{Kind, ListRow, Node, RowButton, TextStyle, Tree};

use crate::settings::{Settings, Trouble};
use crate::shown::{Order, Seen};

/// Switches, buttons and fields, by their ids.
pub const ON: &str = "on";
pub const HOLD: &str = "hold";
pub const RETRY: &str = "retry";
pub const UNDERSTOOD: &str = "understood";
pub const LOOK: &str = "look";
pub const EXTENSION: &str = "extension";
pub const ADD: &str = "add";
pub const SKIP: &str = "skip";
const RELOAD: &str = "reload";
const FETCH: &str = "fetch";
/// Longer names are cut: the panel refuses a text that is too long as a whole.
const LONG: usize = 300;

/// What became of the last file.
#[derive(Debug, Default)]
pub(crate) enum Shown {
    #[default]
    Nothing,
    Seen(Seen),
    Says(&'static str),
}

pub(crate) struct Look<'a> {
    pub settings: &'a Settings,
    pub trouble: Option<Trouble>,
    /// Whether the keys are heard: false when they should be and are not.
    pub works: bool,
    /// What is in the field for another extension, and why the last one was not taken or a setting not kept.
    pub draft: &'a str,
    pub refused: Option<&'a str>,
    pub shown: &'a Shown,
    /// How many are selected.
    pub total: u32,
    /// The number of the process that shows it.
    pub process: u64,
}

/// What was meant by a press on button `id`: something about what the process of that number showed.
pub fn pressed(id: &str) -> Option<(u64, Order)> {
    let mut parts = id.split('.');
    let does = parts.next()?;
    let (process, choice) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    match does {
        RELOAD => Some((process, Order::Reload(choice))),
        FETCH => Some((process, Order::Fetch(choice))),
        _ => None,
    }
}

/// The id of an extension's row: the panel may show one that is gone by now, so its place in the list will not do.
pub fn row(extension: &str) -> String {
    let mut hasher = DefaultHasher::new();
    extension.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

pub(crate) fn of(look: &Look) -> Tree {
    let settings = look.settings;
    let mut all = Vec::new();
    match &look.trouble {
        Some(Trouble::Unread) => {
            let says = "设置文件现在打不开，先使用默认设置。原来的设置没有动。";
            all.push(text("trouble", says, TextStyle::Body));
            all.push(button(LOOK, "重新读取"));
        }
        Some(Trouble::Damaged(name)) => {
            let says = format!(
                "设置已损坏，现在使用默认设置。原来的内容保留在插件的数据文件夹里，文件名是 {name}"
            );
            all.push(text("trouble", &says, TextStyle::Body));
            all.push(button(UNDERSTOOD, "知道了"));
        }
        None => {}
    }
    all.push(toggle(ON, "空白键预览", settings.on, true));
    if settings.on && !look.works {
        let says = "现在无法使用：Windows 没有把按键告诉这个插件。";
        all.push(text("deaf", says, TextStyle::Body));
        all.push(button(RETRY, "重试"));
    }
    all.push(toggle(
        HOLD,
        "按住时预览：按住空白键才显示，放开就关闭",
        settings.hold,
        settings.on,
    ));
    let limits = "在文件资源管理器或桌面选取文件，按空白键预览，再按一次关闭。\
        以管理员身份运行的窗口里没有作用。要在关闭这个面板后继续使用，请保持「在后台运行」开启。";
    all.push(text("limits", limits, TextStyle::Hint));

    all.push(node("line1", Kind::Divider));
    shown(look, &mut all);

    all.push(node("line2", Kind::Divider));
    all.push(text("skips", "略过的类型", TextStyle::Title));
    let what = "这些扩展名的文件只显示一张提示卡，不读取内容。";
    all.push(text("skips_what", what, TextStyle::Hint));
    let field = Kind::TextField {
        value: look.draft.into(),
        placeholder: "扩展名，例如 mp4".into(),
        masked: false,
    };
    let children = vec![node(EXTENSION, field), button(ADD, "添加")];
    all.push(node("more", Kind::Row { children }));
    if let Some(refused) = look.refused {
        all.push(text("refused", refused, TextStyle::Body));
    }
    if !settings.skip.is_empty() {
        let rows = settings.skip.iter().map(|extension| ListRow {
            id: row(extension),
            icon: None,
            title: format!(".{extension}"),
            subtitle: String::new(),
            right: String::new(),
            buttons: vec![RowButton {
                id: "remove".into(),
                label: "移除".into(),
            }],
        });
        let rows = rows.collect();
        all.push(node(SKIP, Kind::List { rows }));
    }
    let kind = Kind::Column { children: all };
    Tree {
        root: node("all", kind),
    }
}

/// `process` is in the id of a button, and the choice: the panel may show one file a moment longer when another is chosen
/// already, and what is pressed is meant for the one that is seen.
fn shown(look: &Look, all: &mut Vec<Node>) {
    let drop_zone = Kind::DropZone {
        label: "也可以把要预览的文件拖到这里".into(),
        accept: Vec::new(),
        multiple: false,
        slim: true,
    };
    all.push(node("file", drop_zone));
    let seen = match look.shown {
        Shown::Seen(seen) => seen,
        Shown::Nothing => {
            let says = "开发中：只读取文件并在这里报告结果，还没有预览窗口";
            return all.push(text("says", says, TextStyle::Hint));
        }
        Shown::Says(says) => return all.push(text("says", says, TextStyle::Hint)),
    };
    all.push(text("name", &seen.name, TextStyle::Title));
    if look.total > 1 {
        let total = format!("已选取 {} 个项目，这是第一个", look.total);
        all.push(text("total", &total, TextStyle::Body));
    }
    if let Some(read) = &seen.content {
        let read = format!("已读取 {read} 字节");
        all.push(text("content", &read, TextStyle::Body));
    }
    for (n, note) in seen.notes.iter().enumerate() {
        all.push(text(&format!("note{n}"), note, TextStyle::Body));
    }
    if let Some(size) = seen.size {
        let size = format!("大小：{size} 字节");
        all.push(text("size", &size, TextStyle::Hint));
    }
    if let Some((fetches, label)) = &seen.button {
        let does = if *fetches { FETCH } else { RELOAD };
        let id = format!("{does}.{}.{}", look.process, seen.choice);
        all.push(button(&id, label));
    }
}

fn toggle(id: &str, label: &str, on: bool, enabled: bool) -> Node {
    let kind = Kind::Toggle {
        label: label.into(),
        on,
        check: false,
        enabled,
    };
    node(id, kind)
}

fn button(id: &str, label: &str) -> Node {
    let kind = Kind::Button {
        label: label.into(),
        enabled: true,
        strong: false,
    };
    node(id, kind)
}

fn text(id: &str, text: &str, style: TextStyle) -> Node {
    let mut text = text.to_string();
    if let Some((at, _)) = text.char_indices().nth(LONG) {
        text.truncate(at);
        text.push('…');
    }
    node(id, Kind::Text { text, style })
}

fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_panel_is_one_the_host_takes() {
        let seen = Shown::Seen(Seen {
            choice: u64::MAX,
            name: "长".repeat(40_000),
            notes: vec!["a".into(), "b".repeat(9_000)],
            content: Some("12".into()),
            size: Some(5),
            button: Some((true, "下载并预览".into())),
        });
        let mut full = Settings::default();
        for n in 0..200 {
            full.add(&format!("{n:长>32}")).unwrap();
        }
        let none = Settings::default();
        for settings in [&none, &full] {
            for trouble in [
                None,
                Some(Trouble::Unread),
                Some(Trouble::Damaged("a".into())),
            ] {
                for shown in [&Shown::Nothing, &Shown::Says("x"), &seen] {
                    let tree = of(&Look {
                        settings,
                        trouble: trouble.clone(),
                        works: false,
                        draft: "mp",
                        refused: Some("x"),
                        shown,
                        total: 5_000,
                        process: u64::MAX,
                    });
                    assert_eq!(tree.check(), Ok(()));
                    assert!(tree.find(RETRY).is_some());
                }
            }
        }
    }

    #[test]
    fn a_button_is_about_what_was_seen_with_it() {
        assert_eq!(pressed("fetch.2.7"), Some((2, Order::Fetch(7))));
        assert_eq!(pressed("reload.1.3"), Some((1, Order::Reload(3))));
        for id in ["fetch", "fetch.1", "file.1.2", "fetch.a.1", "", ON, LOOK] {
            assert_eq!(pressed(id), None, "{id}");
        }
    }
}
