//! Markdown as a laid out document: which kinds of blocks and marks there are, how they look, and the keys the document
//! view does not have itself.

use gpdoc::{
    DecorationFrame, DocumentSource, EditorConfig, EditorView, PaintLayer, PluginViewExt,
    ViewBehavior, ViewPlugin,
};
use gpdoc_plugin::core::{AtomImage, AtomImageSource, SyntaxPalette, TextAlignment, TextLength};
use gpdoc_plugin::marks::{delimited_mark_input, toggle_mark};
use gpdoc_plugin::prelude::*;
use gpui::{
    div, fill, point, prelude::*, px, relative, rems, rgba, size, AnyElement, App, Bounds,
    ClipboardItem, Context, Entity, FontWeight, Global, Hsla, KeyBinding, Keystroke, Window,
};
use lang::{tr, trf};

use crate::nodes::{FILE, RAW_BLOCK, RAW_INLINE};
use crate::theme;

unit_command!(pub ToggleCode, "toggleCode");

// In place of the library's own, which take the words alone.
gpui::actions!(editor, [Copy, Cut]);

plugin_config! {
    pub CodeConfig {
        shortcuts {
            toggle: ToggleCode => ["Mod-e"],
        }
        input_rules CodeRules { backtick: mark("code") }
    }
}

/// Code between words. The one of the library can be neither bold nor a link, which a file may have.
fn code() -> Plugin<CodeConfig> {
    Plugin::<CodeConfig>::new("code", |p| {
        p.mark(MarkSpec::new("code").inclusive_end(false));
        p.input_rules()
            .backtick()
            .set(delimited_mark_input("code", "`"));
        p.command::<ToggleCode>(|ctx, _| toggle_mark("code")(ctx, Attrs::new()));
    })
}

fn colored() -> Plugin {
    Plugin::new("colored", |p| {
        p.syntax_highlighter("codeBlock", |attrs, text| {
            crate::code::colors(get(attrs, "language"), text)
        });
    })
}

/// Source that is shown as it is.
fn raw_block() -> Plugin {
    Plugin::new(RAW_BLOCK, |p| {
        let text = ContentSpec::text(AllowedMarks::Only(vec![]));
        p.node(
            NodeSpec::block(RAW_BLOCK)
                .code(true)
                .group("block")
                .content(text),
        );
        p.on_break(RAW_BLOCK, |ctx| {
            let mut tx = ctx.transaction();
            let range = ctx.selection().bounds(ctx.document());
            let caret = DocPos(range.start.0 + 1);
            tx.push(Edit::ReplaceText {
                range,
                text: "\n".into(),
            });
            tx.select(Selection::caret(caret));
            Ok(Some(tx))
        });
    })
}

fn texts<const N: usize>(names: [&str; N]) -> AttrSpecs {
    let one = |name: &str| {
        let empty = AttrSpec::with_default(AttrType::NullableString, Value::Null);
        (name.into(), empty)
    };
    AttrSpecs::from(names.map(one))
}

fn get<'a>(attrs: &'a Attrs, name: &str) -> &'a str {
    attrs.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn raw_inline() -> Plugin {
    Plugin::new(RAW_INLINE, |p| {
        p.node(gpdoc_plugin::atom::atom(
            RAW_INLINE,
            Placement::Inline,
            texts(["text"]),
        ));
        p.atom_label(RAW_INLINE, |attrs| get(attrs, "text").into());
    })
}

fn image() -> Plugin {
    Plugin::new("image", |p| {
        let attrs = texts(["src", "alt", "title", FILE]);
        p.node(gpdoc_plugin::atom::atom("image", Placement::Inline, attrs));
        p.atom_label("image", |attrs| {
            let words = ["alt", "title", "src"].map(|name| get(attrs, name));
            let words = words
                .into_iter()
                .find(|w| !w.is_empty())
                .unwrap_or_default();
            trf!("[图片：{words}]", "[Image: {words}]")
        });
    })
}

/// Colours for both papers: how words look is worked out when they change, not when FinalTools goes dark.
const LINK: [u8; 4] = [0x3b, 0x82, 0xf6, 0xff];
const FAINT: [u8; 4] = [0x86, 0x8d, 0x97, 0xff];
const CODE: [u8; 4] = [0x8a, 0x94, 0xa6, 0x33];
const RAW: ([u8; 4], [u8; 4]) = ([0xb0, 0x7a, 0x1e, 0xff], [0xc8, 0x96, 0x32, 0x2b]);

