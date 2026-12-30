//! Takes a document apart, or says why it is shown as it is written.
//!
//! What a document costs is not how long it is but how it is made, and some are made to cost as much as they can. So what
//! it would take of the memory is known before it is taken, and all else is counted as it comes: the first thing that is
//! too much is the end of it.

use std::collections::HashMap;
use std::ops::Range;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Instant;

use pulldown_cmark::{
    Alignment, CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd,
};

use crate::document::{Align, Block, Document, Kind, Leaf, Link, Open, Picture, Span, Style};
use crate::front;
use crate::link::judge;
use crate::plain::Plain;
use crate::room::room;

/// The longest file that is typeset.
pub const LONGEST: u64 = 2 << 20;
/// How deep quotes and lists may be in each other, and emphasis, links and the like.
const DEEPEST: usize = 32;
const CELLS: usize = 100_000;
/// How long what is referred to may be, written out each time.
const REFERRED: usize = 8 << 20;
/// So much of that the parser writes out however short its text is.
const ALWAYS: usize = 100_000;
/// What the parser may take of the memory at once, a third of which it gives back before the document is made.
const ROOM: usize = 160 << 20;
/// What the document may, while it is made. With what the parser still has, it is less than what a preview may have in all.
const OWN: usize = 110 << 20;
/// Between two looks at the clock.
const STEP: usize = 256;

/// Reads the text of a file that is `size` bytes long, and gives up at `by`.
pub fn read(text: &str, size: u64, by: Instant) -> Result<Document, Plain> {
    if size > LONGEST {
        return Err(Plain::Size);
    }
    let from = front::find(text).unwrap_or(0);
    // Whatever goes wrong in there is this document's own, and it can be shown as it is all the same.
    catch_unwind(AssertUnwindSafe(|| {
        let body = Body::new(text, from, 0);
        match parse(text, &body, by)? {
            Some(document) => Ok(document),
            None => {
                drop(body);
                let body = Body::new(text, from, REFERRED);
                parse(text, &body, by)?.ok_or(Plain::Broken)
            }
        }
    }))
    .unwrap_or(Err(Plain::Broken))
}

/// What the parser is given: the text without what is before it, and with every line ended the same way. It takes the two
/// characters that end one on Windows for two blanks where they are in code, and one of them alone for none at all.
struct Body {
    text: String,
    /// So many bytes at the beginning are not the document's: one line with nothing on it.
    ///
    /// The parser writes out no more of what is referred to than its text is long, and takes the rest for no links at all,
    /// without a word. A blank line before everything says nothing in Markdown, and has it go on as far as we do.
    blank: usize,
    /// Where in the file's text the rest begins.
    from: usize,
    /// The ends of lines that are a byte longer in the file.
    longer: Vec<u32>,
}

impl Body {
    fn new(text: &str, from: usize, blank: usize) -> Body {
        let mut all = String::with_capacity(blank + text.len() - from);
        if blank > 0 {
            all.push_str(&" ".repeat(blank - 1));
            all.push('\n');
        }
        let mut longer = Vec::new();
        let mut rest = &text[from..];
        while let Some(at) = memchr::memchr(b'\r', rest.as_bytes()) {
            all.push_str(&rest[..at]);
            rest = &rest[at + 1..];
            if let Some(after) = rest.strip_prefix('\n') {
                longer.push(number(all.len()));
                rest = after;
            }
            all.push('\n');
        }
        all.push_str(rest);
        Body {
            text: all,
            blank,
            from,
            longer,
        }
    }

    /// Where in the file's text this is.
    fn source(&self, at: usize) -> usize {
        let longer = self.longer.partition_point(|end| (*end as usize) < at);
        at.saturating_sub(self.blank) + longer + self.from
    }
}

