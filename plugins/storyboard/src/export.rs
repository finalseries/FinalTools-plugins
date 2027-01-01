//! A page or a picture as an image, for the clipboard and for a file.

use std::path::Path;

use lang::{tr, trf};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};
use tiny_skia::{
    FillRule, FilterQuality, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint,
    PremultipliedColorU8, Rect, Stroke, Transform,
};

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

use crate::board::{Board, Layer, Note, Picture, Slot, WIDE};
use crate::ink::{self, Layers};
use crate::marks::{self, base, pieces, Piece};
use crate::sheet::{self, per, Area, Sheet, Words};

/// How many pixels one unit of a page becomes.
const SHARP: f32 = 2.;
/// How much is seen of what is drawn on, in a hundred.
const FAINT: u32 = 13;

/// What is seen of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Show {
    pub draft: bool,
    pub ink: bool,
    pub marks: bool,
    pub reference: bool,
}

impl Show {
    /// For programs that make a video of it, which would draw words, arrows and drafts as things that are there.
    pub const PLAIN: Show = Show {
        draft: false,
        ink: true,
        marks: false,
        reference: false,
    };
}

impl Default for Show {
    fn default() -> Self {
        Show {
            draft: true,
            ink: true,
            marks: true,
            reference: true,
        }
    }
}

/// An image with a white ground.
pub struct Made(Pixmap);

impl Made {
    pub fn size(&self) -> (u32, u32) {
        (self.0.width(), self.0.height())
    }

    /// Red, green, blue. Nothing shines through, so that is all there is.
    fn rgb(&self) -> impl DoubleEndedIterator<Item = &[PremultipliedColorU8]> {
        self.0.pixels().chunks_exact(self.0.width() as usize)
    }

    pub fn png(&self) -> Result<Vec<u8>, String> {
        let pixels: Vec<u8> = self
            .0
            .pixels()
            .iter()
            .flat_map(|p| [p.red(), p.green(), p.blue()])
            .collect();
        let (w, h) = self.size();
        let mut out = Vec::new();
        image::write_buffer_with_format(
            &mut std::io::Cursor::new(&mut out),
            &pixels,
            w,
            h,
            image::ExtendedColorType::Rgb8,
            image::ImageFormat::Png,
        )
        .map_err(|e| e.to_string())?;
        Ok(out)
    }

    /// As the clipboard's `CF_DIB`: a header, and rows from the bottom up, each a multiple of four bytes.
    pub fn dib(&self) -> Vec<u8> {
        let (w, h) = self.size();
        let row = (w as usize * 3).next_multiple_of(4);
        let mut out = Vec::with_capacity(40 + row * h as usize);
        out.extend(40u32.to_le_bytes());
        out.extend((w as i32).to_le_bytes());
        out.extend((h as i32).to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(24u16.to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend((row as u32 * h).to_le_bytes());
        out.extend([0; 16]);
        for pixels in self.rgb().rev() {
            out.extend(pixels.iter().flat_map(|p| [p.blue(), p.green(), p.red()]));
            out.resize(out.len().next_multiple_of(4), 0);
        }
        out
    }
}

/// One picture, as large as a video.
pub fn cell(board: &Board, slot: Slot, show: Show) -> Made {
    let w = if board.ratio() >= 1. { 1920 } else { 1080 };
    let size = ink::size(w, board.ratio());
    Made(drawn(board.picture(slot), size, show, &Fonts::default()))
}

/// A picture as the screen shows images, for the film.
pub fn still(picture: &Picture, width: u32, ratio: f32, show: Show) -> Arc<gpui::RenderImage> {
    let size = ink::size(width, ratio);
    let made = Made(drawn(picture, size, show, &Fonts::default()));
    let pixels = made.0.pixels().iter();
    let pixels = pixels.flat_map(|p| [p.blue(), p.green(), p.red(), 255]);
    ink::picture(size.0, size.1, pixels.collect())
}

/// The line art of a picture, so faint that another one can be drawn on it.
pub fn ghost(picture: &Picture, width: u32, ratio: f32) -> Arc<gpui::RenderImage> {
    let size = ink::size(width, ratio);
    let layers = ink::Layers::of(picture, size);
    let pixels = layers.layer(Layer::Ink).pixels().iter();
    let pixels = pixels.flat_map(|p| {
        let p = p.demultiply();
        let faint = (u32::from(p.alpha()) * FAINT / 100) as u8;
        [p.blue(), p.green(), p.red(), faint]
    });
    ink::picture(size.0, size.1, pixels.collect())
}

/// Does something for each number below `count`, several at a time, and all in the language in which it was begun.
fn many<T: Send>(
    count: usize,
    each: impl Fn(usize) -> Result<T, String> + Sync,
) -> Result<Vec<T>, String> {
    let next = AtomicUsize::new(0);
    let lang = lang::current();
    let some = || {
        let numbers = std::iter::from_fn(|| Some(next.fetch_add(1, Ordering::Relaxed)));
        let numbers = numbers.take_while(|n| *n < count);
        let made = numbers.map(|n| Ok((n, each(n)?)));
        lang::with(lang, || made.collect::<Result<Vec<_>, String>>())
    };
    // The rest of the computer wants to do something, too.
    let hands = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4));
    let mut all = Vec::new();
    std::thread::scope(|scope| {
        let hands: Vec<_> = (0..hands.min(count)).map(|_| scope.spawn(some)).collect();
        for hand in hands {
            all.extend(
                hand.join()
                    .map_err(|_| tr!("有一张没有画出来", "One of the images couldn’t be made"))??,
            );
        }
        Ok::<_, String>(())
    })?;
    all.sort_by_key(|(n, _)| *n);
    Ok(all.into_iter().map(|(_, made)| made).collect())
}