fn mono(style: &mut TextFormat) {
    style.font_family = Some("Consolas".into());
    style.font_size = Some(TextLength::Em(0.93));
}

/// How words look.
fn formats() -> ViewPlugin {
    let aligned = |attrs: &Attrs, style: &mut TextFormat| {
        style.alignment = match get(attrs, "align") {
            "center" => TextAlignment::Center,
            "right" => TextAlignment::Right,
            _ => TextAlignment::Left,
        };
    };
    ViewPlugin::named("looks")
        .node_format("tableHeader", aligned)
        .node_format("tableCell", aligned)
        .mark_format("code", |_, style| {
            mono(style);
            style.background = Some(CODE);
        })
        .mark_format("link", |attrs, style| {
            style.underline = true;
            style.color = Some(LINK);
            let to = get(attrs, "href");
            // Only what a browser or a mail program opens: a file could be a program.
            if ["https://", "http://", "mailto:"]
                .iter()
                .any(|s| to.starts_with(s))
            {
                style.link_href = Some(to.into());
            }
        })
        .node_format(RAW_INLINE, |_, style| {
            mono(style);
            style.color = Some(RAW.0);
            style.background = Some(RAW.1);
        })
        .node_format("codeBlock", |_, style| {
            let dark = theme::dark();
            let palette = if dark {
                SyntaxPalette::Dark
            } else {
                SyntaxPalette::Light
            };
            style.syntax_palette = Some(palette);
        })
        .node_format("image", |attrs, style| {
            style.color = Some(FAINT);
            let file = get(attrs, FILE);
            if !file.is_empty() {
                style.atom_image = Some(AtomImage {
                    source: AtomImageSource::Resource(file.into()),
                    width: None,
                    height: None,
                });
            }
        })
}

/// How deep a block is: 0 is the document's own.
fn depth(before: DocPos, view: &Entity<EditorView>, cx: &App) -> usize {
    let document = view.read(cx).editor().document();
    document.resolve(before).map_or(0, |at| at.depth())
}

fn box_of_code(body: AnyElement, label: Option<String>, raw: bool) -> gpui::Div {
    div()
        .relative()
        .mb(rems(0.8))
        .px(rems(0.9))
        .py(rems(0.6))
        .rounded_md()
        .bg(theme::code())
        .when(raw, |d| {
            d.border_1().border_dashed().border_color(theme::quote())
        })
        .font_family("Consolas")
        .text_size(rems(0.9))
        .line_height(relative(1.55))
        .child(body)
        .children(label.filter(|l| !l.is_empty()).map(|label| {
            div()
                .absolute()
                .top(rems(0.25))
                .right(rems(0.6))
                .text_size(rems(0.72))
                .text_color(theme::faint())
                .child(label)
        }))
}

// A top-level paragraph ends at another top-level boundary. GPDoc normally visits
// paragraphs in order, so we can skip resolving from the start of the document
// for consecutive ones. Each file opens in its own view. IME previews can change
// the displayed positions without changing the committed revision.
#[derive(Default)]
struct ParagraphSpacing {
    next: std::cell::Cell<Option<(gpui::EntityId, u64, usize)>>,
}

impl ParagraphSpacing {
    fn space(&self, block: &gpdoc::NodeView<'_>, cx: &App) -> f32 {
        let view = block.view.read(cx);
        let key = |pos| (block.view.entity_id(), view.editor().revision(), pos);
        if view.is_composing() || self.next.get() != Some(key(block.before.0)) {
            match block.displayed_position(cx) {
                Ok(at) if at.depth() == 0 => {}
                Ok(at) if matches!(&*at.parent().kind, "tableCell" | "tableHeader") => return 0.,
                _ => return 0.25,
            }
        }
        if !view.is_composing() {
            self.next.set(Some(key(block.before.0 + block.node.size())));
        }
        0.75
    }
}

