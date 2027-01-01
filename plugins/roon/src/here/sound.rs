//! Windows' sound: what is on the desk goes to the output that Windows has chosen, and follows when another one is; or to a TV,
//! while it is to be heard there.

use std::time::{Duration, Instant};

use windows::core::{w, Result, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, IAudioClient, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject,
};

use super::air;
use super::desk::{Fill, Shared};
use super::tape::Frame;
use crate::air::{At, Far};

/// Samples as numbers from -1 to 1.
const FLOAT: u16 = 3;
/// What the output has in hand, in units of 100 nanoseconds. A pause and the volume are heard after this long at most.
const AHEAD: i64 = 1_000_000;
/// How often it is asked which output Windows has chosen, and how long to wait when there is none.
const LOOK: Duration = Duration::from_secs(1);
const TURN: u32 = 200;

struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: it is this one's own, and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// An open output for one rate.
struct Out {
    /// Which output, by Windows' name for it.
    of: String,
    client: IAudioClient,
    render: IAudioRenderClient,
    ready: Event,
    size: u32,
    goes: bool,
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
        let size = size_of::<Frame>() as u16;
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
                goes: false,
            })
        }
    }

    fn go(&mut self, on: bool) -> Result<()> {
        if self.goes != on {
            // SAFETY: calls without memory of ours.
            unsafe {
                match on {
                    true => self.client.Start()?,
                    false => self.client.Stop()?,
                }
            }
            self.goes = on;
        }
        Ok(())
    }

    /// What it has in hand is not heard.
    fn drop_all(&mut self) -> Result<()> {
        self.go(false)?;
        // SAFETY: as above; it is stopped, as this wants.
        unsafe { self.client.Reset() }
    }

    /// Frames in hand that were not heard yet.
    fn waiting(&self) -> Result<u32> {
        // SAFETY: as above.
        unsafe { self.client.GetCurrentPadding() }
    }

    /// Hands over what `fill` writes, which says how much that was.
    fn give(&self, most: u32, fill: impl FnOnce(&mut [Frame]) -> usize) -> Result<()> {
        // SAFETY: Windows gives room for `most` frames of the format above, two floats each, until it gets them back; all of
        // it is written before it is read.
        unsafe {
            let to = self.render.GetBuffer(most)?.cast::<Frame>();
            to.write_bytes(0, most as usize);
            let count = fill(std::slice::from_raw_parts_mut(to, most as usize));
            self.render
                .ReleaseBuffer(count.min(most as usize) as u32, 0)
        }
    }

    fn wait(&self) {
        // SAFETY: the event is open as long as `self`.
        unsafe { WaitForSingleObject(self.ready.0, TURN) };
    }
}

/// Plays until the desk is closed.
pub fn play(desk: &Shared, far: &Far) {
    // SAFETY: the first call of a thread of its own, which uses COM until it ends.
    let all: Result<IMMDeviceEnumerator> = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        // Windows lets a busy computer take this thread's turn last.
        let mut task = 0;
        let _ = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task);
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    };
    let Ok(all) = all else { return };
    while let Some(rate) = desk.wanted() {
        match far.at() {
            // No output, or it went away: the next try may find another one.
            At::Here if song(desk, &all, rate, far).is_err() => desk.rest(LOOK),
            At::Here => {}
            At::There => air::song(desk, far, rate),
            At::Nowhere => far.rest(LOOK),
        }
    }
}

/// Plays as long as the rate stays the same, it is to be heard here, and the output is the one Windows has chosen. What that has in hand is always
/// heard to its end; when the output goes away before that, by the next one.
fn song(desk: &Shared, all: &IMMDeviceEnumerator, rate: u32, far: &Far) -> Result<()> {
    let mut out = Out::open(all, rate)?;
    desk.is_far(false);
    let (mut looked, mut leaves) = (Instant::now(), false);
    loop {
        leaves |= far.at() != At::Here;
        let waiting = out.waiting()?;
        desk.holds(waiting);
        let mut fill = Fill::Nothing;
        let free = if leaves { 0 } else { out.size - waiting };
        if free == 0 {
            fill = desk.fill(rate, waiting, &mut []).0;
        } else {
            out.give(free, |to| {
                let count;
                (fill, count) = desk.fill(rate, waiting, to);
                count
            })?;
        }
        if leaves && waiting == 0 {
            return Ok(());
        }
        match fill {
            Fill::Music => out.go(true)?,
            Fill::Nothing => {}
            Fill::Hold => {
                out.go(false)?;
                // An output that is not used for a while is given back.
                if desk.wanted_soon().is_none() && waiting == 0 {
                    return Ok(());
                }
                continue;
            }
            Fill::Drop => {
                out.drop_all()?;
                desk.dropped();
                continue;
            }
            Fill::Close => return Ok(()),
        }
        out.wait();
        if looked.elapsed() > LOOK {
            looked = Instant::now();
            leaves |= chosen(all).is_ok_and(|c| c.1 != out.of);
        }
    }
}
