//! What a game is heard through: the output that Windows has chosen, and another one when that changes. The game puts its sound
//! in the [`Tube`] and a thread takes it out; how much is in it tells the game how fast to go.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::{w, Result, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;

pub type Sample = [f32; 2];

/// Samples as numbers from -1 to 1.
const FLOAT: u16 = 3;
/// What Windows has in hand, in units of 100 nanoseconds.
const AHEAD: i64 = 400_000;
/// How often it is asked which output Windows has chosen, and how long to wait when there is none.
const LOOK: Duration = Duration::from_secs(1);
const TURN: u32 = 200;
/// How much of the way to another loudness is gone with each sample: a jump would be a click.
const SOFT: f32 = 0.004;

#[derive(Default)]
struct Inside {
    samples: VecDeque<Sample>,
    /// What Windows has in hand, in samples.
    waiting: usize,
    /// There is an output that takes what is in it.
    heard: bool,
    /// The game goes on.
    on: bool,
    ends: bool,
    /// From 0 to 1.
    loud: f32,
    /// How loud the last sample was given.
    was: f32,
}

#[derive(Default)]
pub struct Tube {
    inside: Mutex<Inside>,
    told: Condvar,
}

impl Tube {
    fn lock(&self) -> MutexGuard<'_, Inside> {
        self.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How loud from 0 to 100. Half is heard as about half.
    pub fn loud(&self, volume: u8) {
        let part = f32::from(volume.min(100)) / 100.;
        self.lock().loud = part * part;
    }

    pub fn turn(&self, on: bool) {
        self.lock().on = on;
        self.told.notify_all();
    }

    pub fn end(&self) {
        self.lock().ends = true;
        self.told.notify_all();
    }

    /// Puts in what the game made. More than `most` is not kept: nothing takes it out, or not as fast.
    pub fn put(&self, sound: impl Iterator<Item = [i16; 2]>, most: usize) {
        let mut inside = self.lock();
        inside
            .samples
            .extend(sound.map(|s| s.map(|v| f32::from(v) / 32768.)));
        let over = inside.samples.len().saturating_sub(most);
        inside.samples.drain(..over);
    }

    /// How many samples are still to be heard. None when nothing is heard anyway.
    pub fn left(&self) -> Option<usize> {
        let inside = self.lock();
        inside.heard.then(|| inside.samples.len() + inside.waiting)
    }

    fn take(&self, to: &mut [Sample]) -> usize {
        let mut inside = self.lock();
        let count = to.len().min(inside.samples.len());
        let (mut was, loud) = (inside.was, inside.loud);
        for (to, sample) in to.iter_mut().zip(inside.samples.drain(..count)) {
            was += (loud - was) * SOFT;
            *to = sample.map(|v| v * was);
        }
        inside.was = was;
        count
    }
}

/// The thread, for a tube with `rate` samples a second. It ends with [`Tube::end`].
pub fn begin(tube: Arc<Tube>, rate: u32) -> JoinHandle<()> {
    std::thread::spawn(move || play(&tube, rate))
}

struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: it is this one's own, and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// An open output.
struct Out {
    /// Which, by Windows' name for it.
    of: String,
    client: IAudioClient,
    render: IAudioRenderClient,
    ready: Event,
    size: u32,
}

fn chosen(all: &IMMDeviceEnumerator) -> Result<(IMMDevice, String)> {
    // SAFETY: the string is Windows', read before it is given back.
    unsafe {
        let device = all.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let id: PWSTR = device.GetId()?;
        let name = id.to_string().unwrap_or_default();
        CoTaskMemFree(Some(id.0.cast()));
        Ok((device, name))
    }
}

impl Out {
    fn open(all: &IMMDeviceEnumerator, rate: u32) -> Result<Out> {
        let (device, of) = chosen(all)?;
        let size = size_of::<Sample>() as u16;
        let format = WAVEFORMATEX {
            wFormatTag: FLOAT,
            nChannels: 2,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * u32::from(size),
            nBlockAlign: size,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let how = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // SAFETY: `format` outlives the call that reads it; the event is closed after the client that signals it is gone,
        // which is declared before it.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, how, AHEAD, 0, &format, None)?;
            let ready = Event(CreateEventW(None, false, false, None)?);
            client.SetEventHandle(ready.0)?;
            Ok(Out {
                of,
                render: client.GetService()?,
                size: client.GetBufferSize()?,
                client,
                ready,
            })
        }
    }

    fn waiting(&self) -> Result<u32> {
        // SAFETY: only asks.
        unsafe { self.client.GetCurrentPadding() }
    }