/// How blocks look.
fn blocks() -> ViewPlugin {
    let spacing = ParagraphSpacing::default();
    ViewPlugin::named("blocks")
        .wrap_node("paragraph", move |block, body, _, cx| {
            div().pb(rems(spacing.space(&block, cx))).child(body)
        })
        .wrap_node("heading", |block, body, _, cx| {
            let level = block.node.attrs.get("level").and_then(Value::as_u64);
            let level = level.unwrap_or(1).clamp(1, 6) as usize - 1;
            let size = [1.9, 1.5, 1.25, 1.1, 1., 0.95][level];
            let first = block.before.0 == 0;
            let top = depth(block.before, &block.view, cx) == 0 && !first;
            div()
                .pt(rems(if top {
                    [1.1, 1., 0.8, 0.6, 0.5, 0.5][level]
                } else {
                    0.
                }))
                .pb(rems([0.6, 0.5, 0.45, 0.4, 0.4, 0.4][level]))
                .text_size(rems(size))
                .line_height(relative(1.4))
                .font_weight(FontWeight::BOLD)
                .when(level == 5, |d| d.text_color(theme::faint()))
                .child(body)
        })
        .wrap_node("codeBlock", |block, body, _, _| {
            let label = get(&block.node.attrs, "language").to_owned();
            box_of_code(body, Some(label), false)
        })
        .wrap_node(RAW_BLOCK, |_, body, _, _| {
            box_of_code(body, Some(tr!("源码", "Source").into()), true)
        })
        .wrap_node("blockquote", |_, body, _, _| {
            div()
                .mb(rems(0.8))
                .pl(rems(0.9))
                .pt(rems(0.2))
                .border_l_3()
                .border_color(theme::quote())
                .text_color(theme::text().opacity(0.8))
                .child(body)
        })
        .wrap_node("bulletList", |block, body, _, cx| {
            list(depth(block.before, &block.view, cx), body)
        })
        .wrap_node("orderedList", |block, body, _, cx| {
            list(depth(block.before, &block.view, cx), body)
        })
        .wrap_node("taskList", |block, body, _, cx| {
            list(depth(block.before, &block.view, cx), body)
        })
        .wrap_node("table", |_, body, _, _| div().mb(rems(0.9)).child(body))
        .wrap_node("horizontalRule", |_, body, _, _| {
            div().py(rems(0.4)).child(body)
        })
}

fn list(depth: usize, body: AnyElement) -> gpui::Div {
    div()
        .pb(rems(if depth == 0 { 0.6 } else { 0. }))
        .child(body)
}

fn list_items() -> ViewPlugin {
    gpdoc_plugin_list_item::list_item_body(|row, _, _| {
        let marker = if row.start.is_some() {
            row.marker
        } else {
            "•".into()
        };
        // Room for the longest number, so that all begin in one line.
        let last = row.start.unwrap_or(0) + row.list.child_count() as i64;
        let wide = 1.5 + 0.55 * last.to_string().len().saturating_sub(1) as f32;
        div()
            .flex()
            .items_start()
            .child(
                div()
                    .flex_none()
                    .w(rems(wide))
                    .pr(rems(0.5))
                    .text_right()
                    .text_color(theme::faint())
                    .child(marker),
            )
            .child(div().flex_1().min_w_0().child(row.content))
    })
}

fn tasks() -> ViewPlugin {
    gpdoc_plugin_task_list::task_rows(|task, _, _| {
        let mark = div()
            .size(rems(0.95))
            .rounded_sm()
            .border_1()
            .border_color(theme::faint())
            .flex()
            .items_center()
            .justify_center()
            .text_size(rems(0.75))
            .line_height(relative(1.))
            .when(task.checked, |d| {
                let on: Hsla = rgba(0x2563ebff).into();
                d.bg(on)
                    .border_color(on)
                    .text_color(gpui::white())
                    .child("✓")
            });
        let row = task
            .checkbox
            .flex_none()
            .w(rems(1.5))
            .pt(rems(0.38))
            .child(mark);
        div()
            .flex()
            .items_start()
            .child(row)
            .child(div().flex_1().min_w_0().child(task.content))
    })
}

fn table_cells() -> ViewPlugin {
    gpdoc_plugin_table::table_grid(
        |cell, _, _| {
            let head = cell.is_header();
            let selected = cell.selected;
            let edge = div().border_1().border_color(theme::line());
            let cell = cell.layer(edge.when(head, |d| d.bg(theme::head())));
            let cell = if selected {
                cell.layer(div().bg(theme::selection()))
            } else {
                cell
            };
            cell.content(
                div()
                    .px(rems(0.6))
                    .py(rems(0.3))
                    .when(head, |d| d.font_weight(FontWeight::BOLD)),
            )
        },
        |bounds, window, _| window.paint_quad(fill(bounds, theme::accent())),
    )
}

