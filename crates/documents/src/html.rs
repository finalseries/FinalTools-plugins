//! Blocks as a web page that is one file: its pictures are in it, and it fetches nothing.
//!
//! Source that is shown here as it is, such as HTML in Markdown, is shown so on the page as well. It is never run.

use lang::{tr, Spoken, Text};
use std::cell::Cell;
use std::fmt::Write as _;

use crate::blocks::flat;
use crate::md::{Align, Block, Inline, Kind, List, What};
use crate::photo;
use crate::word::xml::{escape, escape_into};
use crate::Images;

const STYLE: &str = "body{max-width:46em;margin:2.5em auto;padding:0 1.25em;font:16px/1.75 \"Microsoft YaHei\",\"PingFang SC\",\"Noto Sans SC\",sans-serif;color:#1f1f1f;background:#fff}\
h1,h2,h3,h4,h5,h6{line-height:1.35;margin:1.6em 0 .6em}\
img{max-width:100%;height:auto}\
pre{padding:.9em 1.1em;background:#f5f5f5;border-radius:6px;overflow:auto;line-height:1.5}\
code{font-family:Consolas,\"Courier New\",monospace;font-size:.92em}\
:not(pre)>code{white-space:pre-wrap;padding:.1em .3em;background:#f0f0f0;border-radius:4px}\
blockquote{margin:1em 0;padding:0 1em;border-left:4px solid #d9d9d9;color:#595959}\
table{border-collapse:collapse;margin:1em 0}\
th,td{padding:.35em .7em;border:1px solid #bfbfbf;vertical-align:top}\
th{background:#f5f5f5}\
hr{border:0;border-top:1px solid #d9d9d9;margin:2em 0}\
ul>li.task{list-style:none;margin-left:-1.4em}\
.kept{white-space:pre-wrap}\
a{color:#0563c1}";
const END: &str = "</body>\n</html>\n";

/// The pictures of a page may be this long as letters. It is all in memory, here and where it is looked at.
const MOST: usize = 256 << 20;

struct Pictures<'a> {
    images: Images<'a>,
    /// How much more there may be. None when there was too much.
    left: Cell<Option<usize>>,
}

pub fn make(blocks: &[Block], title: &str, images: Images) -> Result<String, Spoken> {
    up_to(MOST, blocks, title, images)
}

fn header(title: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"zh\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<style>{STYLE}</style>\n</head>\n<body>\n",
        escape(title)
    )
}

// Spaces at the beginning of a line of text are meant.
fn kept(text: &str) -> bool {
    text.starts_with([' ', '\t']) || text.contains("  ") || text.contains('\t')
}

fn paragraph(keep: bool) -> &'static str {
    if keep {
        "<p class=\"kept\">"
    } else {
        "<p>"
    }
}

/// Like making a page from [crate::blocks::of_text], without building runs for every line and break.
pub fn of_text(text: &str, title: &str) -> String {
    let mut page = header(title);
    // Allow for one paragraph and the end of the page even for a single long line.
    page.reserve(text.len() + 64);
    let nonblank = |line: &&str| !line.trim().is_empty();
    let mut lines = text.lines();
    while let Some(first) = lines.find(nonblank) {
        // A later line can require preserved spaces for the entire paragraph.
        let keep = kept(first) || lines.clone().take_while(nonblank).any(kept);
        page += paragraph(keep);
        escape_into(first, &mut page);
        for line in lines.by_ref().take_while(nonblank) {
            page += "<br>";
            escape_into(line, &mut page);
        }
        page += "</p>\n";
    }
    page += END;
    page
}

fn up_to(most: usize, blocks: &[Block], title: &str, images: Images) -> Result<String, Spoken> {
    let left = Cell::new(Some(most));
    let pictures = Pictures { images, left };
    let mut page = header(title);
    write(blocks, &pictures, false, &mut page);
    if pictures.left.get().is_none() {
        return Err(Text::new(
            "图片太多或太大，放不进一个网页",
            "The images are too many or too large for one webpage",
        )
        .into());
    }
    page += END;
    Ok(page)
}

