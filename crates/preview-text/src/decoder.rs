//! The part of this that is in the process that reads the file.

use safe_read::worker::{Decoder, Extent, Input, Out, Problem};
use safe_read::Unit;

use crate::encoding::Encoding;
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
        match Kind::of(input.head()) {
            // It may be a film as well.
            Kind::Other if input.extension() == Some("ts") => return Err(Problem::Unsupported),
            Kind::Other => return Err(Problem::Damaged),
            Kind::Utf32 => return Err(Problem::Encoding),
            Kind::Marked(_) if Encoding::is_only_mark(input.head()) => return Err(Problem::NoText),
            Kind::Marked(_) | Kind::Wide(_) | Kind::Plain => {}
        }
        let size = input.size();
        let end = size.min(LIMIT);
        let (mut at, mut long) = (0, FIRST);
        let mut part = Vec::new();
        while at < end {
            let left = usize::try_from(end - at).unwrap_or(usize::MAX);
            part.resize(long.min(left), 0);
            let n = input.read_at(at, &mut part)?;
            if n == 0 {
                // It was cut meanwhile.
                break;
            }
            at += n as u64;
            out.part(&part[..n], at, Some(size));
            long = (long * 2).min(MOST);
        }
        Ok(if size > LIMIT {
            Extent::Part
        } else {
            Extent::Whole
        })
    }
}
