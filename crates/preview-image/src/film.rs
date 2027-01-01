//! Pictures that move, in the process that reads: each is made when it is asked for, from the ones before it. What is kept
//! does not grow with how many there are.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{BufReader, Cursor};
use std::sync::{Arc, Mutex, PoisonError};

use safe_read::worker::{Asks, Input, Out, Problem, Shown};

use crate::color::{Described, Dots, Paint};
use crate::file::{Failed, Tape};
use crate::part::{bytes_of, Sheet};
use crate::plan::{Costs, KEPT};
use crate::send::{self, Send};
use crate::show::Rows;

/// Shorter than this nobody means it: it is seen for [`USUAL`] then.
const SHORTEST: u64 = 20_000;
const USUAL: u64 = 100_000;

/// How long a picture is seen, in microseconds, if the file says so long.
fn seen_for(time: u64) -> u64 {
    if time < SHORTEST {
        USUAL
    } else {
        time
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

/// What becomes of a picture before the next one comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    Stays,
    /// It is as clear as glass where it was.
    Goes,
    /// What was there before is there again.
    Back,
}

/// What all of them are put on, blue first and with how much is seen of it.
struct Screen {
    size: (usize, usize),
    dots: Vec<u8>,
    before: Option<(Area, Option<Vec<u8>>)>,
}

impl Screen {
    fn new(size: (u32, u32)) -> Screen {
        let size = (size.0 as usize, size.1 as usize);
        Screen {
            size,
            dots: vec![0; size.0 * size.1 * 4],
            before: None,
        }
    }

    /// `between`: called now and then meanwhile.
    fn show(&self, out: &mut Out, sheet: Sheet, between: &mut dyn FnMut()) {
        if sheet.held == sheet.size {
            return send::all(out, &sheet, &self.dots, between);
        }
        let paint = Paint::new(Dots::Bgra, &Described::Nothing);
        let mut send = Send::new(out, sheet, paint, sheet.size);
        let rows = self.dots.chunks_exact(self.size.0 * 4);
        rows.for_each(|row| send.row(row));
        send.end();
    }

    fn clear(&mut self) {
        self.dots.fill(0);
        self.before = None;
    }

    fn inside(&self, area: Area) -> Area {
        let (x, y) = (area.x.min(self.size.0), area.y.min(self.size.1));
        Area {
            x,
            y,
            w: area.w.min(self.size.0 - x),
            h: area.h.min(self.size.1 - y),
        }
    }

    fn rows(&mut self, area: Area) -> impl Iterator<Item = &mut [u8]> {
        let row = self.size.0 * 4;
        let all = self.dots.chunks_exact_mut(row.max(1));
        let rows = all.skip(area.y).take(area.h);
        rows.map(move |r| &mut r[area.x * 4..][..area.w * 4])
    }

    /// The next picture comes there.
    fn begin(&mut self, area: Area, then: Then) {
        if let Some((area, saved)) = self.before.take() {
            match saved {
                Some(saved) => {
                    let from = saved.chunks_exact((area.w * 4).max(1));
                    let rows = self.rows(area).zip(from);
                    rows.for_each(|(to, from)| to.copy_from_slice(from));
                }
                None => self.rows(area).for_each(|row| row.fill(0)),
            }
        }
        let area = self.inside(area);
        self.before = match then {
            Then::Stays => None,
            Then::Goes => Some((area, None)),
            Then::Back => {
                let mut saved = Vec::with_capacity(area.w * area.h * 4);
                self.rows(area).for_each(|row| saved.extend_from_slice(row));
                Some((area, Some(saved)))
            }
        };
    }

    /// Row `y` of what is there, with three bytes a dot or four. `over`: what is under it is seen through it.
    fn put(&mut self, area: Area, y: usize, row: &[u8], clear: bool, over: bool) {
        let at = self.inside(area);
        if y >= at.h {
            return;
        }
        let from = ((area.y + y) * self.size.0 + at.x) * 4;
        let to = &mut self.dots[from..][..at.w * 4];
        if !clear {
            let dots = row.as_chunks::<3>().0;
            for (to, [b, g, r]) in to.as_chunks_mut::<4>().0.iter_mut().zip(dots) {
                *to = [*b, *g, *r, 255];
            }
        } else if over {
            let dots = row.as_chunks::<4>().0;
            for (to, dot) in to.as_chunks_mut::<4>().0.iter_mut().zip(dots) {
                match dot[3] {
                    255 => *to = *dot,
                    0 => {}
                    _ => *to = through(*dot, *to),
                }
            }
        } else {
            let length = to.len().min(row.len());
            to[..length].copy_from_slice(&row[..length]);
        }
    }
}

/// One dot on another, neither multiplied by how much is seen of it.
fn through(dot: [u8; 4], under: [u8; 4]) -> [u8; 4] {
    let seen = u32::from(dot[3]) * 255;
    let left = u32::from(under[3]) * (255 - u32::from(dot[3]));
    let all = seen + left;
    let mut made = [0; 4];
    for n in 0..3 {
        let sum = u32::from(dot[n]) * seen + u32::from(under[n]) * left;
        made[n] = ((sum + all / 2) / all) as u8;
    }
    made[3] = ((all + 127) / 255) as u8;
    made
}

/// The pictures of one file, one after another.
trait Reel {
    /// Puts the next one on the screen, and says how long it is seen. None at the end.
    fn next(&mut self, screen: &mut Screen) -> Result<Option<u64>, Problem>;

    /// Whether there is another one after that.
    fn has_more(&mut self) -> Result<bool, Problem>;

    /// Begins with those that were asked for since, if they can be made while another one is handed over.
    fn begin_more(&mut self) {}

    /// From the first one on again, and never more than so many of them, if it is said how many.
    fn rewind(&mut self, most: Option<u32>) -> Result<(), Problem>;

    /// How often all of them are seen. None for ever.
    fn plays(&self) -> Option<u32>;

    /// Whether what is shown first is none of them.
    fn begins_with_another(&self) -> bool {
        false
    }
}

/// What a format takes beside what it hands over: what all of them are on, and what comes back when one goes.
pub fn costs(each: f64) -> Costs {
    Costs {
        base: 14 << 20,
        each: 8.0 + each,
    }
}

/// How many pictures of a WebP are decoded at a time: never more than are to be ready. One alone takes longer than a film
/// has for it.
pub fn at_once(size: (u32, u32)) -> usize {
    if u64::from(size.0) * u64::from(size.1) <= 4_000_000 {
        2
    } else {
        1
    }
}

pub enum Of<'a> {
    Gif,
    Png(&'a Described),
    WebP(&'a Described),
}

/// Goes on after the first picture, for as long as somebody asks for more. With `first` that one is shown here as well.
pub fn play(
    input: &mut Input,
    out: &mut Out,
    sheet: Sheet,
    of: Of,
    first: bool,
) -> Result<(), Problem> {
    input.keep(KEPT)?;
    let asks = out.asks();
    let input = RefCell::new(input);
    let mut screen = Screen::new(sheet.size);
    let mut reel: Box<dyn Reel> = match of {
        Of::Gif => Box::new(Gif::new(&input)?),
        Of::Png(described) => Box::new(Png::new(&input, described)?),
        Of::WebP(described) => {
            let k = at_once(sheet.size);
            Box::new(WebP::new(&input, described, &asks, k, sheet.size)?)
        }
    };
    // How many of this round were seen, and which round it is.
    let (mut count, mut round) = (0, 1_u64);
    let mut time = 0;
    if first || !reel.begins_with_another() {
        time = reel.next(&mut screen)?.ok_or(Problem::Damaged)?;
        count = 1;
        if first {
            screen.show(out, sheet, &mut || {});
        }
        if !reel.has_more()? {
            return Ok(());
        }
    }
    out.moves(&mut input.borrow_mut(), time)?;
    // How many there are before one that is damaged.
    let mut whole = None;
    let mut again = false;
    loop {
        asks.take(|| input.borrow_mut().rest());
        if std::mem::take(&mut again) {
            reel.rewind(whole)?;
            screen.clear();
            count = 0;
        }
        let made = match reel.next(&mut screen) {
            Ok(Some(time)) => {
                count += 1;
                let more = whole.is_none_or(|n| count < n).then(|| reel.has_more());
                Some((time, more.unwrap_or(Ok(false))))
            }
            Ok(None) | Err(Problem::Damaged) => None,
            Err(problem) => return Err(problem),
        };
        let ends = match &made {
            Some((_, Ok(more))) => !more,
            Some((_, Err(Problem::Damaged))) | None => {
                // One alone does not move.
                if count < 2 {
                    return Err(Problem::Damaged);
                }
                whole = Some(count);
                true
            }
            Some((_, Err(problem))) => return Err(*problem),
        };
        let last = ends && reel.plays().is_some_and(|n| round >= u64::from(n));
        if ends {
            again = true;
            round = if last { 1 } else { round + 1 };
        }
        let shown = |time| Shown {
            time,
            last,
            lost: whole.is_some(),
        };
        match made {
            Some((time, _)) => {
                screen.show(out, sheet, &mut || reel.begin_more());
                out.frame(shown(time));
            }
            // The one before it was the last.
            None if last => out.frame(shown(0)),
            // The first one is what was asked for.
            None => asks.give(1),
        }
    }
}

type Shared<'c, 'a, 'b> = &'c RefCell<&'a mut Input<'b>>;

/// <https://www.w3.org/Graphics/GIF/spec-gif89a.txt>
struct Gif<'c, 'a, 'b> {
    input: Shared<'c, 'a, 'b>,
    decoder: gif::Decoder<BufReader<Tape<'c, 'a, 'b>>>,
    failed: Failed,
    paint: Option<Paint>,
    /// The next one was looked at, and whether it is there.
    looked: Option<bool>,
    list: Vec<u8>,
}

impl<'c, 'a, 'b> Gif<'c, 'a, 'b> {
    fn new(input: Shared<'c, 'a, 'b>) -> Result<Gif<'c, 'a, 'b>, Problem> {
        let (decoder, failed) = Gif::open(input)?;
        Ok(Gif {
            input,
            decoder,
            failed,
            paint: None,
            looked: None,
            list: Vec::new(),
        })
    }

    #[allow(clippy::type_complexity)]
    fn open(
        input: Shared<'c, 'a, 'b>,
    ) -> Result<(gif::Decoder<BufReader<Tape<'c, 'a, 'b>>>, Failed), Problem> {
        let (tape, failed) = Tape::new(input);
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::Indexed);
        options.set_memory_limit(gif::MemoryLimit::Bytes((64 << 20).try_into().unwrap()));
        let decoder = options.read_info(tape).map_err(|_| failed.why())?;
        Ok((decoder, failed))
    }
}

impl Reel for Gif<'_, '_, '_> {
    fn has_more(&mut self) -> Result<bool, Problem> {
        if let Some(is) = self.looked {
            return Ok(is);
        }
        let next = self.decoder.next_frame_info();
        let is = next.map_err(|_| self.failed.why())?.is_some();
        self.looked = Some(is);
        Ok(is)
    }

    fn next(&mut self, screen: &mut Screen) -> Result<Option<u64>, Problem> {
        if !self.has_more()? {
            return Ok(None);
        }
        self.looked = None;
        let frame = self.decoder.current_frame_info().ok_or(Problem::Damaged)?;
        let area = Area {
            x: frame.left.into(),
            y: frame.top.into(),
            w: frame.width.into(),
            h: frame.height.into(),
        };
        let (clear, delay) = (frame.transparent, frame.delay);
        let then = match frame.dispose {
            gif::DisposalMethod::Any | gif::DisposalMethod::Keep => Then::Stays,
            gif::DisposalMethod::Background => Then::Goes,
            gif::DisposalMethod::Previous => Then::Back,
        };
        let length = area.w * area.h;
        if length == 0 || length > 64 << 20 {
            return Err(Problem::Damaged);
        }
        let paint = self.paint.get_or_insert_with(|| {
            let profile = self.decoder.icc_profile().map(<[u8]>::to_vec);
            let described = profile.map_or(Described::Nothing, Described::Icc);
            Paint::new(Dots::Rgb, &described)
        });
        let list = self.decoder.palette().map_err(|_| Problem::Damaged)?;
        paint.row(&list[..list.len() / 3 * 3], &mut self.list);
        let mut colours = [[0, 0, 0, 255_u8]; 256];
        for (to, [b, g, r]) in colours.iter_mut().zip(self.list.as_chunks::<3>().0) {
            *to = [*b, *g, *r, 255];
        }
        if let Some(clear) = clear {
            colours[usize::from(clear)] = [0; 4];
        }
        let mut dots = vec![0; length];
        let read = self.decoder.read_into_buffer(&mut dots);
        read.map_err(|_| self.failed.why())?;
        screen.begin(area, then);
        let mut row = vec![0; area.w * 4];
        for (y, dots) in dots.chunks_exact(area.w).enumerate() {
            for (to, dot) in row.as_chunks_mut::<4>().0.iter_mut().zip(dots) {
                *to = colours[usize::from(*dot)];
            }
            screen.put(area, y, &row, true, true);
        }
        Ok(Some(seen_for(u64::from(delay) * 10_000)))
    }

    fn rewind(&mut self, _: Option<u32>) -> Result<(), Problem> {
        (self.decoder, self.failed) = Gif::open(self.input)?;
        self.looked = None;
        Ok(())
    }

    /// Once, and then as often again as it says.
    fn plays(&self) -> Option<u32> {
        match self.decoder.repeat() {
            gif::Repeat::Infinite => None,
            gif::Repeat::Finite(n) => Some(u32::from(n) + 1),
        }
    }
}

