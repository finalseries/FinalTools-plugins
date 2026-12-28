//! The decoder of what plays, in the process that reads.

use std::path::PathBuf;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use preview_image::cover::cover;
use safe_read::play::{Command, Going, Media, Now, Track};
use safe_read::reason::Limit;
use safe_read::source::Fault;
use safe_read::worker::{Decoder, Extent, Input, Out, Problem};
use safe_read::Unplayable;

use crate::container::{is_text, Container};
use crate::cut::is_cut;
use crate::engine::{event, missing, Engine, Event, Events, Kind, Lent, Player};
use crate::system::{is_mute, tidy, Light};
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
/// Who waits so long for more of the file waits for that, and does not play on without it: Windows would.
const LATE: Duration = Duration::from_millis(500);
/// As near as this, in seconds, is there.
const NEAR: f64 = 0.5;
/// How often it is looked whether there is anything to be heard on. When it changes there may be nothing for a moment.
const EARS: Duration = Duration::from_secs(1);
/// So often in a row it is begun anew without anything of it being played, and no more.
const TRIES: u32 = 3;

/// Plays what Windows can.
pub struct Films;

/// The same where something is not as it should be: for the tests.
#[derive(Default)]
pub struct Rigged {
    /// On a Windows that comes without a player.
    pub without_player: bool,
    /// While there is such a file in this folder nothing is there to be heard on (`mute`), or nothing more comes of what is
    /// read (`stall`).
    pub folder: Option<PathBuf>,
}

static RIGGED: OnceLock<PathBuf> = OnceLock::new();

fn is_rigged(name: &str) -> bool {
    RIGGED.get().is_some_and(|f| f.join(name).exists())
}

impl Decoder for Rigged {
    fn extensions(&self) -> &'static [&'static str] {
        Films.extensions()
    }

    fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
        if let Some(folder) = &self.folder {
            let _ = RIGGED.set(folder.clone());
        }
        let with = With {
            start: if self.without_player {
                || None
            } else {
                Player::start
            },
            is_mute: || is_rigged("mute") || is_mute(),
            // Once.
            fails: || {
                let of = RIGGED.get().map(|folder| folder.join("fail"));
                of.is_some_and(|file| std::fs::remove_file(file).is_ok())
            },
            before: || {
                while is_rigged("stall") {
                    std::thread::sleep(Duration::from_millis(5));
                }
            },
        };
        show(input, out, with)
    }
}

/// What there is of Windows.
#[derive(Clone, Copy)]
struct With {
    start: fn() -> Option<Player>,
    is_mute: fn() -> bool,
    /// Whether what it is heard on is to fail now.
    fails: fn() -> bool,
    /// Done before some of the file is read.
    before: fn(),
}

impl Decoder for Films {
    fn extensions(&self) -> &'static [&'static str] {
        &[
            "mp4", "m4v", "mov", "3gp", "3g2", "wmv", "asf", "avi", "mkv", "webm", "mpg", "mpeg",
            "ts", "mts", "m2ts", "mp3", "m4a", "aac", "adts", "wav", "wma", "flac", "ogg", "opus",
        ]
    }

    fn show(&self, input: &mut Input, out: &mut Out) -> Result<Extent, Problem> {
        let with = With {
            start: Player::start,
            is_mute,
            fails: || false,
            before: || {},
        };
        show(input, out, with)
    }
}

