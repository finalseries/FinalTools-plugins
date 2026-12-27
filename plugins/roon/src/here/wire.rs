//! What a Squeezebox player and its server say to each other, as Roon speaks it: the player's messages are a word of four
//! letters, a length and the rest; the server's a length first. All numbers are big-endian.
//! <https://lyrion.org/reference/slimproto-protocol/>

use std::io::{Error, ErrorKind, Read, Result};
use std::net::Ipv4Addr;

pub const PORT: u16 = 3483;
/// A player that is a program: what Squeezelite says it is.
const PROGRAM: u8 = 12;
/// The most one message of the server may take: the longest there is asks for a song by an address.
const LONGEST: usize = 16 * 1024;
/// How many samples a second a stream has, by the number told for it.
const RATES: [u32; 13] = [
    11025, 22050, 32000, 44100, 48000, 8000, 12000, 16000, 24000, 96000, 88200, 176_400, 192_000,
];
pub const FASTEST: u32 = 192_000;

/// How the samples of a stream lie in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plain {
    pub bits: u16,
    pub rate: u32,
    pub channels: u16,
    pub big: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// None when the stream says so itself, as a WAV file does.
    Plain(Option<Plain>),
    Flac,
    /// One that was not offered.
    Other,
}

/// Where a song is to be had.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    pub form: Form,
    /// Starts by itself once there is enough of it. Else the server says when.
    pub starts: bool,
    /// What its server answers is to be shown first, and it goes on after [`Said::Continue`].
    pub waits: bool,
    /// How many bytes are enough.
    pub enough: usize,
    /// None is the server itself.
    pub host: Option<Ipv4Addr>,
    pub port: u16,
    pub request: Vec<u8>,
}

/// What the server says.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Play(Stream),
    /// See [`Stream::waits`].
    Continue,
    Stop,
    /// What is not played yet is dropped.
    Flush,
    /// For so many milliseconds; 0 is until told.
    Pause(u32),
    /// When the player's clock is there; 0 is now.
    Go(u32),
    /// Leaves out so many milliseconds.
    Skip(u32),
    /// Wants to know how things are, and this number back.
    Ask(u32),
    /// How loud, left and right.
    Loud([f32; 2]),
    AskName,
    Name(String),
    /// Nothing that matters here.
    Other,
}

/// How things are with the player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The player's clock, in milliseconds.
    pub clock: u32,
    /// Bytes of the song that came.
    pub came: u64,
    /// Bytes that are kept to be played, and how many could be.
    pub kept: u32,
    pub room: u32,
    /// Milliseconds of the song that were heard.
    pub heard: u32,
}

fn message(word: &[u8; 4], rest: &[u8]) -> Vec<u8> {
    let mut out = word.to_vec();
    out.extend((rest.len() as u32).to_be_bytes());
    out.extend(rest);
    out
}

/// The first thing said. `id` is the same for as long as this player is the same one.
pub fn hello(id: [u8; 6]) -> Vec<u8> {
    let mut rest = vec![PROGRAM, 0];
    rest.extend(id);
    // A longer id, the wireless channels, and how much came before the connection broke: none of them.
    rest.extend([0; 16 + 2 + 8]);
    rest.extend(b"EN");
    let able = format!(
        "Model=squeezelite,ModelName=FinalTools,AccuratePlayPoints=1,MaxSampleRate={FASTEST},pcm,flc"
    );
    rest.extend(able.bytes());
    message(b"HELO", &rest)
}

pub fn name(name: &str) -> Vec<u8> {
    let mut rest = vec![0];
    rest.extend(name.bytes().filter(|b| *b != 0));
    rest.push(0);
    message(b"SETD", &rest)
}

