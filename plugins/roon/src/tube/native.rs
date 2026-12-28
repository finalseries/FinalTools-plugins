//! Music without a browser: yt-dlp ([`kit`]) fetches a song into memory, and Windows' Media Foundation plays it ([`media`]).
//! Of the songs nothing is written to the disk. The song after it is fetched ahead, since YouTube lets one wait some seconds.
//! A film comes after its sound, which is heard as soon as it is here.

use std::cell::Cell;
use std::ffi::OsString;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use super::deck::Track;
use super::kit::{Kit, Programs};
use super::media::{Film, Machine, Media};
use super::{Heard, Sound, Voice, Why};
use crate::link::Input;
use crate::lock;
use crate::win::Job;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How often it is told where the song is.
const TICK: Duration = Duration::from_millis(500);
/// A song in memory. Two hours are half of it.
const MOST: usize = 256 << 20;
/// What yt-dlp says when it goes wrong is shorter.
const WORDS: u64 = 64 << 10;
/// A sound that broke, as when the speakers were unplugged, is begun anew where it was; not again this soon.
const AGAIN: Duration = Duration::from_secs(5);

/// A whole file, of a song or of a film.
type Song = Arc<Vec<u8>>;

enum Say {
    Start {
        run: u64,
        of: Wanted,
        from: f64,
    },
    End,
    Ahead(Option<Wanted>),
    Pause(bool),
    Seek(f64),
    Volume(f64, bool),
    Watch(bool),
    /// From the fetching with this number.
    Came(u64, Result<Song, Why>),
    /// The same of the film, which comes after its sound or not at all.
    Film(u64, Option<Song>),
    /// What the sound of the song with this number tells of itself, and what the film with this one does.
    Event(u64, i32),
    Seen(u64, i32),
}

/// Which song, and whether it has a film.
#[derive(Clone, Debug, Default, PartialEq)]
struct Wanted {
    id: String,
    film: bool,
}

impl Wanted {
    fn of(track: &Track) -> Wanted {
        Wanted {
            id: track.id.clone(),
            film: track.film,
        }
    }
}

pub struct Native(Sender<Say>);

impl Native {
    /// `kit` has the programs, or gets them.
    pub fn new(kit: Arc<Kit>, back: Sender<Input>) -> Native {
        let (say, said) = channel();
        let own = say.clone();
        std::thread::spawn(move || {
            // SAFETY: no pointers; undone below on the same thread, once all that was made with it is gone.
            let here = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            Work::new(kit, back, own, Media::start()).work(&said);
            if here {
                // SAFETY: as above.
                unsafe { CoUninitialize() };
            }
        });
        Native(say)
    }

    fn say(&self, say: Say) {
        let _ = self.0.send(say);
    }
}

impl Voice for Native {
    fn start(&mut self, run: u64, track: &Track, from: f64) {
        let of = Wanted::of(track);
        self.say(Say::Start { run, of, from });
    }

    fn ahead(&mut self, track: Option<&Track>) {
        self.say(Say::Ahead(track.map(Wanted::of)));
    }

    fn pause(&mut self, on: bool) {
        self.say(Say::Pause(on));
    }

    fn seek(&mut self, to: f64) {
        self.say(Say::Seek(to));
    }

    fn volume(&mut self, part: f64, muted: bool) {
        self.say(Say::Volume(part, muted));
    }

    fn watch(&mut self, on: bool) {
        self.say(Say::Watch(on));
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        // The thread has a sender of its own, so that its end is to be said.
        self.say(Say::End);
    }
}

struct Work {
    /// Go before what they are made with.
    sound: Option<Machine>,
    film: Option<Film>,
    /// Counts films.
    films: u64,
    /// None on a Windows that has none.
    media: Option<Media>,
    kit: Arc<Kit>,
    back: Sender<Input>,
    say: Sender<Say>,
    run: u64,
    of: Wanted,
    from: f64,
    plays: bool,
    ahead: Option<Wanted>,
    volume: (f64, bool),
    loads: Vec<Load>,
    /// Counts what was fetched. A song may be fetched, let go of and fetched again.
    fetches: u64,
    broke: Option<Instant>,
    /// The film is to be seen, and there is somebody who would see it.
    seen: bool,
    watched: bool,
}

/// A song that is fetched, or here.
struct Load {
    of: Wanted,
    number: u64,
    song: Option<Song>,
    film: Reel,
    /// Dropped, it is not fetched any more.
    _by: Arc<Mutex<Option<Job>>>,
}

enum Reel {
    None,
    /// The player has it.
    Given,
    /// It was not asked for, since nobody would have seen it.
    Rests,
    Comes,
    Here(Song),
}

/// What of it is to be fetched.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Song,
    Both,
    Film,
}

impl Load {
    /// What is still to be asked for, if it is not on its way.
    fn lacks(&self, watched: bool) -> Option<What> {
        (watched && self.song.is_some() && matches!(self.film, Reel::Rests)).then_some(What::Film)
    }

