//! The decoder of what plays, in the process that reads.

use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::Duration;

use preview_image::cover::cover;
use safe_read::play::{Command, Going, Media, Now, Track};
use safe_read::reason::Limit;
use safe_read::source::Fault;
use safe_read::worker::{Decoder, Extent, Input, Out, Problem};
use safe_read::Unplayable;

use crate::container::{is_text, Container};
use crate::engine::{event, missing, Engine, Event, Events, Kind, Lent, Player};
use crate::system::{is_mute, tidy};
use crate::tags::{self, Tags};

/// Neither side of a film is longer.
const SIDE: u32 = 8_192;
/// Nor that of the picture that goes with a song, as it is handed over.
const COVER: u32 = 1_000;
/// While it plays it says where it is as often as this.
const STEP: Duration = Duration::from_millis(250);
/// A picture comes in this time once there is all it takes.
const SEEN: Duration = Duration::from_secs(2);
/// What fails before so many seconds of it were played did not play.
const BEGINS: f64 = 0.5;

/// Plays what Windows can.
pub struct Films;

/// The same on a Windows that comes without a player: for the tests.
pub struct WithoutPlayer;

impl Decoder for WithoutPlayer {
    fn extensions(&self) -> &'static [&'static str] {
        Films.extensions()
    }

    fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
        show(input, out, || None)
    }
}

impl Decoder for Films {
    fn extensions(&self) -> &'static [&'static str] {
        &[
            "mp4", "m4v", "mov", "3gp", "3g2", "wmv", "asf", "avi", "mkv", "webm", "mpg", "mpeg",
            "ts", "mts", "m2ts", "mp3", "m4a", "aac", "adts", "wav", "wma", "flac", "ogg", "opus",
        ]
    }

    fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
        show(input, out, Player::start)
    }
}

fn show(
    input: &mut Input,
    out: &mut Out,
    start: fn() -> Option<Player>,
) -> Result<Extent, Problem> {
    let container = container(input)?;
    let mut tags = tags::read(input, container)?;
    if tags.is_protected {
        return Err(Problem::Unplayable(Unplayable::Protected));
    }
    let picture = tags.cover.take().filter(|_| !tags.has_picture);
    let picture = picture.and_then(|bytes| cover(input, out, bytes, COVER));
    let player = start().ok_or(Problem::Unplayable(Unplayable::NoPlayer))?;
    let size = input.size();
    let file = Lent::new(input);
    let mut opened = open(&player, &file, container, &tags).map_err(|stop| match stop {
        Stop::Fault(fault) => Problem::Reading(fault),
        Stop::TooWide(width, height) => {
            let side = SIDE;
            Problem::Over(Limit::Film {
                width,
                height,
                side,
            })
        }
        Stop::Not(why) => Problem::Unplayable(why),
    })?;
    opened.media.title = tags.title;
    opened.media.artist = tags.artist;
    if let Some(part) = picture.filter(|_| opened.media.size.is_none()) {
        out.part(&part, size, Some(size));
    }
    play(opened, &file, out)
}

fn container(input: &mut Input) -> Result<Container, Problem> {
    let after = match tags::id3_length(input.head()) {
        0 => None,
        length => {
            let mut after = vec![0; 4_096];
            let got = input.read_at(length, &mut after)?;
            after.truncate(got);
            Some(after)
        }
    };
    let head = input.head();
    Container::of(head, after.as_deref()).ok_or(if is_text(head) {
        Problem::Damaged
    } else {
        Problem::Unplayable(Unplayable::Unknown)
    })
}

struct Opened {
    engine: Engine,
    events: Events<Command>,
    tell: Sender<Event<Command>>,
    media: Media,
}

/// Why nothing of it can be played.
#[derive(Clone, Copy)]
enum Stop {
    Fault(Fault),
    TooWide(u32, u32),
    Not(Unplayable),
}

impl Stop {
    /// Without anything to be heard on Windows does not play the best of songs, and does not say why.
    fn or_unheard(self, has_sound: bool) -> Stop {
        match self {
            Stop::Not(Unplayable::Unknown) if has_sound && is_mute() => {
                Stop::Not(Unplayable::Unheard)
            }
            _ => self,
        }
    }
}