/// Says that something happened, `event`, and how things are. `asked` is the number of [`Said::Ask`], or 0.
pub fn status(event: &[u8; 4], state: &State, asked: u32) -> Vec<u8> {
    let mut rest = event.to_vec();
    rest.extend([0; 3]);
    rest.extend(state.room.to_be_bytes());
    rest.extend(state.kept.to_be_bytes());
    rest.extend(state.came.to_be_bytes());
    rest.extend([0xff; 2]);
    rest.extend(state.clock.to_be_bytes());
    rest.extend(state.room.to_be_bytes());
    rest.extend(state.kept.to_be_bytes());
    rest.extend((state.heard / 1000).to_be_bytes());
    rest.extend([0; 2]);
    rest.extend(state.heard.to_be_bytes());
    rest.extend(asked.to_be_bytes());
    rest.extend([0; 2]);
    message(b"STAT", &rest)
}

/// What the server of the song answered, which the other server wants to see.
pub fn answered(head: &[u8]) -> Vec<u8> {
    message(b"RESP", head)
}

/// The next message; an error once the connection is of no use any more.
pub fn next(from: &mut impl Read) -> Result<Said> {
    let mut length = [0; 2];
    from.read_exact(&mut length)?;
    let length = usize::from(u16::from_be_bytes(length));
    if !(4..=LONGEST).contains(&length) {
        return Err(Error::from(ErrorKind::InvalidData));
    }
    let mut packet = vec![0; length];
    from.read_exact(&mut packet)?;
    Ok(read(&packet))
}

fn number(at: &[u8], from: usize) -> Option<u32> {
    let four = at.get(from..from + 4)?;
    Some(u32::from_be_bytes(four.try_into().ok()?))
}

fn read(packet: &[u8]) -> Said {
    let Some((word, rest)) = packet.split_first_chunk::<4>() else {
        return Said::Other;
    };
    match word {
        b"strm" => stream(rest),
        b"audg" => loud(rest),
        b"cont" => Said::Continue,
        b"setd" => match rest {
            [0] => Said::AskName,
            [0, name @ ..] => {
                let name = name.split(|b| *b == 0).next().unwrap_or_default();
                Said::Name(String::from_utf8_lossy(name).into_owned())
            }
            _ => Said::Other,
        },
        _ => Said::Other,
    }
}

fn stream(rest: &[u8]) -> Said {
    // The number has another meaning for each word.
    let Some(number) = number(rest, 14) else {
        return Said::Other;
    };
    match rest[0] {
        b't' => Said::Ask(number),
        b'q' => Said::Stop,
        b'f' => Said::Flush,
        b'p' => Said::Pause(number),
        b'u' => Said::Go(number),
        b'a' => Said::Skip(number),
        b's' => song(rest).map_or(Said::Other, Said::Play),
        _ => Said::Other,
    }
}

fn song(rest: &[u8]) -> Option<Stream> {
    let [_, starts, form, bits, rate, channels, order, enough, ..] = *rest else {
        return None;
    };
    let port = u16::from_be_bytes(rest.get(18..20)?.try_into().ok()?);
    let host = Ipv4Addr::from(number(rest, 20)?);
    let plain = || {
        Some(Plain {
            bits: match bits {
                b'0' => 8,
                b'1' => 16,
                b'2' => 24,
                b'3' => 32,
                _ => return None,
            },
            rate: *RATES.get(usize::from(rate.checked_sub(b'0')?))?,
            channels: match channels {
                b'1' => 1,
                b'2' => 2,
                _ => return None,
            },
            big: order == b'0',
        })
    };
    Some(Stream {
        form: match form {
            b'p' => Form::Plain(plain()),
            b'f' => Form::Flac,
            _ => Form::Other,
        },
        starts: matches!(starts, b'1' | b'3'),
        waits: matches!(starts, b'2' | b'3'),
        enough: usize::from(enough) * 1024,
        host: (!host.is_unspecified()).then_some(host),
        port,
        request: rest.get(24..)?.to_vec(),
    })
}

