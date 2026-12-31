//! Markdown to blocks. What this program has no way to show stays source: nothing of a file is left out.

use std::collections::HashMap;
use std::ops::Range;

use pulldown_cmark::{
    Alignment, BrokenLink, CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag,
};

use super::ast::*;

/// Deeper blocks than this are shown as source.
const DEEPEST: usize = 24;

/// How this file spells what can be spelled in more than one way.
#[derive(Clone, Debug)]
pub struct Habits {
    pub bullet: char,
    pub italic: char,
    pub bold: char,
    /// A break is written `\` rather than two spaces.
    pub backslash: bool,
    pub one_tilde: bool,
}

/// The file as it was read.
#[derive(Debug)]
pub struct Source {
    pub text: String,
    pub blocks: Vec<Block>,
    pub habits: Habits,
    /// Links and pictures as they are written here, for those not written in the plain way.
    pub spelled: HashMap<Vec<Inline>, String>,
    pub links: Links,
}

/// What the names in a file stand for, which a part of it does not say by itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Links {
    /// `[name]` to its address and title.
    named: HashMap<String, (String, String)>,
    /// `[^name]`, the footnotes there are.
    pub notes: Vec<String>,
}

impl Links {
    /// These, and of `old` those that are gone.
    pub fn with(&self, old: &Links) -> Links {
        let mut all = self.clone();
        for (name, to) in &old.named {
            all.named.entry(name.clone()).or_insert(to.clone());
        }
        all
    }
}

impl Source {
    pub fn new(text: &str) -> Source {
        let links = definitions(text);
        let mut reader = Reader::new(text, &links);
        let blocks = noted(canon(reader.top()), &links.notes);
        let (count, spelled) = (reader.count, reader.spelled);
        Source {
            text: text.into(),
            blocks,
            habits: count.habits(),
            spelled,
            links,
        }
    }
}

/// The blocks of `text`, with the links of the file it belongs to.
pub fn parse(text: &str, links: &Links) -> Vec<Block> {
    noted(canon(Reader::new(text, links).top()), &links.notes)
}

/// Text that is the number of a footnote becomes one, as it does in the file.
pub fn noted(mut blocks: Vec<Block>, notes: &[String]) -> Vec<Block> {
    for block in &mut blocks {
        match &mut block.kind {
            Kind::Paragraph(runs) | Kind::Heading(_, runs) => note(runs, notes),
            Kind::Quote(blocks) => *blocks = noted(std::mem::take(blocks), notes),
            Kind::List(list) => {
                for item in &mut list.items {
                    item.blocks = noted(std::mem::take(&mut item.blocks), notes);
                }
            }
            Kind::Table(table) => {
                let cells = table.rows.iter_mut().flat_map(|r| &mut r.cells);
                cells.for_each(|cell| note(cell, notes));
            }
            Kind::Code { .. } | Kind::Raw(_) | Kind::Rule => {}
        }
    }
    blocks
}

fn note(runs: &mut Vec<Inline>, notes: &[String]) {
    let mut gone = false;
    for run in runs.iter_mut() {
        if let What::Raw(name) = &mut run.what {
            // In a link it is text.
            let text = run.marks.link.is_some() || !notes.contains(name);
            if name.starts_with("[^") && text {
                run.what = What::Text(std::mem::take(name));
                gone = true;
            }
        }
    }
    if gone {
        *runs = lines(std::mem::take(runs));
    }
    let mut i = 0;
    while i < runs.len() {
        let run = &mut runs[i];
        i += 1;
        let What::Text(text) = &mut run.what else {
            continue;
        };
        if run.marks.code || run.marks.link.is_some() || !text.contains("[^") {
            continue;
        }
        let found = notes.iter().filter_map(|n| Some((text.find(n)?, n.len())));
        let Some((at, len)) = found.min() else {
            continue;
        };
        let marks = run.marks.clone();
        let rest = text.split_off(at + len);
        let name = text.split_off(at);
        let first = text.is_empty();
        let note = Inline {
            what: What::Raw(name),
            marks: marks.clone(),
        };
        if first {
            runs[i - 1] = note;
        } else {
            runs.insert(i, note);
            i += 1;
        }
        if !rest.is_empty() {
            runs.insert(i, Inline::text(rest, marks));
        }
    }
}

fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
        | Options::ENABLE_GFM
}

fn key(name: &str) -> String {
    let words: Vec<_> = name.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// The length of the front matter: the lines between two `---` a file may begin with. What is no list of settings is a
/// text between two lines.
fn front(text: &str) -> usize {
    let Some(rest) = text.strip_prefix("---\n") else {
        return 0;
    };
    // After an empty line it is more likely a text, or a heading over the second line.
    let apart = rest.lines().next().is_some_and(|l| l.trim().is_empty());
    let mut at = 4;
    let (mut named, mut takes_list, mut blank, mut words) = (false, false, false, false);
    // What values and names are known by further down: `&word`.
    let mut known = std::collections::HashSet::new();
    for line in rest.split_inclusive('\n') {
        at += line.len();
        let line = line.trim_end();
        if matches!(line, "---" | "...") {
            let is_text = !named || apart && (blank || words);
            return if is_text { 0 } else { at };
        }
        blank = line.is_empty();
        if blank || line.trim_start().starts_with('#') {
            continue;
        }
        let fits = match line.chars().next() {
            // More of the setting above.
            Some(' ' | '\t' | ']' | '}') => named,
            Some('-') if line == "-" || line.starts_with("- ") => takes_list,
            _ => {
                let Some((name, value)) = setting(line, &known) else {
                    return 0;
                };
                named = true;
                takes_list = value.is_empty() || value.starts_with(['#', '&', '!']);
                words |= !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_-.\"'".contains(c));
                true
            }
        };
        if !fits {
            return 0;
        }
        let marks = line.split_whitespace();
        known.extend(marks.filter_map(|word| word.strip_prefix('&')));
    }
    0
}

/// `name: value`, or a name with its value below. A name may have a colon too: in quotes, or with no space after it.
fn setting<'a>(
    mut line: &'a str,
    known: &std::collections::HashSet<&str>,
) -> Option<(&'a str, &'a str)> {
    // The type of the name, as in `!!str name: value`, and what others know it by.
    while line.starts_with(['!', '&']) {
        let (word, rest) = line.split_once([' ', '\t'])?;
        let fits = |c: char| c.is_ascii_alphanumeric() || "!-_.:/%,<>".contains(c);
        if word == "&" || !word[1..].chars().all(fits) {
            return None;
        }
        line = rest.trim_start();
    }
    // A name that was said before: `*word :`, with a space before the colon. Else a star is of Markdown.
    let other = line
        .strip_prefix('*')
        .and_then(|l| l.split_whitespace().next());
    let other = other
        .filter(|word| known.contains(word))
        .map(|w| 1 + w.len());
    // As is what other lines begin with.
    if other.is_none() && line.starts_with(|c| "[]{}>|*%@`,".contains(c)) {
        return None;
    }
    let quoted = other.is_some() || line.starts_with(['"', '\'']);
    let name = other.unwrap_or_else(|| if quoted { quoted_len(line) } else { 0 });
    let ends_name = |at: usize| {
        let named = at > 0 && (!quoted || line[name..at].trim().is_empty());
        named && (at + 1 == line.len() || line[at + 1..].starts_with([' ', '\t']))
    };
    let mut colons = line[name..].match_indices(':').map(|(at, _)| name + at);
    let at = colons.find(|at| ends_name(*at))?;
    let value = line[at + 1..].trim();
    is_value(value).then_some((&line[..at], value))
}

/// Whether it may be all that a setting is on its line. Words with one more `: ` in them are of a text.
fn is_value(value: &str) -> bool {
    let is_note = |rest: &str| {
        rest.trim().is_empty()
            || rest.starts_with([' ', '\t']) && rest.trim_start().starts_with('#')
    };
    match value.chars().next() {
        // What goes on in the next lines has no end here.
        Some('"' | '\'') => is_note(&value[quoted_len(value)..]),
        Some('[' | '{' | '|' | '>' | '&' | '*' | '!' | '#') | None => true,
        Some('@' | '`' | '%') => false,
        Some(_) => {
            let note = [" #", "\t#"].iter().filter_map(|n| value.find(n)).min();
            let words = value[..note.unwrap_or(value.len())].trim_end();
            !words.ends_with(':') && !words.contains(": ") && !words.contains(":\t")
        }
    }
}

