//! What the panel shows, as long as there is no window: where to drop a file, and what became of it.

use ft_plugin_guest::core::ui::{Kind, Node, TextStyle, Tree};

use crate::shown::{Order, Seen};

const RELOAD: &str = "reload";
const FETCH: &str = "fetch";
/// Longer names are cut: the panel refuses a text that is too long as a whole.
const LONG: usize = 300;

/// Before a file is chosen, or with something to say in place of it.
pub fn empty(says: Option<&str>) -> Tree {
    let says = says.unwrap_or("开发中：只读取文件并报告结果，还不能显示内容");
    column(vec![drop_zone(), text("says", says, TextStyle::Hint)])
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

/// `process` is the number of the one that says so. A button has it and the choice in its id: the panel may show one file
/// a moment longer when another is chosen already, and what is pressed is meant for the one that is seen.
pub fn of(seen: &Seen, process: u64) -> Tree {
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
        let does = if *fetches { FETCH } else { RELOAD };
        children.push(node(&format!("{does}.{process}.{}", seen.choice), kind));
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
            choice: u64::MAX,
            name: "长".repeat(40_000),
            notes: vec!["a".into(), "b".repeat(9_000)],
            content: Some("12".into()),
            size: Some(5),
            button: Some((true, "下载并预览".into())),
        };
        for tree in [empty(None), empty(Some("x")), of(&seen, u64::MAX)] {
            assert_eq!(tree.check(), Ok(()));
        }
        assert!(of(&seen, 2).find("fetch.2.18446744073709551615").is_some());
    }

    #[test]
    fn a_button_is_about_what_was_seen_with_it() {
        assert_eq!(pressed("fetch.2.7"), Some((2, Order::Fetch(7))));
        assert_eq!(pressed("reload.1.3"), Some((1, Order::Reload(3))));
        for id in ["fetch", "fetch.1", "file.1.2", "fetch.a.1", ""] {
            assert_eq!(pressed(id), None, "{id}");
        }
    }
}
