//! The process ([`run`]): the thread that reads what the host says, the loop that hands it to the
//! [`Plugin`], and the way back that any thread may use.

use std::any::Any;
use std::convert::Infallible;
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::io::FromRawHandle;
use std::os::windows::process::CommandExt;
use std::panic::{catch_unwind, AssertUnwindSafe, Location};
use std::path::{Path, PathBuf};
use std::process::{exit, Command};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};

use ft_plugin_core::process::{last_word, prefix_for_len, read_frame, FromProcess, ToProcess};
use ft_plugin_core::protocol::ToPlugin;
use ft_plugin_core::{wire, API};

use crate::{core, hand, Host, Plugin, Remote, Shown, Way};

/// The longest error text that is written, in bytes: the host reads 16 KB, and its last line is to be among them.
const CRASH_TEXT: usize = 12 * 1024;

/// The last line of an error text the process did not end with, as far as it could say: whatever the text itself ends with, it is not taken
/// for a [`last_word`].
const WENT_ON: &str = "(the process went on, or did not get to say that it ended)\n";

/// [`Link::stays`] where the host never said.
const NOT_ASKED: u8 = 2;

/// The process's side of the two pipes, and what the host said about it.
#[derive(Debug)]
pub(crate) struct Link {
    out: Mutex<File>,
    data_dir: PathBuf,
    dark: AtomicBool,
    language: Mutex<String>,
    gauges: bool,
    strip: bool,
    blocks: bool,
    stacks: bool,
    six: bool,
    settings: bool,
    moving: bool,
    previews: bool,
    rings: bool,
    switches: bool,
    bar: bool,
    answers: bool,
    pastes: bool,
    hosted: bool,
    /// Whether it is kept running: [`NOT_ASKED`], or 0 or 1.
    stays: AtomicU8,
    /// The host's process.
    host: u32,
    quitting: Arc<AtomicBool>,
    crash: Crash,
}

/// The error text, `crash.txt` in the plug-in's folder, as standard error goes nowhere.
#[derive(Debug)]
struct Crash {
    file: PathBuf,
    /// Held while a text is written: one thread's is never mixed with another's. The number the process ends with, once what it ends with
    /// was written: nothing takes the place of either.
    over: Mutex<Option<i32>>,
}

/// That of a process which aborts.
const ABORTED: i32 = 0xC000_0409_u32 as i32;

impl Crash {
    /// Where the process `ends` with this, and with that number, the text says so, and is written whole with that: what another thread
    /// wrote meanwhile is never taken for it. The number it ends with comes back: that of the first text which said so.
    fn write(&self, why: &str, ends: Option<i32>) -> Option<i32> {
        let end = if ends.is_some() { last_word(std::process::id()) } else { WENT_ON.to_string() };
        let mut over = self.over.lock().unwrap_or_else(PoisonError::into_inner);
        if over.is_none() {
            *over = ends;
            let _ = std::fs::write(&self.file, format!("{}\n{end}", &why[..why.floor_char_boundary(CRASH_TEXT)]));
        }
        *over
    }

    /// The process ends with this, unless it does with another thread's already.
    fn end(&self, why: &str, code: i32) -> ! {
        let code = self.write(why, Some(code)).unwrap_or(code);
        exit(code)
    }
}

/// The panics of the process so far, on any thread: what each said, and where, if all that said it were at one place. What the process
/// ends with comes with its words alone: where several said them nothing tells which of those it is.
static PANICS: Mutex<Panics> = Mutex::new(Panics { known: Vec::new(), forgot: false });

struct Panics {
    known: Vec<(String, Option<String>)>,
    /// Some are not known any more: one with new words may not be the first with them.
    forgot: bool,
}

impl Panics {
    /// The process may catch each and go on for long: all of them together are no longer than this, and those of long ago are forgotten.
    const MOST: usize = 4 * CRASH_TEXT;
    /// About what one takes besides its words.
    const EACH: usize = 128;