/// The length of the quoted text a line begins with.
fn quoted_len(line: &str) -> usize {
    let mut all = line.char_indices().peekable();
    let Some((_, quote)) = all.next() else {
        return 0;
    };
    while let Some((at, c)) = all.next() {
        if c == '\\' && quote == '"' {
            all.next();
        } else if c == quote && (quote == '"' || all.next_if(|&(_, c)| c == quote).is_none()) {
            return at + 1;
        }
    }
    line.len()
}

/// Whether a text is only addresses of links, of which nothing is shown.
pub(crate) fn only_addresses(text: &str) -> bool {
    Parser::new_ext(text, options()).next().is_none()
}

fn definitions(text: &str) -> Links {
    let parser = Parser::new_ext(&text[front(text)..], options());
    let mut all: Vec<_> = parser.reference_definitions().iter().collect();
    // Of two with one name the first counts.
    all.sort_by_key(|(_, d)| std::cmp::Reverse(d.span.start));
    let named = all.into_iter().map(|(name, d)| {
        let title = d.title.as_deref().unwrap_or_default();
        (key(name), (d.dest.to_string(), title.to_string()))
    });
    let named = named.collect();
    let notes = parser.filter_map(|event| match event {
        Event::Start(Tag::FootnoteDefinition(name)) => Some(format!("[^{name}]")),
        _ => None,
    });
    Links {
        named,
        notes: notes.collect(),
    }
}

#[derive(Default)]
struct Count {
    bullets: [usize; 3],
    italic: [usize; 2],
    bold: [usize; 2],
    breaks: [usize; 2],
    tildes: [usize; 2],
}

const BULLETS: [char; 3] = ['-', '*', '+'];

impl Count {
    fn habits(&self) -> Habits {
        let first_most = |n: &[usize]| {
            let most = n.iter().max().copied().unwrap_or(0);
            n.iter().position(|&x| x == most).unwrap_or(0)
        };
        Habits {
            bullet: BULLETS[first_most(&self.bullets)],
            italic: ['*', '_'][first_most(&self.italic)],
            bold: ['*', '_'][first_most(&self.bold)],
            backslash: self.breaks[0] >= self.breaks[1],
            one_tilde: self.tildes[1] > self.tildes[0],
        }
    }
}

/// A block that is shown as source.
struct Unfit;

#[derive(Clone, Copy)]
enum Around {
    Quote,
    Columns(usize),
}

struct Reader<'a> {
    text: &'a str,
    front: usize,
    events: Vec<(Event<'a>, Range<usize>)>,
    /// For each start its end.
    ends: Vec<usize>,
    count: Count,
    spelled: HashMap<Vec<Inline>, String>,
}

