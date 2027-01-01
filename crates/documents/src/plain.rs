//! Blocks as plain text: what they say, with the marks of lists and none of the rest.
use lang::{tr, trf};

use crate::blocks::flat;
use crate::md::{Block, Inline, Kind, List, What};

pub fn make(blocks: &[Block]) -> String {
    let mut out = String::new();
    write(blocks, "", &mut out);
    // Only the empty lines at the end go: a line of code or of a table may end with spaces and tabs.
    let text = out.trim_end_matches('\n');
    if text.trim().is_empty() {
        String::new()
    } else {
        format!("{text}\n")
    }
}

/// Every line that is not empty begins with `before`.
fn write(blocks: &[Block], before: &str, out: &mut String) {
    for block in blocks {
        let mut lines = |text: &str| {
            for line in text.split('\n') {
                if !line.is_empty() {
                    *out += before;
                    *out += line;
                }
                out.push('\n');
            }
        };
        match &block.kind {
            Kind::Paragraph(runs) | Kind::Heading(_, runs) => lines(&words(runs)),
            Kind::Code { text, .. } => lines(text.trim_end_matches('\n')),
            Kind::Raw(text) => lines(text),
            Kind::Rule => lines("————————"),
            Kind::Table(table) => {
                for row in &table.rows {
                    let cells = row.cells.iter().map(|c| words(c).replace('\n', " "));
                    lines(&cells.collect::<Vec<_>>().join("\t"));
                }
            }
            Kind::Quote(blocks) => write(blocks, &format!("{before}    "), out),
            Kind::List(all) => list(all, before, out),
        }
        // Between two of them; the lines of a list stand together.
        if before.is_empty() {
            out.push('\n');
        }
    }
}

fn list(list: &List, before: &str, out: &mut String) {
    for (n, item) in list.items.iter().enumerate() {
        let number = list.start.map(|start| start.saturating_add(n as u64));
        let number = number.map_or(String::new(), |n| format!("{n}. "));
        let mark = match item.checked {
            Some(true) => number + "[x] ",
            Some(false) => number + "[ ] ",
            None if number.is_empty() => "- ".into(),
            None => number,
        };
        let mut own = String::new();
        let inner = format!("{before}{}", " ".repeat(mark.len()));
        write(&item.blocks, &inner, &mut own);
        *out += before;
        *out += &mark;
        // Without it, the first line is an empty one: of code, or because the item has nothing.
        *out += match own.strip_prefix(&*inner) {
            Some(own) => own,
            None if own.is_empty() => "\n",
            None => &own,
        };
    }
}

pub fn words(runs: &[Inline]) -> String {
    let runs = flat(runs);
    let mut out = String::new();
    for (i, run) in runs.iter().enumerate() {
        match &run.what {
            What::Text(text) => out += text,
            What::Break => out.push('\n'),
            What::Raw(text) if text == "<br>" => out.push('\n'),
            What::Raw(text) => out += text,
            What::Image { alt, .. } if alt.is_empty() => out += tr!("[图片]", "[Image]"),
            What::Image { alt, .. } => out += &format!("[{alt}]"),
        }
        // The address comes once, after all the words that lead there.
        let Some(link) = &run.marks.link else {
            continue;
        };
        let on = runs.get(i + 1).and_then(|r| r.marks.link.as_ref());
        if on == Some(link) {
            continue;
        }
        let same = |r: &&Inline| r.marks.link.as_ref() == Some(link);
        let mut said: Vec<&str> = runs[..=i]
            .iter()
            .rev()
            .take_while(same)
            .filter_map(|r| match &r.what {
                What::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        said.reverse();
        let said = said.concat();
        let bare = link.href.trim_start_matches("mailto:");
        if said != link.href && said != bare && !link.href.starts_with('#') {
            out += &trf!("（{}）", " ({})", link.href);
        }
    }
    out
}
