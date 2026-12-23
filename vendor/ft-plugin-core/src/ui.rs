//! The interface a plug-in describes: a tree of fixed components that FinalTools draws under the input row with its
//! own GPUI components (the owner's ruling: the plug-in says what is there and what it says; the host decides how it
//! looks, in the person's theme). This module is the description only; drawing is `ft-ui`'s, in another pull request.
//!
//! Every component has an id the plug-in chooses. What the person does to a component comes back to the plug-in as
//! an [`Event`] naming that id (and, inside a list, the row's and the row button's). A plug-in replaces its whole tree
//! each time anything changes ([`crate::protocol::FromPlugin::Ui`]); trees are small (a panel, not a document) and a
//! whole tree is simpler to reason about on both sides than a diff. The host keeps the text a person is typing into a
//! text field whose `value` did not change between two trees, so a plug-in that redraws on every keystroke does not
//! fight the caret.
//!
//! [`Tree::check`] is the shape check the host runs on every tree before it draws it: a plug-in whose tree fails is
//! told nothing and is stopped, as for any other protocol fault.

use serde::{Deserialize, Serialize};

use crate::protocol::{FileId, PictureId};

/// Components in one tree.
pub const MAX_NODES: usize = 2_000;
/// Nesting of columns and rows, the root counted.
pub const MAX_DEPTH: usize = 16;
pub const MAX_ID: usize = 64;
/// Characters in one text, label, placeholder, title, subtitle or right-hand text.
pub const MAX_TEXT: usize = 4_096;
/// Characters in a text field's value.
pub const MAX_VALUE: usize = 65_536;
/// Rows in one list.
pub const MAX_ROWS: usize = 1_000;
/// Buttons on one row.
pub const MAX_ROW_BUTTONS: usize = 4;
/// Extensions one drop zone accepts.
pub const MAX_ACCEPT: usize = 32;
/// The longest unit a slider writes after its number, in characters.
pub const MAX_UNIT: usize = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tree {
    pub root: Node,
}

/// One component. `id` is the plug-in's name for it; `kind` says what it is and what it shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    #[serde(flatten)]
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    /// Children one under another.
    Column { children: Vec<Node> },
    /// Children side by side.
    Row { children: Vec<Node> },
    Text {
        text: String,
        #[serde(default)]
        style: TextStyle,
    },
    /// A press is [`Event::Clicked`]. `strong` fills it with the accent: what Enter in the input box does, or the one of
    /// several that is on. The one that is on has nothing to do, so it is not `enabled` either; it keeps its colours.
    Button {
        label: String,
        #[serde(default = "yes")]
        enabled: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        strong: bool,
    },
    /// A single line of text the person edits. Each change is [`Event::Changed`]; Enter is [`Event::Submitted`].
    /// `masked` is for a secret such as a service key: the host draws a dot for each character instead of the text,
    /// and the text cannot be copied or cut out of the field. Off when absent, and left out of the JSON when off.
    TextField {
        #[serde(default)]
        value: String,
        #[serde(default)]
        placeholder: String,
        #[serde(default, skip_serializing_if = "is_false")]
        masked: bool,
    },
    /// Where files are dropped (or chosen through the host's file dialog, when the host offers one). `accept` lists
    /// the extensions taken, lower case without the dot; empty takes any file. A drop is [`Event::Dropped`], with
    /// only the files whose extension is accepted; with `multiple` off the host hands over the first one.
    DropZone {
        label: String,
        #[serde(default)]
        accept: Vec<String>,
        #[serde(default)]
        multiple: bool,
    },
    /// Rows like the input window's result rows. A press on a row is [`Event::RowClicked`]; a press on a row's
    /// button is [`Event::RowButton`].
    List { rows: Vec<ListRow> },
    /// `value` from 0 to 1, or none for a bar that only moves.
    Progress {
        #[serde(default)]
        value: Option<f32>,
    },
    /// A whole number the person sets by dragging, or with the arrow keys, Page Up and Down, Home and End: from `min` to
    /// `max`, by `step`. Each change is [`Event::Slid`]. `shown` draws the number at the right with `unit` after it, and it
    /// follows the pointer without waiting for the plug-in.
    Slider {
        value: i32,
        #[serde(default)]
        min: i32,
        #[serde(default = "hundred")]
        max: i32,
        #[serde(default = "one")]
        step: i32,
        #[serde(default)]
        shown: bool,
        #[serde(default)]
        unit: String,
        #[serde(default = "yes")]
        enabled: bool,
    },
    /// A picture the plug-in sent ([`crate::protocol::FromPlugin::Picture`]) or a file the person dropped, scaled to
    /// fit; `caption` under it, if any.
    Picture {
        picture: Picture,
        #[serde(default)]
        caption: String,
    },
    /// A small picture for a row, such as a logo or a sign, in a box of the same size for all of them. It is drawn in its
    /// own colours, so the plug-in sends one that goes with the person's theme.
    Icon { picture: Picture },
    Divider,
}