/// <https://www.w3.org/TR/png-3/#apng-frame-based-animation>
struct Png<'c, 'a, 'b> {
    input: Shared<'c, 'a, 'b>,
    reader: png::Reader<BufReader<Tape<'c, 'a, 'b>>>,
    failed: Failed,
    rows: Rows,
    paint: Paint,
    /// How many there are, and how many were seen.
    count: u32,
    at: u32,
    plays: u32,
    another: bool,
    /// The reader is at the next one.
    looked: bool,
}

impl<'c, 'a, 'b> Png<'c, 'a, 'b> {
    fn new(input: Shared<'c, 'a, 'b>, described: &Described) -> Result<Png<'c, 'a, 'b>, Problem> {
        let (reader, failed) = Png::open(input)?;
        let info = reader.info();
        let moves = info.animation_control.ok_or(Problem::Damaged)?;
        let another = info.frame_control.is_none();
        let rows = Rows::new(&reader, described);
        Ok(Png {
            paint: Paint::new(rows.dots, described),
            rows,
            input,
            reader,
            failed,
            count: moves.num_frames,
            at: 0,
            plays: moves.num_plays,
            another,
            looked: !another,
        })
    }

    #[allow(clippy::type_complexity)]
    fn open(
        input: Shared<'c, 'a, 'b>,
    ) -> Result<(png::Reader<BufReader<Tape<'c, 'a, 'b>>>, Failed), Problem> {
        let (tape, failed) = Tape::new(input);
        let limits = png::Limits { bytes: 64 << 20 };
        let mut decoder = png::Decoder::new_with_limits(tape, limits);
        decoder.set_ignore_text_chunk(true);
        decoder.set_ignore_iccp_chunk(true);
        decoder.set_transformations(png::Transformations::EXPAND);
        let reader = decoder.read_info().map_err(|_| failed.why())?;
        Ok((reader, failed))
    }
}

impl Reel for Png<'_, '_, '_> {
    fn has_more(&mut self) -> Result<bool, Problem> {
        if self.at >= self.count {
            return Ok(false);
        }
        if !self.looked {
            let next = self.reader.next_frame_info();
            next.map_err(|_| self.failed.why())?;
            self.looked = true;
        }
        Ok(true)
    }

