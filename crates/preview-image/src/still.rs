//! A picture that is a part of something else, such as a document: in the size it is seen in there, the right way up, with what
//! is behind it where it can be seen through. It never moves, and of several there is only the first or the main one.
//!
//! It is as little to be trusted as a file that was chosen, and made by the same decoders in the same process. How large it is
//! made is known before any of it is decoded, so one that is far larger takes hardly more memory than what is seen of it.

use std::sync::Arc;

use safe_read::kind::Format;
use safe_read::reason::Limit;
use safe_read::worker::{Decoder, Input, Out, Problem, MAX_PART};

use crate::body::back;
use crate::held::Held;
pub use crate::plan::fit;
use crate::plan::{Fit, DOTS, ROOM};
use crate::show::{decode, format_of, Pictures};

/// So many rows are handed over at a time, if they fit.
const ROWS: usize = 256;

/// How one is wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want {
    /// No wider than this, and with no more dots.
    pub wide: u32,
    pub dots: u64,
    /// So many bytes of the memory are taken by something else.
    pub spare: u64,
}

/// One that was made.
pub struct Still {
    held: Held,
}

/// How many rows are in each part of [`Still::send`], but for the last one.
pub fn rows(wide: u32) -> usize {
    (MAX_PART / (wide.max(1) as usize * 4)).clamp(1, ROWS)
}

/// Whether a file with that extension should be a picture that is shown.
fn is_picture(extension: &str) -> bool {
    let format = Format::of_extension(extension);
    format.is_some_and(|format| Pictures.formats().contains(&format))
}

/// Makes the picture of that file. Nothing is handed over yet. [`Problem::Over`] is said of one that is too large whatever there
/// is room for, and [`Problem::TooMuchMemory`] of one there may be room for another time.
pub fn make(input: &mut Input, out: &mut Out, want: &Want) -> Result<Still, Problem> {
    let known = format_of(input.head()).filter(|f| Pictures.formats().contains(f));
    let Some(format) = known else {
        // One that says it is a picture is a damaged one.
        let says = input.extension().is_some_and(is_picture);
        return Err(if says && format_of(input.head()).is_none() {
            Problem::Damaged
        } else {
            Problem::Unsupported
        });
    };
    if !Pictures.has_support(format) {
        return Err(Problem::Unsupported);
    }
    let fit = Fit {
        wide: want.wide,
        dots: want.dots,
        spare: want.spare,
        plays: false,
    };
    let (shown, parts) = out.catch(|out| decode(input, format, out, &fit));
    shown.map_err(|problem| match problem {
        Problem::Over(Limit::Picture { dots, .. }) if dots < DOTS => Problem::TooMuchMemory(ROOM),
        problem => problem,
    })?;
    let mut parts = parts.into_iter().map(Arc::from);
    let first = parts.next().ok_or(Problem::Damaged)?;
    let mut held = Held::new(&first).ok_or(Problem::Damaged)?;
    if !parts.all(|part| held.add(&part)) || !held.has_all() {
        return Err(Problem::Damaged);
    }
    Ok(Still { held })
}

impl Still {
    /// How large it is in the file, the right way up.
    pub fn whole(&self) -> (u32, u32) {
        self.held.size()
    }

    /// How large it was made. It is never larger than in the file.
    pub fn size(&self) -> (u32, u32) {
        self.held.held()
    }

    /// How many pictures the file has, and which of them this is, from 1 on.
    pub fn place(&self) -> (u32, u32) {
        (self.held.sheet.count, self.held.sheet.which)
    }

    /// The file has it move.
    pub fn moves(&self) -> bool {
        self.held.sheet.moves
    }

    /// Hands it over in parts of so many [`rows`], with four bytes a dot, blue first. Nothing can be seen through it: what is
    /// behind it are squares with sides of that many dots.
    pub fn send(self, out: &mut Out, square: u32) {
        let (wide, high) = self.size();
        let most = rows(wide) as u32;
        let is_clear = self.held.is_clear();
        let mut made = Vec::new();
        for y in (0..high).step_by(most as usize) {
            let some = y..high.min(y + most);
            made.resize(wide as usize * some.len() * 4, 0);
            self.held
                .draw((wide, high), (0..wide, some.clone()), false, &mut made);
            if is_clear {
                back(&mut made, wide as usize, (0, y), square.max(1));
            }
            out.part(&made, some.end.into(), Some(high.into()));
        }
    }
}