/// The parts of the view that act: more keys, pasted Markdown, and the caret in the dark.
struct Hands;

impl ViewBehavior for Hands {
    fn selection_color(&self, _: bool) -> Option<Hsla> {
        Some(theme::selection())
    }

    fn paint(
        &self,
        layer: PaintLayer,
        frame: &DecorationFrame<'_>,
        window: &mut Window,
        _: &mut App,
    ) {
        if layer != PaintLayer::Foreground || !frame.focused {
            return;
        }
        let Selection::Text { anchor, head } = frame.selection() else {
            return;
        };
        let Some(b) = (anchor == head)
            .then(|| frame.bounds_for_range(head..head))
            .flatten()
        else {
            return;
        };
        if frame.view.is_composing() {
            crate::app::put_words(window, b.bottom_left());
        } else if theme::dark() {
            // The view's own caret is dark blue, which is not seen on dark paper.
            let at = point(b.left(), b.top() + px(3.));
            let tall = (b.size.height - px(6.)).max(px(1.));
            window.paint_quad(fill(Bounds::new(at, size(px(1.5), tall)), theme::caret()));
        }
    }

    fn key_down(
        &self,
        view: &mut EditorView,
        stroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<EditorView>,
    ) -> bool {
        let m = stroke.modifiers;
        if m.alt || m.platform || view.is_composing() {
            return false;
        }
        let (own, shift) = match (m.control, m.shift, stroke.key.as_str()) {
            (true, shift, "left") => (word(view, false, shift, window, cx), shift),
            (true, shift, "right") => (word(view, true, shift, window, cx), shift),
            (true, shift, "backspace") => (delete_word(view, false, window, cx), shift),
            (true, shift, "delete") => (delete_word(view, true, window, cx), shift),
            (true, false, "enter") => return below(view, window, cx).is_ok(),
            (_, shift, _) => (false, shift),
        };
        if own {
            return true;
        }
        // What the library does itself, but has no key for.
        let page = window.viewport_size().height / window.rem_size();
        let page = (page / 1.7 - 6.).max(1.) as usize;
        let (name, times) = match (m.control, shift, stroke.key.as_str()) {
            (true, false, "left") => ("Left", 1),
            (true, true, "left") => ("ExtendLeft", 1),
            (true, false, "right") => ("Right", 1),
            (true, true, "right") => ("ExtendRight", 1),
            (true, _, "backspace") => ("Backspace", 1),
            (true, _, "delete") => ("DeleteForward", 1),
            (false, true, "home") => ("ExtendToLineLeft", 1),
            (false, true, "end") => ("ExtendToLineRight", 1),
            (true, true, "home") => ("ExtendToDocumentStart", 1),
            (true, true, "end") => ("ExtendToDocumentEnd", 1),
            (false, false, "pageup") => ("Up", page),
            (false, false, "pagedown") => ("Down", page),
            (false, true, "pageup") => ("ExtendUp", page),
            (false, true, "pagedown") => ("ExtendDown", page),
            (false, true, "backspace") => ("Backspace", 1),
            _ => return false,
        };
        (0..times).for_each(|_| press(name, window, cx));
        true
    }

    fn paste(
        &self,
        view: &mut EditorView,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<EditorView>,
    ) -> bool {
        let Some(text) = item.text() else {
            return false;
        };
        paste(view, &text, item.metadata(), window, cx).unwrap_or(false)
    }
}

/// Does what the library names so. It does not give out the actions themselves.
pub fn press(name: &str, window: &mut Window, cx: &mut App) {
    if let Ok(action) = cx.build_action(&format!("gpdoc::{name}"), None) {
        window.dispatch_action(action, cx);
    }
}

fn caret(view: &EditorView) -> Option<(DocPos, DocPos)> {
    match view.editor().selection() {
        Selection::Text { anchor, head } => Some((anchor, head)),
        _ => None,
    }
}