    fn next(&mut self, screen: &mut Screen) -> Result<Option<u64>, Problem> {
        if !self.has_more()? {
            return Ok(None);
        }
        self.looked = false;
        let frame = self.reader.info().frame_control.ok_or(Problem::Damaged)?;
        let length = self.reader.output_buffer_size().ok_or(Problem::Damaged)?;
        let mut dots = vec![0; length];
        let read = self.reader.next_frame(&mut dots);
        let read = read.map_err(|_| self.failed.why())?;
        self.at += 1;
        let area = Area {
            x: frame.x_offset as usize,
            y: frame.y_offset as usize,
            w: frame.width as usize,
            h: frame.height as usize,
        };
        let then = match frame.dispose_op {
            png::DisposeOp::None => Then::Stays,
            png::DisposeOp::Background => Then::Goes,
            png::DisposeOp::Previous => Then::Back,
        };
        screen.begin(area, then);
        // Those of one that is interlaced are as far apart as those of the whole.
        let from = if self.reader.info().interlaced {
            length / self.reader.info().height.max(1) as usize
        } else {
            read.line_size
        };
        let over = frame.blend_op == png::BlendOp::Over;
        let mut row = Vec::new();
        for (y, dots) in dots.chunks_exact(from).take(area.h).enumerate() {
            self.paint
                .row(self.rows.plain(&dots[..read.line_size]), &mut row);
            screen.put(area, y, &row, self.rows.is_clear(), over);
        }
        let by = match frame.delay_den {
            0 => 100,
            by => u64::from(by),
        };
        let time = u64::from(frame.delay_num) * 1_000_000 / by;
        Ok(Some(seen_for(time)))
    }

