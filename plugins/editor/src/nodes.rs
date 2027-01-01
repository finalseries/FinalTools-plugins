//! What a file says, as the tree the screen is drawn from, and back.

use std::path::Path;

use gpdoc_plugin::prelude::{Attrs, Content, ContentRef, Mark, Node, TextRun, Value};

use crate::md::{Align, Block, Inline, Item, Kind, Link, List, Marks, Row, Table, What};

/// The attribute of a picture that names its file for `crate::pictures`. It is not part of the document.
pub const FILE: &str = "file";
pub const RAW_BLOCK: &str = "rawBlock";
pub const RAW_INLINE: &str = "rawInline";

/// `folder` is where the addresses of pictures begin.
pub fn to_nodes(blocks: &[Block], folder: Option<&Path>) -> Vec<Node> {
    Names::new(folder).build(blocks)
}

struct Found<'a> {
    src: &'a str,
    // Node is a shared handle. Keep the first occurrence instead of copying its full path.
    first: Node,
    reused: bool,
}

/// Only successful lookups in this tree, keyed by the address as written.
struct Names<'a> {
    folder: Option<&'a Path>,
    found: [Option<Found<'a>>; 64],
    reuse: bool,
}

impl<'a> Names<'a> {
    fn new(folder: Option<&'a Path>) -> Self {
        Self {
            folder,
            found: [const { None }; 64],
            reuse: true,
        }
    }

    fn build(mut self, blocks: &'a [Block]) -> Vec<Node> {
        let out = nonempty(blocks, &mut self);
        let Some(folder) = self.folder else {
            return out;
        };
        // A file may have disappeared or grown too large between occurrences. In that
        // case discard this tree and try once more with the usual per-image checks.
        let mut used = self.found.iter().map_while(Option::as_ref);
        if used.any(|entry| entry.reused && crate::pictures::name(folder, entry.src).is_none()) {
            drop(out);
            self.found.fill_with(|| None);
            self.reuse = false;
            return nonempty(blocks, &mut self);
        }
        out
    }

    fn image(&mut self, src: &'a str, alt: &str, title: &str, marks: Vec<Mark>) -> Node {
        // Entries fill from the front. Once full, new addresses still resolve normally.
        let slot = if self.reuse {
            self.found
                .iter_mut()
                .find(|entry| entry.as_ref().is_none_or(|e| e.src == src))
        } else {
            None
        };
        if let Some(Some(entry)) = slot {
            entry.reused = true;
            let file = attr(&entry.first, FILE).to_owned();
            return image(src, alt, title, Some(file)).mark(marks);
        }
        let file = self
            .folder
            .and_then(|folder| crate::pictures::name(folder, src));
        let node = image(src, alt, title, file).mark(marks);
        if let Some(empty) = slot {
            if node.attrs.contains_key(FILE) {
                *empty = Some(Found {
                    src,
                    first: node.clone(),
                    reused: false,
                });
            }
        }
        node
    }
}

fn nonempty<'a>(blocks: &'a [Block], names: &mut Names<'a>) -> Vec<Node> {
    let mut out = children(blocks, names);
    if out.is_empty() {
        out.push(Node::textblock("paragraph", ""));
    }
    out
}

fn children<'a>(blocks: &'a [Block], names: &mut Names<'a>) -> Vec<Node> {
    blocks.iter().map(|b| node(b, names)).collect()
}

fn text_of(text: &str) -> Content {
    if text.is_empty() {
        return Content::Inline(Vec::new());
    }
    let run = TextRun {
        text: text.into(),
        marks: Vec::new(),
    };
    Content::Inline(vec![run.into()])
}

