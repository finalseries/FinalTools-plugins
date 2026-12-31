//! What the panel shows: a place to drop a file on and, for a FinalTools without a page for them ([`crate::page`]), the settings.

use std::hash::{DefaultHasher, Hash, Hasher};

use ft_plugin_guest::core::ui::{Kind, ListRow, Node, RowButton, TextStyle, Tree};

use crate::settings::{Settings, Trouble};

/// Switches, buttons and fields, by their ids.
pub const ON: &str = "on";
pub const HOLD: &str = "hold";
pub const LEAVE: &str = "leave";
pub const RETRY: &str = "retry";
pub const UNDERSTOOD: &str = "understood";
pub const LOOK: &str = "look";
pub const EXTENSION: &str = "extension";
pub const ADD: &str = "add";
pub const SKIP: &str = "skip";

pub(crate) struct Look<'a> {
    pub settings: &'a Settings,
    pub trouble: Option<Trouble>,
    /// Whether the keys are heard: false when they should be and are not.
    pub works: bool,
    /// What is in the field for another extension, and why the last one was not taken or a setting not kept.
    pub draft: &'a str,
    pub refused: Option<&'a str>,
    /// Why there is no preview any more, if nobody closed it.
    pub broken: Option<&'a str>,
    /// Whether this FinalTools has it show files beside its results.
    pub beside: bool,
    /// Whether this FinalTools has a page for the settings, so that the panel has none.
    pub apart: bool,
}

/// What is said of it, and the button that is about it.
pub(crate) fn trouble(trouble: &Trouble) -> (String, &'static str, &'static str) {
    match trouble {
        Trouble::Unread => {
            let says = "设置文件现在打不开，先使用默认设置。原来的设置没有动。";
            (says.into(), LOOK, "重新读取")
        }
        Trouble::Damaged(name) => {
            let says = format!(
                "设置已损坏，现在使用默认设置。原来的内容保留在插件的数据文件夹里，文件名是 {name}"
            );
            (says, UNDERSTOOD, "知道了")
        }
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
    if let Some(what) = &look.trouble {
        let (says, id, label) = trouble(what);
        all.push(text("trouble", &says, TextStyle::Body));
        all.push(button(id, label));
    }
    if !look.apart {
        all.push(toggle(ON, "空白键预览", settings.on, true));
    } else if !settings.on {
        all.push(text("off", "空白键预览现在关着", TextStyle::Body));
    }
    if settings.on && !look.works {
        let says = "现在无法使用：Windows 没有把按键告诉这个插件。";
        all.push(text("deaf", says, TextStyle::Body));
        all.push(button(RETRY, "重试"));
    }
    if !look.apart {
        all.push(toggle(
            HOLD,
            "按住时预览：按住空白键才显示，放开就关闭",
            settings.hold,
            settings.on,
        ));
        let leaves = "离开时关闭：切换到其他窗口时关闭预览，固定的除外";
        all.push(toggle(LEAVE, leaves, settings.leave, settings.on));
    }
    let limits = "在文件资源管理器或桌面选取文件，按空白键预览，再按一次关闭。固定的预览会一直留着，直到把它关闭。\
        以管理员身份运行的窗口里没有作用。要在关闭这个面板后继续使用，请保持「在后台运行」开启。";
    all.push(text("limits", limits, TextStyle::Hint));
    if look.beside {
        let beside =
            "在 FinalTools 里搜索文件时，选中的文件也由它显示在结果旁边，不受空白键的开关影响。\
            不需要时，在 FinalTools 的设置里关闭「预览文件」。";
        all.push(text("beside", beside, TextStyle::Hint));
    }

    all.push(node("line1", Kind::Divider));
    if let Some(broken) = look.broken {
        all.push(text("broken", broken, TextStyle::Body));
    }
    let drop_zone = Kind::DropZone {
        label: "也可以把要预览的文件拖到这里".into(),
        accept: Vec::new(),
        multiple: false,
        slim: true,
    };
    all.push(node("file", drop_zone));
    let kinds = "能显示图片、文本、代码、Markdown、PDF 和压缩文件的清单，也能播放影片与声音。其他文件只显示信息。";
    all.push(text("kinds", kinds, TextStyle::Hint));

    all.push(node("line2", Kind::Divider));
    if look.apart {
        let place = "空白键的开关、略过的类型：管理中心 › 我的扩展 › 文件预览";
        all.push(text("apart", place, TextStyle::Hint));
    } else {
        skips(look, &mut all);
    }
    let kind = Kind::Column { children: all };
    Tree {
        root: node("all", kind),
    }
}

fn skips(look: &Look, all: &mut Vec<Node>) {
    let settings = look.settings;
    all.push(text("skips", "略过的类型", TextStyle::Title));
    let what = "这些扩展名的文件只显示信息，不读取内容。";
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
    let text = text.into();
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
    fn the_manifest_is_one_the_host_takes() {
        let manifest = include_str!("../plugin.json");
        let plugin = ft_plugin_guest::core::manifest::decode(manifest).unwrap();
        assert_eq!(plugin.version.to_string(), env!("CARGO_PKG_VERSION"));
        assert!(plugin.previews);
    }

    #[test]
    fn every_panel_is_one_the_host_takes() {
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
                let mut look = Look {
                    settings,
                    trouble: trouble.clone(),
                    works: false,
                    draft: "mp",
                    refused: Some("x"),
                    broken: Some("x"),
                    beside: true,
                    apart: false,
                };
                let tree = of(&look);
                assert_eq!(tree.check(), Ok(()));
                assert!(tree.find(RETRY).is_some());
                look.apart = true;
                let tree = of(&look);
                assert_eq!(tree.check(), Ok(()));
                assert!(tree.find(RETRY).is_some() && tree.find("file").is_some());
                for set in [ON, HOLD, LEAVE, EXTENSION, SKIP] {
                    assert!(tree.find(set).is_none(), "{set} is on the page");
                }
                let page = crate::page::of(&look);
                assert_eq!(page.check(0), Ok(()));
                assert!(page.row(RETRY).is_some());
            }
        }
    }
}