/// None if what is referred to may be too long for the parser with the text as it is.
fn parse(whole: &str, body: &Body, by: Instant) -> Result<Option<Document>, Plain> {
    let text = &*body.text;
    if room(&text[body.blank..], text.len()) > ROOM {
        return Err(Plain::Memory);
    }
    let on_time = || (Instant::now() < by).then_some(()).ok_or(Plain::Time);
    on_time()?;
    let how = Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    let parser = Parser::new_ext(text, how);
    on_time()?;
    if body.blank == 0 {
        let defs = parser.reference_definitions().iter();
        let long = defs.map(|(_, def)| def.dest.len() + def.title.as_ref().map_or(0, |t| t.len()));
        let longest = long.max().unwrap_or(0);
        let most = memchr::memchr_iter(b']', text.as_bytes()).count();
        if longest.saturating_mul(most) >= text.len().max(ALWAYS) {
            return Ok(None);
        }
    }
    let defs = parser.reference_definitions().iter();
    let notes = defs.filter(|(name, _)| name.starts_with('^'));
    let mut builder = Builder::new(body, notes.map(|(_, def)| def.span.clone()).collect());
    builder.front(&whole[..body.from]);
    for (n, (event, range)) in parser.into_offset_iter().enumerate() {
        if n % STEP == 0 {
            on_time()?;
            if builder.room() > OWN {
                return Err(Plain::Memory);
            }
        }
        builder.take(event, range)?;
    }
    builder.lost(text.len());
    builder.count_lines();
    on_time()?;
    Ok(Some(builder.document))
}

struct Builder<'a> {
    body: &'a Body,
    document: Document,
    /// The one that is open.
    leaf: Option<Begun>,
    /// Of the blocks around it, which are open.
    around: Vec<usize>,
    deep: usize,
    inline: Inline,
    /// Within a link that is none, how deep.
    skipped: usize,
    cells: usize,
    columns: usize,
    referred: usize,
    links: HashMap<(String, String), u32>,
    /// Where notes are that the parser may take for something else, in order. Of one that it does not tell of, only where
    /// it begins.
    notes: std::vec::IntoIter<Range<usize>>,
    next_note: Option<Range<usize>>,
    /// Up to here all is in the document.
    seen: usize,
    /// How many lines end before this place.
    line: (usize, u32),
    /// Where the last leaf ends.
    end: usize,
}

struct Begun {
    kind: Kind,
    text: usize,
    spans: usize,
    source: Range<usize>,
}

/// What is around the text that comes next.
#[derive(Default)]
struct Inline {
    slanted: usize,
    bold: usize,
    struck: usize,
    link: Option<u32>,
    picture: Option<u32>,
    /// What was opened, innermost last. A link or a picture in a picture is only its text.
    open: Vec<bool>,
}

fn number(n: usize) -> u32 {
    // A file is no longer than 2 MB, and nothing here is many times as long.
    u32::try_from(n).expect("a document is not that long")
}

