//! From the bytes of a song to what is heard.

use std::io::{Error, ErrorKind, Read, Result};

use super::tape::Frame;
use super::wire::{Form, Plain, FASTEST};

/// Frames that are handed on at once.
const PIECE: usize = 2048;
/// The most a part of a WAV file before the music may take.
const PART: u32 = 1 << 20;

fn wrong() -> Error {
    Error::from(ErrorKind::InvalidData)
}

/// Reads the song to its end. `on` gets how many samples a second there are, then the music; false is that no more of it is
/// wanted.
pub trait Hears {
    fn rate(&mut self, rate: u32);
    fn frames(&mut self, frames: &[Frame]) -> bool;
}

pub fn decode(form: Form, from: &mut dyn Read, to: &mut dyn Hears) -> Result<()> {
    match form {
        Form::Plain(plain) => {
            let mut start = [0; 4];
            from.read_exact(&mut start)?;
            if &start == b"RIFF" {
                let (plain, length) = wav(from)?;
                samples(plain, &mut from.take(length), to)
            } else {
                samples(plain.ok_or_else(wrong)?, &mut start.chain(from), to)
            }
        }
        Form::Flac => flac(from, to),
        Form::Other => Err(wrong()),
    }
}

/// The head of a WAV file, up to the music; and how many bytes of that there are.
fn wav(from: &mut dyn Read) -> Result<(Plain, u64)> {
    let mut head = [0; 8];
    from.read_exact(&mut head)?;
    let mut plain = None;
    loop {
        from.read_exact(&mut head)?;
        let length = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        if &head[..4] == b"data" {
            // One that is sent while it is made does not know its length.
            let length = match length {
                0 | u32::MAX => u64::MAX,
                known => known.into(),
            };
            return Ok((plain.ok_or_else(wrong)?, length));
        }
        if length > PART {
            return Err(wrong());
        }
        let mut part = vec![0; (length + length % 2) as usize];
        from.read_exact(&mut part)?;
        if &head[..4] == b"fmt " {
            plain = form(&part);
        }
    }
}

/// What that part says of the samples.
fn form(part: &[u8]) -> Option<Plain> {
    let two = |at: usize| Some(u16::from_le_bytes([*part.get(at)?, *part.get(at + 1)?]));
    // Whole numbers, said at once or further on. Others, like fractions, are not asked for.
    let kind = match two(0)? {
        0xfffe => two(24)?,
        kind => kind,
    };
    if kind != 1 {
        return None;
    }
    Some(Plain {
        channels: two(2)?,
        rate: u32::from(two(4)?) | u32::from(two(6)?) << 16,
        bits: two(14)?,
        big: false,
    })
}

fn samples(plain: Plain, from: &mut dyn Read, to: &mut dyn Hears) -> Result<()> {
    let (bytes, channels) = (usize::from(plain.bits / 8), usize::from(plain.channels));
    let known = matches!(plain.bits, 16 | 24 | 32) && matches!(channels, 1 | 2);
    if !known || !(8000..=FASTEST).contains(&plain.rate) {
        return Err(wrong());
    }
    to.rate(plain.rate);
    let size = bytes * channels;
    let mut buffer = vec![0; PIECE * size];
    let mut frames = Vec::with_capacity(PIECE);
    let mut kept = 0;
    loop {
        let count = from.read(&mut buffer[kept..])?;
        if count == 0 {
            return Ok(());
        }
        let there = kept + count;
        let whole = there - there % size;
        frames.clear();
        frames.extend(buffer[..whole].chunks_exact(size).map(|frame| {
            let left = sample(&frame[..bytes], plain.big);
            [left, sample(&frame[size - bytes..], plain.big)]
        }));
        if !frames.is_empty() && !to.frames(&frames) {
            return Ok(());
        }
        buffer.copy_within(whole..there, 0);
        kept = there - whole;
    }
}

fn sample(bytes: &[u8], big: bool) -> f32 {
    // At the upper end of a number of 32 bits, whatever its own length is.
    let mut number = [0; 4];
    if big {
        number[..bytes.len()].copy_from_slice(bytes);
        number.reverse();
    } else {
        number[4 - bytes.len()..].copy_from_slice(bytes);
    }
    part(i32::from_le_bytes(number))
}

fn part(number: i32) -> f32 {
    (f64::from(number) / 2_147_483_648.0) as f32
}

