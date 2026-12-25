//! Copying a picture. It takes as much memory as the picture, and Windows' own of that is not given back before the process
//! ends: so a process of its own puts it on the clipboard, and is gone when it is there. What Windows has of it then needs
//! nobody any more.

use std::io::{self, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::clipboard::{self, Failed, Memory, Pieces};
use crate::held::Held;

/// No more dots are copied.
pub const MOST: u64 = 24_000_000;
/// How often is looked whether it is done.
const OFTEN: Duration = Duration::from_millis(30);
/// So many bytes are made at a time.
const PIECE: usize = 4 << 20;

/// What became of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Came {
    Whole,
    /// It has only so many dots across and down.
    Smaller(u32, u32),
    /// Another program has the clipboard.
    Busy,
    Failed,
}

/// Starts the process that copies: a program that calls [`run`] if it is started with this argument.
#[derive(Debug)]
pub struct Copier {
    program: PathBuf,
    argument: &'static str,
}

/// One on its way.
pub struct Copying {
    came: Receiver<Came>,
    due: Instant,
}

/// How many are on their way in this process.
static COUNT: Mutex<usize> = Mutex::new(0);
static LESS: Condvar = Condvar::new();

struct Counted;

impl Counted {
    fn new() -> Counted {
        *COUNT.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Counted
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        *COUNT.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        LESS.notify_all();
    }
}

/// Waits for those on their way, but no longer than that: whoever copies and closes the window at once has it copied.
pub fn finish(most: Duration) {
    let count = COUNT.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = LESS.wait_timeout_while(count, most, |count| *count > 0);
}

/// How large a copy of it is.
fn size(held: &Held) -> (u32, u32) {
    let (w, h) = held.held();
    let dots = u64::from(w) * u64::from(h);
    if dots <= MOST {
        return (w, h);
    }
    let by = (MOST as f64 / dots as f64).sqrt();
    let side = |n: u32| ((f64::from(n) * by) as u32).max(1);
    let (w, h) = (side(w), side(h));
    // One side may have been less than a dot.
    let most = |other: u32| (MOST / u64::from(other)).min(u32::MAX.into()) as u32;
    (w.min(most(h)), h.min(most(w)))
}

impl Copier {
    pub fn new(program: PathBuf, argument: &'static str) -> Copier {
        Copier { program, argument }
    }

    /// All of it as it is stored, and not as it is seen.
    pub fn copy(&self, held: Held) -> Copying {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let (to, came) = channel();
        let mut command = Command::new(&self.program);
        command
            .arg(self.argument)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        let counted = Counted::new();
        let copy = move || {
            let _ = to.send(copy(command, &held).unwrap_or(Came::Failed));
            drop(counted);
        };
        // Without a thread nothing comes, which is said to be a failure.
        let _ = std::thread::Builder::new().name("copy".into()).spawn(copy);
        Copying {
            came,
            due: Instant::now() + OFTEN,
        }
    }
}

impl Copying {
    pub fn due(&self) -> Instant {
        self.due
    }

    pub fn came(&mut self, now: Instant) -> Option<Came> {
        if now < self.due {
            return None;
        }
        self.due = now + OFTEN;
        match self.came.try_recv() {
            Ok(came) => Some(came),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Came::Failed),
        }
    }
}

fn copy(mut command: Command, held: &Held) -> io::Result<Came> {
    let (w, h) = size(held);
    let mut process = command.spawn()?;
    let written: io::Result<()> = process.stdin.take().map_or(Ok(()), |mut to| {
        for n in [w, h, held.is_clear().into()] {
            to.write_all(&n.to_le_bytes())?;
        }
        let row = w as usize * 4;
        let rows = (PIECE / row).max(1);
        let mut dots = vec![0; row * rows.min(h as usize)];
        for y in (0..h).step_by(rows) {
            let end = h.min(y + rows as u32);
            let dots = &mut dots[..row * (end - y) as usize];
            held.draw((w, h), (0..w, y..end), false, dots);
            to.write_all(dots)?;
        }
        Ok(())
    });
    // If it was not listened to it says why.
    let ended = process.wait()?;
    Ok(match (ended.code(), written) {
        (Some(DONE), Ok(())) if (w, h) == held.size() => Came::Whole,
        (Some(DONE), Ok(())) => Came::Smaller(w, h),
        (Some(BUSY), _) => Came::Busy,
        _ => Came::Failed,
    })
}

const DONE: i32 = 0;
const FAILED: i32 = 1;
const BUSY: i32 = 2;

/// The whole of the `main` of the process that copies.
pub fn run() -> ! {
    safe_read::quiet();
    let done = match take(&mut io::stdin().lock()) {
        Ok(()) => DONE,
        Err(Failed::Busy) => BUSY,
        Err(Failed::Other) => FAILED,
    };
    std::process::exit(done)
}

/// Nothing is done to the clipboard before all of it is here.
fn take(from: &mut impl Read) -> Result<(), Failed> {
    let mut next = || -> io::Result<u32> {
        let mut number = [0; 4];
        from.read_exact(&mut number)?;
        Ok(u32::from_le_bytes(number))
    };
    let (w, h, clear) = (next()?, next()?, next()? != 0);
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MOST {
        return Err(Failed::Other);
    }
    let mut plain = Plain::new(w, h)?;
    if !clear {
        rows(from, w, h, &mut plain, None)?;
        return clipboard::put(None, plain.0);
    }
    let mut whole = Pieces::default();
    png(from, w, h, &mut plain, &mut whole)?;
    clipboard::put(Some(Memory::of(whole)?), plain.0)
}

