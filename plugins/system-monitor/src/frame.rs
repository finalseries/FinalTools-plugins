//! Where the window was, and the page it showed (SM-REQ-204). This is no setting: what cannot be read is as if it were
//! not there, and nothing is said about it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::disk::{Content, Folder};

pub const FILE: &str = "window.json";

/// A rectangle, in the pixels of the screen or in those of 100 %.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    /// The upper left corner in pixels of the screen, and the size in those of 100 %: a screen may have another scale by then.
    pub area: Area,
    pub maximized: bool,
    pub page: String,
    /// How wide the person has made the columns of the processes, in lengths of the text (SM-REQ-407).
    #[serde(default)]
    pub columns: BTreeMap<String, f32>,
}

/// A screen: where it is without the task bar, in its pixels, and its scale.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub work: Area,
    pub scale: f32,
    /// What Windows draws of a window above and below the place it is asked for, in pixels: an [`Area`] is without the
    /// title bar.
    pub above: f32,
    pub below: f32,
    pub is_first: bool,
}

impl Screen {
    /// The nearest to `area` that has all of the window on it, in pixels of 100 %.
    fn fit(&self, area: Area, least: (f32, f32)) -> Area {
        let fit = |start: f32, length: f32, from: f32, room: f32, least: f32| {
            let (start, from, room) = (start / self.scale, from / self.scale, room / self.scale);
            let length = length.max(least).min(room);
            // The room that is left first: `from + room` may be rounded to less than `from + length`.
            (start.clamp(from, from + (room - length)), length)
        };
        let work = self.work;
        let (top, room) = (
            work.y + self.above,
            (work.height - self.above - self.below).max(0.),
        );
        let (x, width) = fit(area.x, area.width, work.x, work.width, least.0);
        let (y, height) = fit(area.y, area.height, top, room, least.1);
        Area {
            x,
            y,
            width,
            height,
        }
    }
}

impl Frame {
    pub fn read(folder: &Folder) -> Option<Frame> {
        match folder.read(FILE, 10_000).ok()? {
            Content::Bytes(bytes) => serde_json::from_slice(&bytes).ok(),
            Content::TooBig => None,
        }
    }

    pub fn write(&self, folder: &Folder) -> std::io::Result<()> {
        folder.write_lightly(FILE, &serde_json::to_vec(self).expect("numbers and a name"))
    }
}

/// The place for a window that was at `area`: on which of the `screens`, and where on it in pixels of 100 %. All of it
/// can be seen (SM-EDGE-113). None when none of them has the middle of its title bar.
pub fn place(area: Area, least: (f32, f32), screens: &[Screen]) -> Option<(usize, Area)> {
    let sound = |v: f32| v.is_finite() && v.abs() < 1e6;
    if ![area.x, area.y, area.width, area.height]
        .into_iter()
        .all(sound)
    {
        return None;
    }
    let holds = |s: &Screen| {
        let (x, y) = (area.x + area.width * s.scale / 2., area.y + 10. * s.scale);
        let w = s.work;
        (w.x..w.x + w.width).contains(&x) && (w.y..w.y + w.height).contains(&y)
    };
    let at = screens.iter().position(holds)?;
    Some((at, screens[at].fit(area, least)))
}

