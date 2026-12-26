//! Music without a browser: yt-dlp, which the person installed, fetches a song into memory, and Windows' Media Foundation
//! plays it. Nothing is written to the disk. The song after it is fetched ahead, since YouTube lets one wait some seconds.

use std::ffi::{c_void, OsString};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{implement, s, w, Interface, BSTR, HRESULT};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IStream, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::UI::Shell::SHCreateMemStream;

use super::deck::Track;
use super::{Heard, Sound, Voice, Why};
use crate::link::Input;
use crate::lock;
use crate::win::Job;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How often it is told where the song is.
const TICK: Duration = Duration::from_millis(500);
/// A song in memory. Two hours are half of it.
const MOST: u64 = 256 << 20;
/// What yt-dlp says when it goes wrong is shorter.
const WORDS: u64 = 64 << 10;
/// A sound that broke, as when the speakers were unplugged, is begun anew where it was; not again this soon.
const AGAIN: Duration = Duration::from_secs(5);

type Song = Arc<Vec<u8>>;

enum Say {
    Start {
        run: u64,
        id: String,
        from: f64,
    },
    End,
    Ahead(Option<String>),
    Pause(bool),
    Seek(f64),
    Volume(f64, bool),
    /// From the fetching with this number.
    Came(u64, Result<Song, Why>),
    /// What the sound with this number tells of itself.
    Event(u64, i32),
}

pub struct Native(Sender<Say>);

