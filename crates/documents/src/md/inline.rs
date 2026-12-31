//! Words with marks to Markdown. What is written is read again before it counts, so a spelling that would say something
//! else is not used: first the plain one, then with the usual characters escaped, then with all of them.

use std::collections::HashMap;

use super::ast::*;
use super::parse::{bare_runs, parse, Habits, Links};

/// What the words are written in.
#[derive(Clone, Copy)]
pub struct Env<'a> {
    pub habits: &'a Habits,
    pub links: &'a Links,
    /// Links and pictures the file writes in a way of its own.
    pub spelled: &'a HashMap<Vec<Inline>, String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Paragraph,
    /// A heading or a cell is one line.
    Heading,
    Cell,
}

pub struct Spelled {
    pub text: String,
    /// What it says when it is read again.
    pub says: Vec<Inline>,
    /// A mark had to go: Markdown cannot write it there.
    pub lost: bool,
}

/// How much is escaped: as little as can be, the usual characters, everything.
pub const LEVELS: std::ops::RangeInclusive<u8> = 0..=2;

pub fn spell(runs: &[Inline], place: Place, env: Env, from: u8) -> Option<Spelled> {
    if runs.is_empty() {
        return Some(Spelled {
            text: String::new(),
            says: Vec::new(),
            lost: false,
        });
    }
    let habits = env.habits;
    let other = |c: char| if c == '*' { '_' } else { '*' };
    let mut ways = vec![habits.clone(); 4];
    ways[1].italic = other(habits.italic);
    ways[2].bold = other(habits.bold);
    ways[3].italic = other(habits.italic);
    ways[3].bold = other(habits.bold);
    let try_ways = |runs: &[Inline], lost: bool| {
        let (pieces, gone) = fit(pieces(runs));
        let wanted = tidy(back(&pieces), place);
        for level in from..=*LEVELS.end() {
            for way in &ways {
                let text = render(&pieces, level, way, place, env);
                let says = read(&text, place, env);
                if says.as_ref() == Some(&wanted) {
                    return Some(Spelled {
                        text,
                        says: wanted,
                        lost: lost || gone,
                    });
                }
            }
        }
        None
    };
    // A line that ends where it cannot, as after a tag that stands alone, is a space.
    let joined = || {
        let mut runs = runs.to_vec();
        for run in &mut runs {
            if let What::Text(text) = &mut run.what {
                *text = text.replace('\n', " ");
            }
        }
        try_ways(&runs, false)
    };
    try_ways(runs, false).or_else(joined).or_else(|| {
        let mut plain = runs.to_vec();
        for run in &mut plain {
            run.marks.italic = false;
            run.marks.strike = false;
        }
        try_ways(&plain, true).or_else(|| {
            for run in &mut plain {
                run.marks.bold = false;
            }
            try_ways(&plain, true)
        })
    })
}

fn tidy(runs: Vec<Inline>, place: Place) -> Vec<Inline> {
    match place {
        Place::Paragraph => lines(runs),
        _ => one_line(runs),
    }
}

/// What `text` says in its place, if it is still one thing there.
fn read(text: &str, place: Place, env: Env) -> Option<Vec<Inline>> {
    let whole = match place {
        Place::Paragraph => text.to_owned(),
        Place::Heading => format!("# {text}"),
        Place::Cell => format!("| {text} |\n| --- |"),
    };
    let mut blocks = parse(&whole, env.links);
    let block = blocks.pop().filter(|_| blocks.is_empty())?;
    match block.kind {
        Kind::Paragraph(runs) if place == Place::Paragraph => Some(runs),
        Kind::Heading(1, runs) if place == Place::Heading => Some(runs),
        Kind::Table(mut table) if place == Place::Cell => {
            let mut row = table.rows.pop().filter(|_| table.rows.is_empty())?;
            row.cells.pop().filter(|_| row.cells.is_empty())
        }
        _ => None,
    }
}

#[derive(Clone, Debug)]
enum Unit {
    Text(String),
    Code(String),
    Break,
    /// A tag, a formula or a picture.
    Fixed(What),
    Link(Link, Vec<Inline>),
}

#[derive(Clone, Debug)]
struct Piece {
    unit: Unit,
    /// Italic, strike, bold.
    on: [bool; 3],
}

fn on(marks: &Marks) -> [bool; 3] {
    [marks.italic, marks.strike, marks.bold]
}

fn set(marks: &mut Marks, on: [bool; 3]) {
    [marks.italic, marks.strike, marks.bold] = on;
}