fn show(input: &mut Input, out: &mut Out, with: With) -> Result<Extent, Problem> {
    let container = container(input)?;
    let mut tags = tags::read(input, container)?;
    if tags.is_protected {
        return Err(Problem::Unplayable(Unplayable::Protected));
    }
    let picture = tags.cover.take().filter(|_| !tags.has_picture);
    let picture = picture.and_then(|bytes| cover(input, out, bytes, COVER));
    let (title, artist) = (tags.title.take(), tags.artist.take());
    let is_cut = is_cut(input, container)?;
    let player = (with.start)().ok_or(Problem::Unplayable(Unplayable::NoPlayer))?;
    let file = Lent::new(input, with.before);
    let mut opened =
        open(&player, &file, container, &tags, with.is_mute).map_err(|stop| match stop {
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
    (opened.media.title, opened.media.artist) = (title, artist);
    // Where to go stands at the end of these, and Windows does not say that it cannot do without.
    opened.media.seeks &= !(is_cut && container == Container::Matroska);
    let picture = picture.filter(|_| opened.media.size.is_none());
    play(
        opened,
        container,
        is_cut,
        with.fails,
        out,
        picture.unwrap_or_default(),
    )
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

/// How the file is given to Windows.
struct Origin<'a> {
    player: &'a Player,
    file: &'a Lent<'a>,
    name: String,
    only_sound: bool,
    sounds: &'a [bool],
    is_mute: fn() -> bool,
}

struct Opened<'a> {
    origin: Origin<'a>,
    engine: Engine,
    events: Events<Command>,
    tell: Sender<Event<Command>>,
    media: Media,
}

/// Why nothing of it can be played.
#[derive(Clone, Copy, PartialEq)]
enum Stop {
    Fault(Fault),
    TooWide(u32, u32),
    Not(Unplayable),
}

const UNKNOWN: Stop = Stop::Not(Unplayable::Unknown);

impl Stop {
    /// Without anything to be heard on Windows does not play the best of songs, and does not say why.
    fn or_unheard(self, has_sound: bool, is_mute: fn() -> bool) -> Stop {
        match self {
            UNKNOWN if has_sound && is_mute() => Stop::Not(Unplayable::Unheard),
            _ => self,
        }
    }
}

fn open<'a>(
    player: &'a Player,
    file: &'a Lent,
    container: Container,
    tags: &'a Tags,
    is_mute: fn() -> bool,
) -> Result<Opened<'a>, Stop> {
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
    let origin = |only_sound| Origin {
        player,
        file,
        name: format!("a.{}", container.extension()),
        only_sound,
        sounds: &tags.sounds,
        is_mute,
    };
    let mut has_picture = false;
    let first = origin(is_sound).open(tags, &mut has_picture);
    match first {
        // Its sound may be good all the same.
        Err(UNKNOWN) if !is_sound => {
            let opened = origin(true).open(tags, &mut false);
            let has_sound = !tags.sounds.is_empty();
            let mut opened = opened.map_err(|stop| stop.or_unheard(has_sound, is_mute))?;
            if has_picture || tags.has_picture {
                opened.media.picture = Track::Cannot;
            }
            Ok(opened)
        }
        first => first.map_err(|stop| stop.or_unheard(is_sound, is_mute)),
    }
}

/// What came of it.
#[derive(Default)]
struct Loaded {
    size: Option<(u32, u32)>,
    lacks: Vec<Kind>,
    /// What it was told meanwhile.
    told: Vec<Command>,
}

impl<'a> Origin<'a> {
    fn open(self, tags: &Tags, has_picture: &mut bool) -> Result<Opened<'a>, Stop> {
        let (tell, events) = channel();
        let (player, file, only_sound) = (self.player, self.file, self.only_sound);
        let engine = Engine::open(player, file, &self.name, only_sound, tell.clone());
        let engine = engine.map_err(|_| UNKNOWN)?;
        let Loaded { size, lacks, .. } = self.ready(&engine, &events, has_picture)?;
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
            Track::Cannot if (self.is_mute)() => Track::Unheard,
            sound => sound,
        };
        let there = count(Kind::Picture) > 0 || tags.has_picture;
        let picture = track(size.is_some(), there, Kind::Picture);
        if sound != Track::Plays && picture != Track::Plays {
            let is_none = sound == Track::None && picture == Track::None;
            return Err(if is_none {
                Stop::Not(Unplayable::Nothing)
            } else {
                UNKNOWN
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
            origin: self,
            engine,
            events,
            tell,
            media,
        })
    }

    /// Waits until it can be seen and heard: some of what Windows says it can play fails with the first picture.
    fn ready(
        &self,
        engine: &Engine,
        events: &Events<Command>,
        has_picture: &mut bool,
    ) -> Result<Loaded, Stop> {
        let file = self.file;
        let (mut is_ready, mut is_seen) = (false, false);
        let mut loaded = Loaded::default();
        while !is_ready || loaded.size.is_some() && !is_seen {
            let event = match events.recv_timeout(STEP) {
                Ok(event) => event,
                // It could be played by now, and has nothing to show.
                Err(_) if is_ready && file.rests() > SEEN && file.waits().is_zero() => {
                    return Err(UNKNOWN);
                }
                Err(_) => continue,
            };
            match event {
                Event::Broke => return Err(file.fault().map_or(UNKNOWN, Stop::Fault)),
                Event::Player(event::FAILED, code) => {
                    return Err(match file.fault() {
                        Some(fault) => Stop::Fault(fault),
                        None if is_licence(code) => Stop::Not(Unplayable::Protected),
                        None => UNKNOWN,
                    });
                }
                Event::Player(event::KNOWN, _) => {
                    if engine.has_picture() && !self.only_sound {
                        *has_picture = true;
                        let (stored, shape) = engine.size().ok_or(UNKNOWN)?;
                        if stored.0 > SIDE || stored.1 > SIDE {
                            return Err(Stop::TooWide(stored.0, stored.1));
                        }
                        let seen = seen(stored, shape);
                        engine.show(seen).map_err(|_| UNKNOWN)?;
                        loaded.size = Some(seen);
                    }
                    choose(engine, self.sounds);
                }
                Event::Player(event::READY, _) => is_ready = true,
                Event::Player(event::SEEN, _) => is_seen = true,
                Event::Player(event::MISSING, code) => loaded.lacks.push(missing(code)),
                Event::Told(command) => loaded.told.push(command),
                Event::Player(..) => {}
            }
        }
        Ok(loaded)
    }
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

