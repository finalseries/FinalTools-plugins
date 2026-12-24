//! What the panel shows, as long as there is no window: where to drop a file, and what became of it.

use ft_plugin_guest::core::ui::{Kind, Node, TextStyle, Tree};

use crate::shown::Seen;

pub const RELOAD: &str = "reload";
pub const FETCH: &str = "fetch";
/// Longer names are cut: the panel refuses a text that is too long as a whole.
const LONG: usize = 300;

/// Before a file is chosen, or with something to say in place of it.
pub fn empty(says: Option<&str>) -> Tree {
    let says = says.unwrap_or("开发中：只读取文件并报告结果，还不能显示内容");
    column(vec![drop_zone(), text("says", says, TextStyle::Hint)])
}

pub fn of(seen: &Seen) -> Tree {
    let mut children = vec![drop_zone(), text("name", &seen.name, TextStyle::Title)];
    if let Some(read) = &seen.content {
        let read = format!("已读取 {read} 字节");
        children.push(text("content", &read, TextStyle::Body));
    }
    for (n, note) in seen.notes.iter().enumerate() {
        children.push(text(&format!("note{n}"), note, TextStyle::Body));
    }
    if let Some(size) = seen.size {
        let size = format!("大小：{size} 字节");
        children.push(text("size", &size, TextStyle::Hint));
    }
    if let Some((fetches, label)) = &seen.button {
        let kind = Kind::Button {
            label: label.clone(),
            enabled: true,
            strong: false,
        };
        children.push(node(if *fetches { FETCH } else { RELOAD }, kind));
    }
    column(children)
}

fn column(children: Vec<Node>) -> Tree {
    Tree {
        root: node("all", Kind::Column { children }),
    }
}

fn drop_zone() -> Node {
    let kind = Kind::DropZone {
        label: "把要预览的文件拖到这里".into(),
        accept: Vec::new(),
        multiple: false,
        slim: true,
    };
    node("file", kind)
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
        let seen = Seen {
            name: "长".repeat(40_000),
            notes: vec!["a".into(), "b".repeat(9_000)],
            content: Some("12".into()),
            size: Some(5),
            button: Some((true, "下载并预览".into())),
        };
        for tree in [empty(None), empty(Some("x")), of(&seen)] {
            assert_eq!(tree.check(), Ok(()));
        }
        assert!(of(&seen).find(FETCH).is_some());
        assert!(of(&seen).find(RELOAD).is_none());
    }
}
