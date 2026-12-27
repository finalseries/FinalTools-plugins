/// Where the input method's place in a text, in UTF-16, is in bytes.
pub(super) fn bytes(text: &str, units: usize) -> usize {
    let mut before = 0;
    for (at, c) in text.char_indices() {
        if before >= units {
            return at;
        }
        before += c.len_utf16();
    }
    text.len()
}

/// The other way round.
pub(super) fn units(text: &str, bytes: usize) -> usize {
    text[..bytes].encode_utf16().count()
}