fn flac(from: &mut dyn Read, to: &mut dyn Hears) -> Result<()> {
    let wrong = |e| match e {
        claxon::Error::IoError(e) => e,
        _ => wrong(),
    };
    let mut reader = claxon::FlacReader::new(from).map_err(wrong)?;
    let info = reader.streaminfo();
    let known = (1..=2).contains(&info.channels) && (8..=32).contains(&info.bits_per_sample);
    if !known || !(8000..=FASTEST).contains(&info.sample_rate) {
        return Err(Error::from(ErrorKind::InvalidData));
    }
    to.rate(info.sample_rate);
    let up = 32 - info.bits_per_sample;
    let (mut blocks, mut buffer) = (reader.blocks(), Vec::new());
    let mut frames = Vec::new();
    while let Some(block) = blocks.read_next_or_eof(buffer).map_err(wrong)? {
        let (left, right) = (block.channel(0), block.channel(info.channels - 1));
        frames.clear();
        let both = left.iter().zip(right);
        frames.extend(both.map(|(l, r)| [part(l << up), part(r << up)]));
        if !to.frames(&frames) {
            break;
        }
        buffer = block.into_buffer();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct All(u32, Vec<Frame>);
    impl Hears for All {
        fn rate(&mut self, rate: u32) {
            self.0 = rate;
        }
        fn frames(&mut self, frames: &[Frame]) -> bool {
            self.1.extend(frames);
            true
        }
    }

    /// Hands out three bytes at a time, as a network may.
    struct Slow<'a>(&'a [u8]);
    impl Read for Slow<'_> {
        fn read(&mut self, to: &mut [u8]) -> Result<usize> {
            let most = to.len().min(3);
            self.0.read(&mut to[..most])
        }
    }

    fn heard(form: Form, bytes: &[u8]) -> Result<All> {
        let mut all = All::default();
        decode(form, &mut Slow(bytes), &mut all)?;
        Ok(all)
    }

    #[test]
    fn plain_samples() {
        let plain = |bits, channels, big| {
            Form::Plain(Some(Plain {
                bits,
                rate: 44100,
                channels,
                big,
            }))
        };
        let all = heard(plain(16, 2, false), &[0, 0x40, 0, 0xc0, 0, 0x80, 0, 0, 9]).unwrap();
        assert_eq!((all.0, all.1), (44100, vec![[0.5, -0.5], [-1.0, 0.0]]));
        let all = heard(plain(24, 2, true), &[0x40, 0, 0, 0xc0, 0, 0]).unwrap();
        assert_eq!(all.1, vec![[0.5, -0.5]]);
        let all = heard(plain(16, 1, true), &[0x40, 0, 0x20, 0]).unwrap();
        assert_eq!(all.1, vec![[0.5; 2], [0.25; 2]]);
        assert!(heard(plain(8, 2, false), &[0; 8]).is_err());
        assert!(heard(Form::Plain(None), &[0; 8]).is_err());
        assert!(heard(Form::Other, &[0; 8]).is_err());
        assert!(heard(Form::Flac, &[0; 64]).is_err());
    }

    #[test]
    fn a_flac_file() {
        // 400 frames of 0.5 and -0.25, by ffmpeg.
        let file = "664c614380000022019001900000100000100ac442f0000001904790a38658e40b1e5089a6165535adf9fff8791800018fb7\
        01000501000ff45d";
        let file: Vec<u8> = (0..file.len() / 2)
            .map(|n| u8::from_str_radix(&file[n * 2..][..2], 16).unwrap())
            .collect();
        let all = heard(Form::Flac, &file).unwrap();
        assert_eq!((all.0, all.1), (44100, vec![[0.5, -0.25]; 400]));
        assert!(heard(Form::Flac, &file[..file.len() - 3]).is_err());
    }

    #[test]
    fn a_wav_file() {
        let mut file = b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0fmt \x10\0\0\0\x01\0\x02\0".to_vec();
        file.extend(96000u32.to_le_bytes());
        file.extend([0, 0, 0, 0, 6, 0, 24, 0]);
        file.extend(b"data\x06\0\0\0\0\0\x40\0\0\xc0and more");
        let all = heard(Form::Plain(None), &file).unwrap();
        assert_eq!((all.0, all.1), (96000, vec![[0.5, -0.5]]));
        // Numbers with fractions in it.
        let mut other = file.clone();
        other[31] = 3;
        assert!(heard(Form::Plain(None), &other).is_err());
        file.truncate(30);
        assert!(heard(Form::Plain(None), &file).is_err());
    }
}
