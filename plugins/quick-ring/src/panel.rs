//! What the panel shows: what is on the ring, and what can be put there, by dragging it here, from the desktop, or by typing
//! its name.

use std::path::Path;

use ft_plugin_guest::core::protocol::PictureId;
use ft_plugin_guest::core::ui::{Kind, ListRow, Node, Picture, RowButton, TextStyle, Tree};
use lang::{tr, trf};

use crate::apps::App;
use crate::keys;
use crate::store::{Settings, WAYS};

pub const DROP: &str = "drop";
pub const ITEMS: &str = "items";
pub const MORE: &str = "more";
pub const REMOVE: &str = "remove";
pub const ADD: &str = "add";

pub struct Look<'a> {
    pub settings: &'a Settings,
    pub typed: &'a str,
    /// What can be put there: what was found, or what is on the desktop, each with its number.
    pub more: &'a [(usize, &'a App)],
    /// Windows was asked for its programs, and has not answered.
    pub is_looking: bool,
    pub trouble: Option<&'a str>,
    /// Whether another plug-in does something with files, so that they are of use here.
    pub has_files: bool,
}

/// `picture` sends that of a file, unless it is there already.
pub fn of(look: &Look, mut picture: impl FnMut(&Path) -> Option<PictureId>) -> Tree {
    let settings = look.settings;
    let mut all = vec![node(
        DROP,
        Kind::DropZone {
            label: tr!(
                "把应用、游戏或文件夹的图标拖到这里，放上圆环",
                "Drag an app, game, or folder icon here to add it to the ring"
            )
            .into(),
            accept: Vec::new(),
            multiple: true,
            slim: true,
        },
    )];
    let count = settings.items.iter().flatten().count();
    if let Some(trouble) = look.trouble {
        all.push(text("trouble", trouble, TextStyle::Body));
    }
    all.push(text("how", &how(look, count), TextStyle::Hint));
    let mut sent = |path: &Path| picture(path).map(|picture| Picture::Sent { picture });
    let is_typed = !look.typed.trim().is_empty();
    if !is_typed && count > 0 {
        let title = trf!(zh: ("圆环上的 {count} 个"), en: ("{} on the ring", lang::count(count, "item", "items")));
        all.push(text("title", &title, TextStyle::Title));
        let rows = WAYS
            .iter()
            .zip(&settings.items)
            .filter_map(|((_, way), item)| {
                let item = item.as_ref()?;
                Some(ListRow {
                    id: format!("i{}", item.number),
                    icon: sent(&item.path),
                    title: item.name.clone(),
                    subtitle: String::new(),
                    right: trf!("往{way}", "{way}"),
                    buttons: vec![button(REMOVE, tr!("移除", "Remove"))],
                })
            });
        let rows = rows.collect();
        all.push(node(ITEMS, Kind::List { rows }));
    }
    let title = match (is_typed, look.more.is_empty()) {
        (true, true) if look.is_looking => tr!("正在找…", "Searching…"),
        (true, true) => tr!("没有找到这个名字的应用", "No apps with this name"),
        (true, false) => tr!("找到的应用", "Results"),
        (false, true) => "",
        (false, false) => tr!("桌面上的", "On the desktop"),
    };
    if !title.is_empty() {
        all.push(text("others", title, TextStyle::Title));
    }
    let rows: Vec<_> = look
        .more
        .iter()
        .map(|(n, app)| ListRow {
            id: format!("m{n}"),
            icon: sent(&app.path),
            title: app.name.clone(),
            subtitle: String::new(),
            right: String::new(),
            buttons: vec![button(ADD, tr!("放上圆环", "Add to Ring"))],
        })
        .collect();
    if !rows.is_empty() {
        all.push(node(MORE, Kind::List { rows }));
    }
    Tree {
        root: node("all", Kind::Column { children: all }),
    }
}

fn how(look: &Look, count: usize) -> String {
    let settings = look.settings;
    let mut how = match settings.launch {
        true if count == 0 => tr!(
            "也可以直接打应用的名字来找。",
            "You can also type an app’s name to find it."
        ).to_owned(),
        true if settings.keys.is_empty() => {
            tr!(
                "常用的快捷键都被别的程序占用了，在「管理中心 › 我的扩展」里录一个。",
                "Other apps are using the suggested shortcuts. Record one in Management Center › My Extensions."
            ).into()
        }
        true => trf!(
            "{}，往应用的方向甩一下鼠标，松开就打开。\
            方向、名字和按键在「管理中心 › 我的扩展」里改。",
            "{}, flick the mouse toward an app, and release to open it. \
            Change positions, names, and keys in Management Center › My Extensions.",
            keys::how(&settings.keys)
        ),
        false => tr!(
            "启动圆环已关闭，可以在「管理中心 › 我的扩展」里打开。",
            "The ring for apps is turned off. You can turn it on in Management Center › My Extensions."
        ).into(),
    };
    if settings.files && look.has_files {
        how += lang::gap();
        how += tr!(
            "按住 Ctrl 拖文件，会在圆环上选格式。",
            "Drag files with Ctrl held to choose a format on the ring."
        );
    }
    how
}

fn button(id: &str, label: &str) -> RowButton {
    RowButton {
        id: id.into(),
        label: label.into(),
    }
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
