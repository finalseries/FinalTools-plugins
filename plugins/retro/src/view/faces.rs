//! The pictures of the games as the graphics card has them. They are read when they are first seen, made as large as they are
//! wanted, and let go when there are too many.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{RenderImage, Window};
use image::{Frame, RgbaImage};

use crate::kept::Face;
use crate::picture::Picture;

/// How many bytes of pictures are kept as they are on the disk, and how many that are ready to be painted beyond those that are seen.
const READ: usize = 160 << 20;
const READY: usize = 60;
/// How many are made ready for one picture of the window. The others are as they were until the next.
const AT_ONCE: usize = 10;

pub type Of = (Arc<str>, Face);

#[derive(Default)]
struct One {
    /// None while it is read, and for one that is not there.
    picture: Option<Arc<Picture>>,
    /// How much it is enlarged, by [`times`].
    ready: Option<(i32, Arc<RenderImage>)>,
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

pub fn ready(picture: &Picture, times: i32) -> Arc<RenderImage> {
    if times < 0 {
        return ready(&picture.halved(), times + 1);
    }
    let times = times.max(1) as usize;
    let (wide, high) = (picture.width * times, picture.height * times);
    let pixels = RgbaImage::from_raw(wide as u32, high as u32, picture.enlarged(times));
    // As many bytes as it needs, always.
    let pixels = pixels.unwrap_or_default();
    Arc::new(RenderImage::new(vec![Frame::new(pixels)]))
}

/// By how many times a picture is enlarged to be painted `high` points of the screen high: a little more than needed, for each
/// of its points to be as large as the next. Below 0 it is how often one is halved: the graphics card looks only at the points
/// next to where it paints, and of one that is much too large it would leave some out.
pub fn times(picture: &Picture, high: f32) -> i32 {
    let more = high / picture.height as f32;
    if picture.is_art() {
        more.log2().ceil().clamp(-4., 0.) as i32
    } else {
        more.ceil().clamp(1., 6.) as i32
    }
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
        let bytes = |one: &One| one.picture.as_ref().map_or(0, |p| p.points.len() * 4);
        if self.all.values().map(bytes).sum::<usize>() > READ {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_a_little_larger_than_it_is_painted() {
        let art = Picture::new(300, 440, |_, _| 0);
        let own = Picture::new(240, 160, |_, _| 0);
        for (high, of_art, of_own) in [(900., 0, 6), (440., 0, 3), (228., 0, 2), (220., -1, 2)] {
            assert_eq!((times(&art, high), times(&own, high)), (of_art, of_own));
        }
        assert_eq!(times(&art, 60.), -2);
        let size = |times| ready(&art, times).size(0).height.0;
        assert_eq!([0, -1, -2].map(size), [440, 220, 110]);
    }
}
