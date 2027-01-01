//! The part of this that is in the process that reads the file.

use safe_read::worker::{Decoder, Extent, Input, Out, Problem};
use safe_read::Unit;

use crate::kind::Kind;

/// So much of a file is shown, from its beginning.
pub const LIMIT: u64 = 8 << 20;
/// The first part is small, so that something of a file that comes slowly is seen soon.
const FIRST: usize = 64 << 10;
const MOST: usize = 1 << 20;

/// What has one of these extensions is text, or else damaged. Those of the languages that are coloured first.
const EXTENSIONS: &[&str] = &[
    "c", "h", "cpp", "hpp", "cs", "java", "kt", "swift", "go", "rs", "py", "rb", "php", "js",
    "mjs", "jsx", "ts", "tsx", "css", "scss", "html", "htm", "xml", "svg", "json", "yaml", "yml",
    "toml", "ini", "cfg", "conf", "sql", "sh", "ps1", "bat", "cmd", "lua", "r", "dart", "diff",
    "patch", "md", // And those that are not.
    "txt", "log", "csv", "tsv", "srt", "vtt", "tex", "adoc", "rst", "ipynb",
];

/// Hands over the bytes of a text as they are.
pub struct Text;

impl Decoder for Text {
    fn extensions(&self) -> &'static [&'static str] {
        EXTENSIONS
    }

    /// Also when it cannot be shown: [`Text::show`] says why.
    fn is_text(&self, head: &[u8], extension: Option<&str>) -> bool {
        // Text by its bytes, and none by what is to be seen of it.
        extension != Some("rtf") && Kind::of(head) != Kind::Other
    }

    fn unit(&self) -> Unit {
        Unit::Bytes
    }

    fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
        self.hand_over(input, out, |_| {})
    }
}

impl Text {
    /// All that [`Text::show`] does, and has `also` see the bytes.
    pub fn hand_over(
        &self,
        input: &mut Input,
        out: &mut Out,
        mut also: impl FnMut(&[u8]),
    ) -> Result<Extent, Problem> {
        match Kind::of(input.head()) {
            // It may be a film as well.
            Kind::Other if input.extension() == Some("ts") => return Err(Problem::Unsupported),
            Kind::Other => return Err(Problem::Damaged),
            Kind::Utf32 => return Err(Problem::Encoding),
            Kind::Marked(encoding) if encoding.mark() == input.head() => {
                return Err(Problem::NoText)
            }
            Kind::Marked(_) | Kind::Wide(_) | Kind::Plain => {}
        }
        let size = input.size();
        hand_over(
            size,
            |at, into| Ok(input.read_at(at, into)?),
            |bytes, shown| {
                also(bytes);
                out.part(bytes, shown, Some(size));
            },
        )
    }
}

/// The first [`LIMIT`] bytes of `size`, in parts, each with how much there was up to its end.
fn hand_over(
    size: u64,
    mut read: impl FnMut(u64, &mut [u8]) -> Result<usize, Problem>,
    mut tell: impl FnMut(&[u8], u64),
) -> Result<Extent, Problem> {
    let end = size.min(LIMIT);
    let (mut at, mut long) = (0, FIRST);
    let mut part = Vec::new();
    while at < end {
        let left = usize::try_from(end - at).unwrap_or(usize::MAX);
        part.resize(long.min(left), 0);
        let n = read(at, &mut part)?;
        if n == 0 {
            // The file was cut meanwhile.
            break;
        }
        at += n as u64;
        tell(&part[..n], at);
        long = (long * 2).min(MOST);
    }
    Ok(if at < size {
        Extent::Part
    } else {
        Extent::Whole
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of a file that was said to have `size` bytes and has `there`: how much is told, and as what.
    fn told(size: u64, there: u64) -> (u64, Extent) {
        let mut all = 0;
        let read = |at: u64, into: &mut [u8]| {
            let left = usize::try_from(there.saturating_sub(at)).unwrap();
            Ok(left.min(into.len()))
        };
        let extent = hand_over(size, read, |bytes, shown| {
            all += bytes.len() as u64;
            assert_eq!(all, shown);
        });
        (all, extent.unwrap())
    }

    #[test]
    fn what_is_not_all_there_is_said_to_be_a_part() {
        for size in [1, FIRST as u64, FIRST as u64 + 1, LIMIT] {
            assert_eq!(told(size, size), (size, Extent::Whole));
            // It was cut while it was read.
            assert_eq!(told(size, size - 1), (size - 1, Extent::Part));
            assert_eq!(told(size, 0), (0, Extent::Part));
        }
        assert_eq!(told(LIMIT + 1, LIMIT + 1), (LIMIT, Extent::Part));
    }
}