/// The pictures of a board for a program, and what is said about them, as files in a new folder. Says how many pictures.
pub fn files(board: &Board, folder: &Path) -> Result<usize, String> {
    let (pictures, words) = crate::prompt::files(board);
    let failed = |e: std::io::Error| trf!("没有全部存下来：{e}", "Not all of it was saved: {e}");
    std::fs::create_dir_all(folder).map_err(failed)?;
    crate::file::write(
        &folder.join(tr!("提示词.txt", "Prompts.txt")),
        words.as_bytes(),
    )
    .map_err(failed)?;
    many(pictures.len(), |n| {
        let (slot, name) = &pictures[n];
        let png = cell(board, *slot, Show::PLAIN).png()?;
        crate::file::write(&folder.join(name), &png).map_err(failed)
    })?;
    Ok(pictures.len())
}

/// All pages with something on them, as PNGs.
pub fn pages(board: &Board, show: Show, lines: bool) -> Result<Vec<Vec<u8>>, String> {
    let fonts = Fonts::default();
    many(sheet::pages(board), |n| {
        page_with_fonts(board, n, show, lines, &fonts).png()
    })
}

/// A page, counted from 0. With `lines` there is something to write on by hand.
pub fn page(board: &Board, page: usize, show: Show, lines: bool) -> Made {
    page_with_fonts(board, page, show, lines, &Fonts::default())
}

