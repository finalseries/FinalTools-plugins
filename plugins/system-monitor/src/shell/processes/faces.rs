//! The icons of the programs, as they are in their files. Each is made once and used for all of its processes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{div, img, rems, AnyElement, App, ObjectFit, RenderImage};
use image::{Frame, ImageFormat, RgbaImage};

use super::super::icons::{self, icon};
use super::super::Shell;
use crate::metrics::details::About;
use crate::metrics::program::{Icon, Kind};
use crate::processes::Entry;
use crate::source::Shown;
use crate::theme::{color, Palette};

/// So many are kept. More programs than this do not run at the same time.
const MOST: usize = 512;

/// A program by its place, and what its file says of itself.
type Of<'a> = (&'a Arc<[u16]>, &'a Shown<Arc<About>>);

type Made = HashMap<Arc<[u16]>, Option<Arc<RenderImage>>>;

#[derive(Default)]
pub struct Faces(RefCell<Made>);

/// The window wants blue first, and points have it so. None if it is no picture after all.
fn drawn(of: &Icon) -> Option<Arc<RenderImage>> {
    let pixels = match &of.kind {
        Kind::Points(points) => RgbaImage::from_raw(of.side, of.side, points.clone())?,
        Kind::Png(bytes) => {
            let read = image::load_from_memory_with_format(bytes, ImageFormat::Png);
            let mut pixels = read.ok()?.into_rgba8();
            pixels.pixels_mut().for_each(|p| p.0.swap(0, 2));
            pixels
        }
    };
    Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}

impl Faces {
    fn of(&self, program: &Arc<[u16]>, about: &Shown<Arc<About>>) -> Option<Arc<RenderImage>> {
        if let Some(made) = self.0.borrow().get(program) {
            return made.clone();
        }
        let Shown::Value(about) = about else {
            return None;
        };
        let About::Said(claims) = &**about else {
            return None;
        };
        let Shown::Value(icon) = &claims.icon else {
            return None;
        };
        let made = icon.as_ref().and_then(drawn);
        self.0.borrow_mut().insert(program.clone(), made.clone());
        made
    }

    /// What is on the card for them goes with them.
    pub fn make_room(&self, cx: &mut App) {
        if self.0.borrow().len() < MOST {
            return;
        }
        for made in self.0.take().into_values().flatten() {
            cx.drop_image(made, None);
        }
    }
}

impl Shell {
    /// `size` is in lengths of the text.
    pub(in super::super) fn face(&self, of: &Entry, size: f32, colors: Palette) -> AnyElement {
        let of = of.program().map(|program| (program, &of.about));
        self.face_of(of, size, colors)
    }

    /// That of the program at this place, which said this of itself.
    pub(in super::super) fn face_of(
        &self,
        of: Option<Of<'_>>,
        size: f32,
        colors: Palette,
    ) -> AnyElement {
        let place = div().flex_none().size(rems(size));
        let made = of.and_then(|(program, about)| self.processes.faces.of(program, about));
        match made {
            Some(image) => {
                let image = img(image).size_full().object_fit(ObjectFit::Contain);
                place.child(image).into_any_element()
            }
            None => place
                .rounded(rems(size * 0.24))
                .flex()
                .items_center()
                .justify_center()
                .bg(color(colors.fill))
                .child(icon(icons::program, size * 0.62, color(colors.faint)))
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_no_picture_is_none() {
        let of = |side, kind| drawn(&Icon { side, kind });
        assert!(of(2, Kind::Points(vec![9; 16])).is_some());
        assert!(of(2, Kind::Points(vec![9; 15])).is_none());
        assert!(of(2, Kind::Png(b"nothing".to_vec())).is_none());
    }
}
