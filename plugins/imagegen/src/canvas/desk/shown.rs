//! The pictures as the window has them. They are read on another thread, and those not looked at any more are let go.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{Context, RenderImage, Window};
use image::Frame;

use super::super::book;
use super::Desk;

/// The longest side of one beside what it goes into, of one in a box, and of one that is shown large.
pub(super) const TINY: u32 = 96;
pub(super) const SMALL: u32 = 768;
pub(super) const LARGE: u32 = 2560;
/// So many are held even if they are not in sight.
const HELD: usize = 32;

/// Its name among the copies, and its longest side.
type Which = (String, u32);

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

impl Desk {
    pub(super) fn picture(&mut self, name: &str, side: u32, cx: &mut Context<Self>) -> Shown {
        let which = (name.to_string(), side);
        let now = self.pictures.now;
        if let Some((shown, seen)) = self.pictures.all.get_mut(&which) {
            *seen = now;
            return shown.clone();
        }
        let path = self.book().picture(name);
        let read = cx.background_executor().spawn(async move {
            let pixels = book::pixels(&path, side)?;
            Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
        });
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
        let mut old: Vec<(Which, u64)> = Vec::new();
        for (which, (_, seen)) in &self.pictures.all {
            // One that is large is much, and only one is looked at.
            if *seen < now && (which.1 == LARGE || self.pictures.all.len() > HELD) {
                old.push((which.clone(), *seen));
            }
        }
        old.sort_by_key(|o| o.1);
        let over = self.pictures.all.len().saturating_sub(HELD);
        for (n, (which, _)) in old.into_iter().enumerate() {
            if which.1 != LARGE && n >= over {
                continue;
            }
            if let Some((Shown::There(image), _)) = self.pictures.all.remove(&which) {
                cx.drop_image(image, Some(window));
            }
        }
    }
}