fn pieces(runs: &[Inline]) -> Vec<Piece> {
    let mut out = Vec::new();
    for group in runs.chunk_by(|a, b| a.marks.link.is_some() && a.marks.link == b.marks.link) {
        if let Some(link) = &group[0].marks.link {
            let mut all = [true; 3];
            for run in group {
                let own = on(&run.marks);
                all = [0, 1, 2].map(|i| all[i] && own[i]);
            }
            let mut inner = group.to_vec();
            for run in &mut inner {
                let own = on(&run.marks);
                set(&mut run.marks, [0, 1, 2].map(|i| own[i] && !all[i]));
                run.marks.link = None;
            }
            out.push(Piece {
                unit: Unit::Link(link.clone(), inner),
                on: all,
            });
            continue;
        }
        let run = &group[0];
        out.push(Piece {
            unit: match &run.what {
                What::Text(text) if run.marks.code => Unit::Code(text.clone()),
                What::Text(text) => Unit::Text(text.clone()),
                What::Break => Unit::Break,
                other => Unit::Fixed(other.clone()),
            },
            on: on(&run.marks),
        });
    }
    // A line that ends inside bold text is bold too.
    for i in 1..out.len().saturating_sub(1) {
        if matches!(out[i].unit, Unit::Break) {
            out[i].on = [0, 1, 2].map(|m| out[i - 1].on[m] && out[i + 1].on[m]);
        }
    }
    out
}