fn node<'a>(block: &'a Block, names: &mut Names<'a>) -> Node {
    match &block.kind {
        Kind::Paragraph(runs) => {
            let runs = Content::Inline(words(runs, false, names));
            Node::new("paragraph", Attrs::new(), runs)
        }
        Kind::Heading(level, runs) => {
            let level = Attrs::from([("level".into(), Value::from(i64::from(*level)))]);
            Node::new("heading", level, Content::Inline(words(runs, true, names)))
        }
        Kind::Code { info, text } => {
            let info = if info.is_empty() {
                Value::Null
            } else {
                Value::String(info.clone())
            };
            let info = Attrs::from([("language".into(), info)]);
            Node::new("codeBlock", info, text_of(text))
        }
        Kind::Quote(blocks) => Node::container("blockquote", nonempty(blocks, names)),
        Kind::List(list) => {
            let tasks = list.items.first().is_some_and(|i| i.checked.is_some());
            let items = list.items.iter().map(|item| {
                let mut inner = children(&item.blocks, names);
                if inner.first().is_none_or(|n| n.kind != "paragraph") {
                    inner.insert(0, Node::textblock("paragraph", ""));
                }
                let mut attrs = Attrs::new();
                if tasks {
                    let done = item.checked == Some(true);
                    attrs.insert("checked".into(), Value::Bool(done));
                }
                let kind = if tasks { "taskItem" } else { "listItem" };
                Node::new(kind, attrs, Content::Blocks(inner))
            });
            let items = Content::Blocks(items.collect());
            match list.start {
                Some(start) => {
                    let start = Value::from(i64::try_from(start).unwrap_or(1));
                    Node::new("orderedList", [("start".into(), start)].into(), items)
                }
                None if tasks => Node::new("taskList", Attrs::new(), items),
                None => Node::new("bulletList", Attrs::new(), items),
            }
        }
        Kind::Table(table) => {
            let rows = table.rows.iter().enumerate().map(|(i, row)| {
                let cells = row.cells.iter().enumerate().map(|(n, cell)| {
                    let mut attrs = Attrs::new();
                    let align = match table.align.get(n) {
                        Some(Align::Left) => Some("left"),
                        Some(Align::Center) => Some("center"),
                        Some(Align::Right) => Some("right"),
                        _ => None,
                    };
                    if let Some(align) = align {
                        attrs.insert("align".into(), Value::String(align.into()));
                    }
                    let kind = if i == 0 { "tableHeader" } else { "tableCell" };
                    let inner = Content::Inline(words(cell, true, names));
                    let inner = Node::new("paragraph", Attrs::new(), inner);
                    Node::new(kind, attrs, Content::Blocks(vec![inner]))
                });
                Node::container("tableRow", cells.collect())
            });
            Node::container("table", rows.collect())
        }
        Kind::Rule => Node::leaf("horizontalRule", Attrs::new()),
        Kind::Raw(text) => Node::new(RAW_BLOCK, Attrs::new(), text_of(text)),
    }
}

/// `<br>` in a cell or a heading is the only way to break a line there, so there it is one.
fn is_break(tag: &str) -> bool {
    let name = tag
        .trim_start_matches('<')
        .trim_end_matches(['>', '/', ' ']);
    tag.starts_with('<') && name.eq_ignore_ascii_case("br")
}

fn image(src: &str, alt: &str, title: &str, file: Option<String>) -> Node {
    let mut attrs = Attrs::from([
        ("src".into(), Value::String(src.into())),
        ("alt".into(), Value::String(alt.into())),
        ("title".into(), Value::String(title.into())),
    ]);
    if let Some(file) = file {
        attrs.insert(FILE.into(), Value::String(file));
    }
    Node::leaf("image", attrs)
}

/// A picture that is a file, for a document in `folder`: by the way from there when it leads down, else by its whole
/// address. None when it is not one that is shown.
pub fn picture(path: &Path, folder: Option<&Path>) -> Option<Node> {
    let below = folder.and_then(|f| path.strip_prefix(f).ok());
    let mut to = String::new();
    if below.is_none() {
        to.push_str("file:///");
    }
    for c in below.unwrap_or(path).to_str()?.chars() {
        match c {
            '\\' => to.push('/'),
            ' ' | '%' | '#' | '?' | '(' | ')' | '<' | '>' => {
                to.push_str(&format!("%{:02X}", c as u32));
            }
            c => to.push(c),
        }
    }
    let folder = folder.or(path.parent())?;
    let file = crate::pictures::name(folder, &to)?;
    let alt = path.file_stem()?.to_string_lossy();
    Some(image(&to, &alt.replace(['[', ']'], " "), "", Some(file)))
}

fn words<'a>(runs: &'a [Inline], one_line: bool, names: &mut Names<'a>) -> Vec<Node> {
    let nodes = runs.iter().map(|run| {
        let mut marks = Vec::new();
        let m = &run.marks;
        for (on, kind) in [
            (m.bold, "bold"),
            (m.italic, "italic"),
            (m.strike, "strike"),
            (m.code, "code"),
        ] {
            if on {
                marks.push(Mark::new(kind, Attrs::new()));
            }
        }
        if let Some(link) = &m.link {
            let mut attrs = Attrs::from([("href".into(), Value::String(link.href.clone()))]);
            if !link.title.is_empty() {
                attrs.insert("title".into(), Value::String(link.title.clone()));
            }
            marks.push(Mark::new("link", attrs));
        }
        match &run.what {
            What::Text(text) => {
                return TextRun {
                    text: text.clone(),
                    marks,
                }
                .into()
            }
            What::Break => Node::leaf("hardBreak", Attrs::new()),
            What::Raw(tag) if one_line && is_break(tag) => Node::leaf("hardBreak", Attrs::new()),
            What::Raw(text) => {
                let text = Value::String(text.clone());
                Node::leaf(RAW_INLINE, [("text".into(), text)].into())
            }
            What::Image { src, alt, title } => return names.image(src, alt, title, marks),
        }
        .mark(marks)
    });
    nodes.collect()
}