fn yes() -> bool {
    true
}

fn hundred() -> i32 {
    100
}

fn one() -> i32 {
    1
}

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextStyle {
    #[default]
    Body,
    Title,
    /// Secondary text in the muted colour.
    Hint,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListRow {
    /// Unique within its list.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Picture>,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    /// Right-aligned text on the row (a size, a state).
    #[serde(default)]
    pub right: String,
    #[serde(default)]
    pub buttons: Vec<RowButton>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowButton {
    /// Unique within its row.
    pub id: String,
    pub label: String,
}

/// Where a picture's bytes come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum Picture {
    /// A file the person handed the plug-in (the host has its path and reads it itself).
    File { file: FileId },
    /// Encoded image bytes the plug-in sent with a `Picture` message.
    Sent { picture: PictureId },
}

/// What the person did to a component, named by the ids the plug-in gave, or in the input box.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    Clicked { id: String },
    /// A text field's value after an edit.
    Changed { id: String, value: String },
    /// Enter in a text field, with its value.
    Submitted { id: String, value: String },
    /// A slider's value. `done` is false while the person drags, and true once they let go and for each key. One that waits
    /// for a busy plug-in gives way to a newer one, so not every value on the way is told; the last always is.
    Slid { id: String, value: i32, done: bool },
    /// Files dropped on a drop zone. Each gets a [`FileId`] the plug-in reads it through; the host keeps the paths.
    Dropped { id: String, files: Vec<DroppedFile> },
    RowClicked { list: String, row: String },
    RowButton { list: String, row: String, button: String },
    /// Enter in the input box, with the text there; and the Enter or click that opened the panel, when text followed the
    /// keyword. The same text was told as [`crate::protocol::ToPlugin::Input`] before.
    Entered { text: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DroppedFile {
    pub file: FileId,
    /// The file's name with its extension, without its folder.
    pub name: String,
    /// In bytes.
    pub size: u64,
    /// Where it is, for a plug-in that opens it itself. Absent for the rare path that is not Unicode, whose file is
    /// read through the host as every other can be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// Why a tree is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// More than [`MAX_NODES`] components.
    Nodes,
    /// Deeper than [`MAX_DEPTH`].
    Depth,
    /// An id that is not 1 to 64 of ASCII letters, digits, `.`, `_` and `-`.
    Id(String),
    /// A component id used twice, a row id used twice in one list, or a button id used twice on one row.
    Duplicate(String),
    /// A text longer than its limit or holding a control character other than a line break, on the component named.
    Text(String),
    /// A progress value outside 0 to 1 or not a number.
    Progress(String),
    /// A slider whose `min` is not under its `max`, whose `value` is outside them, whose `step` is under 1 or whose `unit`
    /// is longer than [`MAX_UNIT`] or more than one line.
    Slider(String),
    /// An extension that is not 1 to 16 of lower-case ASCII letters and digits, or too many of them.
    Accept(String),
    /// More rows than [`MAX_ROWS`], or more buttons on a row than [`MAX_ROW_BUTTONS`].
    Rows(String),
}

/// An id as a plug-in writes it.
pub fn is_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_ID && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
}

/// An extension a drop zone names: 1 to 16 of `a-z` and `0-9`, no dot.
pub fn is_extension(s: &str) -> bool {
    (1..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn text_ok(s: &str, max: usize) -> bool {
    s.chars().count() <= max && !s.chars().any(|c| c.is_control() && c != '\n')
}

impl Tree {
    /// Whether slider `id` is there, enabled, and reaches `value`. What the person set on an older tree counts no more
    /// otherwise.
    pub fn slides_to(&self, id: &str, value: i32) -> bool {
        matches!(self.find(id).map(|n| &n.kind), Some(Kind::Slider { min, max, enabled: true, .. }) if (min..=max).contains(&&value))
    }

    /// The shape check: counts, depth, ids and texts within their limits. Nothing about meaning.
    pub fn check(&self) -> Result<(), Fault> {
        let mut seen = Vec::new();
        let mut count = 0usize;
        self.root.check(1, &mut seen, &mut count)
    }

    /// The component with this id, if any.
    pub fn find(&self, id: &str) -> Option<&Node> {
        self.root.find(id)
    }
}

impl Node {
    fn check(&self, depth: usize, seen: &mut Vec<String>, count: &mut usize) -> Result<(), Fault> {
        *count += 1;
        if *count > MAX_NODES {
            return Err(Fault::Nodes);
        }
        if depth > MAX_DEPTH {
            return Err(Fault::Depth);
        }
        if !is_id(&self.id) {
            return Err(Fault::Id(self.id.clone()));
        }
        if seen.contains(&self.id) {
            return Err(Fault::Duplicate(self.id.clone()));
        }
        seen.push(self.id.clone());
        let text = |s: &str, max: usize| text_ok(s, max).then_some(()).ok_or_else(|| Fault::Text(self.id.clone()));
        match &self.kind {
            Kind::Column { children } | Kind::Row { children } => {
                for child in children {
                    child.check(depth + 1, seen, count)?;
                }
            }
            Kind::Text { text: t, .. } => text(t, MAX_TEXT)?,
            Kind::Button { label, .. } => text(label, MAX_TEXT)?,
            Kind::TextField { value, placeholder, .. } => {
                text(value, MAX_VALUE)?;
                text(placeholder, MAX_TEXT)?;
                if value.contains('\n') || placeholder.contains('\n') {
                    return Err(Fault::Text(self.id.clone()));
                }
            }
            Kind::DropZone { label, accept, .. } => {
                text(label, MAX_TEXT)?;
                if accept.len() > MAX_ACCEPT {
                    return Err(Fault::Accept(accept[MAX_ACCEPT].clone()));
                }
                if let Some(bad) = accept.iter().enumerate().find(|(i, e)| !is_extension(e) || accept[..*i].contains(e)) {
                    return Err(Fault::Accept(bad.1.clone()));
                }
            }
            Kind::List { rows } => {
                if rows.len() > MAX_ROWS {
                    return Err(Fault::Rows(self.id.clone()));
                }
                let mut row_ids: Vec<&str> = Vec::with_capacity(rows.len());
                for row in rows {
                    if !is_id(&row.id) {
                        return Err(Fault::Id(row.id.clone()));
                    }
                    if row_ids.contains(&row.id.as_str()) {
                        return Err(Fault::Duplicate(row.id.clone()));
                    }
                    row_ids.push(&row.id);
                    text(&row.title, MAX_TEXT)?;
                    text(&row.subtitle, MAX_TEXT)?;
                    text(&row.right, MAX_TEXT)?;
                    if row.buttons.len() > MAX_ROW_BUTTONS {
                        return Err(Fault::Rows(self.id.clone()));
                    }
                    for (i, b) in row.buttons.iter().enumerate() {
                        if !is_id(&b.id) {
                            return Err(Fault::Id(b.id.clone()));
                        }
                        if row.buttons[..i].iter().any(|o| o.id == b.id) {
                            return Err(Fault::Duplicate(b.id.clone()));
                        }
                        text(&b.label, MAX_TEXT)?;
                    }
                }
            }
            Kind::Progress { value } => {
                if let Some(v) = value {
                    if !(0.0..=1.0).contains(v) {
                        return Err(Fault::Progress(self.id.clone()));
                    }
                }
            }
            Kind::Slider { value, min, max, step, unit, .. } => {
                if min >= max || !(min..=max).contains(&value) || *step < 1 || !text_ok(unit, MAX_UNIT) || unit.contains(['\n', '\u{2028}', '\u{2029}']) {
                    return Err(Fault::Slider(self.id.clone()));
                }
            }
            Kind::Picture { caption, .. } => text(caption, MAX_TEXT)?,
            Kind::Icon { .. } | Kind::Divider => {}
        }
        Ok(())
    }

    fn find(&self, id: &str) -> Option<&Node> {
        if self.id == id {
            return Some(self);
        }
        match &self.kind {
            Kind::Column { children } | Kind::Row { children } => children.iter().find_map(|c| c.find(id)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, kind: Kind) -> Node {
        Node { id: id.into(), kind }
    }

    fn column(id: &str, children: Vec<Node>) -> Node {
        node(id, Kind::Column { children })
    }

    fn panel() -> Tree {
        Tree {
            root: column(
                "root",
                vec![
                    node("title", Kind::Text { text: "Echo".into(), style: TextStyle::Title }),
                    node("drop", Kind::DropZone { label: "拖图片到这里".into(), accept: vec!["png".into(), "jpg".into()], multiple: true }),
                    node(
                        "files",
                        Kind::List {
                            rows: vec![ListRow {
                                id: "f1".into(),
                                icon: Some(Picture::File { file: FileId(1) }),
                                title: "a.png".into(),
                                subtitle: "1.2 MB".into(),
                                right: "done".into(),
                                buttons: vec![RowButton { id: "remove".into(), label: "移除".into() }],
                            }],
                        },
                    ),
                    node("progress", Kind::Progress { value: Some(0.5) }),
                    node("sep", Kind::Divider),
                    node("row", Kind::Row { children: vec![node("name", Kind::TextField { value: "x".into(), placeholder: "名称".into(), masked: false }), node("go", Kind::Button { label: "开始".into(), enabled: true, strong: false })] }),
                    node("preview", Kind::Picture { picture: Picture::Sent { picture: PictureId(7) }, caption: String::new() }),
                    node("logo", Kind::Icon { picture: Picture::Sent { picture: PictureId(8) } }),
                ],
            ),
        }
    }

    #[test]
    fn a_panel_passes_and_round_trips_through_json() {
        let t = panel();
        assert_eq!(t.check(), Ok(()));
        let text = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Tree>(&text).unwrap(), t);
        assert!(t.find("go").is_some());
        assert!(t.find("f1").is_none(), "rows are not components");
    }

    #[test]
    fn the_json_names_kinds_and_defaults_the_optional_fields() {
        let text = r#"{"root":{"id":"r","kind":"column","children":[
            {"id":"t","kind":"text","text":"hi"},
            {"id":"b","kind":"button","label":"go"},
            {"id":"o","kind":"button","label":"on","enabled":false,"strong":true},
            {"id":"f","kind":"text_field"},
            {"id":"d","kind":"drop_zone","label":"drop"},
            {"id":"l","kind":"list","rows":[{"id":"x","title":"X"}]},
            {"id":"p","kind":"progress"},
            {"id":"n","kind":"slider","value":40},
            {"id":"i","kind":"picture","picture":{"source":"file","file":3}},
            {"id":"s","kind":"divider"}]}}"#;
        let t: Tree = serde_json::from_str(text).unwrap();
        assert_eq!(t.check(), Ok(()));
        assert_eq!(t.find("t").unwrap().kind, Kind::Text { text: "hi".into(), style: TextStyle::Body });
        assert_eq!(t.find("b").unwrap().kind, Kind::Button { label: "go".into(), enabled: true, strong: false });
        assert_eq!(t.find("o").unwrap().kind, Kind::Button { label: "on".into(), enabled: false, strong: true });
        assert_eq!(t.find("f").unwrap().kind, Kind::TextField { value: String::new(), placeholder: String::new(), masked: false });
        assert_eq!(t.find("d").unwrap().kind, Kind::DropZone { label: "drop".into(), accept: vec![], multiple: false });
        assert_eq!(t.find("p").unwrap().kind, Kind::Progress { value: None });
        assert_eq!(t.find("n").unwrap().kind, Kind::Slider { value: 40, min: 0, max: 100, step: 1, shown: false, unit: String::new(), enabled: true });
        assert_eq!(t.find("i").unwrap().kind, Kind::Picture { picture: Picture::File { file: FileId(3) }, caption: String::new() });
        assert!(serde_json::from_str::<Tree>(r#"{"root":{"id":"r","kind":"window"}}"#).is_err());
    }

    #[test]
    fn a_sliders_numbers_fit_each_other() {
        let slider = |value, min, max, step, unit: &str| Tree { root: node("n", Kind::Slider { value, min, max, step, shown: true, unit: unit.into(), enabled: true }) }.check();
        for (value, min, max, step, unit) in [(0, 0, 100, 1, "%"), (100, 0, 100, 1, ""), (-5, i32::MIN, i32::MAX, i32::MAX, "毫秒"), (3, 0, 7, 50, "12345678")] {
            assert_eq!(slider(value, min, max, step, unit), Ok(()));
        }
        for (value, min, max, step, unit) in [(0, 0, 0, 1, ""), (1, 2, 1, 1, ""), (101, 0, 100, 1, ""), (-1, 0, 100, 1, ""), (0, 0, 100, 0, ""), (0, 0, 100, 1, "123456789"), (0, 0, 100, 1, "a\nb"), (0, 0, 100, 1, "a\u{2028}b"), (0, 0, 100, 1, "\u{2029}")] {
            assert_eq!(slider(value, min, max, step, unit), Err(Fault::Slider("n".into())), "{value} {min} {max} {step} {unit}");
        }
    }

    #[test]
    fn a_slider_that_is_there_and_enabled_goes_from_its_min_to_its_max() {
        let tree = |enabled| Tree { root: node("n", Kind::Slider { value: 0, min: -5, max: 5, step: 1, shown: false, unit: String::new(), enabled }) };
        assert_eq!([-6, -5, 5, 6].map(|v| tree(true).slides_to("n", v)), [false, true, true, false]);
        assert!(!tree(false).slides_to("n", 0) && !tree(true).slides_to("m", 0));
        assert!(!Tree { root: node("n", Kind::Divider) }.slides_to("n", 0));
    }

    #[test]
    fn ids_are_short_ascii_and_unique_among_components() {
        for bad in ["", "回声", "a b", "a/b", &"a".repeat(MAX_ID + 1)] {
            let t = Tree { root: column("root", vec![node(bad, Kind::Divider)]) };
            assert_eq!(t.check(), Err(Fault::Id(bad.into())), "{bad:?}");
        }
        let t = Tree { root: column("root", vec![node("a", Kind::Divider), column("b", vec![node("a", Kind::Divider)])]) };
        assert_eq!(t.check(), Err(Fault::Duplicate("a".into())));
        let t = Tree { root: column("root", vec![node("root", Kind::Divider)]) };
        assert_eq!(t.check(), Err(Fault::Duplicate("root".into())));
    }

    #[test]
    fn row_ids_are_unique_in_their_list_and_button_ids_on_their_row() {
        let row = |id: &str, buttons: Vec<&str>| ListRow {
            id: id.into(),
            icon: None,
            title: id.into(),
            subtitle: String::new(),
            right: String::new(),
            buttons: buttons.into_iter().map(|b| RowButton { id: b.into(), label: b.into() }).collect(),
        };
        let list = |rows: Vec<ListRow>| Tree { root: node("l", Kind::List { rows }) };
        assert_eq!(list(vec![row("a", vec!["x"]), row("b", vec!["x"])]).check(), Ok(()), "the same button id on two rows");
        assert_eq!(list(vec![row("l", vec![])]).check(), Ok(()), "a row may share a component's id");
        assert_eq!(list(vec![row("a", vec![]), row("a", vec![])]).check(), Err(Fault::Duplicate("a".into())));
        assert_eq!(list(vec![row("a", vec!["x", "x"])]).check(), Err(Fault::Duplicate("x".into())));
        assert_eq!(list(vec![row("a b", vec![])]).check(), Err(Fault::Id("a b".into())));
        assert_eq!(list(vec![row("a", vec![""])]).check(), Err(Fault::Id("".into())));
        assert_eq!(list(vec![row("a", vec!["1", "2", "3", "4", "5"])]).check(), Err(Fault::Rows("l".into())));
        let rows: Vec<ListRow> = (0..=MAX_ROWS).map(|i| row(&format!("r{i}"), vec![])).collect();
        assert_eq!(list(rows).check(), Err(Fault::Rows("l".into())));
    }

    #[test]
    fn counts_and_depth_are_bounded() {
        let mut deep = node("leaf", Kind::Divider);
        for i in 1..MAX_DEPTH {
            deep = column(&format!("c{i}"), vec![deep]);
        }
        assert_eq!(Tree { root: deep.clone() }.check(), Ok(()));
        assert_eq!(Tree { root: column("top", vec![deep]) }.check(), Err(Fault::Depth));
        let wide: Vec<Node> = (0..MAX_NODES - 1).map(|i| node(&format!("n{i}"), Kind::Divider)).collect();
        assert_eq!(Tree { root: column("root", wide.clone()) }.check(), Ok(()));
        let mut more = wide;
        more.push(node("extra", Kind::Divider));
        assert_eq!(Tree { root: column("root", more) }.check(), Err(Fault::Nodes));
    }

    #[test]
    fn texts_keep_their_limits_and_only_line_breaks_among_control_characters() {
        let text = |s: &str| Tree { root: node("t", Kind::Text { text: s.into(), style: TextStyle::Body }) }.check();
        assert_eq!(text("line one\nline two"), Ok(()));
        assert_eq!(text(&"回".repeat(MAX_TEXT)), Ok(()));
        assert_eq!(text(&"回".repeat(MAX_TEXT + 1)), Err(Fault::Text("t".into())));
        assert_eq!(text("a\tb"), Err(Fault::Text("t".into())));
        assert_eq!(text("a\u{7f}"), Err(Fault::Text("t".into())));
        let field = |v: &str, p: &str| Tree { root: node("f", Kind::TextField { value: v.into(), placeholder: p.into(), masked: false }) }.check();
        assert_eq!(field(&"v".repeat(MAX_VALUE), ""), Ok(()));
        assert_eq!(field(&"v".repeat(MAX_VALUE + 1), ""), Err(Fault::Text("f".into())));
        assert_eq!(field("a\nb", ""), Err(Fault::Text("f".into())), "a text field is one line");
        assert_eq!(field("", "a\nb"), Err(Fault::Text("f".into())));
        let caption = Tree { root: node("i", Kind::Picture { picture: Picture::Sent { picture: PictureId(1) }, caption: "x\u{1}".into() }) };
        assert_eq!(caption.check(), Err(Fault::Text("i".into())));
    }

    #[test]
    fn a_masked_text_field_says_so_and_an_unmasked_one_says_nothing() {
        let field = |masked| Node { id: "key".into(), kind: Kind::TextField { value: "k".into(), placeholder: String::new(), masked } };
        let on = serde_json::to_string(&field(true)).unwrap();
        assert!(on.contains(r#""masked":true"#), "{on}");
        let off = serde_json::to_string(&field(false)).unwrap();
        assert!(!off.contains("masked"), "left out when off, as a host without it would write: {off}");
        assert_eq!(serde_json::from_str::<Node>(&on).unwrap(), field(true));
        assert_eq!(serde_json::from_str::<Node>(r#"{"id":"key","kind":"text_field","value":"k"}"#).unwrap(), field(false));
        assert_eq!(Tree { root: field(true) }.check(), Ok(()));
    }

    #[test]
    fn progress_is_a_fraction_or_nothing() {
        let p = |v: Option<f32>| Tree { root: node("p", Kind::Progress { value: v }) }.check();
        assert_eq!(p(None), Ok(()));
        assert_eq!(p(Some(0.0)), Ok(()));
        assert_eq!(p(Some(1.0)), Ok(()));
        assert_eq!(p(Some(1.01)), Err(Fault::Progress("p".into())));
        assert_eq!(p(Some(-0.1)), Err(Fault::Progress("p".into())));
        assert_eq!(p(Some(f32::NAN)), Err(Fault::Progress("p".into())));
    }

    #[test]
    fn accepted_extensions_are_lower_case_without_the_dot_and_distinct() {
        let zone = |accept: Vec<&str>| Tree { root: node("d", Kind::DropZone { label: "drop".into(), accept: accept.into_iter().map(String::from).collect(), multiple: false }) }.check();
        assert_eq!(zone(vec![]), Ok(()));
        assert_eq!(zone(vec!["png", "jpg", "jpeg", "webp", "7z"]), Ok(()));
        for bad in [".png", "PNG", "", "tar.gz", "png ", "abcdefghijklmnopq"] {
            assert_eq!(zone(vec!["png", bad]), Err(Fault::Accept(bad.into())), "{bad:?}");
        }
        assert_eq!(zone(vec!["png", "png"]), Err(Fault::Accept("png".into())));
        let many: Vec<String> = (0..=MAX_ACCEPT).map(|i| format!("e{i}")).collect();
        assert_eq!(zone(many.iter().map(String::as_str).collect()), Err(Fault::Accept(format!("e{MAX_ACCEPT}"))));
    }

    #[test]
    fn events_name_components_rows_and_buttons() {
        let e = Event::RowButton { list: "files".into(), row: "f1".into(), button: "remove".into() };
        assert_eq!(serde_json::to_string(&e).unwrap(), r#"{"kind":"row_button","list":"files","row":"f1","button":"remove"}"#);
        let d: Event = serde_json::from_str(r#"{"kind":"dropped","id":"drop","files":[{"file":4,"name":"a.png","size":1200}]}"#).unwrap();
        assert_eq!(d, Event::Dropped { id: "drop".into(), files: vec![DroppedFile { file: FileId(4), name: "a.png".into(), size: 1200, path: None }] });
        assert_eq!(serde_json::to_string(&d).unwrap(), r#"{"kind":"dropped","id":"drop","files":[{"file":4,"name":"a.png","size":1200}]}"#);
    }
}
