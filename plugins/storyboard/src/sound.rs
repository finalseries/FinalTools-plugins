//! Sounds: what is said, noises and music, as samples, and what is known of where they came from.

use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use lang::{tr, trf};

use crate::noise;

/// How many samples a second has, everywhere in here.
pub const RATE: u32 = 44100;
/// How many bars of a wave there are for a second.
pub const BARS: f32 = 50.;
/// The longest one that is taken, in seconds.
pub const LONGEST: usize = 15 * 60;
/// How long the end of a sound that begins again melts into its start.
const SEAM: f32 = 0.4;

/// One or two channels, one sample of each after the other.
#[derive(Default)]
pub struct Wave {
    channels: usize,
    samples: Vec<i16>,
    /// How loud it is, [`BARS`] times a second. The loudest is 1.
    bars: Vec<f32>,
}

impl Wave {
    pub fn new(channels: usize, samples: Vec<i16>) -> Wave {
        let step = RATE as usize / BARS as usize * channels.max(1);
        let peak = |part: &[i16]| part.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        let peaks: Vec<_> = samples.chunks(step).map(peak).collect();
        // One without any sound is not made to look loud.
        let top = peaks.iter().copied().max().unwrap_or(0).max(650) as f32;
        Wave {
            channels,
            samples,
            bars: peaks.into_iter().map(|p| p as f32 / top).collect(),
        }
    }

    pub fn mono(samples: &[f32]) -> Wave {
        Wave::new(1, samples.iter().map(|s| whole(*s)).collect())
    }

    /// How many samples each channel has.
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }

    pub fn seconds(&self) -> f32 {
        self.frames() as f32 / RATE as f32
    }

    pub fn bars(&self) -> &[f32] {
        &self.bars
    }

    /// What the left and the right ear hear there.
    pub fn at(&self, frame: usize) -> [f32; 2] {
        let from = frame * self.channels;
        let one = |n: usize| {
            self.samples
                .get(from + n)
                .map_or(0., |s| *s as f32 / 32768.)
        };
        match self.channels {
            0 => [0.; 2],
            1 => [one(0); 2],
            _ => [one(0), one(1)],
        }
    }

    /// The same without the seam, when it is heard again and again.
    fn ring(&self) -> Wave {
        let frames = self.frames();
        let seam = ((SEAM * RATE as f32) as usize).min(frames / 4);
        let left = frames - seam;
        let mut samples = self.samples[..left * self.channels].to_vec();
        for n in 0..seam {
            let part = n as f32 / seam as f32 * std::f32::consts::FRAC_PI_2;
            for c in 0..self.channels {
                let at = |frame: usize| self.samples[frame * self.channels + c] as f32;
                let both = at(n) * part.sin() + at(left + n) * part.cos();
                samples[n * self.channels + c] = both.clamp(-32768., 32767.) as i16;
            }
        }
        Wave::new(self.channels, samples)
    }
}

fn whole(sample: f32) -> i16 {
    (sample.clamp(-1., 1.) * 32767.).round() as i16
}

/// Where a sound came from, and what is saved of it.
#[derive(Clone, PartialEq)]
pub enum Source {
    /// One of [`noise::ALL`], by its name.
    Made,
    /// The bytes of a file, and how its name ended. What was recorded here is one, too.
    File { end: String, bytes: Vec<u8> },
}

pub struct Sound {
    pub name: String,
    pub from: Source,
    /// It was recorded here. In a file from before this was kept it is not known, and the name is read as it is.
    pub heard: bool,
    seconds: f32,
    /// Not there until somebody has read it: the sounds of a board that is opened are read later.
    wave: OnceLock<Arc<Wave>>,
    ring: OnceLock<Arc<Wave>>,
}

impl PartialEq for Sound {
    fn eq(&self, other: &Sound) -> bool {
        std::ptr::eq(self, other) || (self.name == other.name && self.from == other.from)
    }
}

/// What the name of a recording begins with, and a number may come after it.
// One language: it is what the files have, and [`Sound::called`] is what people read.
pub const HEARD: &str = "录音";

impl std::fmt::Debug for Sound {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Sound({}, {} s)", self.name, self.seconds())
    }
}

impl Sound {
    pub fn new(name: String, from: Source, wave: Wave) -> Sound {
        let sound = Sound::unread(name, from, wave.seconds());
        let _ = sound.wave.set(Arc::new(wave));
        sound
    }

    /// One of a file, of which only is known how long it is.
    pub fn unread(name: String, from: Source, seconds: f32) -> Sound {
        Sound {
            name,
            from,
            heard: false,
            seconds,
            wave: OnceLock::new(),
            ring: OnceLock::new(),
        }
    }

