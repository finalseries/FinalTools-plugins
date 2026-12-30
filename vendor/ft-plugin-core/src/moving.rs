//! A picture that moves, of the plug-in's own (`docs/08-plugins/native.md`, section 3): its frames side by side in one PNG,
//! with how many there are and how many go by in a second. The host plays them, over and over, and nothing in them is run.
//! It draws them no larger than their place, stops while nobody sees them, and shows the first one alone where the system does
//! not animate what is inside windows.

use serde::{Deserialize, Serialize};

/// The most frames of one, and the fewest: one alone is a picture.
pub const MAX_FRAMES: u8 = 60;
pub const MIN_FRAMES: u8 = 2;
/// The most of them in a second.
pub const MAX_FPS: u8 = 30;
/// The most pixels of a frame on either side, and of all frames together. One over it is not drawn.
pub const MAX_FRAME_SIDE: u32 = 256;
pub const MAX_FRAME_PIXELS: u32 = 2 << 20;
/// Bytes of one that goes around a gauge.
pub const MAX_MOVING: usize = 512 << 10;

/// How the picture is cut and how fast it goes. The frames are of one width: the picture's, divided by `count`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Frames {
    pub count: u8,
    pub fps: u8,
}

impl Frames {
    pub fn fits(self) -> bool {
        (MIN_FRAMES..=MAX_FRAMES).contains(&self.count) && (1..=MAX_FPS).contains(&self.fps)
    }

    /// The width and height of a frame of a picture this large, where it can be cut so and is within the limits.
    pub fn cut(self, (width, height): (u32, u32)) -> Option<(u32, u32)> {
        let count = u32::from(self.count);
        let side = |n: u32| (1..=MAX_FRAME_SIDE).contains(&n);
        let ok = self.fits() && width.is_multiple_of(count) && side(width / count) && side(height) && u64::from(width) * u64::from(height) <= u64::from(MAX_FRAME_PIXELS);
        ok.then(|| (width / count, height))
    }
}

/// One among the pictures that a layout or a page came with, by its number, and another for the dark theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moving {
    pub index: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<usize>,
    pub frames: Frames,
}

impl Moving {
    pub(crate) fn fits(&self, pictures: usize) -> bool {
        self.frames.fits() && self.pictures().all(|i| i < pictures)
    }

    /// The numbers of its pictures.
    pub fn pictures(&self) -> impl Iterator<Item = usize> {
        std::iter::once(self.index).chain(self.dark)
    }
}

/// One around a gauge: how many bytes of the payload it is, after the gauge's icon, and then the one for the dark theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Around {
    pub light: u32,
    /// 0 where the same is for both.
    #[serde(default, skip_serializing_if = "is_none")]
    pub dark: u32,
    pub frames: Frames,
}

fn is_none(n: &u32) -> bool {
    *n == 0
}

impl Around {
    pub(crate) fn fits(&self) -> bool {
        self.frames.fits() && (1..=MAX_MOVING).contains(&(self.light as usize)) && self.dark as usize <= MAX_MOVING
    }

    pub(crate) fn bytes(&self) -> usize {
        self.light as usize + self.dark as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_cut_where_its_frames_are_whole_and_small_enough() {
        let frames = |count, fps| Frames { count, fps };
        assert_eq!(frames(24, 12).cut((24 * 96, 96)), Some((96, 96)));
        assert_eq!(frames(2, 1).cut((512, 256)), Some((256, 256)));
        for (f, size) in [
            (frames(24, 12), (24 * 96 + 1, 96)),
            (frames(24, 12), (0, 96)),
            (frames(24, 12), (24, 0)),
            (frames(2, 12), (514, 96)),
            (frames(2, 12), (512, 257)),
            (frames(60, 12), (60 * 256, 256)),
            (frames(1, 12), (96, 96)),
            (frames(61, 12), (61, 1)),
            (frames(2, 0), (2, 1)),
            (frames(2, 31), (2, 1)),
        ] {
            assert_eq!(f.cut(size), None, "{f:?} {size:?}");
        }
    }
}