fn attr<'a>(node: &'a Node, name: &str) -> &'a str {
    node.attrs.get(name).and_then(Value::as_str).unwrap_or("")
}

fn inner(node: &Node) -> &[Node] {
    match node.content() {
        ContentRef::Blocks(nodes) | ContentRef::Inline(nodes) => nodes,
        _ => &[],
    }
}

pub fn from_nodes(nodes: &[Node]) -> Vec<Block> {
    nodes.iter().map(|n| Block::new(kind(n))).collect()
}

fn kind(node: &Node) -> Kind {
    match &*node.kind {
        "paragraph" => Kind::Paragraph(runs(node)),
        "heading" => {
            let level = node.attrs.get("level").and_then(Value::as_u64);
            Kind::Heading(level.unwrap_or(1).clamp(1, 6) as u8, runs(node))
        }
        "codeBlock" => Kind::Code {
            info: attr(node, "language").into(),
            text: node.text_content(),
        },
        "blockquote" => Kind::Quote(from_nodes(inner(node))),
        "bulletList" | "orderedList" | "taskList" => {
            let start = node.attrs.get("start").and_then(Value::as_u64);
            Kind::List(List {
                start: (&*node.kind == "orderedList").then_some(start.unwrap_or(1)),
                items: inner(node).iter().map(item).collect(),
            })
        }
        "table" => {
            let rows = inner(node);
            let align = rows.first().map_or(Vec::new(), |row| {
                let cells = inner(row).iter().map(|cell| match attr(cell, "align") {
                    "left" => Align::Left,
                    "center" => Align::Center,
                    "right" => Align::Right,
                    _ => Align::None,
                });
                cells.collect()
            });
            let rows = rows.iter().map(|row| Row {
                cells: inner(row).iter().map(cell).collect(),
                span: Default::default(),
            });
            Kind::Table(Table {
                align,
                rows: rows.collect(),
            })
        }
        "horizontalRule" => Kind::Rule,
        _ => Kind::Raw(node.text_content()),
    }
}

fn item(node: &Node) -> Item {
    Item {
        checked: (&*node.kind == "taskItem")
            .then(|| node.attrs.get("checked") == Some(&Value::Bool(true))),
        blocks: from_nodes(inner(node)),
        span: Default::default(),
        mark: Default::default(),
        indent: Default::default(),
    }
}

/// A cell holds one line in the file: what stands below each other here has `<br>` between it there.
fn cell(node: &Node) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    let mut lines = Vec::new();
    texts(node, &mut lines);
    for (i, line) in lines.into_iter().enumerate() {
        if i > 0 {
            out.push(Inline {
                what: What::Break,
                marks: Marks::default(),
            });
        }
        out.extend(line);
    }
    out
}

fn texts(node: &Node, out: &mut Vec<Vec<Inline>>) {
    for child in inner(node) {
        if child.inline_content() {
            out.push(runs(child));
        } else {
            texts(child, out);
        }
    }
}

fn runs(node: &Node) -> Vec<Inline> {
    let runs = inner(node).iter().map(|node| {
        let mut marks = Marks::default();
        let own = match node.content() {
            ContentRef::Text(run) => run.marks,
            _ => node.marks(),
        };
        for mark in own {
            match &*mark.kind {
                "bold" => marks.bold = true,
                "italic" => marks.italic = true,
                "strike" => marks.strike = true,
                "code" => marks.code = true,
                "link" => {
                    let get = |name: &str| {
                        let value = mark.attrs.get(name).and_then(Value::as_str);
                        value.unwrap_or_default().to_owned()
                    };
                    marks.link = Some(Link {
                        href: get("href"),
                        title: get("title"),
                    });
                }
                _ => {}
            }
        }
        let what = match (node.content(), &*node.kind) {
            (ContentRef::Text(run), _) => What::Text(run.text.into()),
            (_, "hardBreak") => What::Break,
            (_, "image") => What::Image {
                src: attr(node, "src").into(),
                alt: attr(node, "alt").into(),
                title: attr(node, "title").into(),
            },
            _ => What::Raw(attr(node, "text").into()),
        };
        Inline { what, marks }
    });
    runs.collect()
}

