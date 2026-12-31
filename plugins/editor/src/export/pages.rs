//! The words of a PDF as the blocks Markdown has.

use documents::blocks::close;
use documents::md::{Block, Inline, Kind, Marks};

use crate::pdf::Written;

/// The lines of the pages of a PDF. One that goes to the right edge goes on in the next.
pub fn of_pages(pages: &[Vec<Written>]) -> Vec<Block> {
    let mut out: Vec<String> = Vec::new();
    let mut open: Option<&Written> = None;
    for lines in pages {
        let right = lines.iter().map(|l| l.area.x1).fold(0., f64::max);
        for line in lines {
            let on = open.take().is_some_and(|l| {
                let near = line.area.y0 > l.area.y0 && line.area.y0 - l.area.y1 < 0.9 * l.size;
                // Or it is the next page, which begins above.
                let near = near || line.area.y1 < l.area.y0;
                near && (l.size - line.size).abs() < 0.1 * l.size
                    && line.area.x0 < l.area.x0 + l.size
            });
            match out.last_mut().filter(|_| on) {
                Some(last) => {
                    let (a, b) = (last.chars().next_back(), line.text.chars().next());
                    if !close(a, b) {
                        last.push(' ');
                    }
                    *last += &line.text;
                }
                None => out.push(line.text.clone()),
            }
            open = (line.area.x1 > right - 2.5 * line.size).then_some(line);
        }
    }
    let say =
        |line: String| Block::new(Kind::Paragraph(vec![Inline::text(line, Marks::default())]));
    out.into_iter().map(say).collect()
}
