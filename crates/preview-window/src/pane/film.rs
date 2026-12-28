//! The picture of what plays, over the content: a surface that the process that plays draws on, and that Windows puts there.
//! Nothing of it comes through this process.

use std::os::windows::io::AsRawHandle;

use safe_read::Play;
use windows::Win32::Graphics::DirectComposition::*;
use windows_numerics::Matrix3x2;

use super::*;

pub(super) struct Film {
    play: Play,
    size: Size,
    at: Cell<Rect>,
    device: IDCompositionDevice,
    target: IDCompositionTarget,
    visual: IDCompositionVisual,
}

impl Film {
    fn new(window: HWND, play: Play) -> Option<Film> {
        let (w, h) = play.media().size?;
        let picture = HANDLE(play.picture()?.as_raw_handle());
        // SAFETY: the window is this thread's, and the surface is open as long as what plays is there.
        let made = unsafe {
            (|| -> windows::core::Result<_> {
                let device: IDCompositionDevice = DCompositionCreateDevice(None)?;
                let target = device.CreateTargetForHwnd(window, true)?;
                let visual = device.CreateVisual()?;
                visual.SetContent(&device.CreateSurfaceFromHandle(picture)?)?;
                visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
                target.SetRoot(&visual)?;
                Ok((device, target, visual))
            })()
        };
        let (device, target, visual) = made.ok()?;
        Some(Film {
            play,
            size: Size {
                w: w as i32,
                h: h as i32,
            },
            at: Cell::default(),
            device,
            target,
            visual,
        })
    }

    /// As large as there is room for all of it, in the middle. An error means that there has to be another one.
    fn put(&self, room: Rect) -> windows::core::Result<()> {
        let size = place::filled(self.size, room.size());
        let at = Rect {
            x: room.x + (room.w - size.w) / 2,
            y: room.y + (room.h - size.h) / 2,
            w: size.w,
            h: size.h,
        };
        if self.at.replace(at) == at {
            return Ok(());
        }
        let how = Matrix3x2 {
            m11: at.w as f32 / self.size.w as f32,
            m12: 0.0,
            m21: 0.0,
            m22: at.h as f32 / self.size.h as f32,
            m31: at.x as f32,
            m32: at.y as f32,
        };
        // SAFETY: what it is moved by outlives the call.
        unsafe {
            self.visual.SetTransform2(&how)?;
            self.device.Commit()
        }
    }
}

impl Drop for Film {
    /// Windows shows what it was told last until it is told something else.
    fn drop(&mut self) {
        // SAFETY: all of it is there still.
        unsafe {
            let _ = self.visual.SetContent(None);
            let _ = self.target.SetRoot(None);
            let _ = self.device.Commit();
        }
    }
}

impl Pane {
    /// Has the picture of what the content plays be there, if it has one, and no other.
    pub(super) fn renew_film(&self) {
        let play = self.with_body(|body| body.film().cloned()).flatten();
        let mut film = self.film.borrow_mut();
        if film.as_ref().map(|film| &film.play) != play.as_ref() {
            // The one before is let go of first.
            film.take();
            *film = play.and_then(|play| Film::new(self.content.get(), play));
        }
        let Some(now) = film.as_ref() else {
            return;
        };
        let mut inside = RECT::default();
        // SAFETY: only asks.
        let focused = unsafe {
            let _ = GetClientRect(self.content.get(), &mut inside);
            self.keyboard.get() && GetFocus() == self.content.get()
        };
        // It would be over the mark that the content has the focus.
        let edge = if focused { units(2, self.dpi.get()) } else { 0 };
        let room = Rect {
            x: edge,
            y: edge,
            w: inside.right - 2 * edge,
            h: inside.bottom - 2 * edge,
        };
        if room.w > 0 && room.h > 0 && now.put(room).is_err() {
            // The next time it is drawn there is another one.
            film.take();
        }
    }
}