#[cfg(test)]
#[path = "../../../crates/documents/src/md/any.rs"]
mod any;

#[cfg(test)]
mod tests {
    use super::any::{change, dump, Dice, PARTS};
    use super::*;
    use crate::md::{canon, Source};
    use gpui::AssetSource;
    use std::fs;

    #[test]
    fn picture_names_are_local_to_one_tree() {
        let folder = std::env::temp_dir().join(format!("ft-editor-names-{}", std::process::id()));
        let other = folder.join("other");
        fs::create_dir_all(&other).unwrap();
        let path = folder.join("a b.png");
        let moved = other.join("a b.png");
        let text = "# [![one](a%20b.png)](#top)\n\n> - ![two](a%20b.png \"title\")\n\n| A |\n| - |\n| ![](a%20b.png) |\n";
        let source = Source::new(text);
        let blocks = &source.blocks;
        let mut names = Names::new(Some(&folder));
        let missing = nonempty(blocks, &mut names);
        assert_eq!(missing, to_nodes(blocks, None));
        assert!(names.found[0].is_none());

        fs::write(&path, b"x").unwrap();
        let tree = nonempty(blocks, &mut names);
        let first = &inner(&tree[0])[0];
        assert!(names.found[0].as_ref().unwrap().first.ptr_eq(first));
        assert!(names.found[1].is_none());
        assert_eq!(
            crate::md::write(&source, from_nodes(&tree)).unwrap().text,
            text
        );

        fs::rename(&path, &moved).unwrap();
        // All nested occurrences use the first success, but a different spelling is a new lookup.
        assert_eq!(nonempty(blocks, &mut names), tree);
        let old = attr(first, FILE);
        assert!(crate::pictures::Pictures.load(old).is_err());
        let other_src = names.image("a%20b.png?raw", "", "", vec![]);
        assert!(!other_src.attrs.contains_key(FILE));
        assert_eq!(names.build(blocks), missing);
        assert_eq!(to_nodes(blocks, Some(&folder)), missing);
        let reopened = to_nodes(blocks, Some(&other));
        let file = crate::pictures::name(&other, "a%20b.png").unwrap();
        assert_eq!(attr(&inner(&reopened[0])[0], FILE), file);
        assert_eq!(from_nodes(&reopened), from_nodes(&tree));
        fs::write(&path, b"replacement").unwrap();
        assert_eq!(to_nodes(blocks, Some(&folder)), tree);
        assert_eq!(
            crate::pictures::Pictures.load(old).unwrap().as_deref(),
            Some(&b"replacement"[..])
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_picture_beside_the_document_is_named_from_there() {
        let folder = std::env::temp_dir().join(format!("ft-editor-nodes-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("图 片")).unwrap();
        let path = folder.join("图 片").join("a(1)#.png");
        std::fs::write(&path, b"x").unwrap();
        let near = picture(&path, Some(&folder)).unwrap();
        assert_eq!(attr(&near, "src"), "图%20片/a%281%29%23.png");
        assert_eq!(attr(&near, "alt"), "a(1)#");
        assert!(!attr(&near, FILE).is_empty());
        let far = picture(&path, None).unwrap();
        assert!(attr(&far, "src").starts_with("file:///") && !attr(&far, FILE).is_empty());
        assert!(picture(&folder, None).is_none());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// The editor's own tree holds all that a file says.
    #[test]
    fn the_screen_has_all_of_the_file() {
        let config = crate::rich::config().unwrap();
        let mut dice = Dice(std::env::var("FT_SEED").map_or(5, |s| s.parse().unwrap()));
        for round in 0..3000 {
            let mut text = String::new();
            for _ in 0..1 + dice.roll(4) {
                let mut part = PARTS[dice.roll(PARTS.len())].to_owned();
                match dice.roll(6) {
                    0 => part = format!("> {}", part.replace('\n', "\n> ")),
                    1 => part = format!("- {}", part.replace('\n', "\n  ")),
                    _ => {}
                }
                text.push_str(&part);
                text.push_str("\n\n");
            }
            let mut blocks = Source::new(&text).blocks;
            if round % 2 == 1 {
                change(&mut blocks, &mut dice);
            }
            let nodes = to_nodes(&blocks, None);
            let editor = gpdoc_plugin::prelude::Editor::from_document(&config, nodes);
            let editor = editor.unwrap_or_else(|e| panic!("{e}\n{text}"));
            let back = canon(from_nodes(editor.document().blocks()));
            let blocks = canon(blocks);
            assert_eq!(dump(&back, 0), dump(&blocks, 0), "{text}");
            assert_eq!(back, blocks, "{text}");
        }
    }
}