/// The place for a window of that size when there is none from before: in the middle of the first screen, and all of it
/// can be seen there too.
pub fn middle(usual: (f32, f32), least: (f32, f32), screens: &[Screen]) -> Option<(usize, Area)> {
    let at = screens.iter().position(|s| s.is_first)?;
    let s = &screens[at];
    let height = usual.1 * s.scale + s.above + s.below;
    let area = Area {
        x: s.work.x + (s.work.width - usual.0 * s.scale) / 2.,
        y: s.work.y + (s.work.height - height) / 2. + s.above,
        width: usual.0,
        height: usual.1,
    };
    Some((at, s.fit(area, least)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::tests::Temp;

    const LEAST: (f32, f32) = (800., 560.);

    fn area(x: f32, y: f32, width: f32, height: f32) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    fn screen(x: f32, width: f32, height: f32, scale: f32) -> Screen {
        Screen {
            work: area(x, 0., width, height),
            scale,
            above: 0.,
            below: 0.,
            is_first: x == 0.,
        }
    }

    /// With the title bar and the lower edge that Windows draws at 100 %.
    fn framed(screen: Screen) -> Screen {
        Screen {
            above: 19. * screen.scale,
            below: 13. * screen.scale,
            ..screen
        }
    }

    #[test]
    fn it_is_where_it_was_and_wholly_on_a_screen() {
        let two = [
            screen(0., 2560., 1380., 1.5),
            screen(2560., 1920., 1040., 1.),
        ];
        let same = place(area(300., 150., 1000., 700.), LEAST, &two);
        assert_eq!(same, Some((0, area(200., 100., 1000., 700.))));
        let second = place(area(2600., 40., 1000., 700.), LEAST, &two);
        assert_eq!(second, Some((1, area(2600., 40., 1000., 700.))));
        // Half beyond the right end of it.
        let beyond = place(area(3900., 600., 1000., 700.), LEAST, &two);
        assert_eq!(beyond, Some((1, area(3480., 340., 1000., 700.))));
        // It was made larger than the screen is now.
        let large = place(area(0., 0., 3000., 2000.), LEAST, &two[..1]);
        assert_eq!(large, Some((0, area(0., 0., 2560. / 1.5, 1380. / 1.5))));
        // And on a second one, where the lengths of 150 % and 175 % are not whole.
        for scale in [1.25, 1.5, 1.75, 2.25] {
            let right = [screen(1920., 2560., 1380., scale)];
            let large = place(area(1920., 0., 2570. / scale, 2000.), LEAST, &right);
            let whole = area(1920. / scale, 0., 2560. / scale, 1380. / scale);
            assert_eq!(large, Some((0, whole)));
        }
    }

    #[test]
    fn its_title_bar_is_on_the_screen_too() {
        for scale in [1., 1.5, 2.] {
            let one = [framed(screen(0., 1280. * scale, 752. * scale, scale))];
            // From a larger screen, and one that was moved half beyond the upper end.
            let large = place(area(145. * scale, 110. * scale, 1285., 938.), LEAST, &one);
            assert_eq!(large, Some((0, area(0., 19., 1280., 720.))));
            let high = place(area(100. * scale, 2., 900., 600.), LEAST, &one);
            assert_eq!(high, Some((0, area(100., 19., 900., 600.))));
            let low = place(area(100. * scale, 700. * scale, 900., 600.), LEAST, &one);
            assert_eq!(low, Some((0, area(100., 139., 900., 600.))));
        }
    }

    #[test]
    fn the_first_time_it_is_in_the_middle_of_the_first_screen() {
        let usual = (1040., 720.);
        let two = [
            framed(screen(2560., 1920., 1040., 1.)),
            framed(screen(0., 2560., 1392., 1.)),
        ];
        let there = middle(usual, LEAST, &two);
        assert_eq!(there, Some((1, area(760., 339., 1040., 720.))));
        // Many a laptop: 1920 × 1080 at 150 %.
        let small = [framed(screen(0., 1920., 1020., 1.5))];
        let there = middle(usual, LEAST, &small);
        assert_eq!(there, Some((0, area(120., 19., 1040., 648.))));
        assert_eq!(middle(usual, LEAST, &two[..1]), None);
        assert_eq!(middle(usual, LEAST, &[]), None);
    }

    #[test]
    fn a_screen_that_is_gone_leaves_no_place() {
        let one = [screen(0., 2560., 1380., 1.5)];
        assert_eq!(place(area(2600., 40., 1000., 700.), LEAST, &one), None);
        assert_eq!(place(area(f32::NAN, 0., 1., 1.), LEAST, &one), None);
        assert_eq!(place(area(0., 0., 1000., 700.), LEAST, &[]), None);
    }

    #[test]
    fn what_cannot_be_read_is_not_there() {
        let temp = Temp::new();
        let folder = Folder::new(&temp.0);
        assert_eq!(Frame::read(&folder), None);
        let frame = Frame {
            area: area(1., 2., 3., 4.),
            maximized: true,
            page: "about".into(),
            columns: [("name".to_owned(), 20.5)].into(),
        };
        frame.write(&folder).unwrap();
        assert_eq!(Frame::read(&folder), Some(frame));
        // One of a version that had no columns.
        let old = r#"{"area":{"x":1,"y":2,"width":3,"height":4},"maximized":true,"page":"about"}"#;
        std::fs::write(temp.0.join(FILE), old).unwrap();
        assert!(Frame::read(&folder).unwrap().columns.is_empty());
        for bad in ["", "{}", "\0\0"] {
            std::fs::write(temp.0.join(FILE), bad).unwrap();
            assert_eq!(Frame::read(&folder), None);
        }
    }
}