fn open(player: &Player, file: &Lent, container: Container, tags: &Tags) -> Result<Opened, Stop> {
    let is_sound = match container {
        Container::Mp3 | Container::Adts | Container::Flac | Container::Wave | Container::Ogg => {
            true
        }
        // These say what is in them.
        Container::Mp4 | Container::Asf | Container::Matroska => {
            !tags.has_picture && !tags.sounds.is_empty()
        }
        _ => false,
    };
    let name = format!("a.{}", container.extension());
    let mut has_picture = false;
    let first = ready(player, file, &name, is_sound, tags, &mut has_picture);
    match first {
        // Its sound may be good all the same.
        Err(Stop::Not(Unplayable::Unknown)) if !is_sound => {
            let opened = ready(player, file, &name, true, tags, &mut false);
            let mut opened = opened.map_err(|stop| stop.or_unheard(!tags.sounds.is_empty()))?;
            if has_picture || tags.has_picture {
                opened.media.picture = Track::Cannot;
            }
            Ok(opened)
        }
        first => first.map_err(|stop| stop.or_unheard(is_sound)),
    }
}

/// Opens it, and waits until it can be seen and heard: some of what Windows says it can play fails with the first picture.
fn ready(
    player: &Player,
    file: &Lent,
    name: &str,
    only_sound: bool,
    tags: &Tags,
    has_picture: &mut bool,
) -> Result<Opened, Stop> {
    let unknown = Stop::Not(Unplayable::Unknown);
    let (tell, events) = channel();
    let engine = Engine::open(player, file, name, only_sound, tell.clone()).map_err(|_| unknown)?;
    let (mut is_ready, mut is_seen, mut size) = (false, false, None);
    let mut lacks = Vec::new();
    while !is_ready || size.is_some() && !is_seen {
        let event = match events.recv_timeout(STEP) {
            Ok(event) => event,
            // It could be played by now, and has nothing to show.
            Err(_) if is_ready && file.rests() > SEEN => return Err(unknown),
            Err(_) => continue,
        };
        match event {
            Event::Broke => return Err(file.fault().map_or(unknown, Stop::Fault)),
            Event::Player(event::FAILED, code) => {
                return Err(match file.fault() {
                    Some(fault) => Stop::Fault(fault),
                    None if is_licence(code) => Stop::Not(Unplayable::Protected),
                    None => unknown,
                });
            }
            Event::Player(event::KNOWN, _) => {
                if engine.has_picture() && !only_sound {
                    *has_picture = true;
                    let (stored, shape) = engine.size().ok_or(unknown)?;
                    if stored.0 > SIDE || stored.1 > SIDE {
                        return Err(Stop::TooWide(stored.0, stored.1));
                    }
                    let seen = seen(stored, shape);
                    engine.show(seen).map_err(|_| unknown)?;
                    size = Some(seen);
                }
                choose(&engine, &tags.sounds);
            }
            Event::Player(event::READY, _) => is_ready = true,
            Event::Player(event::SEEN, _) => is_seen = true,
            Event::Player(event::MISSING, code) => lacks.push(missing(code)),
            _ => {}
        }
    }
    let streams = engine.streams();
    let count = |kind| streams.iter().filter(|(k, _)| *k == kind).count();
    let track = |has, there, kind| {
        if has && !lacks.contains(&kind) {
            Track::Plays
        } else if there || has {
            Track::Cannot
        } else {
            Track::None
        }
    };
    // Of what it knows nothing of Windows does not speak at all.
    let sounds = count(Kind::Sound).max(tags.sounds.len());
    let sound = match track(engine.has_sound(), sounds > 0, Kind::Sound) {
        Track::Cannot if is_mute() => Track::Unheard,
        sound => sound,
    };
    let there = count(Kind::Picture) > 0 || tags.has_picture;
    let picture = track(size.is_some(), there, Kind::Picture);
    if sound != Track::Plays && picture != Track::Plays {
        let is_none = sound == Track::None && picture == Track::None;
        return Err(if is_none {
            Stop::Not(Unplayable::Nothing)
        } else {
            unknown
        });
    }
    tidy();
    let length = engine.length().map(|seconds| (seconds * 1e6) as u64);
    let media = Media {
        size,
        length,
        seeks: length.is_some() && engine.seeks(),
        picture,
        sound,
        sounds: sounds as u32,
        ..Media::default()
    };
    Ok(Opened {
        engine,
        events,
        tell,
        media,
    })
}

