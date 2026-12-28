//! Whether the end of a file is missing, by how long it says it is itself. Windows does not say: it plays what there is, and
//! that it is at the end. MPG, AAC and MP3 that say nothing of their length do not tell either.

use safe_read::source::Fault;

use crate::container::Container;
use crate::tags::{be, id3_length, le, Bytes};

/// So many boxes or pieces are looked at.
const STEPS: usize = 256;
/// No page of Ogg is longer.
const PAGE: u64 = 27 + 255 + 255 * 255;

pub fn is_cut(file: &mut dyn Bytes, container: Container) -> Result<bool, Fault> {
    match container {
        Container::Mp4 => boxes(file),
        Container::Matroska => segment(file),
        Container::Asf => asf(file),
        Container::Avi | Container::Wave => riff(file),
        Container::Ogg => ogg(file),
        Container::Mp3 => mp3(file),
        Container::Transport => packets(file),
        // Of the first of these Windows knows how long it is, and the others do not say.
        Container::Flac | Container::Program | Container::Adts => Ok(false),
    }
}

/// <https://developer.apple.com/documentation/quicktime-file-format>
fn boxes(file: &mut dyn Bytes) -> Result<bool, Fault> {
    let (size, mut at) = (file.size(), 0_u64);
    for _ in 0..STEPS {
        let head = file.some(at, 16)?;
        let Some((length, name)) = head.get(..4).zip(head.get(4..8)) else {
            return Ok(false);
        };
        let length = match (be(length), head.get(8..16)) {
            (1, Some(long)) => be(long),
            // The first is all the rest.
            (0..8, _) => return Ok(false),
            (length, _) => length,
        };
        // Something else may be behind the last one.
        if !name.iter().all(u8::is_ascii_alphanumeric) {
            return Ok(false);
        }
        at = at.saturating_add(length);
        if at > size {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A number of EBML, and how many bytes it takes: <https://www.rfc-editor.org/rfc/rfc8794>. None if it is not known.
fn number(bytes: &[u8]) -> Option<(u64, u64)> {
    let length = bytes.first()?.leading_zeros() as usize + 1;
    let all = be(bytes.get(..length).filter(|b| b.len() <= 8)?);
    let most = (1 << (7 * length)) - 1;
    Some((all & most, length as u64)).filter(|(n, _)| *n != most)
}

/// <https://www.rfc-editor.org/rfc/rfc9559>
fn segment(file: &mut dyn Bytes) -> Result<bool, Fault> {
    let size = file.size();
    let mut at = 0_u64;
    // The head, and what is said to be nothing.
    for _ in 0..8 {
        let head = file.some(at, 12)?;
        let is_long = head.starts_with(&[0x18, 0x53, 0x80, 0x67]);
        let name = if is_long || head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
            4
        } else if head.starts_with(&[0xEC]) {
            1
        } else {
            return Ok(false);
        };
        let Some((length, own)) = number(&head[name..]) else {
            return Ok(false);
        };
        at = at.saturating_add(name as u64 + own).saturating_add(length);
        if is_long {
            return Ok(at > size);
        }
    }
    Ok(false)
}

/// <https://learn.microsoft.com/en-us/windows/win32/wmformat/overview-of-the-asf-format>
fn asf(file: &mut dyn Bytes) -> Result<bool, Fault> {
    const ABOUT: [u8; 16] = *b"\xA1\xDC\xAB\x8C\x47\xA9\xCF\x11\x8E\xE4\x00\xC0\x0C\x20\x53\x65";
    let mut at = 30_u64;
    for _ in 0..STEPS {
        let head = file.some(at, 92)?;
        let Some(length) = head.get(16..24).map(le).filter(|n| *n >= 24) else {
            return Ok(false);
        };
        if head.starts_with(&ABOUT) {
            // It is not known of what was sent as it was made.
            let is_live = head.get(88).is_none_or(|flags| flags & 1 != 0);
            return Ok(!is_live && le(&head[40..48]) > file.size());
        }
        at = at.saturating_add(length);
    }
    Ok(false)
}

/// <https://learn.microsoft.com/en-us/windows/win32/xaudio2/resource-interchange-file-format--riff->
fn riff(file: &mut dyn Bytes) -> Result<bool, Fault> {
    let (size, mut at) = (file.size(), 0_u64);
    for _ in 0..STEPS {
        let head = file.some(at, 28)?;
        let length = match (head.get(..4), head.get(4..8)) {
            (Some(b"RIFF"), Some(length)) => le(length),
            (Some(b"RIFX"), Some(length)) => be(length),
            (Some(b"RF64"), _) if head.get(12..16) == Some(b"ds64") => {
                head.get(20..28).map_or(0, le)
            }
            _ => return Ok(false),
        };
        // Written while nobody knew.
        if matches!(length, 0 | 0xFFFF_FFFF) {
            return Ok(false);
        }
        at = at.saturating_add(8 + length % 2).saturating_add(length);
        // Some count their first eight bytes as well, and some leave out the last one.
        if at > size + 9 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The last page says that it is: <https://www.rfc-editor.org/rfc/rfc3533>
fn ogg(file: &mut dyn Bytes) -> Result<bool, Fault> {
    let size = file.size();
    let from = size.saturating_sub(2 * PAGE);
    let tail = file.some(from, 2 * PAGE)?;
    let Some(at) = tail.windows(5).rposition(|w| w == b"OggS\0") else {
        return Ok(false);
    };
    let page = &tail[at..];
    let laces = page
        .get(26)
        .and_then(|count| page.get(27..27 + usize::from(*count)));
    let Some(laces) = laces else {
        return Ok(true);
    };
    let length: usize = laces.iter().map(|n| usize::from(*n)).sum();
    let is_last = page[5] & 4 != 0;
    Ok(!is_last || page.len() < 27 + laces.len() + length)
}

/// What most programs write into the first frame: how many bytes there are.
fn mp3(file: &mut dyn Bytes) -> Result<bool, Fault> {
    /// Not all of them count the same.
    const ABOUT: u64 = 4_096;
    let start = id3_length(&file.some(0, 10)?);
    let head = file.some(start, 4_096)?;
    let Some(frame) = head.windows(2).position(|w| w[0] == 0xFF && w[1] >= 0xE0) else {
        return Ok(false);
    };
    // After its own four bytes and what goes before the sound, which has one of these lengths.
    let rest = [36, 21, 13].into_iter().find_map(|at| {
        let rest = head.get(frame + at..)?;
        (rest.starts_with(b"Xing") || rest.starts_with(b"Info")).then_some(rest)
    });
    let Some(flags) = rest.and_then(|rest| rest.get(4..8)).map(be) else {
        return Ok(false);
    };
    let at = if flags & 1 != 0 { 12 } else { 8 };
    let bytes = rest.and_then(|rest| rest.get(at..at + 4)).map(be);
    let bytes = bytes.filter(|_| flags & 2 != 0).unwrap_or(0);
    Ok(start + frame as u64 + bytes > file.size() + ABOUT)
}

/// The last packet is as long as the others.
fn packets(file: &mut dyn Bytes) -> Result<bool, Fault> {
    let head = file.some(0, 4_096)?;
    let found = [(188_usize, 0_usize), (192, 4)]
        .into_iter()
        .find_map(|(length, before)| {
            (0..length.min(head.len()))
                .find(|start| head[*start..].iter().step_by(length).all(|b| *b == 0x47))
                .map(|start| (length as u64, (start + length - before) as u64))
        });
    let Some((length, first)) = found else {
        return Ok(false);
    };
    Ok(!(file.size() + length - first % length).is_multiple_of(length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(whole: &[u8], container: Container, cuts: &[usize]) {
        let is = |bytes: &[u8]| is_cut(&mut &*bytes, container).unwrap();
        assert!(!is(whole), "{container:?}");
        for cut in cuts {
            assert!(is(&whole[..*cut]), "{container:?} at {cut}");
        }
        // Whatever there is, there is an answer.
        for cut in 0..whole.len().min(300) {
            is(&whole[..cut]);
        }
    }

    fn sample(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/samples/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn each_kind_tells_that_its_end_is_missing() {
        for (name, container) in [
            ("film.mp4", Container::Mp4),
            ("song.m4a", Container::Mp4),
            ("ac3.mkv", Container::Matroska),
            ("song.wma", Container::Asf),
            ("song.ogg", Container::Ogg),
            ("film.ts", Container::Transport),
        ] {
            let whole = sample(name);
            let length = whole.len();
            check(&whole, container, &[length / 2 + 1, length - 1]);
        }
        let whole = sample("song.mp3");
        check(&whole, Container::Mp3, &[whole.len() - 5_000]);
        // Something behind it does not matter.
        let more = [&sample("film.mp4")[..], &[0xFF; 40]].concat();
        check(&more, Container::Mp4, &[]);
    }

    #[test]
    fn those_with_a_length_at_their_beginning() {
        let riff = |name: &[u8], length: u32, count: usize| {
            [name, &length.to_le_bytes(), b"WAVE", &vec![1; count]].concat()
        };
        check(&riff(b"RIFF", 104, 100), Container::Wave, &[50, 98]);
        for unknown in [0, u32::MAX] {
            check(&riff(b"RIFF", unknown, 100), Container::Wave, &[]);
        }
        // Its own beginning is counted as well.
        check(&riff(b"RIFF", 112, 100), Container::Wave, &[]);
        let long = |length: u64| {
            let head = [
                &b"RF64\xFF\xFF\xFF\xFFWAVEds64\x1C\0\0\0"[..],
                &length.to_le_bytes(),
            ];
            [&head.concat()[..], &[0; 100]].concat()
        };
        check(&long(120), Container::Wave, &[60]);
        assert!(is_cut(&mut &long(u64::MAX)[..], Container::Wave).unwrap());
        // An AVI goes on in another one.
        let two = [riff(b"RIFF", 104, 100), riff(b"RIFF", 204, 200)].concat();
        check(&two, Container::Avi, &[100, 200, 300]);
        // The length of what is sent as it is made nobody knows.
        let live = b"\x1A\x45\xDF\xA3\x80\x18\x53\x80\x67\x01\xFF\xFF\xFF\xFF\xFF\xFF\xFF1234";
        check(live, Container::Matroska, &[]);
    }

    #[test]
    fn packets_are_counted_from_the_first_one() {
        for (length, before, start) in [(188, 0, 0), (188, 0, 50), (192, 4, 0)] {
            let mut whole = vec![0_u8; start + length * 30];
            for at in (start + before..whole.len()).step_by(length) {
                whole[at] = 0x47;
            }
            let end = whole.len();
            check(&whole, Container::Transport, &[end - 1, end - 100]);
            assert!(!is_cut(&mut &whole[..end - length], Container::Transport).unwrap());
        }
    }
}