fn loud(rest: &[u8]) -> Said {
    let (Some(left), Some(right)) = (number(rest, 10), number(rest, 14)) else {
        return Said::Other;
    };
    // Without this the player is to leave the sound as it is.
    if rest[8] == 0 {
        return Said::Loud([1.0; 2]);
    }
    let part = |n: u32| (n as f32 / 65536.0).min(1.0);
    Said::Loud([part(left), part(right)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(packet: &[u8]) -> Said {
        let mut bytes = (packet.len() as u16).to_be_bytes().to_vec();
        bytes.extend(packet);
        next(&mut &bytes[..]).unwrap()
    }

    /// `strm` with a word and a number, and the rest of a song.
    fn strm(start: &[u8], number: u32, rest: &[u8]) -> Vec<u8> {
        let mut packet = b"strm".to_vec();
        packet.extend(start);
        packet.resize(4 + 14, 0);
        packet.extend(number.to_be_bytes());
        packet.extend(rest);
        packet
    }

    #[test]
    fn what_the_server_says() {
        let song = strm(b"s1p2;21\xff", 0, b"\x23\x28\0\0\0\0GET / HTTP/1.0\r\n\r\n");
        let plain = Plain {
            bits: 24,
            rate: 176_400,
            channels: 2,
            big: false,
        };
        let stream = Stream {
            form: Form::Plain(Some(plain)),
            starts: true,
            waits: false,
            enough: 255 * 1024,
            host: None,
            port: 9000,
            request: b"GET / HTTP/1.0\r\n\r\n".to_vec(),
        };
        assert_eq!(said(&song), Said::Play(stream.clone()));
        // As Roon asks for it, and one of another server.
        let song = strm(b"s3f????\0", 0, &[0, 80, 10, 0, 0, 7]);
        let other = Stream {
            form: Form::Flac,
            waits: true,
            enough: 0,
            host: Some(Ipv4Addr::new(10, 0, 0, 7)),
            port: 80,
            request: vec![],
            ..stream
        };
        assert_eq!(said(&song), Said::Play(other));
        for (word, is) in [
            (b"t", Said::Ask(7)),
            (b"p", Said::Pause(7)),
            (b"u", Said::Go(7)),
            (b"a", Said::Skip(7)),
            (b"q", Said::Stop),
            (b"f", Said::Flush),
            (b"x", Said::Other),
        ] {
            assert_eq!(said(&strm(word, 7, &[0; 6])), is);
        }
        let mut loud = b"audg".to_vec();
        loud.extend([0; 8]);
        loud.extend([1, 255, 0, 0, 0x80, 0, 0, 2, 0, 0]);
        assert_eq!(said(&loud), Said::Loud([0.5, 1.0]));
        loud[12] = 0;
        assert_eq!(said(&loud), Said::Loud([1.0; 2]));
        assert_eq!(said(b"setd\0"), Said::AskName);
        assert_eq!(said("setd\0书房\0".as_bytes()), Said::Name("书房".into()));
        // Cut short, or something else.
        for packet in [&b"strms1p"[..], b"strm", b"audg\0", b"setd", b"vers7.7.5"] {
            assert_eq!(said(packet), Said::Other);
        }
        assert_eq!(said(&strm(b"s1p2;21", 0, &[0; 3])), Said::Other);
        assert!(next(&mut &b"\0\x02ab"[..]).is_err());
        assert!(next(&mut &b"\xff\xffabcd"[..]).is_err());
    }

    #[test]
    fn what_the_player_says() {
        let hello = hello([2, 1, 0, 9, 8, 7]);
        assert_eq!(&hello[..4], b"HELO");
        assert_eq!(hello[4..8], (hello.len() as u32 - 8).to_be_bytes());
        assert_eq!(hello[8..16], [12, 0, 2, 1, 0, 9, 8, 7]);
        assert!(hello[8 + 36..].starts_with(b"Model="));
        let state = State {
            clock: 9,
            came: 1 << 33,
            kept: 5,
            room: 6,
            heard: 61_234,
        };
        let status = status(b"STMt", &state, 77);
        assert_eq!(status.len(), 8 + 53);
        let at = |n: usize| number(&status, 8 + n).unwrap();
        assert_eq!((at(7), at(11), at(15), at(19)), (6, 5, 2, 0));
        assert_eq!((at(25), at(37), at(43), at(47)), (9, 61, 61_234, 77));
        assert_eq!(name("a\0b"), b"SETD\0\0\0\x04\0ab\0");
    }
}