fn page_with_fonts(board: &Board, page: usize, show: Show, lines: bool, fonts: &Fonts) -> Made {
    let sheet = Sheet::new(board, page, lines);
    let side = |v: f32| (v * SHARP).round() as u32;
    let mut out = Pixmap::new(side(sheet.w), side(sheet.h)).expect("a page is not empty");
    out.fill(ink::color(0xffffff, 1.));
    let first = page * per(board.layout);
    for (n, area) in sheet.cells.iter().enumerate() {
        let picture = board.picture(board.layout.slot(first + n));
        if picture.blank() {
            continue;
        }
        let (left, top) = (side(area.x), side(area.y));
        let size = (side(area.x + area.w) - left, side(area.y + area.h) - top);
        let drawn = drawn(picture, size, show, fonts);
        out.draw_pixmap(
            left as i32,
            top as i32,
            drawn.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    let big = Transform::from_scale(SHARP, SHARP);
    for rule in &sheet.rules {
        let Area { x, y, w, h } = rule.area();
        if let Some(rect) = Rect::from_xywh(x, y, w, h) {
            out.fill_rect(rect, &paint(rule.color, 1.), big, None);
        }
    }
    let mut end = 0.;
    let measured = |c: char| fonts.wide(c);
    let blocks = sheet.blocks.iter().flat_map(|b| b.wrapped(measured));
    for words in sheet.words.iter().cloned().chain(blocks) {
        let x = words.after.map_or(words.x, |gap| end + gap);
        end = fonts.write(&mut out, &words, x, SHARP, (0., 0.));
    }
    Made(out)
}

fn paint(color: u32, alpha: f32) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(ink::color(color, alpha));
    paint
}

/// Where a reference lies in a picture of this size: in the middle, as large as it can be.
pub fn placed((w, h): (u32, u32), (rw, rh): (u32, u32)) -> Area {
    let (w, h, rw, rh) = (w as f32, h as f32, rw.max(1) as f32, rh.max(1) as f32);
    let k = (w / rw).min(h / rh);
    Area {
        x: (w - rw * k) / 2.,
        y: (h - rh * k) / 2.,
        w: rw * k,
        h: rh * k,
    }
}

fn drawn(picture: &Picture, size: (u32, u32), show: Show, fonts: &Fonts) -> Pixmap {
    let mut out = Pixmap::new(size.0.max(1), size.1.max(1)).expect("a size that is not zero");
    out.fill(ink::color(0xffffff, 1.));
    let over = |out: &mut Pixmap, what: &Pixmap| {
        let how = PixmapPaint::default();
        out.draw_pixmap(0, 0, what.as_ref(), &how, Transform::identity(), None);
    };
    if let Some(reference) = picture.reference.as_ref().filter(|_| show.reference) {
        if let Ok(image) = crate::file::decode(&reference.bytes) {
            let at = placed(size, image.dimensions());
            let small = (at.w.round().max(1.) as u32, at.h.round().max(1.) as u32);
            let image = image::imageops::thumbnail(&image, small.0, small.1);
            if let Some(mut under) = Pixmap::new(small.0, small.1) {
                for (to, from) in under.pixels_mut().iter_mut().zip(image.pixels()) {
                    let [r, g, b, a] = from.0;
                    *to = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
                }
                let how = PixmapPaint {
                    opacity: f32::from(picture.opacity) / 100.,
                    quality: FilterQuality::Nearest,
                    ..Default::default()
                };
                let (x, y) = (at.x.round() as i32, at.y.round() as i32);
                out.draw_pixmap(x, y, under.as_ref(), &how, Transform::identity(), None);
            }
        }
    }
    if show.draft || show.ink {
        let layers = Layers::of(picture, size);
        if show.draft {
            over(&mut out, layers.layer(crate::board::Layer::Draft));
        }
        if show.ink {
            over(&mut out, layers.layer(crate::board::Layer::Ink));
        }
    }
    if show.marks {
        let k = size.0 as f32 / WIDE;
        let place = Transform::from_row(k, 0., 0., k, 0., size.1 as f32 / 2.);
        for mark in &picture.marks {
            for piece in pieces(mark) {
                draw_piece(&mut out, piece, place);
            }
            let high = size.1 as f32 / k;
            if let Some(note) = marks::note(mark, high) {
                let words = words(&note);
                fonts.write(&mut out, &words, words.x, k, (0., size.1 as f32 / 2.));
            }
        }
    }
    out
}

/// A note as words, in units of its picture.
pub fn words(note: &Note) -> Words {
    Words {
        text: note.text.clone(),
        x: note.at.x,
        base: base(note),
        size: note.size,
        bold: false,
        color: note.color,
        after: None,
    }
}

fn draw_piece(out: &mut Pixmap, piece: Piece, place: Transform) {
    let path = |points: &[(f32, f32)], closed: bool| {
        let mut path = PathBuilder::new();
        for (n, (x, y)) in points.iter().enumerate() {
            match n {
                0 => path.move_to(*x, *y),
                _ => path.line_to(*x, *y),
            }
        }
        if closed {
            path.close();
        }
        path.finish()
    };
    match piece {
        Piece::Fill(points, color, alpha) => {
            if let Some(path) = path(&points, true) {
                let paint = paint(color, alpha);
                out.fill_path(&path, &paint, FillRule::Winding, place, None);
            }
        }
        Piece::Line(points, width, color, closed) => {
            if let Some(path) = path(&points, closed) {
                let stroke = Stroke {
                    width,
                    line_cap: LineCap::Butt,
                    line_join: LineJoin::Round,
                    ..Default::default()
                };
                out.stroke_path(&path, &paint(color, 1.), &stroke, place, None);
            }
        }
    }
}

/// The fonts the words on a page are written with, in the order they are asked for a letter. They are read when the first
/// one is.
struct Fonts {
    plain: LazyLock<Vec<Vec<u8>>>,
    bold: LazyLock<Vec<Vec<u8>>>,
}

impl Default for Fonts {
    fn default() -> Fonts {
        Fonts {
            plain: LazyLock::new(|| {
                read_fonts(&[
                    "msyh.ttc",
                    "simsun.ttc",
                    "msjh.ttc",
                    "segoeui.ttf",
                    "arial.ttf",
                ])
            }),
            bold: LazyLock::new(|| {
                read_fonts(&[
                    "msyhbd.ttc",
                    "simhei.ttf",
                    "msjhbd.ttc",
                    "segoeuib.ttf",
                    "arialbd.ttf",
                ])
            }),
        }
    }
}

fn read_fonts(names: &[&str]) -> Vec<Vec<u8>> {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let folder = Path::new(&root).join("Fonts");
    let all = names
        .iter()
        .filter_map(|n| std::fs::read(folder.join(n)).ok());
    all.take(2).collect()
}

fn faces(fonts: &[Vec<u8>]) -> Vec<FontRef<'_>> {
    // The second in a collection of 微软雅黑 is the one for user interfaces, which the screen has, too.
    let fonts = fonts.iter().filter_map(|bytes| {
        let second = FontRef::from_index(bytes, 1);
        second.or_else(|_| FontRef::from_index(bytes, 0)).ok()
    });
    fonts.collect()
}

