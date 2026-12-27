//! The place where a film is seen: a picture in the window, over its cover. The film is drawn by whoever plays it, in the size
//! it likes, into a visual of DirectComposition that is here all the while; the window says where it is to be seen, and is the
//! only one that knows whether anything is in its way.

use std::sync::{Mutex, OnceLock};

use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionRectangleClip,
    IDCompositionScaleTransform, IDCompositionTarget, IDCompositionVisual, IDCompositionVisual2,
    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR, DCOMPOSITION_BORDER_MODE_SOFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOCOPYBITS,
    SWP_NOZORDER, SW_HIDE, SW_SHOWNA, WS_CHILD, WS_EX_NOPARENTNOTIFY, WS_EX_NOREDIRECTIONBITMAP,
};

use crate::lock;

/// Where in the window, in its own pixels, and how round its corners are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub left: i32,
    pub top: i32,
    pub wide: i32,
    pub high: i32,
    pub round: f32,
}

/// A place in a window of this program for a window of another thread's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nest {
    /// Its handle.
    pub window: isize,
    pub frame: Frame,
    /// Which time it was asked for ([`crate::tube::next_page`]).
    pub ask: u64,
}

/// What is there of the film.
struct Set {
    device: IDCompositionDesktopDevice,
    /// What the window shows: as large as the frame, with its corners.
    root: IDCompositionVisual2,
    clip: IDCompositionRectangleClip,
    /// Where the film is drawn to. Each player has one of its own.
    film: IDCompositionVisual2,
    scale: IDCompositionScaleTransform,
    /// How large the film is drawn, and the frame.
    size: (f32, f32),
    frame: Frame,
}

// SAFETY: DirectComposition's things belong to no thread, and are used by one at a time, whoever has the lock.
unsafe impl Send for Set {}

/// The one there is: one film plays at a time, and in one window.
fn set() -> Option<&'static Mutex<Set>> {
    static SET: OnceLock<Option<Mutex<Set>>> = OnceLock::new();
    SET.get_or_init(|| Set::new().ok().map(Mutex::new)).as_ref()
}

impl Set {
    fn new() -> windows::core::Result<Set> {
        // SAFETY: no pointers but those to what is made here, which count who holds them.
        unsafe {
            let device: IDCompositionDesktopDevice =
                DCompositionCreateDevice2(None::<&windows::core::IUnknown>)?;
            let (root, film) = (device.CreateVisual()?, device.CreateVisual()?);
            let (clip, scale) = (
                device.CreateRectangleClip()?,
                device.CreateScaleTransform()?,
            );
            root.SetClip(&clip)?;
            root.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
            Ok(Set {
                device,
                root,
                clip,
                film,
                scale,
                size: (1., 1.),
                frame: Frame::default(),
            })
        }
    }

    /// In place of the film there was, which is not to be seen under the next.
    fn renew(&mut self) -> windows::core::Result<IDCompositionVisual2> {
        // SAFETY: as above.
        unsafe {
            let film = self.device.CreateVisual()?;
            film.SetTransform(&self.scale)?;
            film.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
            self.root.RemoveAllVisuals()?;
            self.root
                .AddVisual(&film, true, None::<&IDCompositionVisual>)?;
            self.film = film.clone();
            Ok(film)
        }
    }

    /// The film is as large as fits, and in the middle.
    fn fit(&self) -> windows::core::Result<()> {
        let (wide, high) = (self.frame.wide as f32, self.frame.high as f32);
        let by = (wide / self.size.0).min(high / self.size.1);
        // SAFETY: as above.
        unsafe {
            self.scale.SetScaleX2(by)?;
            self.scale.SetScaleY2(by)?;
            self.film.SetOffsetX2((wide - self.size.0 * by) / 2.)?;
            self.film.SetOffsetY2((high - self.size.1 * by) / 2.)?;
            let (clip, round) = (&self.clip, self.frame.round);
            clip.SetLeft2(0.)?;
            clip.SetTop2(0.)?;
            clip.SetRight2(wide)?;
            clip.SetBottom2(high)?;
            clip.SetTopLeftRadiusX2(round)?;
            clip.SetTopLeftRadiusY2(round)?;
            clip.SetTopRightRadiusX2(round)?;
            clip.SetTopRightRadiusY2(round)?;
            clip.SetBottomLeftRadiusX2(round)?;
            clip.SetBottomLeftRadiusY2(round)?;
            clip.SetBottomRightRadiusX2(round)?;
            clip.SetBottomRightRadiusY2(round)?;
            self.device.Commit()
        }
    }
}

/// What the next film is drawn to, in place of the one before. None on a Windows that has no such thing.
pub fn visual() -> Option<IDCompositionVisual2> {
    lock(set()?).renew().ok()
}

/// The film is drawn this large, and what is drawn so far is to be seen.
pub fn drawn(wide: f32, high: f32) {
    let Some(set) = set().filter(|_| wide >= 1. && high >= 1.) else {
        return;
    };
    let mut set = lock(set);
    set.size = (wide, high);
    let _ = set.fit();
}

/// A window of its own in the one that has the cover. It goes with that, or when it is dropped.
pub struct Stage {
    window: HWND,
    _target: IDCompositionTarget,
    at: Option<Frame>,
}

impl Stage {
    /// In the window with this handle, which is this thread's. Nothing is to be seen until it has a place.
    pub fn within(window: isize) -> Option<Stage> {
        let window = HWND(window as _);
        let set = lock(set()?);
        let style = WS_EX_NOPARENTNOTIFY | WS_EX_NOREDIRECTIONBITMAP;
        // SAFETY: a class that Windows has, and no pointers that outlive the calls. Such a window lets the pointer through to
        // the one it is in.
        unsafe {
            let own = CreateWindowExW(
                style,
                w!("STATIC"),
                w!(""),
                WS_CHILD,
                0,
                0,
                1,
                1,
                Some(window),
                None,
                None,
                None,
            )
            .ok()?;
            let target = set.device.CreateTargetForHwnd(own, true);
            let target = target.and_then(|t| t.SetRoot(&set.root).map(|()| t));
            let Ok(target) = target.and_then(|t| set.device.Commit().map(|()| t)) else {
                let _ = DestroyWindow(own);
                return None;
            };
            Some(Stage {
                window: own,
                _target: target,
                at: None,
            })
        }
    }

    /// The film is to be seen there, or not at all.
    pub fn place(&mut self, at: Option<Frame>) {
        if self.at == at {
            return;
        }
        self.at = at;
        let Some(at) = at else {
            // SAFETY: the window is this thread's; one that is gone does nothing.
            let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            return;
        };
        if let Some(set) = set() {
            let mut set = lock(set);
            set.frame = at;
            let _ = set.fit();
        }
        let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOCOPYBITS;
        // SAFETY: as above.
        unsafe {
            let _ = SetWindowPos(self.window, None, at.left, at.top, at.wide, at.high, flags);
            let _ = ShowWindow(self.window, SW_SHOWNA);
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        // SAFETY: the window is this thread's. It may be gone with the one it was in.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}