/// Where the word ends that begins at `at`, or begins that ends there. Not beyond the block.
fn word_end(document: &Document, at: DocPos, forward: bool) -> Option<DocPos> {
    let at = document.resolve(at).ok()?;
    let start = at.pos - at.parent_offset;
    let text = at.parent().content.size();
    let text = at.parent().text_between(0, text, "", "\u{fffc}").ok()?;
    let (mut units, mut bytes) = (0, text.len());
    for (i, c) in text.char_indices() {
        if units >= at.parent_offset {
            bytes = i;
            break;
        }
        units += c.len_utf16();
    }
    let to = crate::plain::word(&text, bytes, forward);
    let to = start + text[..to].encode_utf16().count();
    (to != at.pos).then_some(DocPos(to))
}

/// Moves the caret by a word. At an edge of a block it is for the library.
fn word(
    view: &mut EditorView,
    forward: bool,
    extend: bool,
    window: &mut Window,
    cx: &mut Context<EditorView>,
) -> bool {
    let Some((anchor, head)) = caret(view) else {
        return false;
    };
    let Some(to) = word_end(view.editor().document(), head, forward) else {
        return false;
    };
    let anchor = if extend { anchor } else { to };
    let to = Selection::Text { anchor, head: to };
    view.select_document(to, window, cx).is_ok()
}

fn delete_word(
    view: &mut EditorView,
    forward: bool,
    window: &mut Window,
    cx: &mut Context<EditorView>,
) -> bool {
    let Some((_, head)) = caret(view).filter(|(anchor, head)| anchor == head) else {
        return false;
    };
    let Some(to) = word_end(view.editor().document(), head, forward) else {
        return false;
    };
    let range = head.min(to)..head.max(to);
    let mut tx = view.editor().transaction();
    let nodes = Vec::new();
    let caret = Selection::caret(range.start);
    tx.push(Edit::ReplaceInline { range, nodes });
    tx.select(caret);
    view.apply_node_view(tx, window, cx).is_ok()
}

/// Begins a paragraph below the block the caret is in, however deep that is: the way out of a code block or a table.
fn below(
    view: &mut EditorView,
    window: &mut Window,
    cx: &mut Context<EditorView>,
) -> Result<(), Error> {
    let editor = view.editor();
    let end = editor.selection().bounds(editor.document()).end;
    let at = editor.document().resolve(end)?;
    let after = DocPos(if at.depth() == 0 { end.0 } else { at.after(1)? });
    let mut tx = editor.transaction();
    tx.push(Edit::ReplaceNodes {
        range: after..after,
        nodes: vec![Node::textblock("paragraph", "")],
    });
    tx.select(Selection::caret(DocPos(after.0 + 1)));
    view.apply_node_view(tx, window, cx)
}

/// Puts the selection on the clipboard: its text for others, and for this program all of it.
pub fn copy(view: &EditorView, cx: &mut App) -> bool {
    let editor = view.editor();
    let range = editor.selection().bounds(editor.document());
    if range.is_empty() {
        return false;
    }
    let root = editor.document().root();
    let Ok(text) = root.text_between(range.start.0, range.end.0, "\n", "") else {
        return false;
    };
    let Ok(slice) = root.slice(range.start.0, range.end.0, false) else {
        return false;
    };
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let item = ClipboardItem::new_string_with_metadata(text, slice.to_json().to_string());
    cx.write_to_clipboard(item);
    true
}

