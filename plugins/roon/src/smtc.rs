//! Windows' own controls for what plays: the media keys of a keyboard and of headphones come from there, and what plays is
//! shown there. Windows gives a key to one program at a time, the one that plays or did last.

use std::sync::mpsc::channel;
use std::sync::Arc;
use std::thread::JoinHandle;

use windows::core::{factory, w, Ref, Result, HSTRING};
use windows::Foundation::TypedEventHandler;
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
    SystemMediaTransportControlsButton as Button,
    SystemMediaTransportControlsButtonPressedEventArgs as Pressed,
};
use windows::Storage::Streams::{
    DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, MSG, WS_EX_TOOLWINDOW, WS_POPUP,
};

/// What a key is for. The one for both is told as the one that is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Play,
    Pause,
    Previous,
    Next,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Playing,
    Paused,
    Stopped,
}

/// What Windows is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub status: Status,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Which keys do something now: play and pause, and the other two.
    pub main: bool,
    pub previous: bool,
    pub next: bool,
}

/// This program is one of those that play, for as long as this is kept.
pub struct Controls {
    own: SystemMediaTransportControls,
    /// Has the window that Windows wants for it.
    thread: u32,
    work: Option<JoinHandle<()>>,
    shown: Option<Shown>,
    cover: Option<Arc<Vec<u8>>>,
}

impl Controls {
    /// `on` is called on a thread of Windows.
    pub fn new(on: impl Fn(Key) + Send + Sync + 'static) -> Result<Controls> {
        let (say, told) = channel();
        let work = std::thread::spawn(move || {
            // SAFETY: a class that Windows has, and no pointers that outlive a call. The window is this thread's, from when it
            // is made until it is gone. Nobody ever sees it, but it is one of the desktop's: with one that is only for
            // messages Windows gives no controls. So it has to answer what is sent to all of them.
            unsafe {
                let style = WS_EX_TOOLWINDOW;
                let (class, name) = (w!("STATIC"), w!(""));
                let window = CreateWindowExW(
                    style, class, name, WS_POPUP, 0, 0, 0, 0, None, None, None, None,
                );
                let window = match window {
                    Ok(window) => window,
                    Err(wrong) => return drop(say.send(Err(wrong))),
                };
                let own = factory::<SystemMediaTransportControls, _>()
                    .and_then(|f: ISystemMediaTransportControlsInterop| f.GetForWindow(window));
                let good = own.is_ok();
                let _ = say.send(own.map(|own| (own, GetCurrentThreadId())));
                let mut message = MSG::default();
                while good && GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    DispatchMessageW(&message);
                }
                let _ = DestroyWindow(window);
            }
        });
        let told = told
            .recv()
            .unwrap_or_else(|_| Err(windows::core::Error::empty()));
        let (own, thread): (SystemMediaTransportControls, u32) = told?;
        // From here on whatever goes wrong ends the thread as well.
        let controls = Controls {
            own,
            thread,
            work: Some(work),
            shown: None,
            cover: None,
        };
        let pressed = move |_: Ref<SystemMediaTransportControls>, what: Ref<Pressed>| {
            let key = match what.ok()?.Button()? {
                Button::Play => Key::Play,
                Button::Pause => Key::Pause,
                Button::Previous => Key::Previous,
                Button::Next => Key::Next,
                _ => return Ok(()),
            };
            on(key);
            Ok(())
        };
        controls
            .own
            .ButtonPressed(&TypedEventHandler::new(pressed))?;
        Ok(controls)
    }

    /// This is what plays now.
    pub fn show(&mut self, shown: Shown, cover: Option<Arc<Vec<u8>>>) -> Result<()> {
        let same = match (&self.cover, &cover) {
            (Some(was), Some(is)) => Arc::ptr_eq(was, is),
            (None, None) => true,
            _ => false,
        };
        if same && self.shown.as_ref() == Some(&shown) {
            return Ok(());
        }
        let words = |s: &Shown| (s.title.clone(), s.artist.clone(), s.album.clone());
        if !same || self.shown.as_ref().map(words) != Some(words(&shown)) {
            let display = self.own.DisplayUpdater()?;
            display.ClearAll()?;
            display.SetType(MediaPlaybackType::Music)?;
            let music = display.MusicProperties()?;
            music.SetTitle(&HSTRING::from(&shown.title))?;
            music.SetArtist(&HSTRING::from(&shown.artist))?;
            music.SetAlbumTitle(&HSTRING::from(&shown.album))?;
            // Without its picture it is still what plays.
            if let Some(Ok(cover)) = cover.as_ref().map(|c| picture(c)) {
                display.SetThumbnail(&cover)?;
            }
            display.Update()?;
        }
        self.own.SetIsPlayEnabled(shown.main)?;
        self.own.SetIsPauseEnabled(shown.main)?;
        self.own.SetIsPreviousEnabled(shown.previous)?;
        self.own.SetIsNextEnabled(shown.next)?;
        self.own.SetPlaybackStatus(match shown.status {
            Status::Playing => MediaPlaybackStatus::Playing,
            Status::Paused => MediaPlaybackStatus::Paused,
            Status::Stopped => MediaPlaybackStatus::Stopped,
        })?;
        self.own.SetIsEnabled(true)?;
        (self.shown, self.cover) = (Some(shown), cover);
        Ok(())
    }
}

/// As Windows reads it.
fn picture(bytes: &[u8]) -> Result<RandomAccessStreamReference> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    RandomAccessStreamReference::CreateFromStream(&stream)
}

impl Drop for Controls {
    /// The keys are the next program's again.
    fn drop(&mut self) {
        let _ = self.own.SetPlaybackStatus(MediaPlaybackStatus::Closed);
        let _ = self.own.SetIsEnabled(false);
        let Some(work) = self.work.take() else { return };
        crate::win::end(self.thread, work);
    }
}

/// Presses a key, as a keyboard does.
#[cfg(test)]
pub fn press(key: u16) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let one = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(key),
                dwFlags: KEYEVENTF_EXTENDEDKEY | flags,
                ..Default::default()
            },
        },
    };
    let both = [one(KEYBD_EVENT_FLAGS(0)), one(KEYEVENTF_KEYUP)];
    // SAFETY: the two outlive the call, and are as long as said.
    let sent = unsafe { SendInput(&both, size_of::<INPUT>() as i32) };
    assert_eq!(sent, 2);
}