fn back(pieces: &[Piece]) -> Vec<Inline> {
    let mut out = Vec::new();
    for piece in pieces {
        let mut marks = Marks::default();
        set(&mut marks, piece.on);
        let what = match &piece.unit {
            Unit::Text(text) => What::Text(text.clone()),
            Unit::Code(text) => {
                marks.code = true;
                What::Text(text.clone())
            }
            Unit::Break => What::Break,
            Unit::Fixed(what) => what.clone(),
            Unit::Link(link, inner) => {
                for run in inner {
                    let mut run = run.clone();
                    let own = on(&run.marks);
                    set(&mut run.marks, [0, 1, 2].map(|i| own[i] || piece.on[i]));
                    run.marks.link = Some(link.clone());
                    out.push(run);
                }
                continue;
            }
        };
        out.push(Inline { what, marks });
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Punctuation,
    Letter,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() {
        Class::Letter
    } else {
        Class::Punctuation
    }
}

/// The class of the character a piece shows at one of its ends.
fn edge(piece: Option<&Piece>, start: bool) -> Class {
    match piece.map(|p| &p.unit) {
        None | Some(Unit::Break) => Class::Space,
        Some(Unit::Text(text)) => {
            let c = if start {
                text.chars().next()
            } else {
                text.chars().next_back()
            };
            c.map_or(Class::Space, class)
        }
        Some(_) => Class::Punctuation,
    }
}

/// `**“word”**s` is not bold in Markdown: a mark cannot begin or end between punctuation and a letter. There the mark
/// moves in by the punctuation, which looks the same. Spaces at its ends have none either.
fn fit(mut pieces: Vec<Piece>) -> (Vec<Piece>, bool) {
    let mut lost = false;
    for mark in 0..3 {
        let mut i = 0;
        while i < pieces.len() {
            if !pieces[i].on[mark] {
                i += 1;
                continue;
            }
            // Its start.
            let before = edge(i.checked_sub(1).map(|i| &pieces[i]), false);
            if !can_stand(before, edge(Some(&pieces[i]), true)) {
                lost |= give_way(&mut pieces, i, mark, true);
                continue;
            }
            // Its end.
            let mut end = i;
            while pieces.get(end + 1).is_some_and(|p| p.on[mark]) {
                end += 1;
            }
            let after = edge(pieces.get(end + 1), true);
            if !can_stand(after, edge(Some(&pieces[end]), false)) {
                lost |= give_way(&mut pieces, end, mark, false);
                continue;
            }
            i = end + 1;
        }
    }
    (pieces, lost)
}

fn can_stand(outside: Class, inside: Class) -> bool {
    match inside {
        Class::Space => false,
        Class::Punctuation => outside != Class::Letter,
        Class::Letter => true,
    }
}

/// Takes a mark off the outermost character at one end of a piece, or off all the spaces there; whether more than punctuation lost it.
fn give_way(pieces: &mut Vec<Piece>, i: usize, mark: usize, start: bool) -> bool {
    let mut without = pieces[i].clone();
    without.on[mark] = false;
    match &mut pieces[i].unit {
        Unit::Text(text) => {
            // No mark can stand beside any of the spaces: one after another each would become a piece.
            let cut = if start {
                match text.len() - text.trim_start().len() {
                    0 => text.chars().next().map_or(0, char::len_utf8),
                    spaces => spaces,
                }
            } else {
                match text.trim_end().len() {
                    all if all == text.len() => {
                        text.char_indices().next_back().map_or(0, |(at, _)| at)
                    }
                    words => words,
                }
            };
            let rest = text.split_off(cut);
            let mut first = std::mem::replace(text, rest);
            first.shrink_to_fit();
            // `text` is now what comes second.
            let (inner, outer) = if start {
                (std::mem::take(text), first)
            } else {
                (first, std::mem::take(text))
            };
            *text = inner;
            let empty = text.is_empty();
            without.unit = Unit::Text(outer);
            if empty {
                pieces[i] = without;
                return false;
            }
            pieces.insert(if start { i } else { i + 1 }, without);
            false
        }
        Unit::Link(_, inner) => {
            for run in inner {
                let mut own = on(&run.marks);
                own[mark] = true;
                set(&mut run.marks, own);
            }
            pieces[i].on[mark] = false;
            false
        }
        Unit::Break => {
            pieces[i].on[mark] = false;
            false
        }
        _ => {
            pieces[i].on[mark] = false;
            true
        }
    }
}

fn render(pieces: &[Piece], level: u8, habits: &Habits, place: Place, env: Env) -> String {
    let mut out = String::new();
    // Marks that are open, outermost first, with what closes them.
    let mut open: Vec<(usize, String)> = Vec::new();
    let lasts = |mark: usize, from: usize| {
        let more = pieces[from..].iter().take_while(|p| p.on[mark]);
        more.count()
    };
    for (i, piece) in pieces.iter().enumerate() {
        if let Some(first) = open.iter().position(|(mark, _)| !piece.on[*mark]) {
            for (_, closing) in open.drain(first..).rev() {
                out.push_str(&closing);
            }
        }
        let mut new: Vec<usize> = (0..3)
            .filter(|m| piece.on[*m] && !open.iter().any(|(mark, _)| mark == m))
            .collect();
        new.sort_by_key(|m| std::cmp::Reverse(lasts(*m, i)));
        for mark in new {
            let end = i + lasts(mark, i);
            // `_` does nothing inside a word.
            let inside = edge(i.checked_sub(1).map(|i| &pieces[i]), false) == Class::Letter
                || edge(pieces.get(end), true) == Class::Letter;
            let sign = |wanted: char| if inside { '*' } else { wanted };
            let delimiter = match mark {
                0 => sign(habits.italic).to_string(),
                1 if habits.one_tilde => "~".into(),
                1 => "~~".into(),
                _ => sign(habits.bold).to_string().repeat(2),
            };
            out.push_str(&delimiter);
            open.push((mark, delimiter));
        }
        match &piece.unit {
            Unit::Text(text) => {
                let next = pieces.get(i + 1);
                let last = next.is_none() && open.is_empty();
                escape(text, level, place, last, &mut out);
            }
            Unit::Code(text) => out.push_str(&code(text, place)),
            Unit::Break => out.push_str(if habits.backslash { "\\\n" } else { "  \n" }),
            Unit::Fixed(what) => {
                let run = Inline {
                    what: what.clone(),
                    marks: Marks::default(),
                };
                let text = match (env.spelled.get(std::slice::from_ref(&run)), what) {
                    (Some(text), _) => text.clone(),
                    (None, What::Image { src, alt, title }) => {
                        let mut text = String::from("![");
                        escape(alt, level.max(1), place, false, &mut text);
                        text + "]" + &target(src, title)
                    }
                    (None, What::Raw(text)) => text.clone(),
                    _ => String::new(),
                };
                out.push_str(&in_cell(&text, place));
            }
            Unit::Link(link, inner) => out.push_str(&in_cell(
                &written_link(link, inner, level, habits, env),
                place,
            )),
        }
    }
    for (_, closing) in open.into_iter().rev() {
        out.push_str(&closing);
    }
    out
}

fn written_link(link: &Link, inner: &[Inline], level: u8, habits: &Habits, env: Env) -> String {
    let mut runs = inner.to_vec();
    for run in &mut runs {
        run.marks.link = Some(link.clone());
    }
    if let Some(text) = env.spelled.get(&bare_runs(&runs, &Marks::default())) {
        return text.clone();
    }
    if let [Inline {
        what: What::Text(text),
        marks,
    }] = inner
    {
        let scheme = ["https://", "http://", "mailto:"];
        let bare = *text == link.href && *marks == Marks::default() && link.title.is_empty();
        if bare
            && scheme.iter().any(|s| text.starts_with(s))
            && !text.contains(|c: char| c.is_whitespace() || c == '<' || c == '>')
        {
            return format!("<{text}>");
        }
    }
    // Inside the brackets there is no line start, and `]` would end them.
    let (inner, _) = fit(pieces(inner));
    let text = render(&inner, level, habits, Place::Heading, env);
    let mut shown = String::new();
    let mut deep = 0;
    let balanced = text.chars().all(|c| {
        deep += i32::from(c == '[') - i32::from(c == ']');
        deep >= 0
    }) && deep == 0;
    // The number of a footnote is one in a link too.
    if balanced && !text.contains("[^") || level > 1 {
        shown = text;
    } else {
        let mut escaped = false;
        for c in text.chars() {
            if !escaped && matches!(c, '[' | ']') {
                shown.push('\\');
            }
            escaped = c == '\\' && !escaped;
            shown.push(c);
        }
    }
    // One at the end would take the bracket.
    let before = shown.trim_end_matches('\\').len();
    if (shown.len() - before) % 2 == 1 {
        shown.push('\\');
    }
    format!("[{shown}]{}", target(&link.href, &link.title))
}

fn target(href: &str, title: &str) -> String {
    let mut deep = 0;
    let balanced = href.chars().all(|c| {
        deep += i32::from(c == '(') - i32::from(c == ')');
        deep >= 0
    }) && deep == 0;
    let plain = balanced
        && !href.is_empty()
        && !href.starts_with('<')
        && !href.contains(|c: char| c.is_whitespace() || c.is_control());
    let mut out = String::from("(");
    let special = |c: char| {
        if plain {
            c == '\\'
        } else {
            matches!(c, '<' | '>' | '\\')
        }
    };
    if !plain {
        out.push('<');
    }
    escaped(href, special, &mut out);
    if !plain {
        out.push('>');
    }
    if !title.is_empty() {
        out.push_str(" \"");
        escaped(title, |c| matches!(c, '"' | '\\'), &mut out);
        out.push('"');
    }
    out.push(')');
    out
}

fn escaped(text: &str, special: impl Fn(char) -> bool, out: &mut String) {
    for (at, c) in text.char_indices() {
        if special(c) || (c == '&' && entity(&text[at..])) {
            out.push('\\');
        }
        out.push(c);
    }
}

fn code(text: &str, place: Place) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    // The shortest fence that is not in the text.
    let runs: Vec<usize> = text.split(|c| c != '`').map(str::len).collect();
    let fence = "`".repeat((1..=longest + 1).find(|n| !runs.contains(n)).unwrap_or(1));
    let spaced = text.starts_with(' ') && text.ends_with(' ') && !text.trim().is_empty();
    let pad = if text.starts_with('`') || text.ends_with('`') || spaced {
        " "
    } else {
        ""
    };
    let text = in_cell(text, place);
    format!("{fence}{pad}{text}{pad}{fence}")
}