    fn add(&mut self, payload: &(dyn Any + Send), place: Option<&Location>) {
        let Some(said) = said_by(payload) else { return };
        let place = place.map(Location::to_string);
        // More of it is not written, and is not worth the room.
        if said.len() > CRASH_TEXT {
            return;
        }
        let known = self.known.iter().position(|(words, _)| words == said).map(|i| self.known.remove(i));
        self.known.push(match known {
            Some((words, before)) => (words, before.filter(|before| Some(before) == place.as_ref())),
            None => (said.to_string(), place.filter(|_| !self.forgot)),
        });
        // The newest stays, which the process may end with.
        let mut room = Self::MOST;
        let keep = self.known.iter().rev().take_while(|(words, _)| room.checked_sub(words.len() + Self::EACH).is_some_and(|left| (room = left, true).1)).count();
        self.forgot |= keep < self.known.len();
        self.known.drain(..self.known.len() - keep);
    }

    /// The error text of the panic with `payload`, which the process ends with. Where there is but one place at which these words were
    /// said, that is told, as what it is: it may be of one that was caught, as one thrown on with no panic of its own has no place.
    fn text_of(&self, payload: &(dyn Any + Send)) -> String {
        let Some(said) = said_by(payload) else { return "panicked with something that is no text".into() };
        let place = self.known.iter().find(|(words, _)| words == said).and_then(|(_, place)| place.as_ref());
        // More is not written.
        let said = &said[..said.floor_char_boundary(CRASH_TEXT)];
        match place {
            Some(place) => format!("panicked (the only place seen with these words, caught or not: {place}):\n{said}"),
            None => format!("panicked:\n{said}"),
        }
    }
}

fn said_by(payload: &(dyn Any + Send)) -> Option<&str> {
    payload.downcast_ref::<&str>().copied().or_else(|| payload.downcast_ref::<String>().map(String::as_str))
}

/// The message is encoded with an empty payload. Borrow the rest of the frame from the caller.
fn send_frame(out: &Mutex<impl Write>, message: &[u8], payload: &[u8]) -> io::Result<()> {
    let len = message.len() + payload.len();
    if !wire::fits(message) || payload.len() > wire::MAX_PAYLOAD {
        return Err(io::Error::other(format!("a message of {len} bytes is longer than FinalTools takes")));
    }
    let prefix = prefix_for_len(len)?;
    let mut writer = out.lock().unwrap_or_else(PoisonError::into_inner);
    writer.write_all(&prefix)?;
    writer.write_all(message)?;
    writer.write_all(payload)?;
    writer.flush()
}

impl Link {
    /// One frame, whole, whichever thread sends it. One the host does not take is a mistake in the plug-in, and one that
    /// did not go out was meant for a host that is gone: either way nobody would answer, so the process ends, and says
    /// why. Not once it was told to end: it does what it does for that, and nothing it sends counts any more.
    pub(crate) fn send(&self, message: &[u8], payload: &[u8]) {
        let sent = send_frame(&self.out, message, payload);
        if let Err(e) = sent.or_else(|e| if self.quitting() { Ok(()) } else { Err(e) }) {
            self.crash.end(&e.to_string(), 1);
        }
    }

    pub(crate) fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub(crate) fn dark(&self) -> bool {
        self.dark.load(Ordering::Relaxed)
    }

