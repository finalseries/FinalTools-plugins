//! Blocks back to a file. What is as it was keeps its bytes; the rest is written the way the file writes such things.
//! Every changed block is read again and compared with the screen, and then the whole file is.

use std::cell::LazyCell;
use std::collections::HashMap;
use std::sync::LazyLock;

use super::ast::*;
use super::diff::matches;
use super::inline::{spell, Env, Place};
use super::parse::{noted, parse, Links, Source};

#[derive(Debug)]
pub struct Written {
    pub text: String,
    /// The beginnings of the paragraphs where a mark could not be written.
    pub lost: Vec<String>,
}

/// The beginning of the block that Markdown cannot say.
#[derive(Debug, PartialEq, Eq)]
pub struct Unwritable(pub String);

/// How a block is written.
#[derive(Clone, Copy)]
struct How {
    /// Parts that are as they were keep their bytes.
    reuse: bool,
    level: u8,
}

struct Piece {
    gap: String,
    text: String,
    says: Vec<Block>,
}

struct Writer<'a> {
    source: &'a Source,
    /// The definitions there are after the change, for what is written anew because of them.
    links: &'a Links,
    /// Links are written with their address.
    plainly: bool,
    lost: Vec<String>,
}

pub fn write(source: &Source, now: Vec<Block>) -> Result<Written, Unwritable> {
    let now = noted(canon(now), &source.links.notes);
    let mut afresh = vec![false; now.len()];
    // What stands next to a changed block may now be read together with it. It is then written anew as well.
    let mut links = source.links.clone();
    // Every turn writes at least one more of them anew, or it is the last.
    loop {
        let mut writer = Writer {
            source,
            links: &links,
            plainly: false,
            lost: Vec::new(),
        };
        let pieces = writer.top(&now, &afresh)?;
        let mut text = String::new();
        for piece in &pieces {
            text.push_str(&piece.gap);
            text.push_str(&piece.text);
        }
        let tail = source.blocks.last().map_or(0, |b| b.span.0.end);
        let tail = &source.text[tail..];
        text.push_str(
            if tail.is_empty() && source.text.is_empty() && !text.is_empty() {
                "\n"
            } else {
                tail
            },
        );
        let whole = Source::new(&text);
        let count: usize = pieces.iter().map(|p| p.says.len()).sum();
        // As many blocks of the same kinds: each stands by itself, and all that are wrong are known at once.
        let mut aligned = count == whole.blocks.len();
        let mut read = whole.blocks.iter();
        let mut wrong = Vec::new();
        // All pieces in this pass share the same definitions. A retry may change them again.
        let definitions_changed = whole.links != source.links;
        let merged = LazyCell::new(|| whole.links.with(&source.links));
        for (i, piece) in pieces.iter().enumerate() {
            // With another definition a link in a kept block now leads elsewhere, which is meant. One without its
            // definition is no link any more, which is not.
            let alone = (definitions_changed && parse(&piece.text, &source.links) == piece.says)
                .then(|| parse(&piece.text, &merged));
            let says = alone.as_ref().unwrap_or(&piece.says);
            let mut right = true;
            for block in says {
                let there = read.next();
                right &= there == Some(block);
                aligned &= there.is_some_and(|there| {
                    std::mem::discriminant(&there.kind) == std::mem::discriminant(&block.kind)
                });
            }
            if !right {
                wrong.push(i);
            }
        }
        if wrong.is_empty() {
            if read.next().is_none() {
                return Ok(Written {
                    text,
                    lost: writer.lost,
                });
            }
            wrong.push(pieces.len().saturating_sub(1));
        }
        if !aligned {
            // After the first the others are only out of step.
            wrong.truncate(1);
        }
        #[cfg(test)]
        if std::env::var("FT_SHOW").is_ok() {
            println!(
                "wrong at {wrong:?}:\n{text}\n=> {:?}\n",
                whole.blocks.get(wrong[0])
            );
        }
        let mut more = false;
        for &wrong in &wrong {
            let around = wrong.saturating_sub(1)..(wrong + 2).min(now.len());
            // One that only lost its link needs no other.
            let around = if aligned && !afresh.get(wrong).is_none_or(|a| *a) {
                wrong..wrong + 1
            } else {
                around
            };
            more |= afresh[around.clone()].contains(&false);
            afresh[around].fill(true);
        }
        if !more {
            let first = now.get(wrong[0]);
            return Err(Unwritable(first.map_or(String::new(), beginning)));
        }
        links = whole.links;
    }
}

