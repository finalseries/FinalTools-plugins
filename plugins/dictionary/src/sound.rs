//! Plays how a word is said: one short MP3 or WAV at a time, from memory.
//!
//! `winmm.dll` is told which of them it is, and for an MP3 Windows' own decoder does the rest. That library is part of every
//! edition of Windows, so the plug-in starts where Media Foundation is missing. Where the decoder or a loudspeaker is
//! missing, nothing is heard, and the player says so.

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use windows::core::PSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader,
    waveOutWrite, CALLBACK_EVENT, HWAVEOUT, WAVEFORMATEX, WAVEHDR, WAVE_MAPPER,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};

const MAX_BYTES: usize = 1 << 20;
/// Windows decodes the whole sound at once: a small file can be a long one.
const MAX_SECONDS: u32 = 60;
const LOOK: Duration = Duration::from_millis(30);

/// Its thread starts with the first sound and ends with the player.
pub struct Player {
    to: OnceLock<Sender<Option<Vec<u8>>>>,
    /// Told of each sound that cannot be heard.
    silent: Arc<dyn Fn() + Send + Sync>,
}

impl Player {
    pub fn new(silent: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            to: OnceLock::new(),
            silent: Arc::new(silent),
        }
    }

    /// In place of what is playing.
    pub fn play(&self, sound: Vec<u8>) {
        let to = self.to.get_or_init(|| {
            let (to, asked) = channel();
            let silent = Arc::clone(&self.silent);
            // Without a thread there is no sound; the channel is closed then.
            let _ = std::thread::Builder::new()
                .name("sound".into())
                .spawn(move || work(&asked, &*silent));
            to
        });
        // One that is too long is no sound of a word.
        let fits = sound.len() <= MAX_BYTES;
        if to.send(Some(if fits { sound } else { vec![] })).is_err() {
            (self.silent)();
        }
    }

    pub fn stop(&self) {
        if let Some(to) = self.to.get() {
            let _ = to.send(None);
        }
    }
}