impl<'a> Reader<'a> {
    fn new(text: &'a str, links: &Links) -> Reader<'a> {
        let find = |link: BrokenLink| {
            let (href, title) = links.named.get(&key(&link.reference))?;
            Some((CowStr::from(href.clone()), CowStr::from(title.clone())))
        };
        let front = front(text);
        let parser = Parser::new_with_broken_link_callback(&text[front..], options(), Some(find));
        let events = parser.into_offset_iter();
        let events: Vec<_> = events
            .map(|(event, range)| (event, range.start + front..range.end + front))
            .collect();
        let mut ends = vec![0; events.len()];
        let mut open = Vec::new();
        for (i, (event, _)) in events.iter().enumerate() {
            match event {
                Event::Start(_) => open.push(i),
                Event::End(_) => ends[open.pop().expect("starts and ends come in pairs")] = i,
                _ => {}
            }
        }
        Reader {
            text,
            front,
            events,
            ends,
            count: Count::default(),
            spelled: HashMap::new(),
        }
    }

    fn top(&mut self) -> Vec<Block> {
        let text = self.text;
        let raw = |span: Range<usize>| Block {
            kind: Kind::Raw(text[span.clone()].into()),
            span: Span(span),
        };
        let mut out = self
            .blocks(0..self.events.len(), &[], self.front, text.len())
            .unwrap_or_else(|_| vec![raw(self.front..text.len())]);
        if self.front > 0 {
            out.insert(0, raw(0..text[..self.front].trim_end().len()));
        }
        out
    }

    /// The event after the block that begins with event `i`: words outside a paragraph are one block.
    fn after(&self, i: usize, end: usize) -> usize {
        let whole = |i: usize| match &self.events[i].0 {
            Event::Start(_) => self.ends[i] + 1,
            _ => i + 1,
        };
        let mut next = whole(i);
        if inline(&self.events[i].0) {
            while next < end && inline(&self.events[next].0) {
                next = whole(next);
            }
        }
        next
    }

    fn line_start(&self, at: usize) -> usize {
        self.text[..at].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self, at: usize) -> usize {
        self.text[at..]
            .find('\n')
            .map_or(self.text.len(), |i| at + i)
    }

    /// Where the content of a line begins inside `around`, or none when the line does not have its marks.
    fn inside(&self, line: usize, around: &[Around]) -> Option<usize> {
        let bytes = self.text.as_bytes();
        let (mut at, mut column) = (line, 0);
        for one in around {
            match one {
                Around::Quote => {
                    let mut n = 0;
                    while n < 3 && bytes.get(at) == Some(&b' ') {
                        (at, column, n) = (at + 1, column + 1, n + 1);
                    }
                    if bytes.get(at) != Some(&b'>') {
                        return None;
                    }
                    (at, column) = (at + 1, column + 1);
                    if bytes.get(at) == Some(&b' ') {
                        (at, column) = (at + 1, column + 1);
                    }
                }
                Around::Columns(n) => {
                    let to = column + n;
                    while column < to {
                        match bytes.get(at) {
                            Some(b' ') => column += 1,
                            Some(b'\t') => column = (column / 4 + 1) * 4,
                            _ => return None,
                        }
                        at += 1;
                    }
                    if column > to {
                        return None;
                    }
                }
            }
        }
        Some(at)
    }

    /// Whether a line, looked at up to `to`, has nothing but the marks of what is around it.
    fn is_blank(&self, line: usize, to: usize, around: &[Around]) -> bool {
        let end = self.line_end(line).min(to);
        let mut rest = &self.text[line..end];
        // An empty line of a quote in a list may leave out what stands before it.
        if rest.trim().is_empty() {
            return true;
        }
        if let Some(at) = self.inside(line, around) {
            rest = &self.text[at.min(end)..end];
        } else {
            let quotes = around.iter().filter(|a| matches!(a, Around::Quote)).count();
            let marks = rest.matches('>').count();
            return quotes > 0 && marks == quotes && rest.trim_matches([' ', '\t', '>']).is_empty();
        }
        rest.trim().is_empty()
    }

    /// The whole lines of the events, after the marks of what is around them. `from` is where the content of the outer
    /// block goes on.
    fn lines(&self, events: Range<usize>, around: &[Around], from: usize) -> Range<usize> {
        let first = self.events[events.start].1.start.max(from);
        let last = events
            .clone()
            .map(|i| self.events[i].1.end)
            .max()
            .unwrap_or(first)
            .max(first);
        let line = self.line_start(first);
        let start = if line < from {
            let blank =
                self.text[from..].len() - self.text[from..].trim_start_matches([' ', '\t']).len();
            // Code by its indentation keeps it.
            if matches!(
                self.events[events.start].0,
                Event::Start(Tag::CodeBlock(CodeBlockKind::Indented))
            ) {
                from
            } else {
                (from + blank).min(first)
            }
        } else {
            self.inside(line, around).map_or(first, |at| at.min(first))
        };
        let mut end = last;
        // The end of a block is often the start of the next line.
        while end > start && self.text.as_bytes()[end - 1] == b'\n' {
            end -= 1;
        }
        loop {
            let line = self.line_start(end);
            if line <= start || !self.is_blank(line, end, around) {
                break;
            }
            end = line - 1;
        }
        start..self.line_end(end.max(start))
    }

    /// Source without the marks of the blocks around it.
    fn bare(&self, span: Range<usize>, around: &[Around]) -> Result<String, Unfit> {
        if around.is_empty() {
            return Ok(self.text[span].into());
        }
        let mut out = String::new();
        let mut at = span.start;
        loop {
            let end = self.line_end(at).min(span.end);
            out.push_str(&self.text[at..end]);
            if end >= span.end {
                return Ok(out);
            }
            out.push('\n');
            let line = end + 1;
            at = match self.inside(line, around) {
                Some(at) => at.min(self.line_end(line)),
                None if self.is_blank(line, self.text.len(), around) => self.line_end(line),
                None => return Err(Unfit),
            };
        }
    }

    /// What the parser passed over between two blocks: the definitions of links, `[!NOTE]`.
    fn between(
        &self,
        from: usize,
        to: usize,
        around: &[Around],
        out: &mut Vec<Block>,
    ) -> Result<(), Unfit> {
        if from >= to || self.text[from..to].trim().is_empty() {
            return Ok(());
        }
        // Lines that follow each other are one block.
        let mut open: Option<Range<usize>> = None;
        let mut found = Vec::new();
        let mut at = from;
        while at < to {
            let end = self.line_end(at);
            let line = self.line_start(at);
            let (blank, start) = if line < from {
                (self.text[at..end.min(to)].trim().is_empty(), at)
            } else if self.is_blank(line, to, around) {
                (true, line)
            } else {
                (false, self.inside(line, around).ok_or(Unfit)?)
            };
            if blank {
                found.extend(open.take());
            } else {
                open = Some(open.map_or(start, |o| o.start)..end);
            }
            at = end + 1;
        }
        found.extend(open);
        for span in found {
            out.push(Block {
                kind: Kind::Raw(self.bare(span.clone(), around)?),
                span: Span(span),
            });
        }
        Ok(())
    }

    fn blocks(
        &mut self,
        events: Range<usize>,
        around: &[Around],
        mut from: usize,
        end: usize,
    ) -> Result<Vec<Block>, Unfit> {
        if around.len() > DEEPEST {
            return Err(Unfit);
        }
        let mut out = Vec::new();
        let mut i = events.start;
        while i < events.end {
            let next = self.after(i, events.end);
            let span = self.lines(i..next, around, from);
            self.between(from, span.start, around, &mut out)?;
            let mut taken = Vec::new();
            if self
                .block(i..next, around, span.clone(), &mut taken)
                .is_err()
            {
                taken = vec![Block {
                    kind: Kind::Raw(self.bare(span.clone(), around)?),
                    span: Span(span.clone()),
                }];
            }
            out.append(&mut taken);
            from = span.end;
            i = next;
        }
        self.between(from, end, around, &mut out)?;
        Ok(out)
    }

    fn block(
        &mut self,
        events: Range<usize>,
        around: &[Around],
        span: Range<usize>,
        out: &mut Vec<Block>,
    ) -> Result<(), Unfit> {
        let inner = events.start + 1..events.end.saturating_sub(1);
        let first = self.events[events.start].0.clone();
        let kind = match first {
            Event::Start(Tag::Paragraph) => Kind::Paragraph(self.inlines(inner)?),
            Event::Start(Tag::Heading { level, .. }) => {
                Kind::Heading(level as u8, self.inlines(inner)?)
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let mut text = String::new();
                for (event, _) in &self.events[inner] {
                    match event {
                        Event::Text(part) => text.push_str(part),
                        _ => return Err(Unfit),
                    }
                }
                if text.ends_with('\n') {
                    text.pop();
                }
                let info = match kind {
                    CodeBlockKind::Fenced(info) => {
                        let shown = &self.text[span.clone()];
                        let last = shown.rsplit_once('\n').map_or("", |(_, last)| last);
                        let last = last.trim_matches([' ', '\t', '>']);
                        let sign = if last.starts_with('~') { '~' } else { '`' };
                        if last.len() < 3 || last.chars().any(|c| c != sign) {
                            // Without its end: the empty lines after it are not taken as code.
                            text.truncate(text.trim_end_matches('\n').len());
                        }
                        info.to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                Kind::Code { info, text }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                let bytes = self.text.as_bytes();
                let mut at = span.start;
                while bytes.get(at) == Some(&b' ') {
                    at += 1;
                }
                if bytes.get(at) != Some(&b'>') {
                    return Err(Unfit);
                }
                at += 1;
                if bytes.get(at) == Some(&b' ') {
                    at += 1;
                }
                let around = [around, &[Around::Quote]].concat();
                Kind::Quote(self.blocks(inner, &around, at, span.end)?)
            }
            Event::Start(Tag::List(start)) => {
                self.list(start, inner, around, &span, out)?;
                return Ok(());
            }
            Event::Start(Tag::Table(align)) => {
                let align = align.iter().map(|a| match a {
                    Alignment::None => Align::None,
                    Alignment::Left => Align::Left,
                    Alignment::Center => Align::Center,
                    Alignment::Right => Align::Right,
                });
                let align = align.collect();
                let mut rows = Vec::new();
                let mut i = inner.start;
                while i < inner.end {
                    let end = self.ends[i];
                    let at = self.events[i].1.start;
                    let mut cells = Vec::new();
                    let mut j = i + 1;
                    while j < end {
                        cells.push(self.inlines(j + 1..self.ends[j])?);
                        j = self.ends[j] + 1;
                    }
                    let start = self.inside(self.line_start(at), around);
                    let start = start.map_or(at, |s| s.min(at)).max(span.start);
                    rows.push(Row {
                        cells,
                        span: Span(start..self.line_end(at)),
                    });
                    i = end + 1;
                }
                Kind::Table(Table { align, rows })
            }
            Event::Rule => Kind::Rule,
            event if inline(&event) => Kind::Paragraph(self.inlines(events)?),
            _ => return Err(Unfit),
        };
        out.push(Block {
            kind,
            span: Span(span),
        });
        Ok(())
    }

    fn list(
        &mut self,
        start: Option<u64>,
        inner: Range<usize>,
        around: &[Around],
        whole: &Range<usize>,
        out: &mut Vec<Block>,
    ) -> Result<(), Unfit> {
        let mut items: Vec<Item> = Vec::new();
        let mut from = whole.start;
        let mut i = inner.start;
        while i < inner.end {
            let end = self.ends[i];
            let span = self.lines(i..end + 1, around, from);
            if !items.is_empty() {
                // A definition between two items has no block of its own here.
                let mut lost = Vec::new();
                self.between(from, span.start, around, &mut lost)?;
                if !lost.is_empty() {
                    return Err(Unfit);
                }
            }
            let item = self.item(i + 1..end, around, span.clone())?;
            from = span.end;
            items.push(item);
            i = end + 1;
        }
        if start.is_some() && items.iter().any(|i| i.checked.is_some()) {
            return Err(Unfit);
        }
        // Tasks and plain items are two kinds of list on the screen.
        let mut group: Vec<Item> = Vec::new();
        let mut done = |group: &mut Vec<Item>| {
            if let (Some(first), Some(last)) = (group.first(), group.last()) {
                let span = first.span.0.start..last.span.0.end;
                out.push(Block {
                    kind: Kind::List(List {
                        start,
                        items: std::mem::take(group),
                    }),
                    span: Span(span),
                });
            }
        };
        for item in items {
            let other = |last: &Item| last.checked.is_some() != item.checked.is_some();
            if group.last().is_some_and(other) {
                done(&mut group);
            }
            group.push(item);
        }
        done(&mut group);
        Ok(())
    }

    fn item(
        &mut self,
        mut inner: Range<usize>,
        around: &[Around],
        span: Range<usize>,
    ) -> Result<Item, Unfit> {
        let bytes = self.text.as_bytes();
        let line = self.line_start(span.start);
        let column = |to: usize| {
            self.text[line..to].chars().fold(0, |column, c| match c {
                '\t' => (column / 4 + 1) * 4,
                _ => column + 1,
            })
        };
        let mut mark = span.start;
        while matches!(bytes.get(mark), Some(b' ' | b'\t')) {
            mark += 1;
        }
        let mut at = mark;
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        if at == mark {
            let bullet = BULLETS
                .iter()
                .position(|&b| bytes.get(at) == Some(&(b as u8)));
            self.count.bullets[bullet.ok_or(Unfit)?] += 1;
        } else if !matches!(bytes.get(at), Some(b'.' | b')')) {
            return Err(Unfit);
        }
        at += 1;
        let mark = mark..at;
        let after = column(at);
        while matches!(bytes.get(at), Some(b' ' | b'\t')) {
            at += 1;
        }
        let empty = matches!(bytes.get(at), None | Some(b'\n'));
        let mut content = column(at);
        if empty || content - after > 4 {
            content = after + 1;
            at = (mark.end + 1).min(self.text.len());
            if empty {
                at = at.min(self.line_end(mark.start));
            } else if bytes[mark.end] == b'\t' {
                return Err(Unfit);
            }
        }
        let indent = content - column(span.start);
        let around = [around, &[Around::Columns(indent)]].concat();

        // The parser gives the box in front of a task's text, in its paragraph or by itself.
        let mut checked = None;
        let paragraph = matches!(
            self.events.get(inner.start),
            Some((Event::Start(Tag::Paragraph), _))
        );
        let task = inner.start + usize::from(paragraph);
        if let Some((Event::TaskListMarker(done), range)) = self.events.get(task) {
            if task < inner.end {
                checked = Some(*done);
                at = range.end;
                while matches!(bytes.get(at), Some(b' ')) {
                    at += 1;
                }
                if !paragraph {
                    inner.start += 1;
                }
            }
        } else {
            for (box_, done) in [("[ ]", false), ("[x]", true), ("[X]", true)] {
                // A task without text, which other programs know as one.
                let end = self.line_end(at);
                if self.text[at.min(end)..end].trim_end() == box_ {
                    checked = Some(done);
                    let first = self.after(inner.start, inner.end);
                    if self.lines(inner.start..first, &around, at).end != end {
                        return Err(Unfit);
                    }
                    inner.start = first;
                    at = end;
                }
            }
        }
        let blocks = self.blocks(inner, &around, at, span.end)?;
        Ok(Item {
            checked,
            blocks,
            span: Span(span),
            mark: Span(mark),
            indent: Span(0..indent),
        })
    }

    fn inlines(&mut self, events: Range<usize>) -> Result<Vec<Inline>, Unfit> {
        let mut out = Vec::new();
        self.spans(events, &Marks::default(), &mut out, 0)?;
        Ok(out)
    }

    fn spans(
        &mut self,
        events: Range<usize>,
        marks: &Marks,
        out: &mut Vec<Inline>,
        deep: usize,
    ) -> Result<(), Unfit> {
        if deep > 2 * DEEPEST {
            return Err(Unfit);
        }
        let mut i = events.start;
        while i < events.end {
            let (event, range) = self.events[i].clone();
            let next = match event {
                Event::Start(_) => self.ends[i] + 1,
                _ => i + 1,
            };
            let inner = i + 1..next.saturating_sub(1).max(i + 1);
            let raw = |text: String| Inline {
                what: What::Raw(text),
                marks: marks.clone(),
            };
            let byte = self.text.as_bytes().get(range.start).copied();
            let mut under = marks.clone();
            match event {
                Event::Text(text) => out.push(Inline::text(&*text, under)),
                Event::SoftBreak => out.push(Inline::text("\n", under)),
                Event::HardBreak => {
                    self.count.breaks[usize::from(byte != Some(b'\\'))] += 1;
                    out.push(Inline {
                        what: What::Break,
                        marks: under,
                    });
                }
                Event::Code(text) => {
                    under.code = true;
                    out.push(Inline::text(&*text, under));
                }
                Event::InlineHtml(text) | Event::Html(text) => out.push(raw(text.to_string())),
                Event::InlineMath(text) => out.push(raw(format!("${text}$"))),
                Event::DisplayMath(text) => out.push(raw(format!("$${text}$$"))),
                Event::FootnoteReference(name) => out.push(raw(format!("[^{name}]"))),
                Event::TaskListMarker(_) => {}
                Event::Start(tag) => match tag {
                    Tag::Emphasis => {
                        self.count.italic[usize::from(byte == Some(b'_'))] += 1;
                        under.italic = true;
                        self.spans(inner, &under, out, deep + 1)?;
                    }
                    Tag::Strong => {
                        self.count.bold[usize::from(byte == Some(b'_'))] += 1;
                        under.bold = true;
                        self.spans(inner, &under, out, deep + 1)?;
                    }
                    Tag::Strikethrough => {
                        let two = self.text[range.start..].starts_with("~~");
                        self.count.tildes[usize::from(!two)] += 1;
                        under.strike = true;
                        self.spans(inner, &under, out, deep + 1)?;
                    }
                    Tag::Link {
                        link_type,
                        dest_url,
                        title,
                        ..
                    } => {
                        let source = &self.text[range.clone()];
                        under.link = Some(Link {
                            href: dest_url.to_string(),
                            title: title.to_string(),
                        });
                        let mut inside = Vec::new();
                        self.spans(inner, &under, &mut inside, deep + 1)?;
                        let shown = inside.iter().any(|run| match &run.what {
                            What::Text(text) => !text.trim().is_empty(),
                            _ => true,
                        });
                        if !shown || link_type == LinkType::Email {
                            if source.contains('\n') {
                                return Err(Unfit);
                            }
                            out.push(raw(source.into()));
                        } else {
                            if link_type != LinkType::Inline && !source.contains('\n') {
                                let plain = bare_runs(&inside, marks);
                                self.spelled.entry(plain).or_insert(source.into());
                            }
                            out.append(&mut inside);
                        }
                    }
                    Tag::Image {
                        link_type,
                        dest_url,
                        title,
                        ..
                    } => {
                        let source = &self.text[range.clone()];
                        let mut alt = String::new();
                        let mut plain = true;
                        for (event, _) in &self.events[inner] {
                            plain &= matches!(event, Event::Text(_));
                            match event {
                                Event::Text(text) | Event::Code(text) => alt.push_str(text),
                                Event::SoftBreak | Event::HardBreak => alt.push(' '),
                                Event::InlineMath(text) => alt += &format!("${text}$"),
                                Event::DisplayMath(text) => alt += &format!("$${text}$$"),
                                Event::FootnoteReference(name) => alt += &format!("[^{name}]"),
                                // How the words look: a picture has them without that.
                                _ => {}
                            }
                        }
                        if dest_url.is_empty() {
                            if source.contains('\n') {
                                return Err(Unfit);
                            }
                            out.push(raw(source.into()));
                        } else {
                            let what = What::Image {
                                src: dest_url.to_string(),
                                alt,
                                title: title.to_string(),
                            };
                            if (link_type != LinkType::Inline || !plain) && !source.contains('\n') {
                                let run = Inline {
                                    what: what.clone(),
                                    marks: Marks::default(),
                                };
                                self.spelled.entry(vec![run]).or_insert(source.into());
                            }
                            out.push(Inline { what, marks: under });
                        }
                    }
                    _ => return Err(Unfit),
                },
                _ => return Err(Unfit),
            }
            i = next;
        }
        Ok(())
    }
}

/// The runs of a link without the marks that are around it.
pub fn bare_runs(runs: &[Inline], outer: &Marks) -> Vec<Inline> {
    let mut runs = runs.to_vec();
    for run in &mut runs {
        run.marks.bold &= !outer.bold;
        run.marks.italic &= !outer.italic;
        run.marks.strike &= !outer.strike;
    }
    lines(runs)
}

fn inline(event: &Event) -> bool {
    match event {
        Event::Start(tag) => matches!(
            tag,
            Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. }
        ),
        Event::End(_) | Event::Rule | Event::Html(_) => false,
        _ => true,
    }
}