/// With dots that are as wide as high: no row is made longer than it has to be.
fn seen((width, height): (u32, u32), shape: (u32, u32)) -> (u32, u32) {
    let (across, down) = (u64::from(shape.0), u64::from(shape.1));
    if across == 0 || down == 0 {
        return (width, height);
    }
    let wide = (u64::from(height) * across).div_ceil(down);
    let wide = wide.clamp(1, u64::from(SIDE)) as u32;
    // Rounded it would be another one.
    if wide.abs_diff(width) <= 1 {
        (width, height)
    } else {
        (wide, height)
    }
}

/// Which one is heard is up to the file, or else it is the first.
fn choose(engine: &Engine, sounds: &[bool]) {
    let streams = engine.streams();
    let all: Vec<(usize, bool)> = streams
        .iter()
        .enumerate()
        .filter(|(_, (kind, _))| *kind == Kind::Sound)
        .map(|(n, (_, is_on))| (n, *is_on))
        .collect();
    let named = sounds.iter().position(|is_on| *is_on);
    let one = named.filter(|_| sounds.len() == all.len()).unwrap_or(0);
    let wanted = |n| n == one;
    if all.len() < 2 || all.iter().enumerate().all(|(n, one)| one.1 == wanted(n)) {
        return;
    }
    let all = all.iter().enumerate();
    let all: Vec<_> = all.map(|(n, one)| (one.0 as u32, wanted(n))).collect();
    let _ = engine.select(&all);
}

/// The errors of licences, of either kind Windows has had: <https://learn.microsoft.com/en-us/windows/win32/medfound/media-foundation-error-codes>
fn is_licence(code: u32) -> bool {
    matches!(code, 0xC00D_2711..=0xC00D_2FFF | 0xC00D_3700 | 0xC00D_7148..=0xC00D_71FF)
}

/// Does what it is told until something is wrong with the file, or nobody listens any more.
fn play(opened: Opened, file: &Lent, out: &mut Out) -> Result<Extent, Problem> {
    let Opened {
        engine,
        events,
        tell,
        media,
    } = opened;
    let length = media.length;
    let mut state = Playing {
        engine: &engine,
        length: length.map(|micros| micros as f64 / 1e6),
        seeks: media.seeks,
        speed: 100,
        going: None,
        waiting: None,
        done: 0,
        last: 0.0,
        played: 0.0,
    };
    let picture = media.size.and_then(|_| engine.picture());
    let told = move |command| {
        let _ = tell.send(Event::Told(command));
    };
    file.with(|input| out.plays(input, media, picture, told))?;
    let mut said = Now::default();
    loop {
        // One that is paused has nothing to say.
        let first = if state.is_quiet() {
            events.recv().map_err(RecvTimeoutError::from)
        } else {
            events.recv_timeout(STEP)
        };
        for event in first.into_iter().chain(events.try_iter()) {
            match event {
                Event::Told(command) => state.told(command),
                Event::Player(event::THERE, _) => state.there(),
                Event::Player(event::FAILED, _) | Event::Broke => {
                    state.step();
                    let other = if state.played > BEGINS {
                        Problem::Damaged
                    } else {
                        Problem::Unplayable(Unplayable::Unknown)
                    };
                    return Err(file.fault().map_or(other, Problem::Reading));
                }
                _ => {}
            }
        }
        state.step();
        let now = state.now();
        if now != said || state.done > 0 {
            out.now(now, std::mem::take(&mut state.done));
            said = now;
        }
    }
}

struct Playing<'a> {
    engine: &'a Engine,
    /// In seconds.
    length: Option<f64>,
    seeks: bool,
    speed: u32,
    /// Where it is on its way to, and how it will be there.
    going: Option<(f64, Going)>,
    /// Where it is to go after that. Only the last one counts.
    waiting: Option<f64>,
    /// What it was told and has done since that was last said.
    done: u32,
    /// Where it was when it was looked at last, and how much of it was played until then: to go somewhere is not to play.
    last: f64,
    played: f64,
}

