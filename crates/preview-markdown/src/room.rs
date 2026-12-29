//! How much of the memory the parser takes, known before it does.

/// The most bytes it has at once for what it finds in `text`, which with the blanks before it is `long` bytes long.
///
/// That is 48 bytes for each thing, in one row that is moved to another one twice as long whenever it is full. What it
/// finds is counted here by the characters that make it, and never as less than it is.
pub(crate) fn room(text: &str, long: usize) -> usize {
    const EACH: usize = 48;
    /// So many cells it adds to rows that are too short, and no more.
    const ADDED: usize = 1 << 18;
    let bytes = text.as_bytes();
    let (mut count, mut lines) = (16, 1);
    let (mut pipes, mut most_pipes) = (0usize, 0usize);
    let mut before = b'\n';
    // Letters that nothing has counted yet, which are one thing together.
    let mut has_letters = false;
    for (at, &byte) in bytes.iter().enumerate() {
        let is_alone = || matches!(bytes.get(at + 1), None | Some(b' ' | b'\t' | b'\r' | b'\n'));
        let own = match byte {
            // Its end, or the paragraph it is of.
            b'\n' => {
                lines += 1;
                pipes = 0;
                1
            }
            b'|' => {
                pipes += 1;
                most_pipes = most_pipes.max(pipes);
                1
            }
            // A list and an item in it.
            b'*' | b'-' | b'+' if is_alone() => 2,
            b'.' | b')' if before.is_ascii_digit() && is_alone() => 2,
            b'>' | b'[' | b']' | b'*' | b'_' | b'~' | b'&' | b'\\' => 1,
            b'`' if before != b'`' => 1,
            // An address in these is a link and its text.
            b'<' => 2,
            // Half of one may be left over as blanks.
            b'\t' => 1,
            _ => 0,
        };
        before = byte;
        if own == 0 || byte == b'\t' {
            count += own;
            has_letters |= byte != b'`';
        } else {
            count += own + usize::from(has_letters);
            has_letters = false;
        }
    }
    if most_pipes > 0 {
        // Each line may be a row.
        count += lines + ADDED.min((most_pipes + 1).saturating_mul(lines));
    }
    let mut row = (long / 32).max(128);
    let mut most = row;
    while row < count {
        most = row * 3;
        row *= 2;
    }
    most * EACH
}