impl Fonts {
    /// How wide a letter is that is 1 high, as the screen has it: one that the first font does not have is a square.
    fn wide(&self, letter: char) -> f32 {
        let font = self.plain.first().map(std::slice::from_ref);
        let faces = faces(font.unwrap_or_default());
        let wide = faces.first().and_then(|f| {
            let glyph = f.charmap().map(letter)?;
            let metrics = f.glyph_metrics(Size::new(1.), LocationRef::default());
            metrics.advance_width(glyph)
        });
        wide.unwrap_or(1.)
    }

    /// Writes words whose places are units of `scale` pixels, counted from `from`. Says where they end.
    fn write(&self, out: &mut Pixmap, words: &Words, x: f32, scale: f32, from: (f32, f32)) -> f32 {
        let fonts = faces(if words.bold { &self.bold } else { &self.plain });
        let size = Size::new(words.size * scale);
        let start = from.0 + x * scale;
        let mut path = Letters(PathBuilder::new(), start, from.1 + words.base * scale);
        for letter in words.text.chars() {
            let found = fonts
                .iter()
                .find_map(|f| f.charmap().map(letter).map(|glyph| (f, glyph)));
            let Some((font, glyph)) = found else {
                path.1 += words.size * scale;
                continue;
            };
            if let Some(shape) = font.outline_glyphs().get(glyph) {
                let how = DrawSettings::unhinted(size, LocationRef::default());
                let _ = shape.draw(how, &mut path);
            }
            let metrics = font.glyph_metrics(size, LocationRef::default());
            path.1 += metrics.advance_width(glyph).unwrap_or_default();
        }
        let end = (path.1 - from.0) / scale;
        if let Some(path) = path.0.finish() {
            let paint = paint(words.color, 1.);
            let place = Transform::identity();
            out.fill_path(&path, &paint, FillRule::Winding, place, None);
        }
        end
    }
}

/// Letters whose places count up from where the word stands, which is what comes after the path.
struct Letters(PathBuilder, f32, f32);