impl Playing<'_> {
    fn told(&mut self, command: Command) {
        let engine = self.engine;
        let done = match command {
            Command::Play => {
                // On its way to somewhere it is not at its end any more.
                if self.going.is_none() && engine.has_ended() {
                    let _ = engine.seek(0.0);
                }
                engine.play().map(|()| self.will_be(Going::Plays))
            }
            Command::Pause => engine.pause().map(|()| self.will_be(Going::Paused)),
            Command::Seek(to) => return self.seek(to as f64 / 1e6),
            Command::Volume(percent) => engine.volume(f64::from(percent.min(100)) / 100.0),
            Command::Mute(is_on) => engine.mute(is_on),
            Command::Speed(percent) => {
                let percent = percent.clamp(50, 200);
                let done = engine.speed(f64::from(percent) / 100.0);
                done.map(|()| self.speed = percent)
            }
            Command::Repeat(is_on) => engine.repeat(is_on),
        };
        // What it cannot do it stays without: how it goes is said in any case.
        let _ = done;
        self.done += 1;
    }

    fn will_be(&mut self, how: Going) {
        if let Some((_, going)) = &mut self.going {
            *going = how;
        }
    }

    /// Adds what was played since.
    fn step(&mut self) {
        if self.going.is_none() {
            let at = self.engine.at();
            self.played += (at - self.last).max(0.0);
            self.last = at;
        }
    }

    fn seek(&mut self, to: f64) {
        let Some(length) = self.length.filter(|_| self.seeks) else {
            self.done += 1;
            return;
        };
        let to = to.min(length);
        if self.going.is_some() {
            // The one that waited will not be gone to any more.
            self.done += u32::from(self.waiting.replace(to).is_some());
            return;
        }
        self.go(to);
    }

    fn go(&mut self, to: f64) {
        self.step();
        let before = self.how();
        if self.engine.seek(to).is_ok() {
            self.going = Some((to, before));
        } else {
            self.done += 1;
        }
    }

    /// It is where it was to go.
    fn there(&mut self) {
        if self.going.take().is_some() {
            self.done += 1;
            self.last = self.engine.at();
            tidy();
        }
        if let Some(to) = self.waiting.take() {
            self.go(to);
        }
    }

    fn how(&self) -> Going {
        if self.engine.has_ended() {
            Going::Ended
        } else if self.engine.is_paused() {
            Going::Paused
        } else if self.engine.is_ready() {
            Going::Plays
        } else {
            Going::Loads
        }
    }

    fn now(&self) -> Now {
        let (at, going) = match (self.waiting, self.going) {
            (Some(to), Some((_, before))) => (to, before),
            (None, Some(there)) => there,
            _ => (self.engine.at(), self.how()),
        };
        Now {
            at: (at * 1e6) as u64,
            going,
            speed: self.speed,
        }
    }

    fn is_quiet(&self) -> bool {
        self.going.is_none() && matches!(self.how(), Going::Paused | Going::Ended)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_are_as_wide_as_high() {
        for (stored, shape, is) in [
            ((1_280, 720), (16, 9), (1_280, 720)),
            ((1_280, 720), (2_560, 720), (2_560, 720)),
            ((1_440, 1_080), (16, 9), (1_920, 1_080)),
            ((720, 576), (16, 15), (615, 576)),
            ((854, 480), (16, 9), (854, 480)),
            ((640, 360), (0, 0), (640, 360)),
            ((8_192, 4_320), (u32::MAX, 1), (SIDE, 4_320)),
            // As wide as no number of 32 bits is.
            ((4_096, 4_096), (1 << 20, 1), (SIDE, 4_096)),
            ((4_096, 4_096), (1, 1 << 20), (1, 4_096)),
        ] {
            assert_eq!(seen(stored, shape), is, "{stored:?} {shape:?}");
        }
    }

    #[test]
    fn only_errors_of_licences_are() {
        assert!(is_licence(0xC00D_2712) && is_licence(0xC00D_714A));
        assert!(!is_licence(0xC00D_36C4) && !is_licence(0xC00D_5212) && !is_licence(0x8000_4005));
    }
}
