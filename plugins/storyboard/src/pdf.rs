//! Pages that are pictures as one PDF, each in the middle of a sheet of A4.

use std::io::Write;

use lang::tr;

/// A4 the short and the long way, in points.
const PAPER: (f32, f32) = (595.28, 841.89);
/// What a printer does not reach.
const EDGE: f32 = 18.;

/// A file with these PNGs, which have three bytes for each pixel, eight bits each, and are not interlaced: PDF keeps its
/// pictures in the same way, so what is in them is taken as it is.
pub fn file(pages: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    let mut out = b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n".to_vec();
    // Where each object begins. The first two are the catalog and the list of the pages, three more are for each page.
    let mut places = Vec::new();
    let mut object = |out: &mut Vec<u8>, inside: &[&[u8]]| {
        places.push(out.len());
        let _ = writeln!(out, "{} 0 obj", places.len());
        for part in inside {
            out.extend(*part);
        }
        out.extend(b"\nendobj\n");
    };
    object(&mut out, &[b"<< /Type /Catalog /Pages 2 0 R >>"]);
    let kids: Vec<_> = (0..pages.len())
        .map(|n| format!("{} 0 R", n * 3 + 3))
        .collect();
    let list = format!(
        "<< /Type /Pages /Count {} /Kids [{}] >>",
        pages.len(),
        kids.join(" ")
    );
    object(&mut out, &[list.as_bytes()]);
    for (n, png) in pages.iter().enumerate() {
        let (w, h, data) = inside(png).ok_or(tr!(
            "这一页做不成 PDF",
            "Couldn’t make this page into a PDF"
        ))?;
        let first = n * 3 + 3;
        let paper = if w > h { (PAPER.1, PAPER.0) } else { PAPER };
        let k = ((paper.0 - EDGE * 2.) / w as f32).min((paper.1 - EDGE * 2.) / h as f32);
        let (wide, high) = (w as f32 * k, h as f32 * k);
        let (x, y) = ((paper.0 - wide) / 2., (paper.1 - high) / 2.);
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /XObject << /P {} 0 R >> >> /Contents {} 0 R >>",
            paper.0, paper.1, first + 2, first + 1,
        );
        object(&mut out, &[page.as_bytes()]);
        let draw = format!("q {wide:.3} 0 0 {high:.3} {x:.3} {y:.3} cm /P Do Q");
        let head = format!("<< /Length {} >>\nstream\n", draw.len());
        object(
            &mut out,
            &[head.as_bytes(), draw.as_bytes(), b"\nendstream"],
        );
        let head = format!(
            "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 \
             /Filter /FlateDecode /DecodeParms << /Predictor 15 /Colors 3 /BitsPerComponent 8 /Columns {w} >> /Length {} >>\nstream\n",
            data.len(),
        );
        object(&mut out, &[head.as_bytes(), &data, b"\nendstream"]);
    }
    let start = out.len();
    let _ = write!(out, "xref\n0 {}\n0000000000 65535 f \n", places.len() + 1);
    for place in &places {
        let _ = writeln!(out, "{place:010} 00000 n ");
    }
    let _ = write!(
        out,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
        places.len() + 1
    );
    Ok(out)
}

/// How large a PNG is, and its rows as they are packed.
fn inside(png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut rest = png.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let (mut size, mut data) = (None, Vec::new());
    loop {
        let (long, after) = rest.split_first_chunk::<4>()?;
        let (kind, after) = after.split_first_chunk::<4>()?;
        let long = u32::from_be_bytes(*long) as usize;
        let what = after.get(..long)?;
        // Behind it is a sum of it.
        rest = after.get(long + 4..)?;
        match kind {
            b"IHDR" => {
                let (w, what) = what.split_first_chunk::<4>()?;
                let (h, what) = what.split_first_chunk::<4>()?;
                if what != [8, 2, 0, 0, 0] {
                    return None;
                }
                size = Some((u32::from_be_bytes(*w), u32::from_be_bytes(*h)));
            }
            b"IDAT" => data.extend(what),
            b"IEND" => break,
            _ => {}
        }
    }
    let (w, h) = size?;
    Some((w, h, data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::{self, tests::sample, Show};

    fn find(all: &[u8], what: &[u8]) -> usize {
        all.windows(what.len()).position(|w| w == what).unwrap()
    }

    #[test]
    fn a_file_has_every_page_and_says_where_everything_is() {
        let mut board = sample();
        let wide = export::page(&board, 0, Show::default(), false);
        board.ratio = 1;
        board.layout = crate::board::Layout::Pairs;
        let other = export::page(&board, 0, Show::default(), false);
        let pages = [&wide, &other].map(|m| m.png().unwrap());
        let made = file(&pages).unwrap();
        // The end says where the list is, and the list where each object is.
        let text = String::from_utf8_lossy(&made[made.len() - 40..]).into_owned();
        let start = text.split("startxref\n").nth(1).unwrap();
        let start: usize = start.lines().next().unwrap().parse().unwrap();
        let list = std::str::from_utf8(&made[start..]).unwrap();
        let lines: Vec<_> = list.lines().collect();
        assert_eq!(lines[..2], ["xref", "0 9"]);
        for n in 1..9 {
            assert_eq!(lines[n + 2].len() + 1, 20);
            let at: usize = lines[n + 2][..10].parse().unwrap();
            assert!(made[at..].starts_with(format!("{n} 0 obj\n").as_bytes()));
        }
        // What is packed has the length that is said, and all of the rows.
        for (made_, png) in [&wide, &other].into_iter().zip(&pages) {
            let (w, h, data) = inside(png).unwrap();
            assert_eq!((w, h), made_.size());
            let at = find(&made, &data);
            assert!(made[..at].ends_with(format!("/Length {} >>\nstream\n", data.len()).as_bytes()));
            assert!(made[at + data.len()..].starts_with(b"\nendstream"));
        }
    }

    #[test]
    fn what_is_no_such_picture_is_no_page() {
        let png = |color| {
            let mut out = Vec::new();
            let pixels = [0; 16];
            let to = &mut std::io::Cursor::new(&mut out);
            image::write_buffer_with_format(to, &pixels, 2, 2, color, image::ImageFormat::Png)
                .unwrap();
            out
        };
        assert!(file(&[png(image::ExtendedColorType::Rgba8)]).is_err());
        assert!(file(&[b"GIF89a".to_vec()]).is_err());
        let mut short = export::page(&sample(), 0, Show::default(), false)
            .png()
            .unwrap();
        short.truncate(short.len() / 2);
        assert!(file(&[short]).is_err());
    }
}