/// Puts in what is on the clipboard: a copy from here, or Markdown. What it does not take is put in as plain text.
fn paste(
    view: &mut EditorView,
    text: &str,
    own: Option<&String>,
    window: &mut Window,
    cx: &mut Context<EditorView>,
) -> Result<bool, Error> {
    let editor = view.editor();
    let (document, schema) = (editor.document(), editor.schema());
    let selection = editor.selection().bounds(document);
    let at = document.resolve(selection.start)?;
    let cell = (0..=at.depth()).any(|d| at.node(d).kind.starts_with("tableCell"));
    let head = (0..=at.depth()).any(|d| at.node(d).kind.starts_with("tableHeader"));
    let empty = selection.is_empty() && at.parent().content.size() == 0;
    let into = &*at.parent().kind;
    if !matches!(into, "paragraph" | "heading") {
        return Ok(false);
    }
    // Only words go in there, not blocks.
    let narrow = cell || head || into == "heading" && !empty;
    let copied = own.and_then(|json| serde_json::from_str(json).ok());
    let copied = copied.and_then(|json| Slice::from_json(schema, &json).ok());
    let mut range = selection.start.0..selection.end.0;
    let slice = match copied {
        Some(slice) if slice.size() > 0 => slice,
        _ => {
            let blocks = crate::md::Source::new(&text.replace("\r\n", "\n")).blocks;
            let nodes = crate::nodes::to_nodes(&blocks, None);
            let plain = |n: &Node| &*n.kind == "paragraph";
            let ends = (
                nodes.first().is_some_and(plain),
                nodes.last().is_some_and(plain),
            );
            let mut bound = Vec::new();
            for node in &nodes {
                bound.push(schema.bind_node(node)?);
            }
            Slice::new(Fragment::from(bound), ends.0.into(), ends.1.into())
        }
    };
    let words = slice.content.children();
    if narrow && !(words.len() == 1 && words[0].inline_content()) {
        return Ok(false);
    }
    // Whole blocks take the place of an empty paragraph.
    if empty && slice.open_start == 0 {
        range = at.before(at.depth())?..at.after(at.depth())?;
    }
    let step = Step::fit_replace(schema, document.root(), range.start, range.end, &slice)?;
    let Some(step) = step else { return Ok(false) };
    let (next, map) = step.preview(document)?;
    let end = map.changes().next().map_or(range.end, |(_, new)| new.end.0);
    let mut tx = editor.transaction();
    tx.push(step);
    if let Some(caret) = last_text(&next, end) {
        tx.select(caret);
    }
    view.apply_node_view(tx, window, cx)?;
    Ok(true)
}

/// The last place for a caret up to `end`.
fn last_text(document: &Document, end: usize) -> Option<Selection> {
    (0..=end.min(document.root().content.size()))
        .rev()
        .take(64)
        .find_map(|at| {
            let place = document.resolve(DocPos(at)).ok()?;
            place
                .parent()
                .inline_content()
                .then(|| Selection::caret(DocPos(at)))
        })
}

pub fn config() -> Result<EditorConfig, Error> {
    use gpdoc_plugin_link::{link, LinkOptions};
    let links = LinkOptions {
        autolink: false,
        markdown_links: true,
        ..LinkOptions::default()
    };
    EditorConfig::builder()
        .plugin(gpdoc_plugin_paragraph::paragraph())
        .plugin(gpdoc_plugin_heading::heading())
        .plugin(gpdoc_plugin_bold::bold())
        .plugin(gpdoc_plugin_italic::italic())
        .plugin(gpdoc_plugin_strike::strike())
        .plugin(code())
        .plugin(link(links).with_view(Vec::new))
        .plugin(gpdoc_plugin_list_item::list_item().with_view(list_items))
        .plugin(gpdoc_plugin_bullet_list::bullet_list())
        .plugin(gpdoc_plugin_ordered_list::ordered_list())
        .plugin(gpdoc_plugin_task_list::task_list())
        .plugin(gpdoc_plugin_task_list::task_item_with_nesting(true).with_view(tasks))
        .plugin(gpdoc_plugin_table::table().with_view(table_cells))
        .plugin(gpdoc_plugin_code_block::code_block())
        .plugin(colored())
        .plugin(gpdoc_plugin_blockquote::blockquote())
        .plugin(gpdoc_plugin_horizontal_rule::horizontal_rule())
        .plugin(gpdoc_plugin_hard_break::hard_break())
        .plugin(image())
        .plugin(raw_block())
        .plugin(raw_inline())
        .plugin(formats())
        .plugin(blocks())
        .plugin(ViewPlugin::new("hands", || Hands))
        .build()
}

/// Opens blocks, or the tree a draft was kept as.
pub fn open(source: DocumentSource<'_>, cx: &mut App) -> Result<Entity<EditorView>, String> {
    let config = config().map_err(|e| e.to_string())?;
    let view = config.open(source, cx).map_err(|e| e.to_string())?;
    // The library binds its own keys with the first view, and what is bound later goes first.
    struct Bound;
    impl Global for Bound {}
    if !cx.has_global::<Bound>() {
        cx.set_global(Bound);
        let context = Some("gpdocEditor");
        cx.bind_keys([
            KeyBinding::new("ctrl-c", Copy, context),
            KeyBinding::new("ctrl-x", Cut, context),
            KeyBinding::new("ctrl-insert", Copy, context),
        ]);
    }
    Ok(view)
}