    /// What people read: what was made or heard here has a name in each language, and the rest the one it was given.
    pub fn called(&self) -> Cow<'_, str> {
        let name = &*self.name;
        if self.from == Source::Made {
            return noise::called(name).unwrap_or(name).into();
        }
        match name.strip_prefix(HEARD).filter(|_| self.heard) {
            Some("") => tr!("录音", "Recording").into(),
            Some(n) if n.starts_with(' ') && n[1..].parse::<u32>().is_ok() => {
                trf!("录音{n}", "Recording{n}").into()
            }
            _ => name.into(),
        }
    }

    pub fn is_read(&self) -> bool {
        self.wave.get().is_some()
    }

    /// It was read, and there is nothing in it.
    pub fn is_broken(&self) -> bool {
        self.wave.get().is_some_and(|w| w.frames() == 0)
    }

    /// Reads it, if nobody has. One that cannot be read is quiet.
    pub fn read(&self) {
        self.wave.get_or_init(|| {
            let wave = match &self.from {
                Source::Made => noise::noise(&self.name).map(|s| Wave::mono(&s)),
                Source::File { bytes, .. } => decode(bytes).ok(),
            };
            Arc::new(wave.unwrap_or_default())
        });
    }

    /// One of those that are made here.
    pub fn made(name: &str) -> Option<Sound> {
        let samples = noise::noise(name)?;
        Some(Sound::new(name.into(), Source::Made, Wave::mono(&samples)))
    }

    /// What was heard here. What is recorded has a name that begins with [`HEARD`].
    pub fn heard(name: String, samples: &[f32]) -> Sound {
        let wave = Wave::mono(samples);
        let from = Source::File {
            end: "wav".into(),
            bytes: to_wav(&wave),
        };
        let mut sound = Sound::new(name, from, wave);
        sound.heard = true;
        sound
    }

    pub fn seconds(&self) -> f32 {
        self.seconds
    }

    pub fn wave(&self) -> Arc<Wave> {
        self.wave.get().cloned().unwrap_or_default()
    }

    /// The same for one that begins again when it is over.
    pub fn ring(&self) -> Arc<Wave> {
        match self.wave.get() {
            Some(wave) => self.ring.get_or_init(|| Arc::new(wave.ring())).clone(),
            None => Arc::default(),
        }
    }
}

/// How long a sound is heard.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Till {
    /// As long as [`Cue::long`] says.
    #[default]
    Long,
    /// To the end of the shot with this [`id`](crate::board::Shot::id), whatever becomes of the seconds in between.
    Shot(u32),
    /// To the end of the film.
    End,
}

/// Tells a sound in the film from all others, wherever it is moved to. It is not saved, and two that are the same but for it
/// are equal.
#[derive(Clone, Copy, Debug)]
pub struct Tag(u64);

impl Tag {
    pub fn fresh() -> Tag {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Tag(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    pub fn number(self) -> u64 {
        self.0
    }
}

impl PartialEq for Tag {
    fn eq(&self, _: &Tag) -> bool {
        true
    }
}

/// A sound in the film.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub sound: Arc<Sound>,
    /// How many seconds after the start of its shot it begins, or of the film.
    pub at: f32,
    pub long: f32,
    pub till: Till,
    /// How many seconds of its beginning are left out.
    pub skip: f32,
    /// From 0 to 1.
    pub loud: f32,
    pub off: bool,
    /// It becomes quiet while somebody speaks.
    pub ducks: bool,
    pub tag: Tag,
}

impl Cue {
    fn new(sound: Arc<Sound>, loud: f32) -> Cue {
        Cue {
            at: 0.,
            long: sound.seconds(),
            till: Till::Long,
            skip: 0.,
            loud,
            off: false,
            ducks: false,
            tag: Tag::fresh(),
            sound,
        }
    }

    pub fn line(sound: Arc<Sound>) -> Cue {
        Cue::new(sound, 1.)
    }

    pub fn noise(sound: Arc<Sound>, at: f32) -> Cue {
        Cue {
            at,
            ..Cue::new(sound, 0.7)
        }
    }