/// `tight` is within an item of a list that has one paragraph.
fn write(blocks: &[Block], images: &Pictures, tight: bool, out: &mut String) {
    for block in blocks {
        match &block.kind {
            Kind::Paragraph(runs) if tight => write_words(runs, images, out),
            Kind::Paragraph(runs) => {
                let keep = runs
                    .iter()
                    .any(|r| matches!(&r.what, What::Text(t) if kept(t)));
                *out += paragraph(keep);
                *out += &words(runs, images);
                *out += "</p>";
            }
            Kind::Heading(level, runs) => {
                let n = (*level).clamp(1, 6);
                write!(out, "<h{n}>").unwrap();
                write_words(runs, images, out);
                write!(out, "</h{n}>").unwrap();
            }
            Kind::Code { text, .. } | Kind::Raw(text) => {
                *out += &format!("<pre><code>{}</code></pre>", escape(text));
            }
            Kind::Rule => *out += "<hr>",
            Kind::Quote(blocks) => {
                *out += "<blockquote>\n";
                write(blocks, images, false, out);
                *out += "</blockquote>";
            }
            Kind::List(all) => list(all, images, out),
            Kind::Table(table) => {
                *out += "<table>\n";
                for (n, row) in table.rows.iter().enumerate() {
                    let tag = if n == 0 { "th" } else { "td" };
                    *out += "<tr>";
                    for (c, cell) in row.cells.iter().enumerate() {
                        let align = match table.align.get(c) {
                            Some(Align::Center) => " style=\"text-align:center\"",
                            Some(Align::Right) => " style=\"text-align:right\"",
                            Some(Align::Left) => " style=\"text-align:left\"",
                            _ => "",
                        };
                        write!(out, "<{tag}{align}>").unwrap();
                        write_words(cell, images, out);
                        write!(out, "</{tag}>").unwrap();
                    }
                    *out += "</tr>\n";
                }
                *out += "</table>";
            }
        }
        out.push('\n');
    }
}

fn list(list: &List, images: &Pictures, out: &mut String) {
    let (open, close) = match list.start {
        None => ("<ul>".into(), "</ul>"),
        Some(1) => ("<ol>".into(), "</ol>"),
        Some(n) => (format!("<ol start=\"{n}\">"), "</ol>"),
    };
    *out += &format!("{open}\n");
    for item in &list.items {
        *out += match item.checked {
            None => "<li>",
            Some(true) => "<li class=\"task\"><input type=\"checkbox\" checked disabled> ",
            Some(false) => "<li class=\"task\"><input type=\"checkbox\" disabled> ",
        };
        let plain = |b: &&Block| matches!(b.kind, Kind::Paragraph(_));
        let tight = item.blocks.iter().filter(plain).count() < 2;
        write(&item.blocks, images, tight, out);
        *out += "</li>\n";
    }
    *out += close;
}

/// An address a click may lead to. Others could do something on the page.
pub fn safe(href: &str) -> bool {
    let low: String = href
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .take_while(|c| !matches!(c, '/' | '?' | '#'))
        .collect::<String>()
        .to_lowercase();
    match low.split_once(':') {
        None => true,
        Some((scheme, _)) => matches!(scheme, "http" | "https" | "mailto" | "tel" | "file"),
    }
}

fn words(runs: &[Inline], images: &Pictures) -> String {
    let mut out = String::new();
    write_words(runs, images, &mut out);
    out
}

fn write_words(runs: &[Inline], images: &Pictures, out: &mut String) {
    // Only soft breaks need flattening, which can depend on the neighbouring runs.
    let flattened = runs
        .iter()
        .any(|r| matches!(&r.what, What::Text(t) if t.contains('\n')))
        .then(|| flat(runs));
    let mut link = None;
    for run in flattened.as_deref().unwrap_or(runs) {
        let marks = &run.marks;
        let now = marks.link.as_ref().filter(|l| safe(&l.href));
        if now != link {
            if link.is_some() {
                *out += "</a>";
            }
            if let Some(l) = now {
                write!(out, "<a href=\"{}\"", escape(&l.href)).unwrap();
                if !l.title.is_empty() {
                    write!(out, " title=\"{}\"", escape(&l.title)).unwrap();
                }
                out.push('>');
            }
            link = now;
        }
        let tags = [
            (marks.bold, "<strong>", "</strong>"),
            (marks.italic, "<em>", "</em>"),
            (marks.strike, "<del>", "</del>"),
            (marks.code, "<code>", "</code>"),
        ];
        for (on, open, _) in tags {
            if on {
                *out += open;
            }
        }
        match &run.what {
            What::Text(text) => *out += &escape(text),
            // With no end of a line after it, which a paragraph that keeps its spaces would show as well.
            What::Break => *out += "<br>",
            What::Raw(text) if text == "<br>" => *out += "<br>",
            What::Raw(text) => write!(out, "<code>{}</code>", escape(text)).unwrap(),
            What::Image { src, alt, title } => {
                *out += &image(src, alt, title, link.is_some(), images)
            }
        }
        for (on, _, close) in tags.into_iter().rev() {
            if on {
                *out += close;
            }
        }
    }
    if link.is_some() {
        *out += "</a>";
    }
}