    pub(crate) fn language(&self) -> String {
        self.language.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn takes_gauges(&self) -> bool {
        self.gauges
    }

    pub(crate) fn takes_blocks(&self) -> bool {
        self.blocks
    }

    pub(crate) fn takes_stacks(&self) -> bool {
        self.stacks
    }

    pub(crate) fn takes_six(&self) -> bool {
        self.six
    }

    pub(crate) fn takes_settings(&self) -> bool {
        self.settings
    }

    pub(crate) fn takes_moving(&self) -> bool {
        self.moving
    }

    pub(crate) fn takes_previews(&self) -> bool {
        self.previews
    }

    pub(crate) fn takes_rings(&self) -> bool {
        self.rings
    }

    pub(crate) fn takes_switches(&self) -> bool {
        self.switches
    }

    pub(crate) fn takes_bar(&self) -> bool {
        self.bar
    }

    pub(crate) fn takes_answers(&self) -> bool {
        self.answers
    }

    pub(crate) fn takes_paste(&self) -> bool {
        self.pastes
    }

    pub(crate) fn takes_strip(&self) -> bool {
        self.strip
    }

    pub(crate) fn is_hosted(&self) -> bool {
        self.hosted
    }

    pub(crate) fn stays(&self) -> Option<bool> {
        let stays = self.stays.load(Ordering::Relaxed);
        (stays != NOT_ASKED).then_some(stays == 1)
    }

    /// The one that is in front, or was pressed last, has this to give, here to the host alone. Until the person does something else.
    pub(crate) fn let_come_forward(&self) {
        // Neither no number nor the one that means every process.
        if !matches!(self.host, 0 | u32::MAX) {
            // SAFETY: a call by value. Refused, the host's window stays behind, and nothing depends on it.
            unsafe {
                AllowSetForegroundWindow(self.host);
            }
        }
    }

    pub(crate) fn quitting(&self) -> bool {
        self.quitting.load(Ordering::Relaxed)
    }
}

type Handle = *mut std::ffi::c_void;

#[link(name = "kernel32")]
extern "system" {
    fn GetStdHandle(which: u32) -> Handle;
    fn SetStdHandle(which: u32, handle: Handle) -> i32;
    fn SetHandleInformation(handle: Handle, mask: u32, flags: u32) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn AllowSetForegroundWindow(process: u32) -> i32;
}

/// Takes one of the two pipes for this module alone: what the plug-in or a crate of its prints goes nowhere instead of
/// between two frames, and a program the plug-in starts does not hold the pipe open.
fn take(which: u32) -> Option<File> {
    const HANDLE_FLAG_INHERIT: u32 = 1;
    // SAFETY: the handle is the process's own standard one, valid unless null or -1. It is taken out of its place
    // before the one `File` that closes it is made, so nothing else uses it.
    unsafe {
        let handle = GetStdHandle(which);
        if handle.is_null() || handle as isize == -1 || SetStdHandle(which, std::ptr::null_mut()) == 0 {
            return None;
        }
        SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
        Some(File::from_raw_handle(handle))
    }
}

/// The whole of a plug-in's `main`. One `P` lives as long as the process. Ends with the host: on its `Quit`, or at once,
/// busy or not, when the pipe from it closes without one.
///
/// A panic is written to `crash.txt` in the plug-in's folder. On the thread this runs on it ends the process, which the last line of
/// that text then says ([`last_word`]). So does, on any thread, a message longer than the host takes ([`wire::fits`]).
pub fn run<P: Plugin>() -> ! {
    // STD_INPUT_HANDLE and STD_OUTPUT_HANDLE.
    let (Some(mut input), Some(output)) = (take(-10i32 as u32), take(-11i32 as u32)) else {
        eprintln!("this is a FinalTools plug-in; FinalTools starts it");
        exit(2);
    };
    let hello = read_frame(&mut input).ok().flatten().and_then(|frame| Some(wire::decode(&frame).ok()?.0));
    let Some(ToProcess::Hello { data_dir, dark, language, gauges, strip, blocks, hosted, stacks, six, settings, moving, previews, rings, answers, pastes, switches, bar, host: of_host, stays, .. }) = hello else { exit(2) };
    let quitting = Arc::new(AtomicBool::new(false));
    let data_dir = PathBuf::from(data_dir);
    let crash = Crash { file: data_dir.join("crash.txt"), over: Mutex::default() };
    let link = Arc::new(Link { out: Mutex::new(output), data_dir, dark: AtomicBool::new(dark), language: Mutex::new(language), gauges, strip, blocks, stacks, six, settings, moving, previews, rings, answers, pastes, switches, bar, hosted, stays: AtomicU8::new(stays.map_or(NOT_ASKED, u8::from)), host: of_host, quitting: quitting.clone(), crash });
    let of = link.clone();
    std::panic::set_hook(Box::new(move |info| {
        let why = info.to_string();
        // Nothing is left to come after it where a panic aborts.
        let code = of.crash.write(&why, cfg!(panic = "abort").then_some(ABORTED));
        // Another thread ends the process already, and the text is of that.
        if let Some(code) = code.filter(|code| cfg!(panic = "abort") && *code != ABORTED) {
            exit(code);
        }
        PANICS.lock().unwrap_or_else(PoisonError::into_inner).add(info.payload(), info.location());
    }));
    // Only a panic that nobody caught comes back from there, and the process ends with it.
    let Err(payload) = catch_unwind(AssertUnwindSafe(|| works::<P>(&link, input, quitting)));
    let why = PANICS.lock().unwrap_or_else(PoisonError::into_inner).text_of(&*payload);
    // As the text says: whatever is around this, or on another thread, does not go on with it. The number is that of any program that
    // panics.
    link.crash.end(&why, 101)
}

/// Hands the plug-in what the host says until it is over, which ends the process.
fn works<P: Plugin>(link: &Arc<Link>, mut input: File, quitting: Arc<AtomicBool>) -> Infallible {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(Some(frame)) = read_frame(&mut input) {
            let quit = matches!(wire::decode(&frame), Ok((ToProcess::Quit, _)));
            if quit {
                quitting.store(true, Ordering::Relaxed);
            }
            // After a `Quit` the plug-in ends in its own way, also when the pipe closes behind it.
            if tx.send(frame).is_err() || quit {
                return;
            }
        }
        exit(0);
    });
    let mut plugin = P::default();
    let mut host = Host { remote: Remote { way: Way::Process(link.clone()), settings: Arc::default() } };
    let say = |message: FromProcess| link.send(&wire::encode(&message, &[]), &[]);
    say(FromProcess::Ready { api: API });
    plugin.started(&mut host);
    for frame in rx {
        let message = wire::decode::<ToProcess>(&frame);
        if !matches!(message, Ok((ToProcess::Quit, _))) {
            say(FromProcess::Taken);
        }
        match message {
            Ok((ToProcess::Theme { dark }, _)) => {
                link.dark.store(dark, Ordering::Relaxed);
                plugin.theme(dark, &mut host);
            }
            Ok((ToProcess::Language { language }, _)) => {
                link.language.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&language);
                plugin.language(&language, &mut host);
            }
            Ok((ToProcess::Stays { on }, _)) => {
                link.stays.store(on.into(), Ordering::Relaxed);
                plugin.stays(on, &mut host);
            }
            Ok((ToProcess::Shown, _)) => plugin.shown(&mut host),
            Ok((ToProcess::Strip(act), _)) => plugin.strip(act, &mut host),
            Ok((ToProcess::Preview { number, folder }, path)) => plugin.preview(Some(Shown { number, folder, path: core::preview::path(path) }), &mut host),
            Ok((ToProcess::PreviewOver, _)) => plugin.preview(None, &mut host),
            Ok((ToProcess::Ask { ask, text, from }, _)) => plugin.ask(ask, &text, from, &mut host),
            Ok((ToProcess::Removing, _)) => plugin.removing(&mut host),
            Ok((ToProcess::Quit, _)) => {
                plugin.quit(&mut host);
                // `exit` drops nothing, and what the plug-in holds may write on its way out.
                drop(plugin);
                exit(0);
            }
            Ok((ToProcess::Hello { .. }, _)) => {}
            // A message this SDK does not know is passed over, and still `Done`: the host waits for it.
            Err(_) => {
                if let Ok((message, payload)) = wire::decode::<ToPlugin>(&frame) {
                    hand(&mut plugin, message, payload, &mut host);
                }
            }
        }
        say(FromProcess::Done);
    }
    exit(0)
}