impl<'a> Builder<'a> {
    fn new(body: &'a Body, mut notes: Vec<Range<usize>>) -> Builder<'a> {
        // Of two by one name it knows the first alone.
        notes.extend(starts_of_notes(&body.text, body.blank).map(|at| at..at));
        notes.sort_unstable_by_key(|note| (note.start, std::cmp::Reverse(note.end)));
        notes.dedup_by_key(|note| note.start);
        let mut notes = notes.into_iter();
        Builder {
            body,
            document: Document::default(),
            leaf: None,
            around: Vec::new(),
            deep: 0,
            inline: Inline::default(),
            skipped: 0,
            cells: 0,
            columns: 0,
            referred: 0,
            links: HashMap::new(),
            next_note: notes.next(),
            notes,
            seen: body.blank,
            line: (body.blank, 0),
            end: body.blank,
        }
    }

    fn count_lines(&mut self) {
        let last = self
            .body
            .text
            .get(self.line.0..self.end)
            .unwrap_or_default();
        let ends = memchr::memchr_iter(b'\n', last.trim_end().as_bytes()).count();
        self.document.lines = self.line.1 + number(ends) + 1;
    }

    /// How much memory the document takes, or is about to: a row that is nearly full will be moved to one twice as long.
    fn room(&self) -> usize {
        fn of<T>(row: &Vec<T>) -> usize {
            let is_full = row.len() + 4 * STEP > row.capacity() && row.len() > STEP;
            row.capacity() * size_of::<T>() * if is_full { 3 } else { 1 }
        }
        let document = &self.document;
        of(&document.blocks) + of(&document.spans) + of(&document.links) + of(&document.pictures)
    }

    fn front(&mut self, front: &str) {
        if front.is_empty() {
            return;
        }
        let lines = front.replace("\r\n", "\n").replace('\r', "\n");
        self.line.1 = number(memchr::memchr_iter(b'\n', lines.as_bytes()).count());
        self.say(lines.trim_end_matches('\n'), Style::default());
        let end = number(self.document.text.len());
        self.document.blocks.push(Block::Leaf(Leaf {
            kind: Kind::Front,
            text: 0..end,
            spans: 0..1,
            source: 0..number(front.len()),
            line: 0,
        }));
    }

    fn take(&mut self, event: Event, range: Range<usize>) -> Result<(), Plain> {
        if self.skipped > 0 {
            match event {
                Event::Start(tag) => {
                    self.count(&tag)?;
                    self.skipped += 1;
                }
                Event::End(_) => self.skipped -= 1,
                _ => {}
            }
            return Ok(());
        }
        match event {
            Event::Start(tag) => self.start(tag, range)?,
            Event::End(tag) => self.end(tag, range),
            Event::Text(text) => {
                self.within(&range);
                let kind = self.leaf.as_ref().map(|leaf| &leaf.kind);
                if kind == Some(&Kind::Markup) {
                    // What is left of a tab before it.
                    self.say(
                        &text,
                        Style {
                            is_markup: true,
                            ..Style::default()
                        },
                    );
                } else if matches!(kind, Some(Kind::Code(_))) || !text.contains('\n') {
                    self.say(&text, Style::default());
                } else {
                    // Written as its number, it is a blank like any other.
                    self.say(&text.replace('\n', " "), Style::default());
                }
            }
            Event::Code(text) => {
                self.within(&range);
                self.say(
                    &text,
                    Style {
                        is_code: true,
                        ..Style::default()
                    },
                );
            }
            Event::Html(text) | Event::InlineHtml(text) => {
                self.within(&range);
                self.say(
                    &text,
                    Style {
                        is_markup: true,
                        ..Style::default()
                    },
                );
            }
            Event::SoftBreak => {
                self.within(&range);
                self.say(" ", Style::default());
            }
            Event::HardBreak => {
                self.within(&range);
                self.say("\n", Style::default());
            }
            Event::Rule => {
                self.begin(Kind::Rule, range.clone());
                self.finish(range.end);
            }
            Event::TaskListMarker(is_done) => {
                if let Some(&item) = self.around.last() {
                    self.document.blocks[item] = Block::Open(Open::Item(Some(is_done)));
                }
            }
            // Of what is not asked for there is none. If there were, it would be text.
            Event::FootnoteReference(text) | Event::InlineMath(text) | Event::DisplayMath(text) => {
                self.within(&range);
                self.say(&text, Style::default());
            }
        }
        Ok(())
    }

    fn start(&mut self, tag: Tag, range: Range<usize>) -> Result<(), Plain> {
        self.count(&tag)?;
        match tag {
            Tag::Paragraph => self.begin(Kind::Paragraph { is_tight: false }, range),
            Tag::Heading { level, .. } => {
                self.document.headings.push(0);
                self.begin(Kind::Heading(level_of(level)), range);
                let last = self.document.headings.last_mut();
                *last.expect("it was just put there") = number(self.document.blocks.len());
            }
            Tag::CodeBlock(kind) => {
                let language = match &kind {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next(),
                    CodeBlockKind::Indented => None,
                };
                self.begin(Kind::Code(language.unwrap_or_default().into()), range);
            }
            Tag::HtmlBlock => self.begin(Kind::Markup, range),
            Tag::TableCell => self.begin(Kind::Cell, range),
            Tag::BlockQuote(_) => {
                self.deeper()?;
                self.open(Open::Quote, range.start);
            }
            Tag::List(first) => {
                self.deeper()?;
                self.open(Open::List(first), range.start);
            }
            Tag::Item => self.open(Open::Item(None), range.start),
            Tag::Table(aligns) => {
                self.columns = aligns.len();
                let aligns = aligns.iter().map(|align| match align {
                    Alignment::None => Align::None,
                    Alignment::Left => Align::Left,
                    Alignment::Center => Align::Middle,
                    Alignment::Right => Align::Right,
                });
                self.open(Open::Table(aligns.collect()), range.start);
            }
            Tag::TableHead | Tag::TableRow => {
                // All of them, before the first is made: a short row has as many as any other.
                self.cells += self.columns;
                if self.cells > CELLS {
                    return Err(Plain::Cells);
                }
                let is_head = matches!(tag, Tag::TableHead);
                self.open(Open::Row { is_head }, range.start);
            }
            Tag::Link {
                link_type, ref id, ..
            }
            | Tag::Image {
                link_type, ref id, ..
            } if is_reference(link_type) && id.starts_with('^') => {
                // A note is no link, though its text is one word and may be taken for an address.
                self.within(&range);
                let written = self.body.text[range].replace('\n', " ");
                self.say(&written, Style::default());
                self.skipped = 1;
            }
            Tag::Link {
                link_type,
                dest_url,
                title,
                ..
            } => {
                self.within(&range);
                let is_link = self.inline.link.is_none() && self.inline.picture.is_none();
                if is_link {
                    let dest = if link_type == LinkType::Email {
                        format!("mailto:{dest_url}")
                    } else {
                        dest_url.into_string()
                    };
                    self.inline.link = Some(self.link(dest, title.into_string()));
                }
                self.wrap(is_link)?;
            }
            Tag::Image {
                dest_url, title, ..
            } => {
                self.within(&range);
                let is_picture = self.inline.picture.is_none();
                if is_picture {
                    let picture = number(self.document.pictures.len());
                    self.document.pictures.push(Picture {
                        at: dest_url.into_string(),
                        title: title.into_string(),
                    });
                    self.inline.picture = Some(picture);
                }
                self.wrap(is_picture)?;
                // One without a word for it is in the text all the same.
                self.say("", Style::default());
            }
            Tag::Emphasis | Tag::Strong | Tag::Strikethrough => {
                self.within(&range);
                *self.style(tag.to_end()) += 1;
                self.wrap(true)?;
            }
            // Of what is not asked for there is none. What is in it would be text.
            _ => {
                self.within(&range);
                self.wrap(false)?;
            }
        }
        Ok(())
    }

    fn end(&mut self, tag: TagEnd, range: Range<usize>) {
        match tag {
            TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::CodeBlock
            | TagEnd::HtmlBlock
            | TagEnd::TableCell => self.finish(range.end),
            TagEnd::BlockQuote(_) | TagEnd::List(_) => {
                self.deep -= 1;
                self.close(range.end);
            }
            TagEnd::Item | TagEnd::Table | TagEnd::TableHead | TagEnd::TableRow => {
                self.close(range.end);
            }
            tag => {
                let counts = self.inline.open.pop().unwrap_or_default();
                match tag {
                    TagEnd::Link if counts => self.inline.link = None,
                    TagEnd::Image if counts => self.inline.picture = None,
                    TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                        *self.style(tag) -= 1;
                    }
                    _ => {}
                }
            }
        }
    }

