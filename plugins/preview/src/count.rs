//! Until there are decoders: reads files of every format to the end, and shows how many bytes that was.

use safe_read::kind::Format;
use safe_read::worker::{Decoder, Extent, Input, Out, Problem};

/// No file is read further.
const LIMIT: u64 = 256 << 20;
/// What it says is brought up to date after this much.
const STEP: u64 = 16 << 20;

pub struct Count;

impl Decoder for Count {
    fn formats(&self) -> &'static [Format] {
        &Format::ALL
    }

    fn is_text(&self, head: &[u8]) -> bool {
        !head.contains(&0)
    }

    fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
        let size = input.size();
        let mut piece = vec![0; 1 << 20];
        let (mut at, mut said) = (0, 0);
        while at < size.min(LIMIT) {
            let n = input.read_at(at, &mut piece)? as u64;
            at += n;
            if n == 0 || at - said >= STEP {
                said = at;
                out.part(at.to_string().as_bytes(), at, Some(size));
            }
            if n == 0 {
                break;
            }
        }
        if at != said {
            out.part(at.to_string().as_bytes(), at, Some(size));
        }
        Ok(if at < size {
            Extent::Part
        } else {
            Extent::Whole
        })
    }
}