/// Lets the program `command` starts go on when this plug-in ends. Without it, everything a plug-in starts ends with
/// it: right for a tool it works with, wrong for a program the person is to keep. `flags` are the creation flags it is
/// to have besides, such as `CREATE_NO_WINDOW`: a command has one set of them, and this one takes the place of any before.
pub fn outlive(command: &mut Command, flags: u32) -> &mut Command {
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    command.creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_core::process::write_frame;
    use ft_plugin_core::protocol::{FromPlugin, RequestId};

    #[derive(Default)]
    struct ShortWriter {
        bytes: Vec<u8>,
        flushed_at: Vec<usize>,
    }

    impl Write for ShortWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.bytes.write(&bytes[..bytes.len().min(3)])
        }

        fn flush(&mut self) -> io::Result<()> {
            self.flushed_at.push(self.bytes.len());
            Ok(())
        }
    }

    #[test]
    fn borrowed_payloads_give_the_same_stream_and_one_flush_per_frame() {
        let out = Mutex::new(ShortWriter::default());
        let mut expected = Vec::new();
        let mut ends = Vec::new();
        let write = FromPlugin::Write { request: RequestId(7), name: "photo.raw".into(), beside: None };
        for (message, payload) in [(&FromPlugin::Close, &[][..]), (&write, b"\0\xff\x01\x02\x03"), (&write, b"x")] {
            send_frame(&out, &wire::encode(message, &[]), payload).unwrap();
            write_frame(&mut expected, &wire::encode(message, payload)).unwrap();
            ends.push(expected.len());
        }
        let written = out.into_inner().unwrap();
        assert_eq!(written.bytes, expected);
        assert_eq!(written.flushed_at, ends);
    }

    #[test]
    fn either_part_too_long_leaves_even_the_prefix_unwritten() {
        let out = Mutex::new(ShortWriter::default());
        let message = wire::encode(&FromPlugin::Save { request: RequestId(7) }, &[]);
        let payload = vec![0; wire::MAX_PAYLOAD + 1];
        let error = send_frame(&out, &message, &payload).unwrap_err();
        assert_eq!(error.to_string(), format!("a message of {} bytes is longer than FinalTools takes", message.len() + payload.len()));
        let long = FromPlugin::Write { request: RequestId(7), name: "x".repeat(wire::MAX_JSON), beside: None };
        assert!(send_frame(&out, &wire::encode(&long, &[]), b"x").is_err());
        let written = out.into_inner().unwrap();
        assert!(written.bytes.is_empty() && written.flushed_at.is_empty());
    }

    /// What the process ends with is the last that is written, and nothing else reads like it.
    #[test]
    fn nothing_takes_the_place_of_what_it_ended_with() {
        let file = std::env::temp_dir().join(format!("ft-guest-crash-{}.txt", std::process::id()));
        let (crash, end) = (Crash { file: file.clone(), over: Mutex::default() }, last_word(std::process::id()));
        let written = || std::fs::read_to_string(&file).unwrap();
        assert_eq!(crash.write(&end, None), None);
        assert!(written().starts_with(&end) && !written().ends_with(&end));
        assert_eq!(crash.write("why", Some(101)), Some(101));
        crash.write("another thread's", None);
        assert_eq!([1, ABORTED].map(|code| crash.write("another end", Some(code))), [Some(101); 2], "it ends as the text says");
        assert_eq!(written(), format!("why\n{end}"));
        std::fs::remove_file(&file).unwrap();
    }

    /// The place is that of this panic, or is not told: one may be caught, and thrown on after another.
    #[test]
    fn the_text_is_of_the_panic_the_process_ended_with() {
        let (here, there) = (Location::caller(), Location::caller());
        let new = || Panics { known: Vec::new(), forgot: false };
        let mut panics = new();
        panics.add(&"timeout", Some(here));
        panics.add(&"another", Some(there));
        panics.add(&"timeout", Some(here));
        for said in [Box::new("timeout") as Box<dyn Any + Send>, Box::new(String::from("timeout"))] {
            assert_eq!(panics.text_of(&*said), format!("panicked (the only place seen with these words, caught or not: {here}):\ntimeout"));
        }
        // The first is thrown on after one that said the same elsewhere.
        panics.add(&"timeout", Some(there));
        panics.add(&"timeout", Some(there));
        assert_eq!(panics.text_of(&"timeout"), "panicked:\ntimeout", "it is one of two");
        assert!(panics.text_of(&"another").contains(&format!("caught or not: {there}):")));
        assert_eq!(panics.text_of(&"never heard of"), "panicked:\nnever heard of");
        assert_eq!(panics.text_of(&7), "panicked with something that is no text");
        assert!(panics.text_of(&"x".repeat(2 * CRASH_TEXT)).len() < CRASH_TEXT + 20);
        // However many are caught, no more of them stays.
        let mut panics = new();
        for n in 0..300 {
            panics.add(&format!("{n}"), Some(here));
        }
        assert!(!panics.forgot && panics.text_of(&"299").contains(&here.to_string()));
        for n in 0..10_000 {
            panics.add(&format!("{n}"), Some(there));
        }
        panics.add(&"x".repeat(CRASH_TEXT), Some(here));
        assert!(panics.known.len() < 1_000 && panics.known.iter().map(|(words, _)| words.len()).sum::<usize>() < Panics::MOST);
        // Whether the first with these words was there nobody knows by now.
        panics.add(&"0", Some(there));
        assert!(["0", "9999"].iter().all(|said| panics.text_of(said) == format!("panicked:\n{said}")));
    }
}