    fn style(&mut self, tag: TagEnd) -> &mut usize {
        match tag {
            TagEnd::Emphasis => &mut self.inline.slanted,
            TagEnd::Strong => &mut self.inline.bold,
            _ => &mut self.inline.struck,
        }
    }

    /// What is written out here of something that is said once elsewhere. That of a note counts for the parser, and so it
    /// does here: what the parser leaves out is never less than what is too much.
    fn count(&mut self, tag: &Tag) -> Result<(), Plain> {
        if let Tag::Link {
            link_type,
            dest_url,
            title,
            ..
        }
        | Tag::Image {
            link_type,
            dest_url,
            title,
            ..
        } = tag
        {
            if is_reference(*link_type) {
                self.referred += dest_url.len() + title.len();
                if self.referred > REFERRED {
                    return Err(Plain::Links);
                }
            }
        }
        Ok(())
    }

    fn deeper(&mut self) -> Result<(), Plain> {
        self.deep += 1;
        if self.deep > DEEPEST {
            return Err(Plain::Blocks);
        }
        Ok(())
    }

    fn wrap(&mut self, counts: bool) -> Result<(), Plain> {
        self.inline.open.push(counts);
        if self.inline.open.len() > DEEPEST {
            return Err(Plain::Inline);
        }
        Ok(())
    }