/// The first words of a block, for a message.
fn beginning(block: &Block) -> String {
    let words = |runs: &[Inline]| {
        let mut text = String::new();
        for run in runs {
            match &run.what {
                What::Text(part) | What::Raw(part) => text.push_str(part),
                What::Image { alt, .. } => text.push_str(alt),
                What::Break => text.push(' '),
            }
        }
        text
    };
    let text = match &block.kind {
        Kind::Paragraph(runs) | Kind::Heading(_, runs) => words(runs),
        Kind::Code { text, .. } | Kind::Raw(text) => text.clone(),
        Kind::Quote(blocks) => blocks.first().map_or(String::new(), beginning),
        Kind::List(list) => {
            let first = list.items.iter().find_map(|i| i.blocks.first());
            first.map_or(String::new(), beginning)
        }
        Kind::Table(table) => {
            let cells = table.rows.first().map(|r| r.cells.concat());
            words(&cells.unwrap_or_default())
        }
        Kind::Rule => "---".into(),
    };
    let line = text.trim().lines().next().unwrap_or_default();
    let mut short: String = line.chars().take(20).collect();
    if short.len() < line.len() {
        short.push('…');
    }
    short
}

/// Sets `text` into the lines of an outer block.
fn put(text: &str, prefix: &str, out: &mut String) {
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
            out.push_str(if line.is_empty() {
                prefix.trim_end()
            } else {
                prefix
            });
        }
        out.push_str(line);
    }
}

fn blank_line(prefix: &str) -> String {
    format!("\n{}\n{prefix}", prefix.trim_end())
}

/// Which old block a changed one was, by its place between those that stayed, and whether it is one of these.
fn before<T>(
    old: &[T],
    new: usize,
    pairs: &[(usize, usize)],
    alike: impl Fn(&T, usize) -> bool,
) -> Vec<Option<(usize, bool)>> {
    let mut out = vec![None; new];
    let (mut a, mut b) = (0, 0);
    for &(x, y) in pairs.iter().chain([&(old.len(), new)]) {
        let same_number = x - a == y - b;
        for (i, slot) in out.iter_mut().enumerate().take(y).skip(b) {
            if same_number {
                let at = a + (i - b);
                *slot = alike(&old[at], i).then_some((at, false));
            } else if let Some(at) = (a..x).find(|&at| alike(&old[at], i)) {
                *slot = Some((at, false));
                a = at + 1;
            }
        }
        if x < old.len() && y < new {
            out[y] = Some((x, true));
        }
        (a, b) = (x + 1, y + 1);
    }
    out
}

