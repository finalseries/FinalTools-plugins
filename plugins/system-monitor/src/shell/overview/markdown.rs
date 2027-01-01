//! The configuration as Markdown: for a person to read, and for a program that is asked about this computer.
use gpui::SharedString;

use super::model::{Body, Row, Section, Sheet};
use super::sheets::Readings;
use crate::words;

/// What would be taken for a mark of Markdown, or for a tag.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut all = text.chars().peekable();
    while let Some(c) = all.next() {
        let next = all.peek();
        // In a path it stands for itself.
        let is_mark = match c {
            '\\' => next.is_some_and(char::is_ascii_punctuation),
            '<' => next.is_some_and(|n| n.is_ascii_alphabetic() || matches!(n, '/' | '!' | '?')),
            c => matches!(c, '|' | '`' | '*'),
        };
        match c {
            c if is_mark => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn line(out: &mut String, text: &str) {
    out.push_str(text);
    out.push('\n');
}

fn item(out: &mut String, row: &Row) {
    let text = match &row.why {
        Some(why) => words::UNAVAILABLE_WHY.with(&[why]),
        None => row.text.clone(),
    };
    let (label, text) = (plain(&row.label), plain(&text));
    // That of a volume ends like that already.
    let label = label.trim_end_matches(':');
    line(out, &words::SYS_MD_ITEM.with(&[label, &text]));
}

fn table(out: &mut String, heads: &[SharedString], rows: &[Vec<SharedString>]) {
    let row = |cells: &[SharedString]| {
        let cells: Vec<String> = cells.iter().map(|c| plain(c)).collect();
        format!("| {} |", cells.join(" | "))
    };
    line(out, &row(heads));
    line(out, &format!("|{}", " --- |".repeat(heads.len())));
    for cells in rows {
        line(out, &row(cells));
    }
}

fn section(out: &mut String, of: Section, sheet: &Sheet) {
    let name = of.name().text();
    line(out, &format!("\n## {name}"));
    if sheet.title != name {
        let title = plain(&sheet.title);
        line(
            out,
            &match sheet.subtitle.is_empty() {
                true => format!("\n**{title}**"),
                false => format!("\n**{title}** \u{b7} {}", plain(&sheet.subtitle)),
            },
        );
    } else if !sheet.subtitle.is_empty() {
        line(out, &format!("\n{}", plain(&sheet.subtitle)));
    }
    if let Some(note) = &sheet.note {
        line(out, &format!("\n> {}", plain(note)));
    }
    for group in &sheet.groups {
        line(out, &format!("\n### {}\n", plain(&group.title)));
        match &group.body {
            Body::Rows(rows) => rows.iter().for_each(|row| item(out, row)),
            Body::Names(all) => {
                let all: Vec<String> = all.iter().map(|name| plain(name)).collect();
                match all.iter().all(|name| name.len() <= 12) {
                    true => line(out, &all.join(" \u{b7} ")),
                    false => all.iter().for_each(|name| line(out, &format!("- {name}"))),
                }
            }
            Body::Table(heads, rows) => table(out, heads, rows),
        }
    }
}

/// `is_wanted` says it of each of [`Section::ALL`]. What nothing is known of is left out.
pub fn text(of: &Readings<'_>, is_wanted: &[bool; Section::ALL.len()]) -> String {
    let mut out = String::new();
    line(&mut out, &format!("# {}\n", words::SYS_MD_TITLE.text()));
    let time = crate::time::text(crate::system::local(crate::time::now()));
    line(
        &mut out,
        &format!("> {}", words::SYS_MD_NOTE.with(&[&time])),
    );
    let wanted = Section::ALL.iter().zip(is_wanted).filter(|(_, is)| **is);
    let sheets: Vec<_> = wanted.map(|(s, _)| (*s, of.sheet(*s))).collect();
    let sheets = sheets.iter().filter(|(_, sheet)| !sheet.groups.is_empty());
    for (of, sheet) in sheets {
        section(&mut out, *of, sheet);
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn what_is_in_a_cell_stays_in_it() {
        let mut out = String::new();
        let cells = ["a|b".into(), "<b>\nc".into()];
        table(&mut out, &["x".into(), "y".into()], &[cells.to_vec()]);
        assert_eq!(out, "| x | y |\n| --- | --- |\n| a\\|b | \\<b> c |\n");
    }

    #[test]
    fn why_there_is_no_value_is_said() {
        let mut out = String::new();
        let lack = crate::source::Lack::Asleep;
        let row = Row::shown(words::TEMPERATURE, crate::source::Shown::Unavailable(lack));
        item(&mut out, &row);
        assert!(out.contains(&*words::LACK_ASLEEP.text()), "{out}");
    }
}