    fn rewind(&mut self, _: Option<u32>) -> Result<(), Problem> {
        (self.reader, self.failed) = Png::open(self.input)?;
        (self.at, self.looked) = (0, !self.another);
        Ok(())
    }

    fn plays(&self) -> Option<u32> {
        (self.plays > 0).then_some(self.plays)
    }

    fn begins_with_another(&self) -> bool {
        self.another
    }
}

/// <https://www.rfc-editor.org/rfc/rfc9649#name-animation>. Its pictures do not need each other to be decoded, only to be
/// put together, so the next ones are begun as soon as they are asked for.
struct WebP<'c, 'a, 'b> {
    input: Shared<'c, 'a, 'b>,
    described: Arc<Described>,
    asks: Arc<Asks>,
    at_once: usize,
    size: (u32, u32),
    /// Where the file says that it ends, which may be before it does or, if some of it is missing, after.
    end: u64,
    plays: u32,
    /// Where the first one is, the next one to decode with its number, and what is behind the one that is seen.
    first: u64,
    next: (u64, u32),
    behind: u64,
    most: Option<u32>,
    /// Those that are being decoded, in order.
    coming: VecDeque<Coming>,
    /// There is one that is damaged among them, and none is begun after it.
    stuck: bool,
}

struct Coming {
    number: u32,
    behind: u64,
    made: Made,
}