/// What the caret is in, for the buttons.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Around {
    /// The kinds of blocks from the outermost in.
    pub kinds: Vec<String>,
    /// Of a heading.
    pub level: u64,
}

impl Around {
    pub fn has(&self, kind: &str) -> bool {
        self.kinds.iter().any(|k| k == kind)
    }
}

pub fn around(editor: &Editor) -> Around {
    let mut out = Around::default();
    let start = editor.selection().bounds(editor.document()).start;
    let Ok(at) = editor.document().resolve(start) else {
        return out;
    };
    for node in (1..=at.depth()).map(|d| at.node(d)) {
        out.kinds.push(node.kind.to_string());
        if let Some(level) = node.attrs.get("level").and_then(Value::as_u64) {
            out.level = level;
        }
    }
    out
}

/// The attribute of the nearest `kind` around the caret, and where that block begins.
pub fn attr_around(editor: &Editor, kind: &str, name: &str) -> Option<(DocPos, String)> {
    let start = editor.selection().bounds(editor.document()).start;
    let at = editor.document().resolve(start).ok()?;
    let depth = (1..=at.depth())
        .rev()
        .find(|d| *at.node(*d).kind == *kind)?;
    let before = DocPos(at.before(depth).ok()?);
    Some((before, get(&at.node(depth).attrs, name).into()))
}

/// The address of the link the selection begins in or touches.
pub fn link_at(editor: &Editor) -> Option<String> {
    let range = editor.selection().bounds(editor.document());
    let at = editor.document().resolve(range.start).ok()?;
    let near = [at.node_after().ok()?, at.node_before().ok()?];
    near.into_iter().flatten().find_map(|node| {
        let link = node.marks().iter().find(|m| &*m.kind == "link")?;
        Some(get(&link.attrs, "href").to_owned())
    })
}

/// All places that say `what`, which is in small letters.
pub fn all(editor: &Editor, what: &str) -> Vec<(usize, usize)> {
    fn walk(node: &Node, start: usize, what: &str, out: &mut Vec<(usize, usize)>) {
        if node.inline_content() {
            let size = node.content.size();
            let text = node
                .text_between(0, size, "", "\u{fffc}")
                .unwrap_or_default();
            // The hits come in order, so every word is counted once.
            let (mut bytes, mut units) = (0, start);
            let mut place = |to: usize| {
                units += text[bytes..to].encode_utf16().count();
                bytes = to;
                units
            };
            for hit in crate::plain::found(&text, what) {
                out.push((place(hit.start), place(hit.end)));
            }
            return;
        }
        let mut at = start;
        for child in node.content.children() {
            walk(child, at + 1, what, out);
            at += child.size();
        }
    }
    let mut hits = Vec::new();
    walk(editor.document().root(), 0, what, &mut hits);
    hits
}

/// Only the open find bar owns these positions. Revisions are local to a view.
pub struct Matches {
    view: gpui::EntityId,
    revision: u64,
    what: String,
    hits: Vec<(usize, usize)>,
}

pub fn find(
    editor: &Editor,
    view: gpui::EntityId,
    what: &str,
    forward: bool,
    cache: &mut Option<Matches>,
) -> Option<(Selection, usize, usize)> {
    let revision = editor.revision();
    if let Some(saved) = cache {
        if saved.view == view && saved.revision == revision && saved.what == what {
            return next(editor, &saved.hits, forward);
        }
    }
    *cache = None;
    let hits = all(editor, what);
    let result = next(editor, &hits, forward);
    // Keep at most 256 KiB of positions on 64-bit Windows and 4 KiB of query text.
    // Denser results are still searched in full.
    if hits.capacity() <= 16_384 && what.len() <= 4096 {
        *cache = Some(Matches {
            view,
            revision,
            what: what.into(),
            hits,
        });
    }
    result
}