fn rows(
    from: &mut impl Read,
    w: u32,
    h: u32,
    plain: &mut Plain,
    mut png: Option<&mut dyn Write>,
) -> io::Result<()> {
    let mut row = vec![0; w as usize * 4];
    let often = (2 * PIECE / row.len()).max(1) as u32;
    for y in (0..h).rev() {
        if y % often == 0 {
            clipboard::rest();
        }
        from.read_exact(&mut row)?;
        plain.row(y, &row);
        if let Some(png) = &mut png {
            for dot in row.as_chunks_mut::<4>().0 {
                dot.swap(0, 2);
            }
            png.write_all(&row)?;
        }
    }
    Ok(())
}

/// With nothing in it but the dots, and that they are sRGB.
fn png(from: &mut impl Read, w: u32, h: u32, plain: &mut Plain, to: &mut Pieces) -> io::Result<()> {
    let mut encoder = png::Encoder::new(to, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut writer = encoder.write_header()?;
    let mut stream = writer.stream_writer()?;
    rows(from, w, h, plain, Some(&mut stream))?;
    stream.finish()?;
    Ok(writer.finish()?)
}

/// For programs that know nothing of what can be seen through: on white, and without a fourth byte that some of them would
/// take for something. Nor is there one of the newer kind for those that know: some show what is seen through in black, and
/// Windows makes one of this for whoever asks.
/// <https://learn.microsoft.com/en-us/windows/win32/dataxchg/standard-clipboard-formats>
struct Plain(Memory, usize);

impl Plain {
    const HEAD: usize = 40;

    /// <https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-bitmapinfoheader>
    fn new(w: u32, h: u32) -> io::Result<Plain> {
        let row = (w as usize * 3).next_multiple_of(4);
        let length = row * h as usize;
        let mut to = Memory::new(Plain::HEAD + length)?;
        // How long this is, how wide and high, one plane of 24 bits, not packed, how long the rest is, and nothing more.
        let numbers = [40, w, h, 1 | 24 << 16, 0, length as u32, 0, 0, 0, 0];
        for (to, n) in to.as_mut().as_chunks_mut::<4>().0.iter_mut().zip(numbers) {
            *to = n.to_le_bytes();
        }
        Ok(Plain(to, row))
    }

    /// The lowest one is the first.
    fn row(&mut self, y: u32, dots: &[u8]) {
        let from = Plain::HEAD + y as usize * self.1;
        let to = &mut self.0.as_mut()[from..][..self.1];
        for (to, dot) in to
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(dots.as_chunks::<4>().0)
        {
            let seen = u32::from(dot[3]);
            *to = std::array::from_fn(|n| {
                let sum = u32::from(dot[n]) * seen + 255 * (255 - seen);
                ((sum + 127) / 255) as u8
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::part::{whole, Sheet};
    use crate::turn::Turn;
    use safe_read::kind::Format;

    fn held(size: (u32, u32), held: (u32, u32), turn: u32) -> Held {
        let sheet = Sheet {
            size,
            held,
            turn: Turn::of(turn),
            format: Format::Png,
            count: 1,
            which: 1,
            moves: false,
        };
        let part: Arc<[u8]> = whole(&sheet, 0, false, &vec![0; held.0 as usize * 3]).into();
        Held::new(&part).unwrap()
    }

    #[test]
    fn no_copy_is_larger_than_the_most() {
        let of = |s: (u32, u32)| size(&held(s, s, 1));
        assert_eq!(of((6_000, 4_000)), (6_000, 4_000));
        assert_eq!(
            size(&held((6_000, 4_000), (6_000, 4_000), 6)),
            (4_000, 6_000)
        );
        for (w, h) in [
            (6_001, 4_000),
            (8_000, 6_500),
            (1_080, 30_000),
            (900_000, 50),
        ] {
            let (a, b) = of((w, h));
            let dots = u64::from(a) * u64::from(b);
            assert!(dots <= MOST && dots > MOST * 9 / 10, "{a} {b}");
            let (was, is) = (f64::from(w) / f64::from(h), f64::from(a) / f64::from(b));
            assert!((was / is - 1.0).abs() < 0.03, "{w} {h}: {a} {b}");
        }
        // There are no more than these of it.
        let less = held((12_000, 9_000), (4_000, 3_000), 1);
        assert_eq!(size(&less), (4_000, 3_000));
    }

    #[test]
    fn what_does_not_know_glass_sees_white() {
        let mut plain = Plain::new(3, 2).unwrap();
        plain.row(1, &[1, 2, 3, 255, 9, 9, 9, 0, 0, 0, 255, 51]);
        let bytes = plain.0.as_mut();
        assert_eq!(bytes[..4], [40, 0, 0, 0]);
        assert_eq!(
            bytes[Plain::HEAD + 12..][..12],
            [1, 2, 3, 255, 255, 255, 204, 204, 255, 0, 0, 0]
        );
    }
}