    fn link(&mut self, dest: String, title: String) -> u32 {
        *self
            .links
            .entry((dest, title))
            .or_insert_with_key(|(dest, title)| {
                let next = number(self.document.links.len());
                let (to, goes) = judge(dest);
                self.document.links.push(Link {
                    to,
                    title: title.clone(),
                    goes,
                });
                next
            })
    }

    /// Something with blocks in it.
    fn open(&mut self, open: Open, at: usize) {
        self.finish(at);
        self.lost(at);
        self.around.push(self.document.blocks.len());
        self.document.blocks.push(Block::Open(open));
    }

    fn close(&mut self, at: usize) {
        self.finish(at);
        self.lost(at);
        self.around.pop();
        self.document.blocks.push(Block::Close);
    }

    fn begin(&mut self, kind: Kind, source: Range<usize>) {
        self.finish(source.start);
        self.lost(source.start);
        self.leaf = Some(Begun {
            kind,
            text: self.document.text.len(),
            spans: self.document.spans.len(),
            source,
        });
    }

    /// There is text here: if nothing has it, it is an item's whose items are not apart.
    fn within(&mut self, range: &Range<usize>) {
        match &mut self.leaf {
            Some(leaf) => leaf.source.end = leaf.source.end.max(range.end),
            None => self.begin(Kind::Paragraph { is_tight: true }, range.clone()),
        }
    }

    /// Ends the leaf that is open, if one is.
    fn finish(&mut self, at: usize) {
        let Some(leaf) = self.leaf.take() else {
            return;
        };
        self.inline = Inline::default();
        let document = &mut self.document;
        if matches!(leaf.kind, Kind::Code(_) | Kind::Markup)
            && document.text[leaf.text..].ends_with('\n')
        {
            document.text.pop();
            let end = number(document.text.len());
            // All of it is one run.
            if end as usize == leaf.text {
                document.spans.truncate(leaf.spans);
            } else if let Some(run) = document.spans.last_mut() {
                run.end = end;
            }
        }
        let (from, to) = (
            leaf.source.start,
            leaf.source.end.min(at.max(leaf.source.start)),
        );
        let between = self.body.text.as_bytes().get(self.line.0..from);
        let lines = between.map_or(0, |bytes| memchr::memchr_iter(b'\n', bytes).count());
        self.line = (from.max(self.line.0), self.line.1 + number(lines));
        self.seen = self.seen.max(to);
        self.end = to;
        document.blocks.push(Block::Leaf(Leaf {
            kind: leaf.kind,
            text: number(leaf.text)..number(document.text.len()),
            spans: number(leaf.spans)..number(document.spans.len()),
            source: number(self.body.source(from))..number(self.body.source(to)),
            line: self.line.1,
        }));
    }

    fn say(&mut self, text: &str, style: Style) {
        let document = &mut self.document;
        let start = document.text.len();
        if text.contains(['\0', '\r']) {
            let seen = text.chars().filter(|c| *c != '\r');
            let seen = seen.map(|c| if c == '\0' { '\u{FFFD}' } else { c });
            document.text.extend(seen);
        } else {
            document.text.push_str(text);
        }
        let picture = self.inline.picture;
        if document.text.len() == start && picture.is_none() {
            return;
        }
        let new = Span {
            end: number(document.text.len()),
            style: Style {
                is_slanted: self.inline.slanted > 0,
                is_bold: self.inline.bold > 0,
                is_struck: self.inline.struck > 0,
                ..style
            },
            link: self.inline.link,
            picture,
        };
        let first = self.leaf.as_ref().map_or(0, |leaf| leaf.spans);
        let is_more = |last: &Span| {
            (last.style, last.link, last.picture) == (new.style, new.link, new.picture)
                || picture.is_some() && last.picture == picture
        };
        match document.spans[first..]
            .last_mut()
            .filter(|last| is_more(last))
        {
            Some(last) => last.end = new.end,
            None => document.spans.push(new),
        }
    }

