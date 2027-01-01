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

/// What was made of one icon, and who said that it is that.
struct Face {
    from: Arc<About>,
    made: Option<Arc<RenderImage>>,
}

/// Of each place the icons of what was there, the last one at the end: a program may be replaced by another as long as the
/// old one runs.
type Made = HashMap<Arc<[u16]>, Vec<Face>>;

#[derive(Default)]
pub struct Faces(RefCell<Made>);

fn icon_of(about: &About) -> Option<&Option<Icon>> {
    match about {
        About::Said(claims) => claims.icon.as_ref().value(),
        _ => None,
    }
}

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
        let mut all = self.0.borrow_mut();
        let about = about.as_ref().value();
        let Some((about, icon)) = about.and_then(|about| Some((about, icon_of(about)?))) else {
            // As long as it is not known of this one, as it was of the last.
            return all.get(program)?.last()?.made.clone();
        };
        let faces = all.entry(program.clone()).or_default();
        // Each process says it for itself, mostly the same.
        let is_it = |f: &Face| Arc::ptr_eq(&f.from, about) || icon_of(&f.from) == Some(icon);
        if let Some(n) = faces.iter().position(is_it) {
            // The last that was known is at the end, also when that one was there before.
            faces[n..].rotate_left(1);
            return faces.last()?.made.clone();
        }
        let made = icon.as_ref().and_then(drawn);
        faces.push(Face {
            from: about.clone(),
            made: made.clone(),
        });
        made
    }

    /// What is on the card for them goes with them.
    pub fn make_room(&self, cx: &mut App) {
        if self.0.borrow().values().map(Vec::len).sum::<usize>() < MOST {
            return;
        }
        for face in self.0.take().into_values().flatten() {
            let Some(made) = face.made else { continue };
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
    fn a_program_in_the_place_of_another_has_its_own_icon() {
        let faces = Faces::default();
        let place: Arc<[u16]> = Arc::from([1, 2]);
        let of = |shade: Option<u8>| {
            let icon = shade.map(|shade| Icon {
                side: 1,
                kind: Kind::Points(vec![shade; 4]),
            });
            let none = || Shown::Unavailable(crate::source::Lack::NotProvided);
            Shown::Value(Arc::new(About::Said(crate::metrics::program::Claims {
                description: none(),
                company: none(),
                version: none(),
                icon: Shown::Value(icon),
            })))
        };
        assert!(faces.of(&place, &Shown::Reading).is_none());
        assert!(faces.of(&place, &of(None)).is_none());
        let first = faces.of(&place, &of(Some(1))).unwrap();
        // Another process of the same, and one of which nothing is known yet.
        let same = faces.of(&place, &of(Some(1))).unwrap();
        assert!(Arc::ptr_eq(&first, &same));
        let unknown = faces.of(&place, &Shown::Reading).unwrap();
        assert!(Arc::ptr_eq(&first, &unknown));
        let second = faces.of(&place, &of(Some(2))).unwrap();
        assert!(!Arc::ptr_eq(&first, &second));
        let unknown = faces.of(&place, &Shown::Reading).unwrap();
        assert!(Arc::ptr_eq(&second, &unknown));
        // The one before is back.
        let back = faces.of(&place, &of(Some(1))).unwrap();
        assert!(Arc::ptr_eq(&first, &back));
        let unknown = faces.of(&place, &Shown::Reading).unwrap();
        assert!(Arc::ptr_eq(&first, &unknown));
    }

    #[test]
    fn what_is_no_picture_is_none() {
        let of = |side, kind| drawn(&Icon { side, kind });
        assert!(of(2, Kind::Points(vec![9; 16])).is_some());
        assert!(of(2, Kind::Points(vec![9; 15])).is_none());
        assert!(of(2, Kind::Png(b"nothing".to_vec())).is_none());
    }
}