/// `linked` is one that leads somewhere already: a link has none in it.
fn image(src: &str, alt: &str, title: &str, linked: bool, images: &Pictures) -> String {
    // When there is too much already, no more is read.
    let more = images.left.get();
    let ready = more.and_then(|_| (images.images)(src));
    let ready = ready.and_then(|bytes| photo::ready(&bytes));
    let Some((bytes, kind, (w, _))) = ready else {
        // Where it is on the network can be gone to; the page does not fetch it by itself.
        let words = if alt.is_empty() {
            tr!("图片", "Image")
        } else {
            alt
        };
        let words = format!("[{}]", escape(words));
        let there = src.starts_with("http://") || src.starts_with("https://");
        return match there && !linked {
            true => format!("<a href=\"{}\">{words}</a>", escape(src)),
            false => words,
        };
    };
    let left = more.and_then(|n| n.checked_sub(bytes.len().div_ceil(3) * 4));
    images.left.set(left);
    if left.is_none() {
        return String::new();
    }
    let title = match title {
        "" => String::new(),
        title => format!(" title=\"{}\"", escape(title)),
    };
    format!(
        "<img src=\"data:image/{kind};base64,{}\" alt=\"{}\"{title} width=\"{w}\">",
        base64(&bytes),
        escape(alt)
    )
}

pub fn base64(bytes: &[u8]) -> String {
    const ALL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let of = |i: usize| u32::from(part.get(i).copied().unwrap_or(0));
        let all = of(0) << 16 | of(1) << 8 | of(2);
        for i in 0..4 {
            let sign = ALL[(all >> (18 - 6 * i) & 63) as usize];
            out.push(if i <= part.len() { sign.into() } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_matches_its_blocks() {
        let title = "文<&>\"'🚀";
        let lines = [
            "",
            " ",
            "\t",
            "　",
            "\u{a0}",
            "a",
            "a ",
            " b",
            "a  b",
            "x\ty",
            "中文🙂",
            "<br>&\"'",
            "\u{1}\u{fffe}\u{ffff}",
            "a\r\nb",
            "\n\n",
        ];
        for first in lines {
            for next in lines {
                for last in lines {
                    let text = format!("{first}\n{next}\n{last}");
                    let blocks = crate::blocks::of_text(&text);
                    let expected = make(&blocks, title, &|_| unreachable!()).unwrap();
                    assert_eq!(of_text(&text, title), expected, "{text:?}");
                }
            }
        }
    }

    #[test]
    fn bytes_as_letters() {
        for (bytes, text) in [
            (&b""[..], ""),
            (b"M", "TQ=="),
            (b"Ma", "TWE="),
            (b"Man", "TWFu"),
            (b"\xff\xfe\xfd\xfc", "//79/A=="),
        ] {
            assert_eq!(base64(bytes), text);
        }
    }

    #[test]
    fn a_page_has_an_end() {
        let image = image::RgbImage::from_pixel(2, 2, image::Rgb([1, 2, 3]));
        let mut png = std::io::Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let png = png.into_inner();
        let one = png.len().div_ceil(3) * 4;
        let blocks = crate::md::Source::new("![](a) ![](a)\n").blocks;
        let make = |most| up_to(most, &blocks, "", &|_| Some(png.clone()));
        assert_eq!(make(2 * one).unwrap().matches("<img").count(), 2);
        assert!(make(2 * one - 1).is_err());
    }

    #[test]
    fn marks_close_inside_the_link_and_soft_breaks_look_across_runs() {
        use crate::md::{Link, Marks};

        let link = Some(Link {
            href: "https://a.b/?a&b".into(),
            title: "\"".into(),
        });
        let marks = Marks {
            bold: true,
            italic: true,
            strike: true,
            code: true,
            link: link.clone(),
        };
        let next = Marks {
            link,
            ..Marks::default()
        };
        for (first, second, between) in [("甲", "乙", ""), ("甲\n", "乙", ""), ("甲\n", "x", " ")]
        {
            let runs = vec![
                Inline::text(first, marks.clone()),
                Inline::text(second, next.clone()),
            ];
            let page = make(&[Block::new(Kind::Paragraph(runs))], "", &|_| None).unwrap();
            assert_eq!(
                page.split_once("<body>\n").unwrap().1,
                format!(
                    "<p><a href=\"https://a.b/?a&amp;b\" title=\"&quot;\"><strong><em><del><code>甲{between}</code></del></em></strong>{second}</a></p>\n</body>\n</html>\n"
                )
            );
        }
    }

    #[test]
    fn addresses_that_do_something_are_none() {
        for ok in [
            "https://a.b/c:d",
            "a/b.html",
            "#x",
            "mailto:a@b.c",
            "图.md",
            "?a:b",
        ] {
            assert!(safe(ok), "{ok}");
        }
        for no in [
            "javascript:alert(1)",
            " JAVA\tscript:x",
            "data:text/html,x",
            "vbscript:x",
        ] {
            assert!(!safe(no), "{no}");
        }
    }
}