/// What Windows says when it cannot be heard any more: <https://learn.microsoft.com/en-us/windows/win32/medfound/media-foundation-error-codes>,
/// and those of `audioclient.h`.
fn is_of_ears(code: u32) -> bool {
    matches!(code, 0x8889_0000..=0x8889_FFFF | 0xC00D_4E84..=0xC00D_4E8F)
}

/// Does what it is told until something is wrong with the file, or nobody listens any more.
fn play(
    opened: Opened,
    container: Container,
    is_cut: bool,
    fails: fn() -> bool,
    out: &mut Out,
    with: Vec<u8>,
) -> Result<Extent, Problem> {
    let Opened {
        origin,
        engine,
        events,
        tell,
        media,
    } = opened;
    let file = origin.file;
    let mut state = Playing {
        origin: &origin,
        engine: &engine,
        events: &events,
        tell: tell.clone(),
        length: media.length.map(|micros| micros as f64 / 1e6),
        seeks: media.seeks,
        is_film: media.size.is_some(),
        is_heard: media.sound == Track::Plays,
        is_rough: container == Container::Transport,
        says_length: matches!(
            container,
            Container::Mp4 | Container::Matroska | Container::Asf | Container::Flac
        ),
        volume: 100,
        mutes: true,
        speed: 100,
        repeats: false,
        wants: false,
        loads: false,
        trip: None,
        waiting: None,
        done: 0,
        last: 0.0,
        from: 0.0,
        good: 0.0,
        played: 0.0,
        stop: None,
        edge: None,
        short: is_cut,
        near: false,
        unheard: false,
        lost: false,
        deaf: false,
        doubts: false,
        looked: Instant::now(),
        tries: 0,
    };
    let picture = media.size.and_then(|_| engine.picture());
    let told = move |command| {
        let _ = tell.send(Event::Told(command));
    };
    file.with(|input| out.plays(input, media, picture, &with, told))?;
    drop(with);
    let mut said = Now::default();
    let mut light = Light::default();
    loop {
        // One that is paused has nothing more to say.
        let first = if state.is_quiet() && state.now() == said {
            events.recv().map_err(RecvTimeoutError::from)
        } else {
            events.recv_timeout(STEP)
        };
        for event in first.into_iter().chain(events.try_iter()) {
            match event {
                Event::Told(command) => state.told(command)?,
                Event::Player(event::THERE, _) => state.there(),
                Event::Player(event::FAILED, code) => state.fell(code)?,
                Event::Broke => return Err(state.end()),
                Event::Player(..) => {}
            }
        }
        state.step();
        if fails() {
            state.fell(0x8889_0004)?;
        }
        state.listen()?;
        state.steer();
        let now = state.now();
        let is_seen = now.going == Going::Plays && state.trip.is_none();
        light.keep(state.is_film && is_seen);
        if now != said || state.done > 0 {
            out.now(now, std::mem::take(&mut state.done));
            said = now;
        }
    }
}

/// On its way to somewhere.
struct Trip {
    to: f64,
    /// Somebody told it to go there, and waits for it.
    is_told: bool,
    /// It is the second time: the first one led elsewhere.
    is_again: bool,
    /// It cannot go on from there.
    ends: bool,
    since: Instant,
}