fn work(asked: &Receiver<Option<Vec<u8>>>, silent: &dyn Fn()) {
    let mut playing: Option<Playing> = None;
    loop {
        let next = match playing {
            Some(_) => asked.recv_timeout(LOOK),
            None => asked.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match next {
            Ok(next) => {
                let last = asked.try_iter().last().unwrap_or(next);
                // The one before is over before the next begins.
                drop(playing.take());
                playing = last.and_then(|sound| {
                    let started = Playing::start(&sound);
                    if started.is_none() {
                        silent();
                    }
                    started
                });
            }
            Err(RecvTimeoutError::Timeout) => playing = playing.filter(|p| !p.over()),
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// `MPEGLAYER3WAVEFORMAT`, which the `windows` crate has only together with all of DirectShow. Of a WAV only `wave` is read.
#[derive(Clone, Copy, Default)]
#[repr(C, packed(1))]
struct Format {
    wave: WAVEFORMATEX,
    id: u16,
    flags: u32,
    block: u16,
    frames_per_block: u16,
    delay: u16,
}

struct Playing {
    out: HWAVEOUT,
    /// Windows sets it when the device is open, when the sound is over, and when the device is closed. Each wait resets it.
    told: HANDLE,
    /// Of a box, and `sound`'s bytes are what it points to: Windows has both until the header is unprepared.
    header: *mut WAVEHDR,
    sound: Vec<u8>,
    /// A device that was unplugged may never say that it is done.
    until: Instant,
}

impl Playing {
    fn start(sound: &[u8]) -> Option<Self> {
        let Sound {
            format,
            length,
            mut bytes,
        } = read(sound)?;
        // SAFETY: an event of our own, without a name.
        let told = unsafe { CreateEventW(None, false, false, None) }.ok()?;
        let mut out = HWAVEOUT::default();
        // SAFETY: the format is as long as `cbSize` says, packed as Windows has it, and is read during the call only, as is
        // the place for the handle written. The event is closed after the device is.
        let opened = unsafe {
            waveOutOpen(
                Some(&mut out),
                WAVE_MAPPER,
                (&raw const format).cast(),
                Some(told.0 as usize),
                None,
                CALLBACK_EVENT,
            )
        };
        if opened != 0 {
            // SAFETY: nobody else has it.
            let _ = unsafe { CloseHandle(told) };
            return None;
        }
        // That the device is open was said by now. What is said next is that the sound is over.
        // SAFETY: the event is open.
        let _ = unsafe { ResetEvent(told) };
        let header = Box::into_raw(Box::new(WAVEHDR {
            lpData: PSTR(bytes.as_mut_ptr()),
            dwBufferLength: bytes.len() as u32,
            ..Default::default()
        }));
        let until = Instant::now() + length + Duration::from_secs(3);
        // From here on `drop` lets go of all of it, whatever fails.
        let playing = Self {
            out,
            told,
            header,
            sound: bytes,
            until,
        };
        // SAFETY: the device is open. The header and the bytes it points to stay where they are, and nothing here touches
        // them, until `drop` has unprepared the header.
        let given = unsafe {
            waveOutPrepareHeader(out, header, SIZE) == 0 && waveOutWrite(out, header, SIZE) == 0
        };
        given.then_some(playing)
    }

    fn over(&self) -> bool {
        // SAFETY: the event is open until `drop`. The header, to which Windows writes on a thread of its own, is not looked at.
        let told = unsafe { WaitForSingleObject(self.told, 0) } == WAIT_OBJECT_0;
        told || Instant::now() > self.until
    }
}

const SIZE: u32 = size_of::<WAVEHDR>() as u32;

impl Drop for Playing {
    fn drop(&mut self) {
        // SAFETY: the device was opened by `start` and is closed here, once. `waveOutReset` gives the header back, and only
        // a header that Windows let go of is freed; one it did not is left to it, with its bytes. One that was never
        // prepared counts as let go of. The event is closed once the device is.
        unsafe {
            let _ = waveOutReset(self.out);
            if waveOutUnprepareHeader(self.out, self.header, SIZE) == 0 {
                drop(Box::from_raw(self.header));
            } else {
                std::mem::forget(std::mem::take(&mut self.sound));
            }
            // A device that does not close may still set the event.
            if waveOutClose(self.out) == 0 {
                let _ = CloseHandle(self.told);
            }
        }
    }
}

struct Sound {
    format: Format,
    length: Duration,
    /// Without what is before and after it in the file.
    bytes: Vec<u8>,
}

fn read(sound: &[u8]) -> Option<Sound> {
    if sound.starts_with(b"RIFF") {
        read_wav(sound)
    } else {
        read_mp3(sound)
    }
}

/// One of plain samples, as every WAV of Youdao's is.
fn read_wav(wav: &[u8]) -> Option<Sound> {
    let mut rest = wav.strip_prefix(b"RIFF")?.get(4..)?;
    rest = rest.strip_prefix(b"WAVE")?;
    let mut wave = None;
    loop {
        let (head, after) = rest.split_at_checked(8)?;
        let size = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
        // One that was sent while it was made may say that it is longer than it is.
        let chunk = &after[..size.min(after.len())];
        match &head[..4] {
            b"fmt " => wave = Some(samples(chunk)?),
            b"data" => {
                let wave: WAVEFORMATEX = wave?;
                let (second, block) = (wave.nAvgBytesPerSec, usize::from(wave.nBlockAlign));
                let most = second as usize * MAX_SECONDS as usize;
                let whole = chunk.len().min(most) / block * block;
                return (whole > 0).then(|| Sound {
                    format: Format {
                        wave,
                        ..Format::default()
                    },
                    length: Duration::from_millis(whole as u64 * 1000 / u64::from(second)),
                    bytes: chunk[..whole].to_vec(),
                });
            }
            _ => {}
        }
        // A chunk of odd length has a byte after it.
        rest = after.get(size.checked_add(size % 2)?..)?;
    }
}

/// What a WAV's `fmt ` says, where it is of plain samples.
fn samples(chunk: &[u8]) -> Option<WAVEFORMATEX> {
    let short = |at: usize| Some(u16::from_le_bytes(chunk.get(at..at + 2)?.try_into().ok()?));
    let (tag, channels, bits) = (short(0)?, short(2)?, short(14)?);
    let rate = u32::from_le_bytes(chunk.get(4..8)?.try_into().ok()?);
    let plain = tag == 1 && matches!(channels, 1 | 2) && matches!(bits, 8 | 16);
    if !plain || !(8_000..=48_000).contains(&rate) {
        return None;
    }
    let block = channels * bits / 8;
    Some(WAVEFORMATEX {
        wFormatTag: tag,
        nChannels: channels,
        nSamplesPerSec: rate,
        nAvgBytesPerSec: rate * u32::from(block),
        nBlockAlign: block,
        wBitsPerSample: bits,
        cbSize: 0,
    })
}

fn read_mp3(mp3: &[u8]) -> Option<Sound> {
    let Frames {
        first,
        count,
        bytes,
    } = frames(mp3)?;
    let samples = u64::from(count * first.samples);
    let format = Format {
        wave: WAVEFORMATEX {
            wFormatTag: 0x55, // WAVE_FORMAT_MPEGLAYER3
            nChannels: first.channels,
            nSamplesPerSec: first.rate,
            // Windows makes room for the decoded sound by this. The first frame of a sound whose bit rate changes does not
            // have it.
            nAvgBytesPerSec: (bytes.len() as u64 * u64::from(first.rate) / samples) as u32,
            nBlockAlign: 1,
            wBitsPerSample: 0,
            cbSize: 12, // What follows `wave`.
        },
        id: 1,    // MPEGLAYER3_ID_MPEG
        flags: 2, // MPEGLAYER3_FLAG_PADDING_OFF
        block: (bytes.len() / count as usize) as u16,
        frames_per_block: 1,
        delay: 0,
    };
    let length = Duration::from_millis(samples * 1000 / u64::from(first.rate));
    Some(Sound {
        format,
        length,
        bytes: bytes.to_vec(),
    })
}

/// What the four bytes in front of a frame say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Frame {
    rate: u32,
    channels: u16,
    /// How many it decodes to, for each channel.
    samples: u32,
    /// In bytes, with the four.
    length: usize,
}

impl Frame {
    fn read(at: &[u8]) -> Option<Self> {
        let &[0xff, kind, rates, mode, ..] = at else {
            return None;
        };
        // Eleven bits that are set, and Layer III.
        if kind & 0xe6 != 0xe2 {
            return None;
        }
        // How far the sampling rate is halved: MPEG-1, 2 and 2.5.
        let halved = match kind >> 3 & 3 {
            3 => 0,
            2 => 1,
            0 => 2,
            _ => return None,
        };
        let kbits: [u32; 14] = if halved == 0 {
            [
                32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
            ]
        } else {
            [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]
        };
        let kbits = kbits.get(usize::from(rates >> 4).checked_sub(1)?)?;
        let rate = [44_100, 48_000, 32_000].get(usize::from(rates >> 2 & 3))? >> halved;
        let samples = if halved == 0 { 1152 } else { 576 };
        let length = samples / 8 * 1000 * kbits / rate + u32::from(rates >> 1 & 1);
        let channels = if mode >> 6 == 3 { 1 } else { 2 };
        Some(Self {
            rate,
            channels,
            samples,
            length: length as usize,
        })
    }

    fn goes_with(&self, other: &Self) -> bool {
        (self.rate, self.channels) == (other.rate, other.channels)
    }
}

struct Frames<'a> {
    first: Frame,
    count: u32,
    /// They alone, without the tags before and after them.
    bytes: &'a [u8],
}

fn frames(mp3: &[u8]) -> Option<Frames<'_>> {
    let mp3 = &mp3[tag(mp3).min(mp3.len())..];
    // A tag may have the look of a frame in it, but not of two, one right after the other.
    let (start, first) = (0..mp3.len()).find_map(|at| {
        let first = Frame::read(&mp3[at..])?;
        let second = Frame::read(mp3.get(at + first.length..)?)?;
        second.goes_with(&first).then_some((at, first))
    })?;
    let (mut end, mut count) = (start, 0);
    while let Some(frame) = Frame::read(&mp3[end..]) {
        let whole = end + frame.length <= mp3.len();
        if !whole || !frame.goes_with(&first) || count * first.samples >= MAX_SECONDS * first.rate {
            break;
        }
        end += frame.length;
        count += 1;
    }
    Some(Frames {
        first,
        count,
        bytes: &mp3[start..end],
    })
}

/// How long the ID3 tag in front is. There may be a picture in it.
fn tag(mp3: &[u8]) -> usize {
    match mp3 {
        [b'I', b'D', b'3', _, _, _, a, b, c, d, ..] => {
            [a, b, c, d]
                .into_iter()
                .fold(0, |sum, &seven| sum << 7 | usize::from(seven & 0x7f))
                + 10
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames that decode to silence: 48 kHz, one channel, 64 kbit/s, 24 ms each, as Youdao's are.
    fn silence(frames: usize) -> Vec<u8> {
        let mut frame = [0; 192];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x54, 0xc0]);
        frame.repeat(frames)
    }

    #[test]
    fn a_frame_says_how_it_is_to_be_played() {
        let frame =
            |bytes: [u8; 4]| Frame::read(&bytes).map(|f| (f.rate, f.channels, f.samples, f.length));
        assert_eq!(
            frame([0xff, 0xfb, 0x54, 0xc0]),
            Some((48_000, 1, 1152, 192))
        );
        // 128 kbit/s in stereo, without and with the byte that evens it out.
        assert_eq!(
            frame([0xff, 0xfb, 0x90, 0x00]),
            Some((44_100, 2, 1152, 417))
        );
        assert_eq!(
            frame([0xff, 0xfb, 0x92, 0x00]),
            Some((44_100, 2, 1152, 418))
        );
        // MPEG-2 and 2.5.
        assert_eq!(frame([0xff, 0xf3, 0x84, 0xc0]), Some((24_000, 1, 576, 192)));
        assert_eq!(frame([0xff, 0xe3, 0x18, 0xc0]), Some((8_000, 1, 576, 72)));
        // Layer II, the version and the rates that are none, and a frame without a rate.
        for odd in [
            [0xff, 0xfd, 0x54, 0],
            [0xff, 0xeb, 0x54, 0],
            [0xff, 0xfb, 0xf4, 0],
            [0xff, 0xfb, 0x5c, 0],
        ] {
            assert_eq!(frame(odd), None);
        }
        assert_eq!(frame([0xff, 0xfb, 0x04, 0]), None);
        assert_eq!(Frame::read(&[0xff, 0xfb, 0x54]), None);
    }

    #[test]
    fn only_the_frames_of_a_sound_are_played() {
        // A tag of 200 bytes that has a frame's look in it, and one of the old kind at the end.
        let mut mp3 = b"ID3\x04\0\0\0\0\x01\x48".to_vec();
        mp3.extend([0xff, 0xfb, 0x54, 0xc0].repeat(50));
        mp3.extend(silence(5));
        mp3.extend(b"TAG and what follows");
        let sound = read(&mp3).unwrap();
        let wave = sound.format.wave;
        assert_eq!(
            ({ wave.wFormatTag }, { wave.nSamplesPerSec }),
            (0x55, 48_000)
        );
        assert_eq!({ wave.nAvgBytesPerSec }, 8_000);
        assert_eq!(sound.length, Duration::from_millis(5 * 24));
        assert_eq!(sound.bytes, silence(5));
        // One that was cut off ends with its last whole frame.
        assert_eq!(frames(&silence(3)[..500]).unwrap().count, 2);
    }

    #[test]
    fn a_long_sound_is_cut() {
        assert_eq!(frames(&silence(5000)).unwrap().count, 2500);
        let sound = read(&wav(48_000, 1, &[0; 48_000 * 2 * 61])).unwrap();
        assert_eq!(sound.length, Duration::from_secs(60));
    }

    /// As Youdao sends some: a chunk of remarks comes before the samples, here of odd length.
    fn wav(rate: u32, channels: u16, data: &[u8]) -> Vec<u8> {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0".to_vec();
        wav.extend(channels.to_le_bytes());
        wav.extend(rate.to_le_bytes());
        let block = channels * 2;
        wav.extend((rate * u32::from(block)).to_le_bytes());
        wav.extend(block.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"LIST\x03\0\0\0abc\0data");
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(data);
        wav
    }

    #[test]
    fn the_samples_of_a_wav_are_played_as_they_are() {
        let data: Vec<u8> = (0..=255).collect();
        let mut whole = wav(24_000, 2, &data);
        whole.extend(b"LIST\x02\0\0\0ab");
        let sound = read(&whole).unwrap();
        let wave = sound.format.wave;
        assert_eq!(
            ({ wave.wFormatTag }, { wave.nChannels }, { wave.cbSize }),
            (1, 2, 0)
        );
        assert_eq!(({ wave.nSamplesPerSec }, { wave.nBlockAlign }), (24_000, 4));
        assert_eq!({ wave.nAvgBytesPerSec }, 96_000);
        assert_eq!(sound.bytes, data);
        // Cut off, it ends with its last whole sample; and it may be cut off anywhere.
        let short = wav(24_000, 2, &data);
        assert_eq!(
            read(&short[..short.len() - 1]).unwrap().bytes,
            data[..data.len() - 4]
        );
        for end in 0..short.len() {
            assert!(read(&short[..end]).is_none_or(|s| s.bytes.len() < data.len()));
        }
        // Compressed, of no channel, of a rate that is none, and without its format.
        for (at, value) in [(20, 0x11), (22, 0), (26, 0xff), (12, b'x')] {
            let mut odd = short.clone();
            odd[at] = value;
            assert!(read(&odd).is_none(), "{at}");
        }
        assert!(read(&wav(8_000, 1, &[])).is_none());
    }

    #[test]
    fn what_is_no_sound_is_not_played() {
        let page = b"<html>not found</html>".to_vec();
        let huge_tag = b"ID3\x04\0\0\x7f\x7f\x7f\x7f".to_vec();
        for odd in [
            vec![],
            page,
            huge_tag,
            b"ID3".to_vec(),
            vec![0xff; 4000],
            silence(1),
        ] {
            assert!(read(&odd).is_none());
        }
        // The player opens no device for it, and says each time that nothing is heard.
        let (tell, told) = channel();
        let player = Player::new(move || tell.send(()).unwrap());
        player.stop();
        for odd in [b"nothing".to_vec(), vec![0; MAX_BYTES + 1]] {
            player.play(odd);
            told.recv_timeout(Duration::from_secs(20)).unwrap();
        }
        player.stop();
        assert!(told.try_recv().is_err());
    }

    #[test]
    #[ignore = "opens the loudspeaker, though what it plays is silence"]
    fn a_sound_is_played_to_its_end_and_can_be_stopped() {
        let began = Instant::now();
        let sound = Playing::start(&silence(50)).unwrap();
        while !sound.over() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let took = began.elapsed();
        assert!((1100..4000).contains(&took.as_millis()), "{took:?}");
        drop(sound);

        let began = Instant::now();
        let sound = Playing::start(&wav(48_000, 1, &[0; 48_000])).unwrap();
        while !sound.over() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let took = began.elapsed();
        assert!((400..3300).contains(&took.as_millis()), "{took:?}");
        drop(sound);

        let sound = Playing::start(&silence(2000)).unwrap();
        assert!(!sound.over());
        let began = Instant::now();
        drop(sound);
        assert!(began.elapsed() < Duration::from_secs(1));

        let (to, asked) = channel();
        let thread = std::thread::spawn(move || work(&asked, &|| panic!("it is heard")));
        for _ in 0..5 {
            to.send(Some(silence(2000))).unwrap();
            std::thread::sleep(Duration::from_millis(100));
        }
        to.send(None).unwrap();
        drop(to);
        thread.join().unwrap();
    }
}