/// In a table every `|` ends a cell, wherever it stands.
fn in_cell(text: &str, place: Place) -> String {
    if place != Place::Cell || !text.contains('|') {
        return text.into();
    }
    let mut out = String::new();
    let mut before = ' ';
    for c in text.chars() {
        if c == '|' && before != '\\' {
            out.push('\\');
        }
        out.push(c);
        before = c;
    }
    out
}

fn entity(rest: &str) -> bool {
    let name = rest[1..].split(|c: char| !c.is_ascii_alphanumeric() && c != '#');
    let name = name.map(str::len).next().unwrap_or(0);
    name > 0 && rest[1 + name..].starts_with(';')
}

fn escape(text: &str, level: u8, place: Place, last: bool, out: &mut String) {
    let mut line = out.is_empty() || out.ends_with('\n');
    let mut chars = text.char_indices().peekable();
    // Still in the number a line begins with.
    let mut number = false;
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map(|(_, c)| *c);
        let before = text[..at].chars().next_back();
        let spaced = |c: Option<char>| c.is_none_or(char::is_whitespace);
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let special = match c {
            '\\' => match next {
                Some(next) => next.is_ascii_punctuation() || next == '\n',
                // Unless more comes after it in another piece, it stands at the end.
                None => !last || place == Place::Cell,
            },
            '|' if place == Place::Cell => true,
            _ if level == 0 || !c.is_ascii_punctuation() => false,
            _ if level > 1 => true,
            '`' | '[' | '$' => true,
            '*' | '~' => !(spaced(before) && spaced(next)),
            '_' => !(spaced(before) && spaced(next) || word(before) && word(next)),
            '<' => next.is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?')),
            '&' => entity(&text[at..]),
            '#' | '>' | '+' | '-' | '=' | '|' | ':' => line,
            '.' | ')' => number,
            _ => false,
        };
        if special {
            out.push('\\');
        }
        out.push(c);
        number = c.is_ascii_digit() && (line || number);
        line = c == '\n';
    }
}