struct Playing<'a> {
    origin: &'a Origin<'a>,
    engine: &'a Engine,
    events: &'a Events<Command>,
    tell: Sender<Event<Command>>,
    /// In seconds.
    length: Option<f64>,
    seeks: bool,
    is_film: bool,
    is_heard: bool,
    /// Windows goes only near to where it is to go.
    is_rough: bool,
    /// The length is that in the file, and none that Windows reckons.
    says_length: bool,
    volume: u32,
    mutes: bool,
    speed: u32,
    repeats: bool,
    /// It is to play, as soon as it can.
    wants: bool,
    /// It waits for more of the file.
    loads: bool,
    trip: Option<Trip>,
    /// Where it is to go after that. Only the last one counts.
    waiting: Option<f64>,
    /// What it was told and has done since that was last said.
    done: u32,
    /// Where it was when it was looked at last.
    last: f64,
    /// Where it began to play from, and the last place it is known to have played at.
    from: f64,
    good: f64,
    /// How much of it was played until then: to go somewhere is not to play.
    played: f64,
    /// It ended here, which is not its end.
    stop: Option<f64>,
    /// There is nothing after this.
    edge: Option<f64>,
    short: bool,
    near: bool,
    unheard: bool,
    /// It stopped as it could not be heard, and cannot go to where it was.
    lost: bool,
    /// What it was heard on is gone, and Windows plays no more of it.
    deaf: bool,
    /// Nothing was there to be heard on when that was looked for last.
    doubts: bool,
    looked: Instant,
    /// How often it was begun anew since anything was played, or since it was told to go somewhere.
    tries: u32,
}