    /// Of the notes before `at` that nothing in the document has, each gets a paragraph. `[^1]: word` is what CommonMark
    /// has for the address of a link by the name of `^1`, which is not seen. Whoever wrote it meant a note, and wants it read.
    fn lost(&mut self, at: usize) {
        while let Some(note) = self.next_note.take_if(|note| note.start < at) {
            self.next_note = self.notes.next();
            if note.start < self.seen {
                continue;
            }
            let next = self.next_note.as_ref().map_or(at, |next| next.start);
            let (text, end) = if note.end > note.start {
                whole_note(&self.body.text[note.clone()])
            } else {
                first_note(&self.body.text[note.start..next.min(at)])
            };
            let end = note.start + end;
            // Not `begin`, which looks for these.
            self.leaf = Some(Begun {
                kind: Kind::Paragraph { is_tight: false },
                text: self.document.text.len(),
                spans: self.document.spans.len(),
                source: note.start..end,
            });
            self.say(&text, Style::default());
            self.finish(end);
        }
    }
}

#[test]
fn links_are_shared_only_by_original_destination_and_title() {
    use crate::link::{Goes, Nowhere};

    let body = Body::new("", 0, 0);
    let mut builder = Builder::new(&body, vec![]);
    // A line separator and its escaped form look the same once written.
    let raw = "https://example.invalid/\u{2028}";
    let escaped = "https://example.invalid/%E2%80%A8";
    assert_eq!(builder.link(raw.into(), "one".into()), 0);
    assert_eq!(builder.link(escaped.into(), "one".into()), 1);
    assert_eq!(builder.link(escaped.into(), "two".into()), 2);
    assert_eq!(builder.link(raw.into(), "one".into()), 0);
    assert_eq!(builder.link(escaped.into(), "one".into()), 1);

    let links = &builder.document.links;
    assert_eq!(links.len(), 3);
    assert_eq!(links[0].to, links[1].to);
    assert_eq!(links[0].goes, Goes::Nowhere(Nowhere::Malformed));
    assert!(matches!(links[1].goes, Goes::Web(_)));
    assert_eq!(links[1].title, "one");
    assert_eq!(links[2].title, "two");
}

fn is_reference(link: LinkType) -> bool {
    matches!(
        link,
        LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut
    )
}

fn level_of(level: HeadingLevel) -> u8 {
    level as u8
}

/// Where the name in brackets that `text` begins with ends, if it is followed by `:`.
fn end_of_name(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = 1;
    loop {
        match *bytes.get(at)? {
            b'\\' => at += 2,
            b'[' => return None,
            b']' => return (bytes.get(at + 1) == Some(&b':')).then_some(at + 2),
            _ => at += 1,
        }
    }
}

/// Where a line begins with `[^…]:`, from `at` on, whatever may be before a block on its line.
fn starts_of_notes(text: &str, at: usize) -> impl Iterator<Item = usize> + use<'_> {
    let mut next = at;
    text[at..].split_inclusive('\n').filter_map(move |line| {
        next += line.len();
        let bare = line.trim_start_matches(|c: char| {
            matches!(c, ' ' | '\t' | '>' | '-' | '+' | '*' | '.' | ')') || c.is_ascii_digit()
        });
        let at = next - bare.len();
        (bare.starts_with("[^") && end_of_name(&text[at..]).is_some()).then_some(at)
    })
}

/// A line without what says that it goes on in the quote or the item of the one before it.
fn going_on(line: &str) -> &str {
    line.trim_start_matches([' ', '\t', '>']).trim_end()
}

/// The note that is all of `text`, on one line, and how long it is there.
fn whole_note(text: &str) -> (String, usize) {
    let lines: Vec<_> = text.lines().map(going_on).collect();
    (lines.join(" ").trim_end().to_owned(), text.len())
}

/// The note that `text` begins with, on one line, and how long it is there: up to a blank line, or to where the next thing
/// is said by its name.
fn first_note(text: &str) -> (String, usize) {
    let name = end_of_name(text).unwrap_or_default();
    let (mut all, mut end) = (String::new(), 0);
    for line in text.split_inclusive('\n') {
        let bare = going_on(line);
        // What is right after the name is the note's in any case.
        let is_next = || {
            // Its name may go on in the next line.
            let rest = text[end..].trim_start_matches([' ', '\t', '>']);
            end > name && rest.starts_with('[') && end_of_name(rest).is_some()
        };
        if end > 0 && (bare.is_empty() || !all.ends_with("]:") && is_next()) {
            break;
        }
        if end > 0 {
            all.push(' ');
        }
        all.push_str(bare);
        end += line.len();
    }
    (all, end)
}