    fn give(&self, most: u32, fill: impl FnOnce(&mut [Sample]) -> usize) -> Result<()> {
        if most == 0 {
            // For nothing it gives no place at all.
            return Ok(());
        }
        // SAFETY: Windows gives room for `most` samples of the format above, two floats each, until it gets them back; all of
        // it is written before it is read.
        unsafe {
            let to = self.render.GetBuffer(most)?.cast::<Sample>();
            to.write_bytes(0, most as usize);
            let count = fill(std::slice::from_raw_parts_mut(to, most as usize));
            let count = count.min(most as usize) as u32;
            self.render.ReleaseBuffer(count, 0)
        }
    }

    fn go(&self, on: bool) -> Result<()> {
        // SAFETY: calls without memory of ours.
        unsafe {
            match on {
                true => self.client.Start(),
                false => self.client.Stop(),
            }
        }
    }
}

/// This thread may use COM, until it is dropped. What came from COM is to be gone by then.
struct Com;

impl Com {
    fn begin() -> Result<Com> {
        // SAFETY: a call without memory of ours. It is ended by the same thread, for this is not sent to another.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Com)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: once for the one time that it began.
        unsafe { CoUninitialize() }
    }
}

/// Windows lets a busy computer take this thread's turn last, until it is dropped.
struct First(HANDLE);

impl First {
    fn begin() -> Result<First> {
        let mut task = 0;
        // SAFETY: `task` outlives the call.
        unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) }.map(First)
    }
}

impl Drop for First {
    fn drop(&mut self) {
        // SAFETY: what it was given as it began, given back once.
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.0) };
    }
}

fn play(tube: &Tube, rate: u32) {
    // In this order: what is made last goes first.
    let Ok(_com) = Com::begin() else { return };
    let _first = First::begin();
    // SAFETY: COM was begun on this thread.
    let all: Result<IMMDeviceEnumerator> =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) };
    let Ok(all) = all else { return };
    loop {
        let mut inside = tube.lock();
        while !inside.on && !inside.ends {
            inside = tube
                .told
                .wait(inside)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if inside.ends {
            return;
        }
        drop(inside);
        let song = song(tube, &all, rate);
        let mut inside = tube.lock();
        (inside.heard, inside.waiting) = (false, 0);
        if song.is_err() && !inside.ends {
            // No output, or it went away: the next try may find another one.
            let waited = tube.told.wait_timeout(inside, LOOK);
            drop(waited.unwrap_or_else(PoisonError::into_inner));
        }
    }
}

/// Until the game stands still, and all of it was heard, or another output is chosen.
fn song(tube: &Tube, all: &IMMDeviceEnumerator, rate: u32) -> Result<()> {
    let out = Out::open(all, rate)?;
    // A little of nothing first, or the first turn that is late is a gap.
    out.give(out.size / 2, |to| to.len())?;
    out.go(true)?;
    let mut looked = Instant::now();
    loop {
        let waiting = out.waiting()?;
        out.give(out.size - waiting, |to| tube.take(to))?;
        let waiting = out.waiting()?;
        {
            let mut inside = tube.lock();
            (inside.heard, inside.waiting) = (true, waiting as usize);
            if inside.ends || !inside.on && waiting == 0 {
                break;
            }
        }
        // SAFETY: the event is open as long as `out`.
        unsafe { WaitForSingleObject(out.ready.0, TURN) };
        if looked.elapsed() > LOOK {
            looked = Instant::now();
            if chosen(all)?.1 != out.of {
                break;
            }
        }
    }
    out.go(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_put_in_comes_out_and_no_more_is_kept() {
        let tube = Tube::default();
        tube.loud(100);
        tube.lock().was = 1.;
        assert_eq!(tube.left(), None);
        tube.put((0..10).map(|n| [n * 1000, 0]), 6);
        tube.lock().heard = true;
        assert_eq!(tube.left(), Some(6));
        let mut to = [[9.; 2]; 8];
        assert_eq!(tube.take(&mut to), 6);
        assert_eq!(to[0], [4000. / 32768., 0.]);
        assert_eq!(to[6], [9.; 2]);
        assert_eq!(tube.left(), Some(0));
    }

    #[test]
    fn loudness_changes_softly() {
        let tube = Tube::default();
        tube.loud(100);
        tube.put((0..4000).map(|_| [i16::MIN; 2]), 9999);
        let mut to = vec![[0.; 2]; 4000];
        tube.take(&mut to);
        let steps = to.windows(2).map(|w| (w[1][0] - w[0][0]).abs());
        assert!(steps.fold(0., f32::max) < 0.005);
        assert!(to[3999][0] < -0.99);
    }
}