type Made = Arc<Mutex<Option<Result<Picture, Problem>>>>;

/// One of them by itself.
struct Picture {
    area: Area,
    time: u64,
    then: Then,
    over: bool,
    clear: bool,
    dots: Vec<u8>,
}

/// Where the inside of a piece is, and how long.
type Piece = (u64, u64);

const HEAD: usize = 16;

impl<'c, 'a, 'b> WebP<'c, 'a, 'b> {
    fn new(
        input: Shared<'c, 'a, 'b>,
        described: &Described,
        asks: &Arc<Asks>,
        at_once: usize,
        size: (u32, u32),
    ) -> Result<WebP<'c, 'a, 'b>, Problem> {
        let mut length = [0; 4];
        input.borrow_mut().read_at(4, &mut length)?;
        let mut film = WebP {
            input,
            described: Arc::new(described.clone()),
            asks: asks.clone(),
            at_once,
            size,
            end: u64::from(u32::from_le_bytes(length)) + 8,
            plays: 1,
            first: 12,
            next: (12, 0),
            behind: 12,
            most: None,
            coming: VecDeque::new(),
            stuck: false,
        };
        let plays = film.find(b"ANIM", 12)?;
        if let Some((at, length @ 6..)) = plays {
            let mut bytes = [0; 2];
            input.borrow_mut().read_at(at + 4, &mut bytes)?;
            film.plays = u16::from_le_bytes(bytes).into();
            film.first = at + length + (length & 1);
        }
        Ok(film)
    }

    /// The next piece of that kind from there on. It is damaged if its end is not there, and so is a file that ends before
    /// it says so. What is behind that end is no part of it.
    fn find(&self, kind: &[u8; 4], mut at: u64) -> Result<Option<Piece>, Problem> {
        let mut input = self.input.borrow_mut();
        let there = input.size();
        let end = self.end.min(there);
        loop {
            // The byte that makes the last one even is left out by some.
            if self.end <= there && (at == end || at == end + 1) {
                return Ok(None);
            }
            let mut head = [0; 8];
            if at + 8 > end || input.read_at(at, &mut head)? < 8 {
                return Err(Problem::Damaged);
            }
            let [a, b, c, d, length @ ..] = head;
            let length = u64::from(u32::from_le_bytes(length));
            at += 8;
            if [a, b, c, d] == *kind {
                if at + length > end {
                    return Err(Problem::Damaged);
                }
                return Ok(Some((at, length)));
            }
            at += length + (length & 1);
        }
    }

    /// Reads the next one and has it decoded.
    fn begin(&mut self) -> Result<(), Problem> {
        let mut found = Ok(None);
        if self.most.is_none_or(|n| self.next.1 < n) {
            found = self.find(b"ANMF", self.next.0);
        }
        if let (Ok(None), 1..) = (&found, self.next.1) {
            self.next = (self.first, 0);
            found = self.find(b"ANMF", self.first);
        }
        let number = self.next.1;
        let made = Made::default();
        let mut behind = self.next.0;
        let mut next = self.next;
        let bytes = match found {
            Ok(Some((at, length))) if (24..=KEPT).contains(&length) => {
                behind = at + length + (length & 1);
                next = (behind, number + 1);
                let mut bytes = vec![0; length as usize];
                let read = self.input.borrow_mut().read_at(at, &mut bytes)?;
                (read == bytes.len()).then_some(bytes)
            }
            Err(problem) if problem != Problem::Damaged => return Err(problem),
            _ => None,
        };
        match bytes {
            Some(bytes) => {
                let (to, asks) = (made.clone(), self.asks.clone());
                let (described, size) = (self.described.clone(), self.size);
                std::thread::Builder::new()
                    .name("decode".into())
                    .spawn(move || {
                        let decode = || decode(&bytes, &described, size);
                        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(decode));
                        let made = made.unwrap_or(Err(Problem::Damaged));
                        *to.lock().unwrap_or_else(PoisonError::into_inner) = Some(made);
                        asks.nudge();
                    })
                    .map_err(|_| Problem::TooMuchMemory(256 << 20))?;
            }
            None => {
                self.stuck = true;
                *made.lock().unwrap_or_else(PoisonError::into_inner) = Some(Err(Problem::Damaged));
            }
        }
        self.coming.push_back(Coming {
            number,
            behind,
            made,
        });
        // Not before: if anything went wrong up to here this one is still to come.
        self.next = next;
        Ok(())
    }
}

