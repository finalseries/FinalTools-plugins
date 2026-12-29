//! The part of this that is in the process that reads the file.
//!
//! The file is handed over as it is before anything else is done with it. Only then is it taken apart, and only when
//! whoever has the windows asks for that: if it breaks this process, or keeps it for too long, they have the text already.

use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

use preview_text::encoding::{Chosen, Encoding};
use preview_text::kind::Kind;
use preview_text::Text;
use safe_read::worker::{Decoder, Extent, Input, Out, Problem, MAX_PART};
use safe_read::{Ask, Unit};

use crate::pack::pack;
use crate::parse::{read, LONGEST};
use crate::shot;

/// How long a document may take from when it is read until it is seen.
pub(crate) const TIME: Duration = Duration::from_secs(3);
/// What does not look at the clock is given so much more, and then ended with all of this process.
const MORE: Duration = Duration::from_millis(200);

pub(crate) const EXTENSIONS: &[&str] = &["md", "markdown", "mkd"];

/// Hands over the bytes of a document, what it says once that is asked for ([`ask`]), and then its pictures ([`shot::ask`]).
pub struct Markdown;

/// To have the document taken apart, in this encoding or in the one it is most likely in.
pub(crate) fn ask(encoding: Option<Encoding>) -> Ask {
    Ask::new(encoding.map_or("", Encoding::label).as_bytes())
}

impl Decoder for Markdown {
    fn extensions(&self) -> &'static [&'static str] {
        EXTENSIONS
    }

    fn is_text(&self, head: &[u8], extension: Option<&str>) -> bool {
        extension.is_some_and(|e| EXTENSIONS.contains(&e)) && Kind::of(head) != Kind::Other
    }

    fn unit(&self) -> Unit {
        Unit::Bytes
    }

    fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
        let size = input.size();
        let mut bytes = Vec::new();
        let shown = Text.hand_over(input, out, |part| {
            if size <= LONGEST {
                bytes.extend_from_slice(part);
            }
        })?;
        if size > LONGEST || shown == Extent::Part {
            return Ok(shown);
        }
        out.opens(input)?;
        loop {
            let Some(ask) = out.next(input, true) else {
                continue;
            };
            if shot::answer(&ask, input, out) {
                out.answer(false);
                continue;
            }
            let said = in_time(|| {
                let by = Instant::now() + TIME;
                let encoding = Encoding::of_label(ask.bytes()).unwrap_or_else(|| {
                    let system = Encoding::of_system();
                    Chosen::of(&bytes, false, system).encoding
                });
                let text = encoding.decode(&bytes, false).text;
                pack(&read(&text, bytes.len() as u64, by))
            });
            for part in said.chunks(MAX_PART) {
                out.part(part, 1, None);
            }
            out.answer(false);
        }
    }
}

/// Ends this process if that takes too long.
fn in_time<T>(what: impl FnOnce() -> T) -> T {
    let (done, is_done) = channel::<()>();
    std::thread::spawn(move || {
        if is_done.recv_timeout(TIME + MORE) == Err(RecvTimeoutError::Timeout) {
            std::process::exit(1);
        }
    });
    let what = what();
    drop(done);
    what
}