impl OutlinePen for Letters {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(self.1 + x, self.2 - y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(self.1 + x, self.2 - y);
    }

    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        let (left, base) = (self.1, self.2);
        self.0.quad_to(left + a, base - b, left + x, base - y);
    }

    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        let (l, base) = (self.1, self.2);
        self.0
            .cubic_to(l + a, base - b, l + c, base - d, l + x, base - y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::board::{Depth, Dot, Layer, Layout, Light, Mark, RATIOS};
    use std::sync::Arc;

    /// Two shots with some of everything.
    pub fn sample() -> Board {
        let mut board = Board::default();
        let line = |layer, color, y: f32| {
            let dots = (0..60).map(|n| Dot {
                x: 80. + n as f32 * 14.,
                y: y + (n as f32 / 6.).sin() * 60.,
                p: 0.2 + 0.6 * (n as f32 / 20.).sin().abs(),
            });
            Mark::Stroke(crate::board::Stroke {
                layer,
                erase: false,
                color,
                width: 6.,
                dots: dots.collect(),
                rubs: Vec::new(),
            })
        };
        let dot = |x, y| Dot { x, y, p: 0.5 };
        let shot = board.shot_mut(0);
        (shot.size, shot.way) = ("近景", "左摇");
        let picture = board.picture_mut(Slot::default());
        picture.marks = [
            line(Layer::Draft, 0x8db9ec, -120.),
            line(Layer::Ink, 0x1c1c1e, 60.),
            Mark::Camera(dot(120., 180.), dot(420., 150.)),
            Mark::Subject(vec![dot(560., 180.), dot(660., 90.), dot(820., 120.)]),
            Mark::Frame(dot(240., -200.), dot(760., 90.)),
        ]
        .map(Arc::new)
        .into();
        board.shot_mut(1).size = "大特写";
        let slot = Slot {
            shot: 0,
            last: true,
        };
        board.picture_mut(slot).marks = vec![Arc::new(line(Layer::Ink, 0xd9372c, 0.))];
        board
    }

    fn dark(made: &Made, area: Area) -> usize {
        let Area { x, y, w, h } = area;
        let rows = made.0.pixels().chunks_exact(made.0.width() as usize);
        let side = |v: f32| (v * SHARP) as usize;
        rows.skip(side(y))
            .take(side(h))
            .flat_map(|r| &r[side(x)..side(x + w)])
            .filter(|p| p.red() < 128)
            .count()
    }

    #[test]
    fn a_page_has_the_picture_the_number_and_the_tag() {
        let board = sample();
        let made = page(&board, 0, Show::default(), false);
        let sheet = Sheet::new(&board, 0, false);
        assert_eq!(
            made.size(),
            ((sheet.w * 2.) as u32, (sheet.h * 2.).round() as u32)
        );
        let inside = |a: Area| Area {
            x: a.x + 3.,
            y: a.y + 3.,
            w: a.w - 6.,
            h: a.h - 6.,
        };
        assert!(dark(&made, inside(sheet.cells[0])) > 500);
        assert_eq!(dark(&made, inside(sheet.cells[2])), 0);
        let number = Area {
            x: 38.,
            y: sheet.cells[0].y + 8.,
            w: 30.,
            h: 24.,
        };
        assert!(dark(&made, number) > 20, "the number of the shot");
    }

    #[test]
    fn all_pages_match_the_individual_pages_in_order() {
        let mut board = sample();
        board.shot_mut(per(board.layout)).act = "她推开门，走进来。".into();
        let show = Show::default();
        let all = pages(&board, show, true).unwrap();
        assert_eq!(all.len(), 2);
        for (n, png) in all.into_iter().enumerate() {
            let single = page(&board, n, show, true).png().unwrap();
            assert!(png == single, "page {n}");
        }
    }

    #[test]
    fn all_pages_are_in_the_language_in_which_they_were_begun() {
        let board = sample();
        let show = Show::default();
        let chinese = lang::with(lang::Lang::Zh, || pages(&board, show, true).unwrap());
        lang::with(lang::Lang::En, || {
            let all = pages(&board, show, true).unwrap();
            assert!(all[0] == page(&board, 0, show, true).png().unwrap());
            assert!(all[0] != chinese[0]);
        });
    }

    #[test]
    fn what_is_hidden_is_not_copied() {
        let board = sample();
        let none = Show {
            draft: false,
            ink: false,
            marks: false,
            reference: false,
        };
        let count = |show| {
            let made = cell(&board, Slot::default(), show);
            made.0
                .pixels()
                .iter()
                .filter(|p| p.red() < 250 || p.blue() < 250)
                .count()
        };
        assert_eq!(count(none), 0);
        let one = [
            Show {
                draft: true,
                ..none
            },
            Show { ink: true, ..none },
            Show {
                marks: true,
                ..none
            },
        ];
        assert!(one.into_iter().all(|show| count(show) > 1000));
    }

    #[test]
    fn words_are_written_on_a_page_and_in_a_picture() {
        let mut board = sample();
        let empty = page(&board, 0, Show::default(), false);
        let shot = board.shot_mut(1);
        (shot.act, shot.say) = ("她推开门，走进来。".into(), "谁？".into());
        let made = page(&board, 0, Show::default(), false);
        let sheet = Sheet::new(&board, 0, false);
        assert_eq!(sheet.blocks.len(), 2);
        for block in &sheet.blocks {
            let line = Area {
                x: block.x,
                y: block.base - block.size,
                w: block.wide,
                h: block.size * 1.3,
            };
            assert!(dark(&made, line) > 20 && dark(&empty, line) == 0);
        }
        let slot = Slot {
            shot: 2,
            last: false,
        };
        let note = Note {
            at: Dot {
                x: 100.,
                y: 0.,
                p: 0.,
            },
            text: "推".into(),
            size: 60.,
            color: 0,
        };
        board.picture_mut(slot).marks = vec![Arc::new(Mark::Words(note))];
        let made = cell(&board, slot, Show::default());
        let place = |x: f32, y: f32| Area {
            x: x * 0.96,
            y: 270. + (y - 40.) * 0.96,
            w: 58.,
            h: 77.,
        };
        assert!(dark(&made, place(100., 0.)) > 200);
        assert_eq!(dark(&made, place(180., 0.)), 0);
        assert_eq!(dark(&made, place(100., 90.)), 0);
        assert_eq!(dark(&cell(&board, slot, Show::PLAIN), place(100., 0.)), 0);
    }

    #[test]
    fn for_a_program_a_picture_is_the_line_art_and_nothing_else() {
        let board = sample();
        let made = cell(&board, Slot::default(), Show::PLAIN);
        // The arrows are red and blue, the draft is light blue; the ink is grey.
        let color = |p: &PremultipliedColorU8| {
            let all = [p.red(), p.green(), p.blue()];
            all.iter().max().unwrap() - all.iter().min().unwrap() > 20
        };
        assert_eq!(made.0.pixels().iter().filter(|p| color(p)).count(), 0);
        let whole = Area {
            x: 0.,
            y: 0.,
            w: 960.,
            h: 540.,
        };
        assert!(dark(&made, whole) > 500);
    }

    #[test]
    fn a_picture_has_the_size_of_a_video() {
        let sizes = RATIOS.iter().enumerate().map(|(ratio, _)| {
            let board = Board {
                ratio,
                ..Default::default()
            };
            cell(&board, Slot::default(), Show::default()).size()
        });
        let sizes: Vec<_> = sizes.collect();
        assert_eq!(sizes[..2], [(1920, 1080), (1080, 1920)]);
        assert_eq!(sizes[4], (1920, 1920));
    }

    #[test]
    fn the_two_forms_of_a_copy_have_the_same_pixels() {
        let mut board = sample();
        board.ratio = 2;
        let made = cell(&board, Slot::default(), Show::default());
        let png = image::load_from_memory(&made.png().unwrap())
            .unwrap()
            .to_rgb8();
        let mut bmp = b"BM".to_vec();
        let dib = made.dib();
        bmp.extend((14 + dib.len() as u32).to_le_bytes());
        bmp.extend([0; 4]);
        bmp.extend(54u32.to_le_bytes());
        bmp.extend(dib);
        let bmp = image::load_from_memory(&bmp).unwrap().to_rgb8();
        assert!(png == bmp);
        assert_eq!(png.dimensions(), made.size());
    }

    /// Writes the pages to look at: `FT_SHEETS=<folder> cargo test -p storyboard --lib sheets_to_look_at -- --ignored`.
    #[test]
    #[ignore]
    fn sheets_to_look_at() {
        let folder = std::path::PathBuf::from(std::env::var_os("FT_SHEETS").unwrap());
        let mut board = sample();
        let act = "她推开门，慢慢走进 kitchen，停在桌边。窗外的雨声越来越大，灯闪了一下。";
        for n in 0..3 {
            let shot = board.shot_mut(n);
            (shot.time, shot.act, shot.say) =
                (25 + n as u32 * 5, act.repeat(n + 1), "「谁？」".into());
        }
        (board.film, board.scene, board.before) = ("雨夜的厨房".into(), "3".into(), 11);
        let sun = Light {
            sun: Dot {
                x: 150.,
                y: -180.,
                p: 0.5,
            },
            to: Dot {
                x: 520.,
                y: 20.,
                p: 0.5,
            },
            depth: Depth::Back,
            on: true,
        };
        let marks = &mut board.picture_mut(Slot::default()).marks;
        marks.push(Arc::new(Mark::Light(sun)));
        for (layout, name) in Layout::ALL {
            board.layout = layout;
            for (lines, end) in [(false, ""), (true, " lines")] {
                let png = page(&board, 0, Show::default(), lines).png().unwrap();
                std::fs::write(folder.join(format!("{name}{end}.png")), png).unwrap();
            }
            for n in 3..60 {
                board.shots.resize_with(n + 1, Arc::default);
                board.shots[n] = board.shots[n % 3].clone();
            }
            let began = std::time::Instant::now();
            let all = pages(&board, Show::default(), true).unwrap();
            let made = crate::pdf::file(&all).unwrap();
            println!(
                "{name}: {} pages, {:?}, {} KB",
                all.len(),
                began.elapsed(),
                made.len() / 1000
            );
            std::fs::write(folder.join(format!("{name}.pdf")), made).unwrap();
            board.shots.truncate(3);
        }
    }
}