/// A picture as a file of its own, for a decoder that knows such ones: <https://www.rfc-editor.org/rfc/rfc9649#section-2.7>
fn decode(piece: &[u8], described: &Described, size: (u32, u32)) -> Result<Picture, Problem> {
    let (head, inside) = piece.split_at_checked(HEAD).ok_or(Problem::Damaged)?;
    let number = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], 0]);
    let (w, h) = (number(6) + 1, number(9) + 1);
    let area = Area {
        x: number(0) as usize * 2,
        y: number(3) as usize * 2,
        w: w as usize,
        h: h as usize,
    };
    if area.x + area.w > size.0 as usize || area.y + area.h > size.1 as usize {
        return Err(Problem::Damaged);
    }
    let mut file = b"RIFF\0\0\0\0WEBP".to_vec();
    if inside.starts_with(b"ALPH") {
        file.extend(b"VP8X\x0A\0\0\0\x10\0\0\0");
        file.extend(&(w - 1).to_le_bytes()[..3]);
        file.extend(&(h - 1).to_le_bytes()[..3]);
    }
    file.extend(inside);
    let length = (file.len() - 8) as u32;
    file[4..8].copy_from_slice(&length.to_le_bytes());
    let wrong = |_| Problem::Damaged;
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(file)).map_err(wrong)?;
    if decoder.dimensions() != (w, h) || decoder.is_animated() {
        return Err(Problem::Damaged);
    }
    let clear = decoder.has_alpha();
    let mut dots = vec![0; decoder.output_buffer_size().ok_or(Problem::Damaged)?];
    decoder.read_image(&mut dots).map_err(wrong)?;
    let paint = Paint::new(if clear { Dots::Rgba } else { Dots::Rgb }, described);
    let mut made = Vec::new();
    for row in dots.chunks_exact_mut(area.w * bytes_of(clear)) {
        paint.row(row, &mut made);
        row.copy_from_slice(&made);
    }
    let how = head[15];
    Ok(Picture {
        area,
        time: seen_for(u64::from(number(12)) * 1_000),
        then: if how & 1 != 0 {
            Then::Goes
        } else {
            Then::Stays
        },
        over: how & 2 == 0,
        clear,
        dots,
    })
}