impl Native {
    pub fn new(back: Sender<Input>) -> Native {
        let (say, said) = channel();
        let own = say.clone();
        std::thread::spawn(move || {
            // SAFETY: no pointers; undone below on the same thread, once all that was made with it is gone.
            let here = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            Work::new(back, own, Media::start()).work(&said);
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
        let id = track.id.clone();
        self.say(Say::Start { run, id, from });
    }

    fn ahead(&mut self, track: Option<&Track>) {
        self.say(Say::Ahead(track.map(|t| t.id.clone())));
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
}

impl Drop for Native {
    fn drop(&mut self) {
        // The thread has a sender of its own, so that its end is to be said.
        self.say(Say::End);
    }
}

struct Work {
    /// Goes before what it is made with.
    sound: Option<Machine>,
    /// None on a Windows that has none.
    media: Option<Media>,
    back: Sender<Input>,
    say: Sender<Say>,
    run: u64,
    id: String,
    from: f64,
    plays: bool,
    ahead: Option<String>,
    volume: (f64, bool),
    songs: Vec<(String, Load)>,
    /// Counts what was fetched. A song may be fetched, let go of and fetched again.
    fetches: u64,
    broke: Option<Instant>,
}

enum Load {
    /// Dropped, it is not fetched any more.
    Fetched {
        number: u64,
        _by: Arc<Mutex<Option<Job>>>,
    },
    Here(Song),
}

impl Work {
    fn new(back: Sender<Input>, say: Sender<Say>, media: Option<Media>) -> Work {
        Work {
            media,
            back,
            say,
            run: 0,
            id: String::new(),
            from: 0.0,
            plays: false,
            ahead: None,
            volume: (1.0, false),
            songs: Vec::new(),
            fetches: 0,
            sound: None,
            broke: None,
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
                Ok(Say::Start { run, id, from }) => {
                    self.sound = None;
                    (self.run, self.id, self.from, self.plays) = (run, id, from, true);
                    self.broke = None;
                    self.fetch();
                    self.begin();
                }
                Ok(Say::Ahead(id)) => {
                    self.ahead = id;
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
                }
                Ok(Say::Volume(part, muted)) => {
                    self.volume = (part, muted);
                    if let Some(sound) = &self.sound {
                        sound.volume(part, muted);
                    }
                }
                Ok(Say::Came(number, song)) => self.came(number, song),
                Ok(Say::Event(run, event)) if run == self.run => self.event(event),
                Ok(Say::Event(..)) => {}
                Err(RecvTimeoutError::Timeout) => self.tell_place(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn tell(&self, sound: Sound) {
        let _ = self.back.send(Input::Tube(Heard::Sound(self.run, sound)));
    }

    /// Fetches what plays, and after that what comes then. All else is let go of.
    fn fetch(&mut self) {
        let (id, ahead) = (&self.id, &self.ahead);
        self.songs
            .retain(|(i, _)| i == id || Some(i) == ahead.as_ref());
        let is_here = |of: &str| {
            let own = self.songs.iter().find(|s| s.0 == of);
            own.map(|s| matches!(s.1, Load::Here(_)))
        };
        let wanted = match (is_here(id), ahead) {
            (None, _) => Some(id),
            (Some(true), Some(ahead)) if is_here(ahead).is_none() => Some(ahead),
            _ => None,
        };
        if let Some(id) = wanted.cloned() {
            self.fetches += 1;
            let number = self.fetches;
            let by = fetch(id.clone(), number, self.say.clone());
            self.songs.push((id, Load::Fetched { number, _by: by }));
        }
    }

    fn came(&mut self, number: u64, song: Result<Song, Why>) {
        let is = |load: &Load| matches!(load, Load::Fetched { number: n, .. } if *n == number);
        let Some(own) = self.songs.iter_mut().find(|s| is(&s.1)) else {
            return;
        };
        let id = own.0.clone();
        match song {
            Ok(song) => {
                own.1 = Load::Here(song);
                if self.id == id && self.sound.is_none() {
                    self.begin();
                }
                self.fetch();
            }
            Err(why) => {
                self.songs.retain(|s| s.0 != id);
                if self.id == id {
                    self.tell(Sound::Wrong(why));
                } else {
                    // It is tried again once it is its turn, and then it is told.
                    self.ahead = None;
                }
            }
        }
    }

    /// Plays the song, if it is here.
    fn begin(&mut self) {
        let own = self.songs.iter().find(|s| s.0 == self.id);
        let Some((_, Load::Here(song))) = own else {
            return;
        };
        let media = self.media.as_ref();
        let machine = media.and_then(|m| Machine::new(m, self.run, song, self.say.clone()).ok());
        match machine {
            Some(machine) => {
                machine.volume(self.volume.0, self.volume.1);
                if self.plays {
                    machine.pause(false);
                }
                self.sound = Some(machine);
            }
            None => self.tell(Sound::Wrong(Why::Unplayable)),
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
            self.tell(Sound::At { at, of, plays });
        }
    }
}

/// Media Foundation itself. Looked for when it is wanted: some editions of Windows come without it, and this program would
/// not even start there if it named the library.
struct Media {
    library: HMODULE,
}

impl Media {
    /// Once on the thread that is to use it.
    fn start() -> Option<Media> {
        type Start = unsafe extern "system" fn(u32, u32) -> HRESULT;
        // SAFETY: a library of Windows' own, from its own folder; the function is of the type it is written down as.
        unsafe {
            let library =
                LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let start = GetProcAddress(library, s!("MFStartup"))?;
            let start: Start = std::mem::transmute(start);
            start(MF_VERSION, MFSTARTUP_LITE).is_ok().then_some(())?;
            Some(Media { library })
        }
    }

    fn attributes(&self) -> windows::core::Result<IMFAttributes> {
        type Create = unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT;
        let mut made = None;
        // SAFETY: the function is of the type it is written down as, and `made` outlives the call.
        unsafe {
            let create = GetProcAddress(self.library, s!("MFCreateAttributes"));
            let create: Create =
                std::mem::transmute(create.ok_or_else(windows::core::Error::empty)?);
            create(&mut made, 1).ok()?;
        }
        made.ok_or_else(windows::core::Error::empty)
    }

    fn stream(&self, of: &IStream) -> windows::core::Result<IMFByteStream> {
        type Create = unsafe extern "system" fn(*mut c_void, *mut Option<IMFByteStream>) -> HRESULT;
        let mut made = None;
        // SAFETY: as above. `of` is only borrowed, and what is made holds it by itself.
        unsafe {
            let create = GetProcAddress(self.library, s!("MFCreateMFByteStreamOnStream"));
            let create: Create =
                std::mem::transmute(create.ok_or_else(windows::core::Error::empty)?);
            create(of.as_raw(), &mut made).ok()?;
        }
        made.ok_or_else(windows::core::Error::empty)
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        type Stop = unsafe extern "system" fn() -> HRESULT;
        // SAFETY: as above. The library stays loaded: threads of its own may be on their way out.
        unsafe {
            if let Some(stop) = GetProcAddress(self.library, s!("MFShutdown")) {
                let stop: Stop = std::mem::transmute(stop);
                let _ = stop();
            }
        }
    }
}

/// Media Foundation's, with one song. Silent once it is dropped.
struct Machine(IMFMediaEngineEx);

#[implement(IMFMediaEngineNotify)]
struct Ear(u64, Sender<Say>);

impl IMFMediaEngineNotify_Impl for Ear_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> windows::core::Result<()> {
        let _ = self.1.send(Say::Event(self.0, event as i32));
        Ok(())
    }
}

impl Machine {
    fn new(
        media: &Media,
        run: u64,
        song: &[u8],
        say: Sender<Say>,
    ) -> windows::core::Result<Machine> {
        // SAFETY: COM and Media Foundation were started on this thread, or the calls fail. The stream copies the song, and
        // each thing made here is counted by whoever holds it.
        unsafe {
            let class = &CLSID_MFMediaEngineClassFactory;
            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(class, None, CLSCTX_INPROC_SERVER)?;
            let about = media.attributes()?;
            let ear: IMFMediaEngineNotify = Ear(run, say).into();
            about.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &ear)?;
            let flags = MF_MEDIA_ENGINE_AUDIOONLY.0 as u32;
            let engine: IMFMediaEngineEx = factory.CreateInstance(flags, &about)?.cast()?;
            let machine = Machine(engine);
            let stream = SHCreateMemStream(Some(song)).ok_or_else(windows::core::Error::empty)?;
            let stream = media.stream(&stream)?;
            // The name tells what is in it.
            let name = BSTR::from("song.m4a");
            machine.0.SetSourceFromByteStream(&stream, &name)?;
            Ok(machine)
        }
    }

    fn pause(&self, on: bool) {
        // SAFETY: the engine is alive as long as this. One that cannot do it says so in an event.
        let _ = unsafe {
            match on {
                true => self.0.Pause(),
                false => self.0.Play(),
            }
        };
    }

    fn seek(&self, to: f64) {
        // SAFETY: as above.
        let _ = unsafe { self.0.SetCurrentTime(to) };
    }

    fn volume(&self, part: f64, muted: bool) {
        // SAFETY: as above.
        let _ = unsafe { self.0.SetVolume(part).and(self.0.SetMuted(muted)) };
    }

    /// Where it is, how long it is, and whether it goes on. None while it is not known.
    fn place(&self) -> Option<(f64, Option<f64>, bool)> {
        // SAFETY: as above.
        let (at, of, rests, ready) = unsafe {
            let (at, of) = (self.0.GetCurrentTime(), self.0.GetDuration());
            (at, of, self.0.IsPaused().as_bool(), self.0.GetReadyState())
        };
        let known = |t: &f64| t.is_finite() && *t > 0.0;
        // From here on it has something to play.
        let ready = i32::from(ready) >= MF_MEDIA_ENGINE_READY_HAVE_CURRENT_DATA.0;
        ready.then(|| (at.max(0.0), Some(of).filter(known), !rests))
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        // SAFETY: nothing is asked of it after this.
        let _ = unsafe { self.0.Shutdown() };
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

/// yt-dlp, if it is installed.
fn program(folders: &[PathBuf]) -> Option<PathBuf> {
    let all = folders.iter().map(|f| f.join("yt-dlp.exe"));
    all.into_iter().find(|f| f.is_file())
}

fn command(program: &Path, folders: &[PathBuf], id: &str) -> Command {
    let mut command = Command::new(program);
    let path: OsString = std::env::join_paths(folders).unwrap_or_default();
    command
        .env("PATH", path)
        // The person's own settings are for downloads.
        .args(["--ignore-config", "--no-playlist", "--no-progress"])
        // YouTube's page has a riddle in JavaScript. Of these it takes the one that is there.
        .args(["--js-runtimes", "deno", "--js-runtimes", "node"])
        .args(["--js-runtimes", "quickjs"])
        // What Windows can play.
        .args(["--format", "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]"])
        .args(["--match-filters", "!is_live", "--output", "-", "--"])
        .arg(format!("https://music.youtube.com/watch?v={id}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    command
}

/// Fetches a song on a thread of its own, as long as what it gives back is held.
fn fetch(id: String, number: u64, say: Sender<Say>) -> Arc<Mutex<Option<Job>>> {
    let holds: Arc<Mutex<Option<Job>>> = Arc::default();
    let held = Arc::downgrade(&holds);
    std::thread::spawn(move || {
        let folders = folders();
        let song = match program(&folders) {
            None => Err(Why::NoProgram),
            Some(program) => read(command(&program, &folders, &id), |job| {
                // Nobody wants it any more, and it ends right here.
                if let Some(held) = held.upgrade() {
                    *lock(&held) = Some(job);
                }
            }),
        };
        let _ = say.send(Say::Came(number, song));
    });
    holds
}

/// All a program writes. It ends with the job that `hold` is given.
fn read(mut command: Command, hold: impl FnOnce(Job)) -> Result<Song, Why> {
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
    let mut song = Vec::new();
    let read = out.map(|o| o.take(MOST + 1).read_to_end(&mut song));
    let long = song.len() as u64 > MOST;
    if long {
        let _ = child.kill();
    }
    let good = child.wait().is_ok_and(|s| s.success());
    let words = words.join().ok().flatten().unwrap_or_default();
    match read {
        _ if long => Err(Why::TooLong),
        Some(Ok(_)) if good && !song.is_empty() => {
            forget_edits(&mut song);
            Ok(Arc::new(song))
        }
        _ => Err(why(&words)),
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
    if has(&[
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
        // Without one it finds nothing that could be played, and says that too.
        Why::NoRuntime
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
    fn a_list_of_edits_is_made_one_that_says_nothing() {
        let boxed = |name: &[u8; 4], within: &[u8]| {
            let size = (within.len() as u32 + 8).to_be_bytes();
            [&size[..], name, within].concat()
        };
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
            Why::Refused
        );
        assert_eq!(
            why("ERROR: [youtube] x: Sign in to confirm your age"),
            Why::Gone
        );
        assert_eq!(
            why("WARNING: No supported JavaScript runtime could be found"),
            Why::NoRuntime
        );
        let format = "ERROR: [youtube] x: Requested format is not available";
        assert_eq!(why(format), Why::Gone);
        assert_eq!(
            why(&format!("WARNING: No JS runtime\n{format}")),
            Why::NoRuntime
        );
        assert_eq!(why(""), Why::Refused);
    }

    #[test]
    fn an_id_is_the_last_word_and_no_option() {
        let command = command(Path::new("C:\\yt-dlp.exe"), &[], "-abcdefghij");
        let words: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
        let last = "https://music.youtube.com/watch?v=-abcdefghij";
        assert_eq!(words[words.len() - 2..], ["--", last]);
    }

    #[test]
    fn what_was_let_go_of_says_nothing_of_the_same_song_fetched_again() {
        let ((back, heard), (say, _said)) = (channel(), channel());
        let mut work = Work::new(back, say, None);
        (work.run, work.id) = (3, "a".into());
        let _by = Arc::default();
        work.songs
            .push(("a".into(), Load::Fetched { number: 2, _by }));
        work.came(1, Err(Why::Refused));
        assert!(heard.try_recv().is_err() && work.songs.len() == 1);
        work.came(2, Err(Why::Refused));
        assert!(matches!(
            heard.try_recv(),
            Ok(Input::Tube(Heard::Sound(3, Sound::Wrong(Why::Refused))))
        ));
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
            let mut work = Work::new(back, own_say, Media::start());
            (work.run, work.id) = (3, "a".into());
            let song = Load::Here(Arc::new(b"no song at all".to_vec()));
            work.songs.push(("a".into(), song));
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