    fn is_whole(&self) -> bool {
        self.song.is_some() && !matches!(self.film, Reel::Comes)
    }
}

impl Work {
    fn new(kit: Arc<Kit>, back: Sender<Input>, say: Sender<Say>, media: Option<Media>) -> Work {
        Work {
            media,
            kit,
            back,
            say,
            run: 0,
            of: Wanted::default(),
            from: 0.0,
            plays: false,
            ahead: None,
            volume: (1.0, false),
            loads: Vec::new(),
            fetches: 0,
            sound: None,
            film: None,
            films: 0,
            broke: None,
            seen: false,
            watched: false,
        }
    }

    fn work(mut self, said: &Receiver<Say>) {
        loop {
            let next = match self.sound {
                Some(_) => said.recv_timeout(TICK),
                None => said.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(Say::End) => return,
                Ok(Say::Start { run, of, from }) => {
                    self.sound = None;
                    match &mut self.film {
                        // Once more from here on, and it need not be fetched again.
                        Some(film) if self.of == of => film.again(from),
                        _ => self.drop_film(),
                    }
                    (self.run, self.of, self.from, self.plays) = (run, of, from, true);
                    self.broke = None;
                    self.fetch();
                    self.begin();
                }
                Ok(Say::Ahead(of)) => {
                    self.ahead = of;
                    self.fetch();
                }
                Ok(Say::Pause(on)) => {
                    self.plays = !on;
                    if let Some(sound) = &self.sound {
                        sound.pause(on);
                    }
                }
                Ok(Say::Seek(to)) => {
                    self.from = to;
                    if let Some(sound) = &self.sound {
                        sound.seek(to);
                    }
                    if let Some(film) = &mut self.film {
                        film.seek(to);
                    }
                }
                Ok(Say::Volume(part, muted)) => {
                    self.volume = (part, muted);
                    if let Some(sound) = &self.sound {
                        sound.volume(part, muted);
                    }
                }
                Ok(Say::Watch(on)) => {
                    self.watched = on;
                    self.fetch();
                    self.tell_place();
                }
                Ok(Say::Came(number, song)) => self.came(number, song),
                Ok(Say::Event(run, event)) if run == self.run => self.event(event),
                Ok(Say::Film(number, film)) => self.film_came(number, film),
                Ok(Say::Seen(film, event)) if film == self.films => self.see(event),
                Ok(Say::Event(..) | Say::Seen(..)) => {}
                Err(RecvTimeoutError::Timeout) => self.tell_place(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn tell(&self, sound: Sound) {
        let _ = self.back.send(Input::Tube(Heard::Sound(self.run, sound)));
    }

    /// The player gives it back: it is fetched once more when it is to be seen again.
    fn drop_film(&mut self) {
        (self.film, self.seen) = (None, false);
        for load in &mut self.loads {
            if matches!(load.film, Reel::Given) {
                load.film = Reel::Rests;
            }
        }
    }

    /// Fetches what plays, and after that what comes then. All else is let go of.
    fn fetch(&mut self) {
        if !self.watched {
            for load in &mut self.loads {
                if load.song.is_some() && matches!(load.film, Reel::Comes) {
                    // Nobody would see it. What still comes of it is not for this any more.
                    self.fetches += 1;
                    (load.number, load.film) = (self.fetches, Reel::Rests);
                    load._by = Arc::default();
                }
            }
        }
        let (of, ahead) = (&self.of, &self.ahead);
        self.loads
            .retain(|l| l.of == *of || Some(&l.of) == ahead.as_ref());
        // The first that is not whole has the way for itself.
        let both = [Some(of), ahead.as_ref()].into_iter().flatten();
        // Before the first song there is none.
        for of in both.filter(|of| !of.id.is_empty()).cloned() {
            let own = self.loads.iter().position(|l| l.of == of);
            let what = match own.map(|n| &self.loads[n]) {
                None if of.film && self.watched => What::Both,
                None => What::Song,
                Some(own) => match own.lacks(self.watched) {
                    Some(what) => what,
                    None if own.is_whole() => continue,
                    None => return,
                },
            };
            self.fetches += 1;
            let number = self.fetches;
            let (kit, back, say) = (self.kit.clone(), self.back.clone(), self.say.clone());
            let by = fetch(of.clone(), what, number, kit, back, say);
            let film = match what {
                What::Song if of.film => Reel::Rests,
                What::Song => Reel::None,
                What::Both | What::Film => Reel::Comes,
            };
            // What there is of it stays.
            let song = own.and_then(|n| self.loads.remove(n).song);
            self.loads.push(Load {
                of,
                number,
                song,
                film,
                _by: by,
            });
            return;
        }
    }

    fn came(&mut self, number: u64, song: Result<Song, Why>) {
        let Some(own) = self.loads.iter_mut().find(|l| l.number == number) else {
            return;
        };
        let of = own.of.clone();
        match song {
            Ok(song) => {
                own.song = Some(song);
                if self.of == of && self.sound.is_none() {
                    self.begin();
                }
                self.fetch();
            }
            Err(why) => {
                self.loads.retain(|l| l.number != number);
                if self.of == of {
                    self.tell(Sound::Wrong(why));
                } else {
                    // It is tried again once it is its turn, and then it is told.
                    self.ahead = None;
                }
            }
        }
    }

    fn film_came(&mut self, number: u64, film: Option<Song>) {
        let Some(own) = self.loads.iter_mut().find(|l| l.number == number) else {
            return;
        };
        own.film = film.map_or(Reel::None, Reel::Here);
        self.roll();
        self.fetch();
    }

    /// Plays the song, if it is here.
    fn begin(&mut self) {
        let own = self.loads.iter().find(|l| l.of == self.of);
        let Some(song) = own.and_then(|l| l.song.as_ref()) else {
            return;
        };
        let (run, say) = (self.run, self.say.clone());
        let hears = Box::new(move |event| drop(say.send(Say::Event(run, event))));
        let media = self.media.as_ref();
        match media.and_then(|m| Machine::new(m, song, hears).ok()) {
            Some(machine) => {
                machine.volume(self.volume.0, self.volume.1);
                if self.plays {
                    machine.pause(false);
                }
                self.sound = Some(machine);
                self.roll();
            }
            None => self.tell(Sound::Wrong(Why::Unplayable)),
        }
    }

    /// Plays the film to it, if that is here. Without one the song is heard all the same.
    fn roll(&mut self) {
        if self.sound.is_none() {
            return;
        }
        if self.film.is_some() {
            if self.seen {
                self.tell(Sound::Film(true));
            }
            return;
        }
        let own = self.loads.iter_mut().find(|l| l.of == self.of);
        let Some(own) = own.filter(|l| matches!(l.film, Reel::Here(_))) else {
            return;
        };
        // The player has one of its own, and films are large.
        let Reel::Here(film) = std::mem::replace(&mut own.film, Reel::Given) else {
            return;
        };
        self.films += 1;
        let (number, say) = (self.films, self.say.clone());
        let hears = Box::new(move |event| drop(say.send(Say::Seen(number, event))));
        let media = self.media.as_ref();
        self.film = media.and_then(|m| Film::new(m, &film, hears).ok());
        self.tell_place();
    }

    fn see(&mut self, event: i32) {
        let Some(film) = &mut self.film else { return };
        let mut seen = film.hears(event);
        if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 {
            (self.film, seen) = (None, false);
        } else if event == MF_MEDIA_ENGINE_EVENT_CANPLAY.0
            || event == MF_MEDIA_ENGINE_EVENT_SEEKED.0
        {
            // It is where it was put to by now, and the song went on.
            self.tell_place();
        }
        if self.seen != seen {
            self.seen = seen;
            self.tell(Sound::Film(seen));
        }
    }

    fn event(&mut self, event: i32) {
        let Some(sound) = &self.sound else { return };
        if event == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 {
            if self.from > 0.0 {
                sound.seek(self.from);
            }
        } else if event == MF_MEDIA_ENGINE_EVENT_ENDED.0 {
            self.sound = None;
            self.tell(Sound::Over);
        } else if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 {
            self.sound = None;
            if self.broke.is_some_and(|at| at.elapsed() < AGAIN) {
                return self.tell(Sound::Wrong(Why::Unplayable));
            }
            self.broke = Some(Instant::now());
            self.begin();
        } else if event == MF_MEDIA_ENGINE_EVENT_TIMEUPDATE.0
            || event == MF_MEDIA_ENGINE_EVENT_PLAYING.0
            || event == MF_MEDIA_ENGINE_EVENT_PAUSE.0
            || event == MF_MEDIA_ENGINE_EVENT_SEEKED.0
        {
            self.tell_place();
        }
    }

    fn tell_place(&mut self) {
        if let Some((at, of, plays)) = self.sound.as_ref().and_then(Machine::place) {
            // Where to go on, should it break.
            self.from = at;
            if let Some(film) = &mut self.film {
                film.follow(at, plays, self.watched);
            }
            self.tell(Sound::At { at, of, plays });
        }
    }
}

/// The folders programs are in. Where they are installed to is looked at too: FinalTools knows only those there were when it
/// was started.
fn folders() -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let own = |name: &str, rest: &str| Some(PathBuf::from(std::env::var_os(name)?).join(rest));
    let more = [
        own("LOCALAPPDATA", r"Microsoft\WinGet\Links"),
        own("USERPROFILE", r"scoop\shims"),
        own("USERPROFILE", r".deno\bin"),
        own("ProgramFiles", "nodejs"),
        own("ProgramData", r"chocolatey\bin"),
    ];
    let all = std::env::split_paths(&path).chain(more.into_iter().flatten());
    // One that is not whole would be looked for in the folder this works in.
    all.filter(|f| f.is_absolute()).collect()
}

/// What Windows can play. The film is not larger than its place, and after the sound, so that that is here first.
const SONG: &str = "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]";
const FILM: &str = "bestvideo[vcodec^=avc1][height<=720]";

/// The person's own yt-dlp, for when there is no getting one.
fn installed(folders: &[PathBuf]) -> Option<PathBuf> {
    let all = folders.iter().map(|f| f.join("yt-dlp.exe"));
    all.into_iter().find(|f| f.is_file())
}

/// Those of them that yt-dlp is to look into: where there is what works out YouTube's riddle, and Windows' own. It goes through
/// all it is given, and gives up at the first that Windows does not let it into. That may be any that goes by way of a link the
/// person made, as Scoop's do, once FinalTools was started by its installer: Windows does not follow those from there.
fn useful(folders: &[PathBuf]) -> Vec<PathBuf> {
    let has = |f: &&PathBuf| ["deno.exe", "node.exe"].iter().any(|p| f.join(p).is_file());
    let windows = std::env::var_os("SystemRoot").map(|w| PathBuf::from(w).join("System32"));
    folders.iter().filter(has).cloned().chain(windows).collect()
}

fn command(programs: &Programs, folders: &[PathBuf], id: &str, what: What) -> Command {
    let mut command = Command::new(&programs.program);
    let path: OsString = std::env::join_paths(useful(folders)).unwrap_or_default();
    let mut runtime = OsString::from("quickjs");
    if let Some(own) = &programs.runtime {
        runtime.push(":");
        runtime.push(own);
    }
    let formats = match what {
        What::Song => SONG.into(),
        What::Both => format!("{SONG},{FILM}"),
        What::Film => FILM.into(),
    };
    command
        .env("PATH", path)
        // The person's own settings are for downloads.
        .args(["--ignore-config", "--no-playlist", "--no-progress"])
        // YouTube's page has a riddle in JavaScript. The first two are faster at it, where the person has them.
        .args(["--js-runtimes", "deno", "--js-runtimes", "node"])
        .arg("--js-runtimes")
        .arg(runtime)
        .args(["--format", &formats])
        .args(["--match-filters", "!is_live", "--output", "-", "--"])
        .arg(format!("https://music.youtube.com/watch?v={id}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    command
}

/// What went wrong for no reason that stays is tried once more after this.
const ONCE_MORE: Duration = Duration::from_secs(2);

/// Fetches a song on a thread of its own, as long as what it gives back is held.
fn fetch(
    of: Wanted,
    what: What,
    number: u64,
    kit: Arc<Kit>,
    back: Sender<Input>,
    say: Sender<Say>,
) -> Arc<Mutex<Option<Job>>> {
    let holds: Arc<Mutex<Option<Job>>> = Arc::default();
    let held = Arc::downgrade(&holds);
    std::thread::spawn(move || {
        let tells = |part| drop(back.send(Input::Tube(Heard::Fetches(part))));
        let programs = || {
            let mut told = false;
            let programs = kit.programs(&mut |part| {
                told = true;
                tells(Some(part));
            });
            if told {
                tells(None);
            }
            programs
        };
        let sounds = Cell::new(what == What::Film);
        let try_once = |programs: &Programs, folders: &[PathBuf]| {
            let hold = |job| {
                // Nobody wants it any more, and it ends right here.
                if let Some(held) = held.upgrade() {
                    *lock(&held) = Some(job);
                }
            };
            read(
                command(programs, folders, &of.id, what),
                hold,
                // One that was stopped has nothing to say of what went wrong.
                &|words| {
                    if held.strong_count() > 0 && !words.trim().is_empty() {
                        kit.note(words);
                    }
                },
                &mut |song| {
                    sounds.set(true);
                    let _ = say.send(Say::Came(number, Ok(song)));
                },
            )
        };
        let folders = folders();
        // Most often it is over a moment later.
        let once_more = |programs: &Programs, got: Result<Song, Why>| match got {
            Err(why) if why.passes() && !sounds.get() => {
                std::thread::sleep(ONCE_MORE);
                match held.strong_count() {
                    // Nobody waits for it any more.
                    0 => Err(why),
                    _ => try_once(programs, &folders),
                }
            }
            got => got,
        };
        let file = match programs() {
            Ok(programs) => match try_once(&programs, &folders) {
                // YouTube is another than it was, and so may yt-dlp be.
                Err(Why::Refused) if kit.is_renewed(true) => match self::programs(&kit) {
                    Ok(programs) => try_once(&programs, &folders),
                    Err(why) => Err(why),
                },
                got => once_more(&programs, got),
            },
            Err(why) => match installed(&folders) {
                Some(program) => {
                    let runtime = None;
                    let programs = Programs { program, runtime };
                    once_more(&programs, try_once(&programs, &folders))
                }
                None => Err(why),
            },
        };
        match sounds.get() {
            // Without it the sound goes on by itself.
            true => drop(say.send(Say::Film(number, file.ok()))),
            false => {
                let _ = say.send(Say::Came(number, file));
                if what == What::Both {
                    let _ = say.send(Say::Film(number, None));
                }
            }
        }
        kit.is_renewed(false);
    });
    holds
}

/// Those that are there, after there was another.
fn programs(kit: &Kit) -> Result<Programs, Why> {
    kit.programs(&mut |_| ())
}

/// Where each file in it ends that has another after it. Each begins with a box of its own kind, and there is none in the
/// middle of one.
#[derive(Default)]
struct Cut {
    /// Where the next box begins.
    at: usize,
}

impl Cut {
    /// Where the second file begins, once that is here.
    fn find(&mut self, file: &[u8]) -> Option<usize> {
        while let Some(head) = file.get(self.at..self.at + 8) {
            if self.at > 0 && head[4..] == *b"ftyp" {
                return Some(self.at);
            }
            let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
            let size = match size {
                1 => {
                    let long = file.get(self.at + 8..self.at + 16)?;
                    usize::try_from(u64::from_be_bytes(long.try_into().ok()?)).ok()?
                }
                _ => size,
            };
            // To the end, or none at all.
            if size < 8 {
                self.at = usize::MAX / 2;
                return None;
            }
            self.at = self.at.saturating_add(size).min(usize::MAX / 2);
        }
        None
    }
}

/// The last file of all a program writes. The one before it, if there is one, goes to `first` as soon as it is whole. The
/// program ends with the job that `hold` is given. What it says goes to `note` when there is no file.
fn read(
    mut command: Command,
    hold: impl FnOnce(Job),
    note: &dyn Fn(&str),
    first: &mut dyn FnMut(Song),
) -> Result<Song, Why> {
    let mut child = command.spawn().map_err(|_| Why::NoProgram)?;
    match Job::around(&child) {
        Ok(job) => hold(job),
        Err(_) => {
            let _ = (child.kill(), child.wait());
            return Err(Why::Refused);
        }
    }
    let (out, words) = (child.stdout.take(), child.stderr.take());
    // Read at the same time: a pipe that is full stops the program.
    let words = std::thread::spawn(move || {
        let (mut told, mut words) = (Vec::new(), words?);
        let _ = words.by_ref().take(WORDS).read_to_end(&mut told);
        let _ = std::io::copy(&mut words, &mut std::io::sink());
        Some(String::from_utf8_lossy(&told).into_owned())
    });
    let (mut file, mut cut, mut long) = (Vec::new(), Some(Cut::default()), false);
    let mut out = out.ok_or(Why::Refused)?;
    let mut part = vec![0; 64 << 10];
    let read = loop {
        match out.read(&mut part) {
            Ok(0) => break true,
            Ok(more) => file.extend_from_slice(&part[..more]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break false,
        }
        let next = cut.as_mut().and_then(|c| c.find(&file));
        if let Some(at) = next.filter(|at| *at <= MOST) {
            cut = None;
            let mut song = std::mem::take(&mut file);
            file = song.split_off(at);
            forget_edits(&mut song);
            first(Arc::new(song));
        }
        if file.len() > MOST {
            long = true;
            let _ = child.kill();
            break false;
        }
    };
    let good = child.wait().is_ok_and(|s| s.success());
    let words = words.join().ok().flatten().unwrap_or_default();
    match read {
        _ if long => Err(Why::TooLong),
        true if good && !file.is_empty() => {
            forget_edits(&mut file);
            Ok(Arc::new(file))
        }
        _ => {
            note(&words);
            Err(why(&words))
        }
    }
}

/// Some songs come with a list of what of them is to be played, which is all but the first hundredths of a second. In a file
/// that is in parts, as these are, Media Foundation takes it for nothing at all, and is at the end at once. So it is made a
/// box that says nothing, and the rest stays where it is.
fn forget_edits(song: &mut [u8]) {
    /// Where the boxes of this name are among those from `from` to `to`: their beginnings and ends.
    fn boxes(song: &[u8], from: usize, to: usize, name: &[u8; 4]) -> Vec<(usize, usize)> {
        let (mut at, mut found) = (from, Vec::new());
        while let Some(head) = song.get(at..at + 8).filter(|_| at + 8 <= to) {
            let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
            // One of another kind of size is as large as only the sound itself is, which comes after all this.
            if size < 8 || size > to - at {
                break;
            }
            if head[4..] == *name {
                found.push((at, at + size));
            }
            at += size;
        }
        found
    }
    let within = |song: &[u8], all: Vec<(usize, usize)>, name| -> Vec<(usize, usize)> {
        let inner = all
            .into_iter()
            .flat_map(|(from, to)| boxes(song, from + 8, to, name));
        inner.collect()
    };
    let whole = boxes(song, 0, song.len(), b"moov");
    let tracks = within(song, whole, b"trak");
    for (at, _) in within(song, tracks, b"edts") {
        song[at + 4..at + 8].copy_from_slice(b"free");
    }
}

/// What it is about, by yt-dlp's own words.
fn why(words: &str) -> Why {
    let has = |all: &[&str]| all.iter().any(|w| words.contains(w));
    // Warnings on the way may be of something that went well after all.
    let ends = |all: &[&str]| {
        let mut errors = words.lines().filter(|l| l.starts_with("ERROR"));
        errors.any(|l| all.iter().any(|w| l.contains(w)))
    };
    if ends(&[
        "not a bot",
        "HTTP Error 429",
        "rate-limited",
        "try again later",
    ]) {
        Why::Limited
    } else if ends(&[
        "getaddrinfo failed",
        "Failed to resolve",
        "timed out",
        "Connection refused",
        "Connection reset",
        "Connection aborted",
        "WinError 100",
    ]) {
        Why::Offline
    } else if has(&[
        "Private video",
        "Video unavailable",
        "in your country",
        "been removed",
        "members-only",
        "confirm your age",
        "does not pass filter",
    ]) {
        Why::Gone
    } else if has(&["JavaScript runtime", "JS runtime"]) {
        // Without one it finds nothing that could be played, and says that too. That is not the song's fault.
        Why::Refused
    } else if has(&["not available"]) {
        Why::Gone
    } else {
        Why::Refused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(line: &str) -> Command {
        let mut command = Command::new("cmd.exe");
        command
            .args(["/d", "/c", line])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW);
        command
    }

    fn read(command: Command, hold: impl FnOnce(Job)) -> Result<Song, Why> {
        super::read(command, hold, &|_| (), &mut |_| panic!())
    }

    fn boxed(name: &[u8; 4], within: &[u8]) -> Vec<u8> {
        let size = (within.len() as u32 + 8).to_be_bytes();
        [&size[..], name, within].concat()
    }

    #[test]
    fn what_a_program_writes_is_the_song_or_why_there_is_none() {
        let mut job = None;
        let song = read(cmd("echo song"), |j| job = Some(j)).ok().unwrap();
        assert_eq!(&song[..], b"song\r\n");
        let mut wrong = |line| read(cmd(line), |j| job = Some(j)).unwrap_err();
        assert_eq!(wrong("echo ERROR: Private video 1>&2 & exit 1"), Why::Gone);
        assert_eq!(wrong("exit 0"), Why::Refused, "an empty one is none");
        let missing = read(Command::new("Z:\\none\\yt-dlp.exe"), |_| ());
        assert_eq!(missing.unwrap_err(), Why::NoProgram);
    }

    #[test]
    fn a_song_is_here_before_its_film() {
        let folder = crate::tests::Folder::new();
        let song = [boxed(b"ftyp", b"M4A "), boxed(b"mdat", b"....ftyp....")].concat();
        let film = [boxed(b"ftyp", b"dash"), boxed(b"mdat", b"film")].concat();
        let file = folder.0.join("both");
        std::fs::write(&file, [&song[..], &film].concat()).unwrap();
        let (mut first, mut job) = (Vec::new(), None);
        let line = format!("type {}", file.display());
        let last = super::read(cmd(&line), |j| job = Some(j), &|_| (), &mut |f| {
            first.push(f)
        });
        assert_eq!(first, [Arc::new(song)]);
        assert_eq!(last, Ok(Arc::new(film)));
    }

    #[test]
    fn where_a_file_ends_is_found_whatever_comes_of_it() {
        let one = [boxed(b"ftyp", b"M4A "), boxed(b"mdat", &[7; 90])].concat();
        // One whose size takes eight bytes.
        let long = [
            &[0, 0, 0, 1][..],
            b"mdat",
            &20u64.to_be_bytes(),
            &[7, 7, 7, 7],
        ]
        .concat();
        let one = [one, long].concat();
        let both = [&one[..], &boxed(b"ftyp", b"dash")].concat();
        let mut cut = Cut::default();
        let found: Vec<_> = (0..both.len())
            .filter_map(|n| cut.find(&both[..n]))
            .collect();
        assert_eq!(found.first(), Some(&one.len()));
        assert_eq!(Cut::default().find(&one), None);
        assert_eq!(Cut::default().find(&[0; 40]), None);
        assert_eq!(Cut::default().find(&[255; 40]), None);
    }

    #[test]
    fn a_list_of_edits_is_made_one_that_says_nothing() {
        let song = |edits: &[u8; 4]| {
            let track = [
                boxed(b"tkhd", b"x"),
                boxed(edits, b"12"),
                boxed(b"mdia", b"edts"),
            ];
            let film = [boxed(b"mvhd", b""), boxed(b"trak", &track.concat())].concat();
            let sound = boxed(b"mdat", &boxed(b"edts", b""));
            [boxed(b"ftyp", b"dash"), boxed(b"moov", &film), sound].concat()
        };
        let mut own = song(b"edts");
        forget_edits(&mut own);
        assert!(own == song(b"free"));
        // Whatever comes, it is only looked at.
        for cut in 0..own.len() {
            forget_edits(&mut song(b"edts")[..cut]);
        }
        forget_edits(&mut [0; 40]);
        forget_edits(&mut [255; 40]);
    }

    #[test]
    fn nobody_waits_for_a_song_that_is_not_wanted() {
        let began = Instant::now();
        let song = read(cmd("ping -n 30 127.0.0.1"), drop);
        assert!(song.is_err() && began.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn it_says_what_is_wrong() {
        assert_eq!(
            why("ERROR: [youtube] x: Sign in to confirm you’re not a bot"),
            Why::Limited
        );
        // The same words as for one that is gone, and more.
        let enough = "ERROR: [youtube] x: Video unavailable. This content isn’t available, try again later. The current session has been rate-limited by YouTube for up to an hour.";
        assert_eq!(why(enough), Why::Limited);
        let away = "ERROR: [youtube] x: Unable to download API page: Failed to resolve 'www.youtube.com' ([Errno 11001] getaddrinfo failed)";
        assert_eq!(why(away), Why::Offline);
        let once = "WARNING: [youtube] The read operation timed out. Retrying (1/3)...";
        let other = "ERROR: unable to download video data: HTTP Error 403: Forbidden";
        assert_eq!(why(&format!("{once}\n{other}")), Why::Refused);
        let again = [Why::Refused, Why::Offline, Why::Limited, Why::Gone].map(Why::passes);
        assert_eq!(again, [true, true, false, false]);
        assert_eq!(
            why("ERROR: [youtube] x: Sign in to confirm your age"),
            Why::Gone
        );
        assert_eq!(
            why("WARNING: No supported JavaScript runtime could be found"),
            Why::Refused
        );
        let format = "ERROR: [youtube] x: Requested format is not available";
        assert_eq!(why(format), Why::Gone);
        assert_eq!(
            why(&format!("WARNING: No JS runtime\n{format}")),
            Why::Refused
        );
        assert_eq!(why(""), Why::Refused);
    }

    fn wanted(id: &str, film: bool) -> Wanted {
        let id = id.into();
        Wanted { id, film }
    }

    #[test]
    fn an_id_is_the_last_word_and_no_option() {
        let programs = Programs {
            program: "C:\\yt-dlp.exe".into(),
            runtime: Some("C:\\qjs.exe".into()),
        };
        let words = |what| {
            let command = command(&programs, &[], "-abcdefghij", what);
            let words = command.get_args().map(|a| a.to_string_lossy().into_owned());
            words.collect::<Vec<_>>()
        };
        let song = words(What::Song);
        let last = "https://music.youtube.com/watch?v=-abcdefghij";
        assert_eq!(song[song.len() - 2..], ["--", last]);
        assert!(song.contains(&"quickjs:C:\\qjs.exe".into()) && song.contains(&SONG.into()));
        assert!(words(What::Both).contains(&format!("{SONG},{FILM}")));
        assert!(words(What::Film).contains(&FILM.into()));
    }

    #[test]
    fn it_looks_only_where_there_is_something_for_it() {
        let folder = crate::tests::Folder::new();
        let (with, without) = (folder.0.join("with"), folder.0.join("without"));
        for of in [&with, &without] {
            std::fs::create_dir_all(of).unwrap();
        }
        std::fs::write(with.join("node.exe"), b"").unwrap();
        std::fs::write(without.join("postgres.exe"), b"").unwrap();
        let all = [without, folder.0.join("gone"), with.clone()];
        let useful = useful(&all);
        assert_eq!(useful[0], with);
        assert!(
            useful.len() == 2 && useful[1].ends_with("System32"),
            "{useful:?}"
        );
    }

    /// One that gets nothing, and has no folder to put it into: it would be in a file.
    fn kit() -> Arc<Kit> {
        let folder = std::env::current_exe().unwrap().join("none");
        Arc::new(Kit::by(folder, Box::new(|_, _| None), String::new()))
    }

    fn load(of: &Wanted, number: u64) -> Load {
        Load {
            of: of.clone(),
            number,
            song: None,
            film: if of.film { Reel::Comes } else { Reel::None },
            _by: Arc::default(),
        }
    }

    #[test]
    fn nothing_is_fetched_before_there_is_a_song() {
        let ((back, _heard), (say, _said)) = (channel(), channel());
        let mut work = Work::new(kit(), back, say, None);
        work.watched = true;
        work.fetch();
        assert!(work.loads.is_empty());
        work.of = wanted("one", true);
        work.fetch();
        assert_eq!(work.loads.len(), 1);
    }

    #[test]
    fn what_was_let_go_of_says_nothing_of_the_same_song_fetched_again() {
        let ((back, heard), (say, _said)) = (channel(), channel());
        let mut work = Work::new(kit(), back, say, None);
        (work.run, work.of) = (3, wanted("a", false));
        work.loads.push(load(&work.of, 2));
        work.came(1, Err(Why::Refused));
        assert!(heard.try_recv().is_err() && work.loads.len() == 1);
        work.came(2, Err(Why::Refused));
        assert!(matches!(
            heard.try_recv(),
            Ok(Input::Tube(Heard::Sound(3, Sound::Wrong(Why::Refused))))
        ));
    }

    #[test]
    fn a_film_is_waited_for_before_the_next_song_is_fetched() {
        let ((back, _heard), (say, _said)) = (channel(), channel());
        let mut work = Work::new(kit(), back, say, None);
        work.of = wanted("a", true);
        work.loads.push(load(&work.of, 1));
        work.loads[0].song = Some(Arc::default());
        assert!(!work.loads[0].is_whole());
        work.film_came(7, None);
        assert!(!work.loads[0].is_whole(), "it is another's");
        work.film_came(1, None);
        assert!(work.loads[0].is_whole());
        // The same song without its film is another.
        work.ahead = Some(wanted("a", false));
        work.loads.push(load(&wanted("a", false), 2));
        work.fetch();
        assert_eq!(work.loads.len(), 2);
    }

    #[test]
    fn a_film_is_fetched_only_where_it_is_seen() {
        let mut own = load(&wanted("a", true), 1);
        own.film = Reel::Rests;
        assert_eq!(own.lacks(true), None, "the song comes first");
        assert!(!own.is_whole());
        own.song = Some(Arc::default());
        // The next song may come, and the film once somebody looks.
        assert!(own.is_whole() && own.lacks(false).is_none());
        assert_eq!(own.lacks(true), Some(What::Film));
        own.film = Reel::Comes;
        assert_eq!(own.lacks(true), None);
    }

    #[test]
    fn a_film_nobody_would_see_is_not_fetched_to_its_end() {
        let ((back, _heard), (say, _said)) = (channel(), channel());
        let mut work = Work::new(kit(), back, say, None);
        work.of = wanted("a", true);
        work.loads.push(load(&work.of, 1));
        work.fetches = 1;
        // The song itself is still wanted.
        work.fetch();
        assert!(work.loads[0].number == 1 && matches!(work.loads[0].film, Reel::Comes));
        work.loads[0].song = Some(Arc::default());
        let job = Arc::downgrade(&work.loads[0]._by);
        work.fetch();
        assert!(job.upgrade().is_none() && matches!(work.loads[0].film, Reel::Rests));
        // What of it was on its way is too late.
        work.film_came(1, Some(Arc::default()));
        assert!(matches!(work.loads[0].film, Reel::Rests));
    }

    #[test]
    fn a_film_the_player_gave_back_is_there_to_be_fetched_again() {
        let ((back, _heard), (say, _said)) = (channel(), channel());
        let mut work = Work::new(kit(), back, say, None);
        let mut given = load(&wanted("a", true), 1);
        (given.song, given.film) = (Some(Arc::default()), Reel::Given);
        assert_eq!(given.lacks(true), None);
        work.loads.push(given);
        work.drop_film();
        assert_eq!(work.loads[0].lacks(true), Some(What::Film));
    }

    #[test]
    fn a_song_without_its_film_says_nothing_of_one() {
        let (back, _heard) = channel();
        let (say, said) = channel();
        // Nothing is fetched, and so there is only that.
        let _by = fetch(wanted("a", true), What::Song, 4, kit(), back, say);
        let told: Vec<_> = said.iter().collect();
        assert!(matches!(told[..], [Say::Came(4, _)]));
    }

    #[test]
    fn what_is_no_song_is_said_to_be_none() {
        let (back, heard) = channel();
        let (say, said) = channel();
        let own_say = say.clone();
        // It goes on, and ends when it is told to.
        let own = std::thread::spawn(move || {
            // SAFETY: no pointers; the thread ends with it.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let mut work = Work::new(kit(), back, own_say, Media::start());
            (work.run, work.of) = (3, wanted("a", false));
            let mut load = load(&work.of, 1);
            load.song = Some(Arc::new(b"no song at all".to_vec()));
            work.loads.push(load);
            work.begin();
            work.work(&said);
        });
        let told = heard.recv_timeout(Duration::from_secs(20)).unwrap();
        let Input::Tube(Heard::Sound(3, Sound::Wrong(why))) = told else {
            panic!();
        };
        assert_eq!(why, Why::Unplayable);
        drop(Native(say));
        own.join().unwrap();
    }
}
