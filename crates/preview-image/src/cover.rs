//! The picture a file of another kind has inside, such as the cover of a song. It is as little to be trusted as a file of its
//! own: the decoders are the same, in the same process, and what they may take is less.

use std::sync::Arc;

use safe_read::kind::{by_head, Format};
use safe_read::worker::{Input, Out, Problem};

use crate::held::Held;
use crate::marks;
use crate::part::{self, bytes_of, Sheet, FULL, HEAD};
use crate::plan::Fit;
use crate::show::png;
use crate::turn::Turn;
use crate::wic;

/// Of the picture as it is stored.
pub const BYTES: usize = 32 << 20;
/// What it may take beside what any other picture may: there is something else to be done with the file.
const SPARED: u64 = 148 << 20;

/// One part as [`Held`] takes it, the right way up and with no side longer than `side`. None if it is no JPEG or PNG, which
/// all of them are, or is damaged or too large.
pub fn cover(input: &mut Input, out: &mut Out, bytes: Vec<u8>, side: u32) -> Option<Vec<u8>> {
    if bytes.len() > BYTES {
        return None;
    }
    let (shown, parts) = out.catch(|out| input.instead(bytes, |input| decode(input, out)));
    shown.ok()?;
    let mut parts = parts.into_iter().map(Arc::from);
    let mut held = Held::new(&parts.next()?)?;
    if !parts.all(|part| held.add(&part)) || !held.has_all() {
        return None;
    }
    Some(small(&held, side))
}

/// It does not move, whatever it says, and is shown whole or not at all.
fn decode(input: &mut Input, out: &mut Out) -> Result<(), Problem> {
    let format = by_head(input.head(), None);
    let marks = match format {
        Some(Format::Jpeg) => marks::jpeg(input)?,
        Some(Format::Png) => marks::png(input)?,
        _ => return Err(Problem::Unsupported),
    };
    let (width, height) = marks.size;
    if u64::from(width) * u64::from(height) > FULL {
        return Err(Problem::TooMuchMemory(FULL));
    }
    let fit = Fit {
        spare: SPARED,
        plays: false,
        ..Fit::ALL
    };
    match format {
        Some(Format::Png) => png(input, marks, out, &fit),
        _ => wic::show(input, Format::Jpeg, marks, out, &fit),
    }
}

fn small(held: &Held, side: u32) -> Vec<u8> {
    let (width, height) = held.size();
    let by = f64::from(side) / f64::from(width.max(height));
    let to = |n: u32| match by {
        by if by < 1.0 => ((f64::from(n) * by) as u32).max(1),
        _ => n,
    };
    let size = (to(width), to(height));
    let sheet = Sheet {
        size,
        held: size,
        turn: Turn::NONE,
        moves: false,
        ..held.sheet
    };
    let mut part = vec![0; HEAD + size.0 as usize * size.1 as usize * bytes_of(true)];
    part::begin(&mut part, &sheet, 0, size.1, true);
    held.draw(size, (0..size.0, 0..size.1), false, &mut part[HEAD..]);
    part
}
