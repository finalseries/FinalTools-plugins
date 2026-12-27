//! The process ([`run`]): the thread that reads what the host says, the loop that hands it to the
//! [`Plugin`], and the way back that any thread may use.

use std::fs::File;
use std::os::windows::io::FromRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{exit, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};

use ft_plugin_core::process::{read_frame, write_frame, FromProcess, ToProcess};
use ft_plugin_core::protocol::ToPlugin;
use ft_plugin_core::{wire, API};

use crate::{Host, Plugin, Remote, Way};

/// The process's side of the two pipes, and what the host said about it.
#[derive(Debug)]
pub(crate) struct Link {
    out: Mutex<File>,
    data_dir: PathBuf,
    dark: AtomicBool,
    gauges: bool,
    strip: bool,
    blocks: bool,
    hosted: bool,
    /// The host's process.
    host: u32,
    quitting: Arc<AtomicBool>,
}

impl Link {
    /// One frame, whole, whichever thread sends it. One the host does not take is a mistake in the plug-in, and one that
    /// did not go out was meant for a host that is gone: either way nobody would answer, so the process ends, and says
    /// why. Not once it was told to end: it does what it does for that, and nothing it sends counts any more.
    pub(crate) fn send(&self, frame: &[u8]) {
        let sent = if wire::fits(frame) {
            write_frame(&mut *self.out.lock().unwrap_or_else(PoisonError::into_inner), frame)
        } else {
            Err(std::io::Error::other(format!("a message of {} bytes is longer than FinalTools takes", frame.len())))
        };
        if let Err(e) = sent.or_else(|e| if self.quitting() { Ok(()) } else { Err(e) }) {
            self.crashed(&e);
            exit(1);
        }
    }

    /// Standard error goes nowhere.
    fn crashed(&self, why: &dyn std::fmt::Display) {
        let _ = std::fs::write(self.data_dir.join("crash.txt"), format!("{why}\n"));
    }

    pub(crate) fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub(crate) fn dark(&self) -> bool {
        self.dark.load(Ordering::Relaxed)
    }

    pub(crate) fn takes_gauges(&self) -> bool {
        self.gauges
    }

    pub(crate) fn takes_blocks(&self) -> bool {
        self.blocks
    }

    pub(crate) fn takes_strip(&self) -> bool {
        self.strip
    }

    pub(crate) fn is_hosted(&self) -> bool {
        self.hosted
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
/// A panic is written to `crash.txt` in the plug-in's folder. On the thread this runs on it ends the process. So does, on
/// any thread, a message longer than the host takes ([`wire::fits`]).
pub fn run<P: Plugin>() -> ! {
    // STD_INPUT_HANDLE and STD_OUTPUT_HANDLE.
    let (Some(mut input), Some(output)) = (take(-10i32 as u32), take(-11i32 as u32)) else {
        eprintln!("this is a FinalTools plug-in; FinalTools starts it");
        exit(2);
    };
    let hello = read_frame(&mut input).ok().flatten().and_then(|frame| Some(wire::decode(&frame).ok()?.0));
    let Some(ToProcess::Hello { data_dir, dark, gauges, strip, blocks, hosted, host: of_host, .. }) = hello else { exit(2) };
    let quitting = Arc::new(AtomicBool::new(false));
    let link = Arc::new(Link { out: Mutex::new(output), data_dir: data_dir.into(), dark: AtomicBool::new(dark), gauges, strip, blocks, hosted, host: of_host, quitting: quitting.clone() });
    let of = link.clone();
    std::panic::set_hook(Box::new(move |info| of.crashed(info)));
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
    let mut host = Host { remote: Remote { way: Way::Process(link.clone()) } };
    let say = |message: FromProcess| link.send(&wire::encode(&message, &[]));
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
            Ok((ToProcess::Shown, _)) => plugin.shown(&mut host),
            Ok((ToProcess::Strip(act), _)) => plugin.strip(act, &mut host),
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
                    plugin.handle(message, payload, &mut host);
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