    pub fn music(sound: Arc<Sound>) -> Cue {
        Cue {
            till: Till::End,
            ducks: true,
            ..Cue::new(sound, 0.6)
        }
    }
}

/// Without the quiet before the first word and after the last one, and how many seconds were left out at the start. None when
/// nothing was heard.
pub fn trimmed(samples: &[f32]) -> Option<(&[f32], f32)> {
    let step = RATE as usize / 50;
    let peak = |part: &[f32]| part.iter().fold(0f32, |top, s| top.max(s.abs()));
    let peaks: Vec<_> = samples.chunks(step).map(peak).collect();
    let top = peaks.iter().copied().fold(0f32, f32::max);
    if top < 0.004 {
        return None;
    }
    let heard = |p: &f32| *p > (top * 0.07).max(0.006).min(top * 0.9);
    let (first, last) = (
        peaks.iter().position(heard)?,
        peaks.iter().rposition(heard)?,
    );
    let more = |seconds: f32| (seconds * RATE as f32) as usize;
    let from = (first * step).saturating_sub(more(0.08));
    let to = ((last + 1) * step + more(0.2)).min(samples.len());
    Some((&samples[from..to], from as f32 / RATE as f32))
}

pub fn too_long() -> String {
    trf!(
        "这个声音太长了，最长 {} 分钟",
        "This sound is too long. The longest is {} minutes.",
        LONGEST / 60
    )
}

/// The samples of a file. What this program wrote it reads itself, and Windows the rest.
pub fn decode(bytes: &[u8]) -> Result<Wave, String> {
    if let Some(wave) = from_wav(bytes) {
        return match wave.frames() > LONGEST * RATE as usize {
            true => Err(too_long()),
            false => Ok(wave),
        };
    }
    #[cfg(windows)]
    return crate::audio::decode(bytes);
    #[cfg(not(windows))]
    Err(tr!("这个声音文件打不开", "Couldn’t open this sound file").into())
}

/// A sound from a file that somebody has chosen.
pub fn chosen(name: &str, end: &str, bytes: Vec<u8>) -> Result<Sound, String> {
    let wave = decode(&bytes)?;
    if wave.frames() == 0 {
        return Err(tr!("这个文件里没有声音", "There is no sound in this file").into());
    }
    let end = end.to_lowercase();
    Ok(Sound::new(name.into(), Source::File { end, bytes }, wave))
}

fn to_wav(wave: &Wave) -> Vec<u8> {
    let size = wave.samples.len() as u32 * 2;
    let channels = wave.channels as u16;
    let mut out = Vec::with_capacity(size as usize + 44);
    out.extend(b"RIFF");
    out.extend((size + 36).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    out.extend(channels.to_le_bytes());
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * u32::from(channels) * 2).to_le_bytes());
    out.extend((channels * 2).to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(wave.samples.iter().flat_map(|s| s.to_le_bytes()));
    out
}

/// A WAV as this program writes it. All others are read by Windows.
pub fn from_wav(bytes: &[u8]) -> Option<Wave> {
    let (head, samples) = bytes.split_at_checked(44)?;
    let same = |at: usize, what: &[u8]| head[at..].starts_with(what);
    let ours = same(0, b"RIFF") && same(8, b"WAVEfmt \x10\0\0\0\x01\0") && same(36, b"data");
    let rate = same(24, &RATE.to_le_bytes()) && same(34, &16u16.to_le_bytes());
    let channels = usize::from(head[22]);
    let whole = same(40, &(samples.len() as u32).to_le_bytes());
    if !ours || !rate || !whole || !matches!(channels, 1 | 2) || head[23] != 0 {
        return None;
    }
    let samples = samples.as_chunks::<2>().0.iter();
    Some(Wave::new(
        channels,
        samples.map(|s| i16::from_le_bytes(*s)).collect(),
    ))
}

/// Samples with another rate, one of each channel after the other, as ones with [`RATE`].
pub fn at_our_rate(channels: usize, rate: u32, samples: Vec<i16>) -> Vec<i16> {
    if rate == RATE {
        return samples;
    }
    // Between two samples there are so many places that are told apart, and so many samples around it are asked.
    const PLACES: usize = 256;
    const AROUND: usize = 16;
    // What is too high for the lower rate would come back as something else.
    let low = (RATE as f32 / rate as f32).min(1.) * 0.96;
    let shape = |far: f32| {
        let x = far * std::f32::consts::PI;
        let wave = if x.abs() < 1e-4 {
            1.
        } else {
            (x * low).sin() / (x * low)
        };
        let edge = (far / AROUND as f32).clamp(-1., 1.) * std::f32::consts::FRAC_PI_2;
        wave * low * edge.cos().powi(2)
    };
    let table: Vec<[f32; AROUND * 2]> = (0..=PLACES)
        .map(|place| {
            let part = place as f32 / PLACES as f32;
            let all: [f32; AROUND * 2] =
                std::array::from_fn(|n| shape(n as f32 - (AROUND as f32 - 1.) - part));
            let sum: f32 = all.iter().sum();
            all.map(|v| v / sum)
        })
        .collect();
    let frames = samples.len() / channels;
    let step = rate as f64 / RATE as f64;
    let count = (frames as f64 / step) as usize;
    let mut out = Vec::with_capacity(count * channels);
    for n in 0..count {
        let at = n as f64 * step;
        let first = at as usize;
        let weights = &table[((at - first as f64) * PLACES as f64).round() as usize];
        for c in 0..channels {
            let mut sum = 0.;
            for (k, weight) in weights.iter().enumerate() {
                let frame = (first + k + 1).checked_sub(AROUND);
                let sample = frame.and_then(|f| samples.get(f * channels + c));
                sum += sample.map_or(0., |s| *s as f32 / 32768.) * weight;
            }
            out.push(whole(sum));
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn tone(hertz: f32, rate: u32, seconds: f32) -> Vec<f32> {
        let step = hertz * std::f32::consts::TAU / rate as f32;
        let count = (seconds * rate as f32) as usize;
        (0..count).map(|n| (n as f32 * step).sin() * 0.5).collect()
    }

    #[test]
    fn a_recording_is_read_in_the_language_in_use_and_a_file_as_it_is() {
        for (name, heard, reads) in [
            ("录音", true, "Recording"),
            ("录音 12", true, "Recording 12"),
            ("录音 12", false, "录音 12"),
            ("录音 一", true, "录音 一"),
            ("录音棚", true, "录音棚"),
            ("开门", true, "开门"),
        ] {
            let sound = Sound::heard(name.into(), &tone(440., RATE, 0.1));
            assert!(sound.heard);
            let sound = Sound { heard, ..sound };
            lang::with(lang::Lang::Zh, || assert_eq!(sound.called(), name));
            lang::with(lang::Lang::En, || assert_eq!(sound.called(), reads));
        }
    }

    #[test]
    fn what_was_heard_is_a_wav_that_is_read_again() {
        let sound = Sound::heard("录音".into(), &tone(440., RATE, 0.5));
        let Source::File { end, bytes } = &sound.from else {
            panic!("no file");
        };
        assert_eq!(end, "wav");
        let back = from_wav(bytes).unwrap();
        assert_eq!((back.channels, &back.samples), (1, &sound.wave().samples));
        assert_eq!((back.seconds(), back.bars.len()), (0.5, 25));
        assert!(back.bars.iter().all(|b| *b > 0.95));
        for cut in [0, 10, 44, bytes.len() - 1] {
            assert!(
                from_wav(&bytes[..cut]).is_none_or(|w| w.frames() == 0),
                "{cut}"
            );
        }
    }

    #[test]
    fn the_quiet_around_a_line_is_left_out() {
        let quiet = vec![0.001; RATE as usize];
        let all = [quiet.clone(), tone(300., RATE, 0.5), quiet.clone()].concat();
        let (line, skip) = trimmed(&all).unwrap();
        assert!((skip - 0.92).abs() < 0.03, "{skip}");
        assert!((line.len() as f32 / RATE as f32 - 0.78).abs() < 0.03);
        assert!(trimmed(&quiet).is_none() && trimmed(&[]).is_none());
    }

    fn small(samples: Vec<f32>) -> Vec<i16> {
        samples.into_iter().map(whole).collect()
    }

    #[test]
    fn another_rate_sounds_the_same() {
        for rate in [8000, 22050, 48000, 96000] {
            let there = at_our_rate(1, rate, small(tone(1000., rate, 0.2)));
            let want = tone(1000., RATE, 0.2);
            assert!(there.len().abs_diff(want.len()) < 8, "{rate}");
            for n in 300..there.len() - 300 {
                let off = there[n] as f32 / 32767. - want[n];
                assert!(off.abs() < 0.01, "{rate} {n}: {off}");
            }
        }
        // Both channels, and none that is too high for this rate.
        let two: Vec<_> = tone(1000., 48000, 0.2)
            .into_iter()
            .flat_map(|s| [s, 0.])
            .collect();
        let there = at_our_rate(2, 48000, small(two));
        assert!(there.as_chunks::<2>().0.iter().all(|s| s[1] == 0));
        let high = at_our_rate(1, 96000, small(tone(40000., 96000, 0.2)));
        let loud = high[300..high.len() - 300]
            .iter()
            .map(|s| s.unsigned_abs())
            .max();
        assert!(loud.unwrap() < 400, "{loud:?}");
    }

    #[test]
    fn one_that_begins_again_has_no_seam() {
        let sound = Sound::heard("a".into(), &tone(100.3, RATE, 2.));
        let ring = sound.ring();
        assert_eq!(
            ring.frames(),
            RATE as usize * 2 - (SEAM * RATE as f32) as usize
        );
        let jump = |a: usize, b: usize| (ring.at(a)[0] - ring.at(b)[0]).abs();
        assert!(jump(ring.frames() - 1, 0) < 0.02);
        // One without anything in it stays so.
        let none = Sound::heard("b".into(), &[]);
        assert_eq!((none.ring().frames(), none.wave().at(5)), (0, [0.; 2]));
    }
}