impl Playing<'_> {
    fn told(&mut self, command: Command) -> Result<(), Problem> {
        let engine = self.engine;
        // What it cannot do it stays without: how it goes is said in any case.
        match command {
            // There is nothing else of a song.
            Command::Play if self.unheard && !self.is_film => {}
            Command::Play => {
                // On its way to somewhere it is not at its end any more.
                let has_ended = self.has_ended();
                match &mut self.trip {
                    Some(trip) => trip.ends = false,
                    None if !has_ended => {}
                    None if self.seeks => self.go(0.0, false),
                    None => {
                        (self.tries, self.lost) = (0, false);
                        // What it is told meanwhile comes after this.
                        (self.wants, self.done) = (true, self.done + 1);
                        return self.anew(0.0, false);
                    }
                }
                // Only now: at its end it does not want to any more.
                self.wants = true;
            }
            Command::Pause => self.wants = false,
            Command::Seek(to) => {
                // It may go wrong each time that is wanted.
                self.tries = 0;
                self.seek(to as f64 / 1e6);
                return Ok(());
            }
            Command::Volume(percent) => {
                self.volume = percent.min(100);
                let _ = engine.volume(f64::from(self.volume) / 100.0);
            }
            Command::Mute(is_on) => {
                self.mutes = is_on;
                let _ = engine.mute(is_on);
            }
            Command::Speed(percent) => {
                let percent = percent.clamp(50, 200);
                if engine.speed(f64::from(percent) / 100.0).is_ok() {
                    self.speed = percent;
                }
            }
            Command::Repeat(is_on) => {
                self.repeats = is_on;
                let _ = engine.repeat(is_on);
            }
        }
        self.done += 1;
        Ok(())
    }

    fn has_ended(&self) -> bool {
        self.stop.is_some() || self.engine.has_ended()
    }

    /// Looks how far it is. When there is no more of a file Windows says that it is at its end, wherever that is.
    fn step(&mut self) {
        if self.trip.is_some() || self.stop.is_some() || self.deaf {
            return;
        }
        let length = self.length.filter(|_| self.says_length).unwrap_or(0.0);
        // The length may be a little more than there is. But if it went where nothing is, it was nowhere.
        let is_early = |at: f64| {
            let is_nowhere = self.short && at <= self.from + 0.1;
            let most = if is_nowhere {
                NEAR
            } else {
                2.0 + length / 100.0
            };
            length - at > most
        };
        if self.engine.has_ended() {
            self.wants = false;
            if is_early(self.last) {
                (self.short, self.stop) = (true, Some(self.good));
                if self.last > self.from + BEGINS {
                    self.edge = self.stop;
                }
            }
            return;
        }
        let at = self.engine.at();
        if at < self.last {
            // It began again by itself.
            self.short |= self.repeats && at + 1.0 < self.last && is_early(self.last);
            self.from = at;
        }
        self.played += (at - self.last).max(0.0);
        self.last = at;
        // The clock goes on for a moment where there is nothing.
        if at > self.from + BEGINS {
            (self.good, self.tries) = (at, 0);
        }
    }

    fn seek(&mut self, to: f64) {
        let Some(length) = self.length.filter(|_| self.seeks) else {
            self.done += 1;
            return;
        };
        let to = to.min(length);
        if self.trip.is_some() {
            // The one that waited will not be gone to any more.
            self.done += u32::from(self.waiting.replace(to).is_some());
            return;
        }
        self.go(to, true);
    }

    fn go(&mut self, to: f64, is_told: bool) {
        self.step();
        // While it plays Windows starts the clock at once, is late with the first pictures, and then shows none until the next one
        // that needs no other: that may take seconds. Nor does it say then where it really came to.
        let _ = self.engine.pause();
        let edge = self.edge.filter(|edge| to > *edge);
        let to = edge.unwrap_or(to);
        if self.engine.seek(to).is_ok() {
            (self.stop, self.near) = (None, false);
            self.trip = Some(Trip {
                to,
                is_told,
                is_again: false,
                ends: edge.is_some(),
                since: Instant::now(),
            });
        } else {
            self.done += u32::from(is_told);
        }
    }

    /// It is where it was to go, or as near as it gets.
    fn there(&mut self) {
        let Some(trip) = &mut self.trip else {
            return;
        };
        let at = if self.engine.has_ended() {
            trip.to
        } else {
            self.engine.at()
        };
        // A film may begin a little after its beginning.
        let is_off = (at - trip.to).abs() > NEAR && trip.to > 0.0;
        if is_off && self.is_rough && !trip.is_again && self.waiting.is_none() {
            trip.is_again = true;
            if self.engine.seek((2.0 * trip.to - at).max(0.0)).is_ok() {
                return;
            }
        }
        (self.last, self.from) = (at, at);
        self.near |= is_off && trip.is_told;
        self.done += u32::from(trip.is_told);
        // Not if it goes on to somewhere else at once.
        let ends = trip.ends && self.waiting.is_none();
        self.stop = ends.then_some(at);
        self.wants &= !ends;
        self.trip = None;
        tidy();
        if let Some(to) = self.waiting.take() {
            self.go(to, true);
        }
    }

    /// Has it play or not, as it is wanted and as there is enough of it.
    fn steer(&mut self) {
        self.loads = self.origin.file.waits() > LATE;
        let is_held = self.loads || self.trip.is_some();
        let plays = self.wants && !is_held && self.stop.is_none() && !self.deaf;
        if plays == self.engine.is_paused() && !self.engine.has_ended() {
            let _ = if plays {
                self.engine.play()
            } else {
                self.engine.pause()
            };
        }
    }

    /// Windows plays no more of it, and says why.
    fn fell(&mut self, code: u32) -> Result<(), Problem> {
        if self.origin.file.fault().is_some() {
            return Err(self.end());
        }
        // A film that is only seen by now fails for another reason.
        let may_be = !self.is_film || !self.unheard;
        if self.is_heard && (is_of_ears(code) || may_be && (self.origin.is_mute)()) {
            // What it is to be heard on now is seen in a moment.
            self.deaf = true;
            return Ok(());
        }
        // That there is no more of it may show only when it is to go there.
        if self.played <= BEGINS && !self.short {
            return Err(self.end());
        }
        let (is_told, good) = (self.trip.is_some() || self.last > self.good, self.good);
        self.wants = false;
        self.anew(good, true)?;
        (self.short, self.near) = (true, is_told);
        Ok(())
    }

    /// Whether it can be heard. If something else is there to be heard on Windows goes on with that by itself; what it does not
    /// do is to begin again after there was nothing.
    fn listen(&mut self) -> Result<(), Problem> {
        let is_urgent = self.doubts || self.deaf && !self.unheard;
        if !self.is_heard || !is_urgent && self.looked.elapsed() < EARS {
            return Ok(());
        }
        self.looked = Instant::now();
        let is_mute = (self.origin.is_mute)();
        let is_sure = std::mem::replace(&mut self.doubts, is_mute && !self.unheard);
        let to = self.trip.as_ref().map_or(self.last, |trip| trip.to);
        let to = self.waiting.unwrap_or(to);
        let is_new = is_mute && is_sure && !self.unheard;
        if is_new {
            (self.unheard, self.doubts) = (true, false);
            self.wants &= self.is_film;
        }
        let is_back = !is_mute && (self.unheard || self.deaf);
        self.unheard &= is_mute;
        // A film is seen all the same, also if Windows gave it up once more.
        let is_only_seen = self.is_film && self.unheard && (is_new || self.deaf);
        if !is_back && !is_only_seen {
            return Ok(());
        }
        let ends = self.trip.is_none() && self.has_ended();
        if self.seeks {
            self.anew(to, ends)
        } else if self.deaf {
            // It would begin again by itself.
            (self.wants, self.lost) = (false, !ends);
            self.anew(to, true)
        } else {
            Ok(())
        }
    }

    /// Begins with the file again, and goes there. With `ends` it cannot go on from there.
    fn anew(&mut self, to: f64, ends: bool) -> Result<(), Problem> {
        let is_told = self.trip.take().is_some_and(|trip| trip.is_told);
        self.done += u32::from(is_told) + u32::from(self.waiting.take().is_some());
        self.stop = None;
        self.tries += 1;
        if self.tries > TRIES {
            return Err(self.end());
        }
        let (origin, engine) = (self.origin, self.engine);
        // What was said of it before does not count any more.
        let is_told = |event| match event {
            Event::Told(command) => Some(command),
            _ => None,
        };
        let mut told: Vec<Command> = self.events.try_iter().filter_map(is_told).collect();
        let loads = engine.load(origin.player, origin.file, &origin.name, self.tell.clone());
        let loaded = loads.map_err(|_| UNKNOWN).and_then(|()| {
            let mut has_picture = false;
            origin.ready(engine, self.events, &mut has_picture)
        });
        let loaded = loaded.map_err(|_| self.end())?;
        told.extend(loaded.told);
        self.deaf = false;
        let _ = engine.volume(f64::from(self.volume) / 100.0);
        let _ = engine.mute(self.mutes);
        let _ = engine.speed(f64::from(self.speed) / 100.0);
        let _ = engine.repeat(self.repeats);
        (self.last, self.from) = (to, to);
        // It is at its beginning.
        if to > 0.0 && self.seeks && engine.seek(to).is_ok() {
            self.trip = Some(Trip {
                to,
                is_told: false,
                is_again: true,
                ends,
                since: Instant::now(),
            });
        } else {
            self.stop = ends.then_some(to);
        }
        told.into_iter().try_for_each(|command| self.told(command))
    }

    /// Why there is no more of it.
    fn end(&self) -> Problem {
        let other = if self.played > BEGINS {
            Problem::Damaged
        } else {
            Problem::Unplayable(Unplayable::Unknown)
        };
        self.origin.file.fault().map_or(other, Problem::Reading)
    }

    fn how(&self) -> Going {
        let is_there = self.trip.is_none();
        let is_late = matches!(&self.trip, Some(trip) if trip.since.elapsed() > LATE);
        if self.trip.as_ref().is_some_and(|trip| trip.ends) || is_there && self.has_ended() {
            Going::Ended
        } else if !self.wants {
            Going::Paused
        } else if self.loads || self.deaf || is_late || is_there && !self.engine.is_ready() {
            Going::Loads
        } else {
            Going::Plays
        }
    }

    fn now(&self) -> Now {
        let to = self.waiting.or(self.trip.as_ref().map(|trip| trip.to));
        let at = to.or(self.stop).unwrap_or_else(|| {
            if self.deaf {
                self.last
            } else {
                self.engine.at()
            }
        });
        Now {
            at: (at * 1e6) as u64,
            going: self.how(),
            speed: self.speed,
            short: self.short,
            unheard: self.unheard,
            near: self.near,
            lost: self.lost,
        }
    }

    fn is_quiet(&self) -> bool {
        self.trip.is_none()
            && !self.unheard
            && !self.deaf
            && matches!(self.how(), Going::Paused | Going::Ended)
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
    fn only_errors_of_what_it_is_heard_on_are() {
        assert!(is_of_ears(0x8889_0004) && is_of_ears(0xC00D_4E85) && is_of_ears(0xC00D_4E87));
        assert!(!is_of_ears(0xC00D_36E5) && !is_of_ears(0x8000_4005));
    }

    #[test]
    fn only_errors_of_licences_are() {
        assert!(is_licence(0xC00D_2712) && is_licence(0xC00D_714A));
        assert!(!is_licence(0xC00D_36C4) && !is_licence(0xC00D_5212) && !is_licence(0x8000_4005));
    }
}