/// The next hit after the selection or before it, its one-based index and the total.
fn next(
    editor: &Editor,
    hits: &[(usize, usize)],
    forward: bool,
) -> Option<(Selection, usize, usize)> {
    let now = editor.selection().bounds(editor.document());
    let nth = if forward {
        let after = hits.partition_point(|h| h.0 < now.end.0);
        if after == hits.len() {
            0
        } else {
            after
        }
    } else {
        let before = hits.partition_point(|h| h.1 <= now.start.0);
        before
            .checked_sub(1)
            .unwrap_or(hits.len().saturating_sub(1))
    };
    let &(from, to) = hits.get(nth)?;
    let hit = Selection::Text {
        anchor: DocPos(from),
        head: DocPos(to),
    };
    Some((hit, nth + 1, hits.len()))
}

/// A single edit also maps the gaps between hits as replaced. We set the final caret
/// explicitly and the view only tracks folds at block boundaries through that map.
fn paragraph_edit(editor: &Editor, places: &[(usize, usize)], with: &str) -> Option<Edit> {
    if places.len() < 2
        || !matches!(editor.selection(), Selection::Text { anchor, head } if anchor == head)
        || with.contains(['\r', '\n'])
    {
        return None;
    }
    let from = places.first()?.0;
    let to = places.last()?.1;
    let at = editor.document().resolve(DocPos(from)).ok()?;
    let paragraph = at.parent();
    let mut pos = at.pos - at.parent_offset;
    if &*paragraph.kind != "paragraph"
        || paragraph.child_count() != 1
        || to > pos + paragraph.content.size()
    {
        return None;
    }
    let ContentRef::Text(run) = paragraph.child(0).content() else {
        return None;
    };
    if !run.marks.is_empty() || run.text.contains(['\r', '\n']) {
        return None;
    }

    // Walk the run once. Reject unordered hits and positions inside a surrogate pair.
    let mut chars = run.text.char_indices();
    let mut byte_at = |target| {
        while pos < target {
            pos += chars.next()?.1.len_utf16();
        }
        (pos == target).then_some(chars.offset())
    };
    let mut previous = byte_at(from)?;
    let mut text = String::new();
    for &(start, end) in places {
        if start >= end {
            return None;
        }
        text.push_str(&run.text[previous..byte_at(start)?]);
        text.push_str(with);
        previous = byte_at(end)?;
    }
    Some(Edit::ReplaceText {
        range: DocPos(from)..DocPos(to),
        text,
    })
}

/// Puts a text in these places, in one step. Gives how many it was put in.
pub fn replace(
    view: &mut EditorView,
    places: &[(usize, usize)],
    with: &str,
    window: &mut Window,
    cx: &mut Context<EditorView>,
) -> usize {
    let Some(first) = places.first() else {
        return 0;
    };
    let mut tx = view.editor().transaction();
    let batch = if view.is_composing() {
        None
    } else {
        paragraph_edit(view.editor(), places, with)
    };
    if let Some(edit) = batch {
        tx.push(edit);
    } else {
        // From the last on, so that the places before stay where they are.
        for &(from, to) in places.iter().rev() {
            tx.push(Edit::ReplaceText {
                range: DocPos(from)..DocPos(to),
                text: with.into(),
            });
        }
    }
    let end = DocPos(first.0 + with.encode_utf16().count());
    tx.select(Selection::caret(end));
    let done = view.apply_node_view(tx, window, cx);
    if done.is_ok() {
        places.len()
    } else {
        0
    }
}

/// Selects the whole of the link the caret is in or touches.
pub fn select_link(view: &mut EditorView, window: &mut Window, cx: &mut Context<EditorView>) {
    let editor = view.editor();
    let Some(address) = link_at(editor) else {
        return;
    };
    let caret = editor.selection().bounds(editor.document()).start;
    let Ok(at) = editor.document().resolve(caret) else {
        return;
    };
    let start = at.pos - at.parent_offset;
    // Its words may be several nodes, as when a part of them is bold.
    let (mut from, mut to) = (0, 0);
    for child in at.parent().content.children() {
        let link = child.marks().iter().find(|m| &*m.kind == "link");
        if link.is_none_or(|m| get(&m.attrs, "href") != address) {
            if from < to && to >= at.parent_offset {
                break;
            }
            from = to + child.size();
        }
        to += child.size();
    }
    let all = Selection::Text {
        anchor: DocPos(start + from),
        head: DocPos(start + to),
    };
    if (from..=to).contains(&at.parent_offset) {
        let _ = view.select_document(all, window, cx);
    }
}