impl Reel for WebP<'_, '_, '_> {
    fn has_more(&mut self) -> Result<bool, Problem> {
        Ok(self.find(b"ANMF", self.behind)?.is_some())
    }

    fn next(&mut self, screen: &mut Screen) -> Result<Option<u64>, Problem> {
        let made = loop {
            // This one, and those that are asked for besides.
            let mut wanted = 1;
            self.asks.wait(|more| {
                wanted = self.at_once.min(1 + more as usize);
                true
            });
            while self.coming.len() < wanted && !self.stuck {
                self.begin()?;
            }
            let (count, stuck) = (self.coming.len(), self.stuck);
            let Some(first) = self.coming.front() else {
                return Err(Problem::Damaged);
            };
            let made = || first.made.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(made) = made().take() {
                self.behind = first.behind;
                break made;
            }
            self.asks.wait(|more| {
                let more = self.at_once.min(1 + more as usize) > count && !stuck;
                more || made().is_some()
            });
        };
        self.coming.pop_front();
        let picture = made?;
        screen.begin(picture.area, picture.then);
        let row = picture.area.w * bytes_of(picture.clear);
        for (y, row) in picture.dots.chunks_exact(row).enumerate() {
            screen.put(picture.area, y, row, picture.clear, picture.over);
        }
        Ok(Some(picture.time))
    }

    fn begin_more(&mut self) {
        let mut wanted = 0;
        self.asks.wait(|more| {
            wanted = self.at_once.min(more as usize);
            true
        });
        while self.coming.len() < wanted && !self.stuck {
            // What is wrong is found again when it is this one's turn.
            if self.begin().is_err() {
                break;
            }
        }
    }

    fn rewind(&mut self, most: Option<u32>) -> Result<(), Problem> {
        let is_there = self.coming.front().is_some_and(|c| c.number == 0);
        if !is_there || self.stuck || most != self.most {
            self.coming.clear();
            self.next = (self.first, 0);
        }
        (self.stuck, self.most) = (false, most);
        Ok(())
    }

    fn plays(&self) -> Option<u32> {
        (self.plays > 0).then_some(self.plays)
    }
}