impl<'a> Writer<'a> {
    fn env(&self) -> Env<'a> {
        static NONE: LazyLock<HashMap<Vec<Inline>, String>> = LazyLock::new(HashMap::new);
        let (links, spelled) = if self.plainly {
            (self.links, &*NONE)
        } else {
            (&self.source.links, &self.source.spelled)
        };
        Env {
            habits: &self.source.habits,
            links,
            spelled,
        }
    }

    fn slice(&self, span: &Span) -> &'a str {
        &self.source.text[span.0.clone()]
    }

    fn gap(&self, a: &Span, b: &Span) -> &'a str {
        &self.source.text[a.0.end..b.0.start.max(a.0.end)]
    }

    fn top(&mut self, now: &[Block], afresh: &[bool]) -> Result<Vec<Piece>, Unwritable> {
        let how = How {
            reuse: true,
            level: 0,
        };
        self.pieces(now, &self.source.blocks, "", how, false, true, afresh)
    }

    #[allow(clippy::too_many_arguments)]
    fn pieces(
        &mut self,
        now: &[Block],
        old: &'a [Block],
        prefix: &str,
        how: How,
        tight: bool,
        top: bool,
        afresh: &[bool],
    ) -> Result<Vec<Piece>, Unwritable> {
        let pairs = matches(old, now);
        let was = before(old, now.len(), &pairs, |old, i| {
            std::mem::discriminant(&old.kind) == std::mem::discriminant(&now[i].kind)
        });
        let mut out: Vec<Piece> = Vec::new();
        for (i, block) in now.iter().enumerate() {
            let hint = was[i].map(|(at, _)| &old[at]);
            let anew = afresh.get(i).copied().unwrap_or(false);
            let mut same = was[i].is_some_and(|(_, same)| same) && how.reuse && !anew;
            let last = i.checked_sub(1).map(|i| &now[i].kind);
            let next_to_it = |i: usize| {
                let (a, b) = (was[i - 1]?.0, was[i]?.0);
                (a + 1 == b).then(|| (&old[a], &old[b]))
            };
            let beside = anew || i > 0 && afresh.get(i - 1).copied().unwrap_or(false);
            let neighbours = if i > 0 && !beside {
                next_to_it(i)
            } else {
                None
            };
            let gap = match (neighbours, last, &block.kind) {
                _ if i == 0 => match (top, old.first()) {
                    (true, Some(first)) => self.source.text[..first.span.0.start].to_owned(),
                    _ => String::new(),
                },
                (Some((a, b)), ..) if how.reuse => self.gap(&a.span, &b.span).to_owned(),
                (_, Some(Kind::Raw(text)), _) if !top && is_alert(text) => format!("\n{prefix}"),
                (_, Some(Kind::List(a)), Kind::List(b)) if one_list(a, b) => format!("\n{prefix}"),
                (_, Some(Kind::Paragraph(_)), Kind::List(list))
                    if tight && list.start.is_none_or(|n| n == 1) =>
                {
                    format!("\n{prefix}")
                }
                _ => blank_line(prefix),
            };
            // Two lists of one kind in a row are one list unless their marks differ.
            let mut avoid = None;
            if let (Some(Kind::List(a)), Kind::List(b)) = (last, &block.kind) {
                if a.start.is_some() == b.start.is_some() && !one_list(a, b) {
                    avoid = out.last().and_then(|p| list_sign(&p.text));
                    if same && list_sign(self.slice(&hint.unwrap().span)) == avoid {
                        same = false;
                    } else if same {
                        avoid = None;
                    }
                }
            }
            if same {
                let text = self.slice(&hint.unwrap().span).to_owned();
                out.push(Piece {
                    gap,
                    text,
                    says: vec![block.clone()],
                });
                continue;
            }
            let mut ways = vec![how];
            if top {
                ways = vec![
                    How {
                        reuse: !anew,
                        level: 0,
                    },
                    How {
                        reuse: false,
                        level: 0,
                    },
                    How {
                        reuse: false,
                        level: 2,
                    },
                ];
            }
            if top {
                if anew {
                    // The first two are one then.
                    ways.remove(0);
                }
                self.plainly = anew;
            }
            let mut done = None;
            for way in ways {
                let kept = self.lost.len();
                let (text, says) = self.block(block, hint, prefix, way, avoid)?;
                // Source is what it is; the look at the whole file finds one that runs on into what follows.
                let right = !top
                    || matches!(block.kind, Kind::Raw(_))
                    || parse(&text, self.env().links) == says;
                if right {
                    done = Some(Piece { gap, text, says });
                    break;
                }
                self.lost.truncate(kept);
            }
            out.push(done.ok_or_else(|| Unwritable(beginning(block)))?);
        }
        Ok(out)
    }

    /// The text of the blocks inside another, and what they say.
    fn inner(
        &mut self,
        now: &[Block],
        old: &'a [Block],
        prefix: &str,
        how: How,
        tight: bool,
    ) -> Result<(String, Vec<Block>), Unwritable> {
        let mut text = String::new();
        let mut says = Vec::new();
        for piece in self.pieces(now, old, prefix, how, tight, false, &[])? {
            text.push_str(&piece.gap);
            text.push_str(&piece.text);
            says.extend(piece.says);
        }
        Ok((text, says))
    }

    fn words(
        &mut self,
        runs: &[Inline],
        place: Place,
        how: How,
    ) -> Result<(String, Vec<Inline>), Unwritable> {
        let start = || beginning(&Block::new(Kind::Paragraph(runs.to_vec())));
        let done = spell(runs, place, self.env(), how.level).ok_or_else(|| Unwritable(start()))?;
        if done.lost {
            self.lost.push(start());
        }
        Ok((done.text, done.says))
    }

    fn block(
        &mut self,
        block: &Block,
        old: Option<&'a Block>,
        prefix: &str,
        how: How,
        avoid: Option<char>,
    ) -> Result<(String, Vec<Block>), Unwritable> {
        let mut out = String::new();
        let was = old.map_or("", |old| self.slice(&old.span));
        let says = match &block.kind {
            Kind::Paragraph(runs) => {
                let (text, says) = self.words(runs, Place::Paragraph, how)?;
                put(&text, prefix, &mut out);
                Kind::Paragraph(says)
            }
            Kind::Heading(level, runs) => {
                let (text, says) = self.words(runs, Place::Heading, how)?;
                let under = was.lines().last().unwrap_or_default().trim();
                let under = under.trim_start_matches(['>', ' ']);
                let sign = if *level == 1 { '=' } else { '-' };
                let same_level =
                    matches!(old, Some(Block { kind: Kind::Heading(l, _), .. }) if l == level);
                if same_level
                    && *level < 3
                    && was.contains('\n')
                    && !under.is_empty()
                    && under.chars().all(|c| c == sign)
                    && !text.is_empty()
                {
                    put(&format!("{text}\n{under}"), prefix, &mut out);
                } else {
                    out.push_str(&"#".repeat(usize::from(*level)));
                    if !text.is_empty() {
                        out.push(' ');
                        out.push_str(&text);
                    }
                }
                Kind::Heading(*level, says)
            }
            Kind::Code { info, text } => {
                let first = was.trim_start().chars().next();
                let fenced = matches!(first, Some('`' | '~')) && {
                    let sign = first.unwrap_or('`');
                    was.trim_start().chars().take_while(|c| *c == sign).count() > 2
                };
                let edge = |line: Option<&str>| line.is_some_and(|l| !l.trim().is_empty());
                if how.reuse
                    && old.is_some()
                    && !fenced
                    && info.is_empty()
                    && edge(text.split('\n').next())
                    && edge(text.split('\n').next_back())
                {
                    let lines: Vec<_> = text
                        .split('\n')
                        .map(|l| {
                            if l.is_empty() {
                                String::new()
                            } else {
                                format!("    {l}")
                            }
                        })
                        .collect();
                    put(&lines.join("\n"), prefix, &mut out);
                } else {
                    let mut sign = if fenced { first.unwrap_or('`') } else { '`' };
                    if info.contains('`') {
                        sign = '~';
                    }
                    let length = |text: &str| text.chars().take_while(|c| *c == sign).count();
                    let inside = text.lines().map(|l| length(l.trim_start())).max();
                    let own = if fenced { length(was.trim_start()) } else { 3 };
                    let fence = sign
                        .to_string()
                        .repeat(own.max(3).max(inside.unwrap_or(0) + 1));
                    // Or it would be a longer fence.
                    let space = if info.starts_with(sign) { " " } else { "" };
                    let whole = if text.is_empty() {
                        format!("{fence}{space}{info}\n{fence}")
                    } else {
                        format!("{fence}{space}{info}\n{text}\n{fence}")
                    };
                    put(&whole, prefix, &mut out);
                }
                block.kind.clone()
            }
            Kind::Quote(blocks) => {
                let old: &[Block] = match old.map(|o| &o.kind) {
                    Some(Kind::Quote(old)) => old,
                    _ => &[],
                };
                let inside = format!("{prefix}> ");
                let (text, says) = self.inner(blocks, old, &inside, how, false)?;
                out.push_str(if text.is_empty() { ">" } else { "> " });
                out.push_str(&text);
                Kind::Quote(says)
            }
            Kind::List(list) => {
                let (text, says) = self.list(list, old, prefix, how, avoid)?;
                out.push_str(&text);
                Kind::List(says)
            }
            Kind::Table(table) => {
                let (text, says) = self.table(table, old, prefix, how)?;
                out.push_str(&text);
                Kind::Table(says)
            }
            Kind::Rule => {
                // `- ---` is a rule, not a rule in a list.
                let list = prefix.ends_with(' ') && !prefix.ends_with("> ");
                // Neither is one that begins a file and has another after it.
                out.push_str(
                    if self.plainly || list && self.source.habits.bullet != '*' {
                        "***"
                    } else {
                        "---"
                    },
                );
                Kind::Rule
            }
            Kind::Raw(text) => {
                put(text, prefix, &mut out);
                let says = if is_alert(text) {
                    vec![block.clone()]
                } else {
                    parse(text, self.env().links)
                };
                return Ok((out, says));
            }
        };
        Ok((out, vec![Block::new(says)]))
    }

    fn list(
        &mut self,
        list: &List,
        old: Option<&'a Block>,
        prefix: &str,
        how: How,
        avoid: Option<char>,
    ) -> Result<(String, List), Unwritable> {
        let was = match old.map(|o| &o.kind) {
            Some(Kind::List(was)) if was.start.is_some() == list.start.is_some() => Some(was),
            _ => None,
        };
        let old_items: &[Item] = was.map_or(&[], |w| &w.items);
        let numbered = list.start.is_some();
        let old_sign = old_items
            .first()
            .and_then(|item| self.slice(&item.mark).chars().next_back());
        let mut sign = old_sign.unwrap_or(if numbered {
            '.'
        } else {
            self.source.habits.bullet
        });
        if avoid == Some(sign) {
            sign = match sign {
                '.' => ')',
                ')' => '.',
                '-' => '*',
                _ => '-',
            };
        }
        let own = old_sign == Some(sign);
        let number = |item: &Item| {
            let mark = self.slice(&item.mark);
            mark[..mark.len() - 1].parse::<u64>().ok()
        };
        // `1.` for every item is a habit too.
        let step = match old_items {
            [a, b, ..] if numbered && number(a) == number(b) => 0,
            _ => 1,
        };
        let open = old_items
            .windows(2)
            .any(|two| self.gap(&two[0].span, &two[1].span).matches('\n').count() > 1);

        let pairs = matches(old_items, &list.items);
        let hints = before(old_items, list.items.len(), &pairs, |_, _| true);
        // Items that are where they were keep their numbers, whatever these are.
        let begins_as_it_did = was.is_some_and(|w| w.start == list.start);
        let mut last = None;
        // A longer number is no mark. The first alone counts, so the others may be the same.
        let next = |n: u64| if n + step > 999_999_999 { n } else { n + step };
        let mut out = String::new();
        let mut says = Vec::new();
        for (i, item) in list.items.iter().enumerate() {
            let hint = hints[i].map(|(at, same)| (&old_items[at], same));
            if i > 0 {
                let kept = match (hints[i - 1], hints[i]) {
                    (Some((a, _)), Some((b, _))) if a + 1 == b => {
                        Some((&old_items[a], &old_items[b]))
                    }
                    _ => None,
                };
                match kept {
                    Some((a, b)) if how.reuse && own => out.push_str(self.gap(&a.span, &b.span)),
                    _ if open => out.push_str(&blank_line(prefix)),
                    _ => {
                        out.push('\n');
                        out.push_str(prefix);
                    }
                }
            }
            let stays = hints[i].filter(|(at, _)| *at == i && begins_as_it_did && own);
            let mark = match (list.start, stays) {
                (Some(_), Some((at, _))) => self.slice(&old_items[at].mark).to_owned(),
                (Some(start), None) => {
                    format!("{}{sign}", last.map_or(start, next))
                }
                (None, _) => sign.to_string(),
            };
            last = mark[..mark.len() - 1].parse().ok();
            let same_width = |old: &Item| old.mark.0.len() == mark.len();
            if let Some((old, true)) = hint {
                if how.reuse && own && same_width(old) {
                    let (from, to) = (old.span.0.start, old.span.0.end);
                    out.push_str(&self.source.text[from..old.mark.0.start]);
                    out.push_str(&mark);
                    out.push_str(&self.source.text[old.mark.0.end..to]);
                    says.push(item.clone());
                    continue;
                }
            }
            let hint = hint.map(|(old, _)| old);
            let lead = hint.map_or("", |old| {
                &self.source.text[old.span.0.start..old.mark.0.start]
            });
            let lead = if how.reuse && lead.trim_matches(' ').is_empty() {
                lead
            } else {
                ""
            };
            let pad = hint.map_or(1, |old| {
                let used = lead.len() + old.mark.0.len();
                match old.indent.0.end.saturating_sub(used) {
                    pad @ 1..=4 => pad,
                    _ => 1,
                }
            });
            let indent = lead.len() + mark.len() + pad;
            let as_was = hint.is_some_and(|old| old.indent.0.end == indent);
            let how = How {
                reuse: how.reuse && as_was,
                ..how
            };
            let old_blocks: &[Block] = hint.map_or(&[], |old| &old.blocks);
            let tight = match old_blocks {
                [a, b, ..] => self.gap(&a.span, &b.span).matches('\n').count() < 2,
                _ => true,
            };
            let inside = format!("{prefix}{}", " ".repeat(indent));
            let (text, blocks) = self.inner(&item.blocks, old_blocks, &inside, how, tight)?;
            let mut line = format!("{lead}{mark}{}", " ".repeat(pad));
            match item.checked {
                Some(true) => line.push_str("[x] "),
                Some(false) => line.push_str("[ ] "),
                None => {}
            }
            line.push_str(&text);
            out.push_str(line.trim_end_matches(' '));
            says.push(Item {
                blocks,
                ..item.clone()
            });
        }
        let says = List {
            start: list.start,
            items: says,
        };
        Ok((out, says))
    }

    fn table(
        &mut self,
        table: &Table,
        old: Option<&'a Block>,
        prefix: &str,
        how: How,
    ) -> Result<(String, Table), Unwritable> {
        let wide = table.align.len();
        let was = match old.map(|o| &o.kind) {
            Some(Kind::Table(was)) if was.align.len() == wide && how.reuse => Some(was),
            _ => None,
        };
        let old_rows: &[Row] = was.map_or(&[], |w| &w.rows);
        // The line under the header, which says how the columns stand.
        let rule = old_rows.first().map(|header| {
            let from = header.span.0.end + 1;
            let rest = &self.source.text[from..];
            rest.split('\n').next().unwrap_or_default()
        });
        let widths = rule.map_or(Vec::new(), widths);
        let bare = old_rows
            .first()
            .is_some_and(|r| !self.slice(&r.span).starts_with('|'));

        let pairs = matches(old_rows, &table.rows);
        let hints = before(old_rows, table.rows.len(), &pairs, |_, _| true);
        let mut out = String::new();
        let mut says = Vec::new();
        for (i, row) in table.rows.iter().enumerate() {
            if i > 0 {
                out.push('\n');
                out.push_str(prefix);
            }
            // The header has the spelling of a header only in its own place.
            let kept = hints[i].filter(|(old, same)| *same && (i == 0) == (*old == 0));
            if let Some((old, _)) = kept {
                out.push_str(self.slice(&old_rows[old].span));
                says.push(row.clone());
            } else {
                let mut cells = Vec::new();
                let mut line = String::new();
                for (n, cell) in row.cells.iter().enumerate() {
                    let (mut text, cell) = self.words(cell, Place::Cell, how)?;
                    cells.push(cell);
                    let room = widths.get(n).copied().unwrap_or(0);
                    let room = room.saturating_sub(2 + width(&text));
                    match table.align[n] {
                        Align::Right => text.insert_str(0, &" ".repeat(room)),
                        Align::Center => {
                            text.insert_str(0, &" ".repeat(room / 2));
                            text.push_str(&" ".repeat(room - room / 2));
                        }
                        _ => text.push_str(&" ".repeat(room)),
                    }
                    line.push_str("| ");
                    line.push_str(&text);
                    line.push(' ');
                }
                line.push('|');
                // Without outer bars a line must still have one.
                let line = if bare && wide > 1 && !row.cells[0].is_empty() {
                    line[2..line.len() - 1].trim_end()
                } else {
                    &line
                };
                out.push_str(line);
                says.push(Row {
                    cells,
                    span: Span::default(),
                });
            }
            if i == 0 {
                out.push('\n');
                match (was, rule) {
                    (Some(was), Some(rule)) if was.align == table.align => out.push_str(rule),
                    _ => {
                        out.push_str(prefix);
                        for align in &table.align {
                            out.push_str(match align {
                                Align::None => "| --- ",
                                Align::Left => "| :-- ",
                                Align::Center => "| :-: ",
                                Align::Right => "| --: ",
                            });
                        }
                        out.push('|');
                    }
                }
            }
        }
        let says = Table {
            align: table.align.clone(),
            rows: says,
        };
        Ok((out, says))
    }
}

/// `[!NOTE]`, the first line of a quote that is a note.
fn is_alert(text: &str) -> bool {
    text.starts_with("[!") && text.ends_with(']') && !text.contains('\n')
}

/// Tasks beside plain items: one list in the file, two on the screen.
fn one_list(a: &List, b: &List) -> bool {
    let tasks = |l: &List| l.items.first().is_some_and(|i| i.checked.is_some());
    a.start.is_none() && b.start.is_none() && tasks(a) != tasks(b)
}

/// The bullet of a written list, or what stands after its number.
fn list_sign(text: &str) -> Option<char> {
    let text = text.trim_start();
    text.trim_start_matches(|c: char| c.is_ascii_digit())
        .chars()
        .next()
}

/// The width of each cell between its bars.
fn widths(rule: &str) -> Vec<usize> {
    let rule = rule.trim_start_matches(['>', ' ']).trim_end();
    let rule = rule.strip_prefix('|').unwrap_or(rule);
    let rule = rule.strip_suffix('|').unwrap_or(rule);
    rule.split('|').map(str::len).collect()
}

/// Columns of a fixed-width font.
fn width(text: &str) -> usize {
    text.chars()
        .map(|c| if (c as u32) < 0x1100 { 1 } else { 2 })
        .sum()
}
