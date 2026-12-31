//! The pictures of the games as the graphics card has them. They are read when they are first seen, made as large as they are
//! wanted, and let go when there are too many.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{RenderImage, Window};
use image::{Frame, RgbaImage};

use crate::kept::Face;
use crate::picture::Picture;

/// How many pictures are kept as they are on the disk, and how many that are ready to be painted beyond those that are seen.
const READ: usize = 800;
const READY: usize = 60;
/// How many are made ready for one picture of the window. The others are as they were until the next.
const AT_ONCE: usize = 10;

pub type Of = (Arc<str>, Face);

#[derive(Default)]
struct One {
    /// None while it is read, and for one that is not there.
    picture: Option<Arc<Picture>>,
    /// By how many times it is enlarged.
    ready: Option<(usize, Arc<RenderImage>)>,
    /// When it was seen last.
    seen: u64,
}

#[derive(Default)]
pub struct Faces {
    all: HashMap<Of, One>,
    /// Those that are to be read.
    wanted: Vec<Of>,
    turn: u64,
    made: usize,
    /// Some were not made ready.
    more: bool,
    /// What another picture took the place of.
    old: Vec<Arc<RenderImage>>,
}

pub fn ready(picture: &Picture, times: usize) -> Arc<RenderImage> {
    let (wide, high) = (picture.width * times, picture.height * times);
    let pixels = RgbaImage::from_raw(wide as u32, high as u32, picture.enlarged(times));
    // As many bytes as it needs, always.
    let pixels = pixels.unwrap_or_default();
    Arc::new(RenderImage::new(vec![Frame::new(pixels)]))
}

/// By how many times a picture is enlarged to be painted `high` points of the screen high: a little more than needed, for each
/// of its points to be as large as the next.
pub fn times(picture: &Picture, high: f32) -> usize {
    (high / picture.height as f32).ceil().clamp(1., 6.) as usize
}

impl Faces {
    /// Before anything is painted.
    pub fn begin(&mut self) {
        self.turn += 1;
        (self.made, self.more) = (0, false);
    }

    /// The picture, ready to be `high` points of the screen high.
    pub fn get(&mut self, of: &Of, high: f32, window: &mut Window) -> Option<Arc<RenderImage>> {
        let Some(one) = self.all.get_mut(of) else {
            self.want(of);
            return None;
        };
        one.seen = self.turn;
        let picture = one.picture.as_ref()?;
        let times = times(picture, high);
        if let Some((has, image)) = &one.ready {
            if *has == times || self.made >= AT_ONCE {
                self.more |= *has != times;
                return Some(image.clone());
            }
        }
        if self.made >= AT_ONCE {
            self.more = true;
            return None;
        }
        self.made += 1;
        let image = ready(picture, times);
        if let Some((_, old)) = one.ready.replace((times, image.clone())) {
            let _ = window.drop_image(old);
        }
        Some(image)
    }

    pub fn picture(&mut self, of: &Of) -> Option<Arc<Picture>> {
        match self.all.get(of) {
            Some(one) => one.picture.clone(),
            None => {
                self.want(of);
                None
            }
        }
    }

    fn want(&mut self, of: &Of) {
        let seen = self.turn;
        let one = One {
            seen,
            ..One::default()
        };
        self.all.insert(of.clone(), one);
        self.wanted.push(of.clone());
    }

    /// After all is painted: lets go of what was not seen for long. Whether there is more to be made ready.
    pub fn end(&mut self, window: &mut Window) -> bool {
        for image in self.old.drain(..) {
            let _ = window.drop_image(image);
        }
        let turn = self.turn;
        let idle = |one: &One| one.ready.is_some() && one.seen != turn;
        let mut old: Vec<u64> = self
            .all
            .values()
            .filter(|o| idle(o))
            .map(|o| o.seen)
            .collect();
        if old.len() > READY {
            old.sort_unstable();
            let until = old[old.len() - READY];
            for one in self.all.values_mut().filter(|o| idle(o)) {
                if one.seen < until {
                    if let Some((_, image)) = one.ready.take() {
                        let _ = window.drop_image(image);
                    }
                }
            }
        }
        if self.all.len() > READ {
            self.all
                .retain(|_, one| one.ready.is_some() || one.seen + 600 > turn);
        }
        std::mem::take(&mut self.more)
    }

    /// Whether some were not made ready and nobody was told.
    #[cfg(test)]
    pub fn owes(&self) -> bool {
        self.more
    }

    #[cfg(test)]
    pub fn is_ready(&self, of: &Of) -> bool {
        self.all.get(of).is_some_and(|one| one.ready.is_some())
    }

    /// The picture is not there any more.
    pub fn forget(&mut self, of: &Of) {
        let one = self.all.remove(of);
        self.old
            .extend(one.and_then(|o| o.ready).map(|(_, image)| image));
    }

    /// What is to be read now.
    pub fn wanted(&mut self) -> Vec<Of> {
        std::mem::take(&mut self.wanted)
    }

    /// The picture as it is from now on.
    pub fn put(&mut self, of: Of, picture: Option<Arc<Picture>>) {
        let one = self.all.entry(of).or_default();
        one.picture = picture;
        self.old.extend(one.ready.take().map(|(_, image)| image));
    }
}
