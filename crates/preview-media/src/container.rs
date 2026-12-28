//! What a file holds its pictures and sound in, by its first bytes. Nothing else is handed to Windows: what is a list of
//! addresses, whatever its extension, is not played.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    /// Also MOV and 3GP.
    Mp4,
    /// Also WebM.
    Matroska,
    /// WMV and WMA.
    Asf,
    Avi,
    Wave,
    /// MPG.
    Program,
    /// TS, and M2TS with its four bytes more.
    Transport,
    Mp3,
    Adts,
    Flac,
    Ogg,
}

impl Container {
    /// The extension Windows knows it by: that of the file may be another one's.
    pub fn extension(self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::Matroska => "mkv",
            Container::Asf => "wmv",
            Container::Avi => "avi",
            Container::Wave => "wav",
            Container::Program => "mpg",
            Container::Transport => "ts",
            Container::Mp3 => "mp3",
            Container::Adts => "aac",
            Container::Flac => "flac",
            Container::Ogg => "ogg",
        }
    }

    /// `head` is the first 4,096 bytes, or all there are. What begins with a tag is told by what comes `after` it.
    pub fn of(head: &[u8], after: Option<&[u8]>) -> Option<Container> {
        // Some of these names are words that a text may begin with.
        if is_text(head) {
            return None;
        }
        let found = match head {
            [w, x, y, z, a, b, c, d, ..]
                if is_box([*a, *b, *c, *d]) && is_length([*w, *x, *y, *z]) =>
            {
                Container::Mp4
            }
            [0x1A, 0x45, 0xDF, 0xA3, ..] => Container::Matroska,
            [0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, ..] => Container::Asf,
            [b'R', b'I', b'F', b'F', _, _, _, _, b'A', b'V', b'I', b' ', ..] => Container::Avi,
            [b'R', b'I', b'F', b'F' | b'X', _, _, _, _, b'W', b'A', b'V', b'E', ..]
            | [b'R', b'F', b'6', b'4', _, _, _, _, b'W', b'A', b'V', b'E', ..] => Container::Wave,
            [0, 0, 1, 0xBA | 0xB3, ..] => Container::Program,
            [b'f', b'L', b'a', b'C', ..] => Container::Flac,
            [b'O', b'g', b'g', b'S', ..] => Container::Ogg,
            [b'I', b'D', b'3', ..] => match after.map(|after| Container::of(after, None)) {
                Some(Some(found)) => found,
                _ => Container::Mp3,
            },
            _ if is_transport(head) => Container::Transport,
            // Something else may be before the first one.
            _ => return frames(head),
        };
        Some(found)
    }
}

/// The kinds of boxes one of these begins with: <https://developer.apple.com/documentation/quicktime-file-format>
fn is_box(kind: [u8; 4]) -> bool {
    matches!(
        &kind,
        b"ftyp" | b"moov" | b"mdat" | b"free" | b"skip" | b"wide" | b"pnot" | b"styp"
    )
}

/// With its own eight bytes. 0 is up to the end of the file, and after 1 comes a longer number.
fn is_length(bytes: [u8; 4]) -> bool {
    matches!(u32::from_be_bytes(bytes), 0 | 1 | 8..)
}

/// Packets of 188 bytes, or of 192 with the time before each.
fn is_transport(head: &[u8]) -> bool {
    const SYNC: u8 = 0x47;
    [188, 192].into_iter().any(|length| {
        let mut starts = 0..length.min(head.len());
        starts.any(|start| {
            let mut at = head[start..].iter().step_by(length);
            at.len() >= 4 && at.all(|byte| *byte == SYNC)
        })
    })
}

/// Two frames of MPEG audio, or of AAC, where one ends and the next begins.
fn frames(head: &[u8]) -> Option<Container> {
    (0..head.len()).find_map(|at| {
        let rest = &head[at..];
        let (kind, length) = frame(rest)?;
        let (next, _) = frame(rest.get(length..)?)?;
        (kind == next).then_some(kind)
    })
}

