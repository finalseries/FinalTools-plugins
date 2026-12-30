//! The pictures as the window has them. They are read on another thread, and those not looked at any more are let go.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{Context, RenderImage, Window};
use image::Frame;

use super::super::book;
use super::{fan, Desk};

/// What it is read for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Look {
    /// In the library, and beside what it goes into.
    Tiny,
    /// On the canvas.
    Small,
    /// Over all of the window.
    Large,
    /// So blurred that one only sees that something is coming.
    Fog,
    /// One of three on the empty canvas, turned by so many degrees.
    Fan(i8),
}

impl Look {
    /// So many are held even if they are not in sight. One that is large is much, and only one is looked at.
    fn held(self) -> usize {
        match self {
            Look::Tiny => 240,
            Look::Small => 32,
            Look::Large => 0,
            Look::Fog | Look::Fan(_) => 8,
        }
    }

    fn read(self, path: &Path) -> Option<image::RgbaImage> {
        match self {
            Look::Tiny => book::pixels(path, 240),
            Look::Small => book::pixels(path, 768),
            Look::Large => book::pixels(path, 2560),
            Look::Fog => {
                // Without its edge, which would be a line around it.
                let all = image::imageops::blur(&book::pixels(path, 56)?, 5.);
                let (w, h) = all.dimensions();
                let (x, y) = (w / 12, h / 12);
                let inner = image::imageops::crop_imm(&all, x, y, w - 2 * x, h - 2 * y);
                Some(inner.to_image())
            }
            Look::Fan(turned) => Some(fan::card(&book::pixels(path, 320)?, f32::from(turned))),
        }
    }
}

type Which = (PathBuf, Look);

#[derive(Clone)]
pub(super) enum Shown {
    Reading,
    There(Arc<RenderImage>),
    /// It cannot be read.
    Bad,
}

#[derive(Default)]
pub(super) struct Pictures {
    all: HashMap<Which, (Shown, u64)>,
    /// Counts the frames.
    now: u64,
}

pub(super) fn image(pixels: image::RgbaImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new(vec![Frame::new(pixels)]))
}

impl Desk {
    /// A picture on the canvas.
    pub(super) fn own(&mut self, name: &str, look: Look, cx: &mut Context<Self>) -> Shown {
        let path = self.book().picture(name);
        self.picture(&path, look, cx)
    }

    pub(super) fn picture(&mut self, path: &Path, look: Look, cx: &mut Context<Self>) -> Shown {
        let which = (path.to_path_buf(), look);
        let now = self.pictures.now;
        if let Some((shown, seen)) = self.pictures.all.get_mut(&which) {
            *seen = now;
            return shown.clone();
        }
        let path = path.to_path_buf();
        let read = cx
            .background_executor()
            .spawn(async move { look.read(&path).map(image) });
        let new = (Shown::Reading, now);
        self.pictures.all.insert(which.clone(), new);
        cx.spawn(async move |desk, cx| {
            let shown = read.await.map_or(Shown::Bad, Shown::There);
            let _ = desk.update(cx, |d, cx| {
                // It may have been let go and read again meanwhile. One that was shown is not put aside for the same
                // one: the window would hold on to it.
                if let Some((place @ Shown::Reading, _)) = d.pictures.all.get_mut(&which) {
                    *place = shown;
                    cx.notify();
                }
            });
        })
        .detach();
        Shown::Reading
    }

    /// After all that is in sight was asked for.
    pub(super) fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.pictures.now;
        self.pictures.now += 1;
        let mut kinds: HashMap<Look, Vec<(u64, Which)>> = HashMap::new();
        for (which, (_, seen)) in &self.pictures.all {
            let of = kinds.entry(which.1).or_default();
            of.push((*seen, which.clone()));
        }
        for (look, mut of) in kinds {
            let over = of.len().saturating_sub(look.held());
            of.sort_by_key(|o| o.0);
            for (seen, which) in of.into_iter().take(over) {
                if seen == now {
                    continue;
                }
                if let Some((Shown::There(image), _)) = self.pictures.all.remove(&which) {
                    cx.drop_image(image, Some(window));
                }
            }
        }
    }

    /// A file is another one from now on, or gone.
    pub(super) fn read_again(&mut self, path: &Path) {
        // What is shown of it stays with the window until that has let go of it by itself.
        let bad = |s: &Shown| matches!(s, Shown::Bad);
        self.pictures
            .all
            .retain(|w, (shown, _)| w.0 != path || !bad(shown));
    }
}
