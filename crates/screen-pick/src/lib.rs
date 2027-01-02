//! Point at a control of any program, or drag around a part of the screen.
//!
//! Where a control is, a program tells through UI Automation, as it tells a screen reader. A game or a canvas tells nothing of
//! what is in it: there is its window, and what the person drags around.
//!
//! The screen is photographed first, and the picture is what the person points at: nothing moves away under the pointer, and no
//! press reaches a program. No hook is needed for that. It is shown by a window that never becomes the active one, so that the
//! program in front goes on looking as it does.
//!
//! [`tree`] is the order in which a program is asked and what of it is remembered, [`uia`] the asking, [`photo`] the picture
//! and what is cut out of it, and [`over`] the window.

#![cfg(windows)]
#![deny(unsafe_code)]

mod kinds;
#[allow(unsafe_code)]
pub mod over;
#[allow(unsafe_code)]
pub mod photo;
pub mod tree;
#[allow(unsafe_code)]
pub mod uia;

pub use kinds::kind;
pub use over::pick;
use tree::Rect;
pub use uia::uncover;

/// A control, as the program it is of tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Control {
    /// UI Automation's number: [`kind`] has the word for it.
    pub kind: i32,
    pub name: String,
}

/// What the person chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    /// The picture: what was dragged around and no more, or a control with a frame around it and some of its window beside it.
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// The same, as large as it is ever shown to the person.
    pub small: Vec<u8>,
    /// None for what was dragged around.
    pub control: Option<Control>,
    /// The file of the program, such as `chrome.exe`, and what its window is called.
    pub program: String,
    pub title: String,
    /// What is written there, as far as the program says it. Nothing of a box for a password.
    pub texts: Vec<String>,
}

/// What is cut out around a control: all of it with a little beside it, and so much at least that it can be seen what it
/// belongs to. Nothing of another window.
fn around(control: &Rect, window: &Rect, scale: f32) -> Rect {
    let units = |n: f32| (n * scale).round() as i32;
    let side = |from: i32, to: i32, least: i32, first: i32, last: i32| {
        let more = units(24.0).max((least - (to - from)) / 2);
        let (mut from, mut to) = (from - more, to + more);
        // At the edge of the window there is more at the other side.
        if from < first {
            (from, to) = (first, to + first - from);
        }
        if to > last {
            (from, to) = ((from + last - to).max(first), last);
        }
        (from, to)
    };
    let (left, right) = side(
        control.left,
        control.right,
        units(560.0),
        window.left,
        window.right,
    );
    let (top, bottom) = side(
        control.top,
        control.bottom,
        units(360.0),
        window.top,
        window.bottom,
    );
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_small_control_comes_with_what_is_beside_it() {
        let window = rect(-100, 0, 1900, 1000);
        let cut = around(&rect(900, 500, 1000, 540), &window, 1.0);
        assert_eq!(cut, rect(670, 340, 1230, 700));
        // In a corner it is as much, and nothing of another window.
        let cut = around(&rect(-90, 10, 10, 50), &window, 1.0);
        assert_eq!(cut, rect(-100, 0, 460, 360));
        let cut = around(&rect(1800, 950, 1890, 990), &window, 1.0);
        assert_eq!(cut, rect(1340, 640, 1900, 1000));
    }

    #[test]
    fn a_large_one_has_an_edge_and_a_window_is_all_there_is() {
        let window = rect(0, 0, 1900, 1000);
        let cut = around(&rect(100, 100, 900, 800), &window, 1.5);
        assert_eq!(cut, rect(64, 64, 936, 836));
        assert_eq!(around(&window, &window, 1.5), window);
        let small = rect(10, 10, 210, 110);
        assert_eq!(around(&small, &small, 2.0), small);
    }
}