fn frame(head: &[u8]) -> Option<(Container, usize)> {
    let [0xFF, b, c, d, rest @ ..] = head else {
        return None;
    };
    // <https://www.iso.org/standard/43345.html>: twelve bits set, and no layer.
    if b & 0xF6 == 0xF0 {
        let [e, f, ..] = rest else {
            return None;
        };
        let length = usize::from(d & 3) << 11 | usize::from(*e) << 3 | usize::from(f >> 5);
        return (length >= 7).then_some((Container::Adts, length));
    }
    if b & 0xE0 != 0xE0 {
        return None;
    }
    let (version, layer) = (b >> 3 & 3, b >> 1 & 3);
    let (rate, speed, pad) = (usize::from(c >> 4), usize::from(c >> 2 & 3), c >> 1 & 1);
    if version == 1 || layer == 0 || speed == 3 || !(1..15).contains(&rate) {
        return None;
    }
    let is_first = version == 3;
    let hertz = [44_100, 48_000, 32_000][speed] >> usize::from(3 - version.max(1)).min(2);
    // Thousands of bits a second.
    let rates: [usize; 14] = match (is_first, layer) {
        (true, 3) => [
            32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
        ],
        (true, 2) => [
            32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
        ],
        (true, _) => [
            32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ],
        (false, 3) => [
            32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
        ],
        (false, _) => [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    };
    let bits = rates[rate - 1] * 1_000;
    let pad = usize::from(pad);
    let length = match (layer, is_first) {
        (3, _) => (12 * bits / hertz + pad) * 4,
        (1, false) => 72 * bits / hertz + pad,
        _ => 144 * bits / hertz + pad,
    };
    Some((Container::Mp3, length))
}

/// No program that plays anything writes this at the beginning of a file.
pub fn is_text(head: &[u8]) -> bool {
    let is_wide = head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]);
    // What is cut in the middle of a character is text all the same.
    let valid = match std::str::from_utf8(head) {
        Ok(_) => true,
        Err(error) => error.error_len().is_none(),
    };
    let is_odd = |b: &u8| *b < 32 && !matches!(b, b'\t' | b'\n' | b'\r' | 12 | 27);
    !head.is_empty()
        && (valid && !head.iter().any(is_odd) || is_wide && head.len().is_multiple_of(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(head: &[u8]) -> Option<Container> {
        Container::of(head, None)
    }

    #[test]
    fn each_is_told_by_its_beginning() {
        for (head, is) in [
            (&b"\0\0\0\x18ftypisom"[..], Container::Mp4),
            (b"\0\0\0\x08wide\0\0", Container::Mp4),
            (b"\x1A\x45\xDF\xA3....", Container::Matroska),
            (b"\x30\x26\xB2\x75\x8E\x66\xCF\x11\xA6", Container::Asf),
            (b"RIFF\x24\0\0\0AVI LIST", Container::Avi),
            (b"RIFF\x24\0\0\0WAVEfmt ", Container::Wave),
            (b"\0\0\x01\xBA....", Container::Program),
            (b"fLaC\0\0", Container::Flac),
            (b"OggS\0\x02", Container::Ogg),
            (b"ID3\x03\0\0", Container::Mp3),
        ] {
            assert_eq!(of(head), Some(is), "{head:?}");
            assert!((0..3).all(|n| of(&head[..n]).is_none()));
        }
        let after = |bytes: &[u8]| Container::of(b"ID3\x04\0\0", Some(bytes));
        assert_eq!(after(b"fLaC\0\0"), Some(Container::Flac));
        assert_eq!(after(b"\0\0\0"), Some(Container::Mp3));
    }

    #[test]
    fn packets_may_begin_anywhere_and_are_to_be_several() {
        for (length, start) in [(188, 0), (188, 100), (192, 4)] {
            let mut head = vec![0_u8; 4_096];
            let mut at = start;
            while at < head.len() {
                head[at] = 0x47;
                at += length;
            }
            assert_eq!(of(&head), Some(Container::Transport));
            head[start + 2 * length] = 0;
            assert_eq!(of(&head), None);
            assert_eq!(of(&head[..start + 2 * length]), None);
        }
    }

    #[test]
    fn frames_are_told_by_where_the_next_one_is() {
        // 128 kbit/s and 44,100 Hz: 417 bytes.
        let mp3 = [&[0xFF, 0xFB, 0x90, 0x00][..], &[0; 413]].concat();
        let aac = [&[0xFF, 0xF1, 0x50, 0x80, 0x02, 0x1F, 0xFC][..], &[0; 9]].concat();
        for (one, is) in [(mp3, Container::Mp3), (aac, Container::Adts)] {
            let two = [&one[..], &one].concat();
            assert_eq!(of(&two), Some(is));
            assert_eq!(of(&[&[0; 700][..], &two].concat()), Some(is));
            assert_eq!(of(&one), None);
            assert_eq!(of(&[&one[..], &[0], &one].concat()), None);
        }
    }

    #[test]
    fn lists_of_addresses_are_text_and_nothing_else() {
        let wide: Vec<u8> = "\u{FEFF}<ASX>"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        for text in [
            &b"#EXTM3U\nhttps://example.com/a.ts\n"[..],
            b"<ASX version=\"3.0\"><ENTRY/></ASX>",
            b"[playlist]\r\nFile1=https://example.com",
            "\u{FEFF}影片\n".as_bytes(),
            &"影".as_bytes()[..2],
            &wide,
            b"let free = 1;\n",
            b"let skip: number[] = [];",
            b"ID3 = 1;",
            b"OggS();",
        ] {
            assert!(is_text(text) && of(text).is_none(), "{text:?}");
        }
        assert!(!is_text(b"") && !is_text(b"\0\0") && !is_text(&[0x80, 0x81, 0xFF]));
        assert_eq!(of(b"\0\x01\x02"), None);
        assert_eq!(of(b"\0\0\0\x07free\0\0"), None);
    }
}
