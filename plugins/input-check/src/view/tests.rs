//! A person at a window that is not on the screen.

use std::cell::{Cell, RefCell};
use std::time::Instant;

use gpui::{point, px, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};

use super::*;
use crate::state::{button, Pad, Report, When};

/// What the window did to the world.
#[derive(Clone, Default)]
struct World {
    front: Rc<Cell<Option<bool>>>,
    shaken: Rc<RefCell<Vec<(u32, usize)>>>,
}

struct Desk<'a> {
    book: Book,
    view: Entity<View>,
    world: World,
    cx: &'a mut VisualTestContext,
}

fn when() -> When {
    When {
        at: Instant::now(),
        tick: 0,
    }
}

impl Desk<'_> {
    fn new(cx: &mut TestAppContext) -> Desk<'_> {
        let (book, world) = (Book::default(), World::default());
        let (front, shaken) = (world.front.clone(), world.shaken.clone());
        let tools = Tools {
            front: Rc::new(move |_, on| front.set(Some(on))),
            shake: Rc::new(move |slot, side| shaken.borrow_mut().push((slot, side))),
        };
        let own = book.clone();
        let (view, cx) = cx.add_window_view(|window, cx| View::new(own, tools, None, window, cx));
        cx.simulate_resize(gpui::size(px(940.), px(620.)));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        Desk {
            book,
            view,
            world,
            cx,
        }
    }

    fn write(&mut self, write: impl FnOnce(&mut State) -> bool) {
        self.book.write(write);
        self.wait(20);
    }

    fn wait(&mut self, ms: u64) {
        self.cx.run_until_parked();
        self.cx.executor().advance_clock(Duration::from_millis(ms));
        self.cx.run_until_parked();
    }

    fn click(&mut self, x: f32, y: f32) {
        let at = point(px(x), px(y));
        self.cx
            .simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        self.cx
            .simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        self.cx.run_until_parked();
    }

    fn device(&mut self) -> Option<Device> {
        self.view.update(self.cx, |v, _| v.device)
    }

    fn title(&mut self) -> String {
        self.view.update(self.cx, |v, _| v.headline().title)
    }

    fn list(&mut self) -> bool {
        self.view.update(self.cx, |v, _| v.list)
    }
}

/// In a window of 940 to 620.
const COPY: (f32, f32) = (870., 580.);
const LIST: (f32, f32) = (793., 580.);
const AGAIN: (f32, f32) = (714., 580.);
const PAD_TAB: (f32, f32) = (562., 26.);
const DESK: (f32, f32) = (470., 190.);

#[gpui::test]
fn what_is_touched_is_shown(cx: &mut TestAppContext) {
    let mut desk = Desk::new(cx);
    assert_eq!(desk.device(), None);
    assert_eq!(desk.world.front.get(), Some(true));
    desk.write(|s| s.moved(1, when()));
    assert_eq!(desk.device(), None, "a mouse that only moves shows nothing");
    desk.write(|s| s.key_down(0x1e, None, when()));
    assert_eq!(desk.device(), Some(Device::Keyboard));
    assert_eq!(desk.title(), "按过的键都正常");
    desk.write(|s| s.wheel(120, when()));
    assert_eq!(desk.device(), Some(Device::Mouse));
    desk.write(|s| s.pad_came(Pad::xbox(0)));
    assert_eq!(desk.device(), Some(Device::Mouse), "it only came");
    let press = Report {
        buttons: 1 << button::A,
        ..Default::default()
    };
    desk.write(|s| s.pad_says(PadId::Xbox(0), press, 1, when()));
    assert_eq!(desk.device(), Some(Device::Pad));
    desk.click(DESK.0, DESK.1);
    assert_eq!(desk.device(), Some(Device::Mouse), "a click is one, too");
}

#[gpui::test]
fn its_own_buttons_do_what_they_say(cx: &mut TestAppContext) {
    let mut desk = Desk::new(cx);
    desk.click(PAD_TAB.0, PAD_TAB.1);
    assert_eq!(desk.device(), Some(Device::Pad));
    assert_eq!(desk.title(), "还没有接上手柄");
    // Nothing to copy, and so no button: it is a click like any other.
    desk.click(COPY.0, COPY.1);
    assert_eq!(desk.device(), Some(Device::Mouse));
    desk.write(|s| s.key_down(0x12, None, when()));
    desk.click(LIST.0, LIST.1);
    assert!(desk.list());
    assert_eq!(desk.device(), Some(Device::Keyboard));
    desk.write(|s| s.wheel(120, when()));
    assert!(desk.list(), "the wheel turns the list");
    desk.click(COPY.0, COPY.1);
    let copied = desk.cx.read_from_clipboard().and_then(|c| c.text());
    assert!(copied.unwrap().contains("【键盘】按过的键都正常"));
    assert!(desk.view.update(desk.cx, |v, _| v.just_copied));
    desk.wait(1500);
    assert!(!desk.view.update(desk.cx, |v, _| v.just_copied));
    desk.write(|s| s.key_down(0x13, None, when()));
    assert!(!desk.list(), "a key goes back to the keyboard");
    desk.click(AGAIN.0, AGAIN.1);
    assert_eq!(desk.device(), None);
    assert!(!desk.book.read().keys.seen(0x12));
}

#[gpui::test]
fn a_pad_is_shaken(cx: &mut TestAppContext) {
    let mut desk = Desk::new(cx);
    desk.write(|s| s.pad_came(Pad::xbox(2)));
    desk.click(PAD_TAB.0, PAD_TAB.1);
    // Below the names of the sticks.
    desk.click(138., 455.);
    desk.click(802., 455.);
    assert_eq!(*desk.world.shaken.borrow(), [(2, 0), (2, 1)]);
    assert_eq!(desk.device(), Some(Device::Pad));
    // Another takes its place before the window is drawn anew.
    desk.book.write(|s| s.pad_came(Pad::xbox(3)));
    desk.book.write(|s| {
        s.shown = 1;
        true
    });
    let old = PadId::Xbox(2);
    desk.view.update(desk.cx, |v, cx| v.shake(old, 0, cx));
    assert_eq!(desk.world.shaken.borrow().len(), 2);
    assert_eq!(desk.book.read().pad().unwrap().shaken, [false; 2]);
    desk.write(|s| s.pad_left(PadId::Xbox(3)));
    desk.write(|s| {
        s.shown = 0;
        true
    });
    desk.write(|s| s.pad_left(PadId::Xbox(2)));
    assert_eq!(desk.title(), "还没有接上手柄");
}

#[gpui::test]
fn esc_is_a_key_and_closes_only_when_it_is_held(cx: &mut TestAppContext) {
    let mut desk = Desk::new(cx);
    desk.write(|s| s.key_down(crate::keys::ESC, None, when()));
    assert_eq!(desk.title(), "Esc 有反应");
    desk.wait(1000);
    desk.write(|s| s.key_up(crate::keys::ESC, when()));
    desk.wait(3000);
    assert_eq!(desk.title(), "按过的键都正常");
    desk.write(|s| s.key_down(crate::keys::ESC, None, when()));
    desk.wait(2100);
    assert!(desk.view.update(desk.cx, |v, _| v.leaving));
    assert_eq!(desk.cx.windows().len(), 1, "not while it is held");
    desk.write(|s| s.key_up(crate::keys::ESC, when()));
    assert_eq!(desk.cx.windows().len(), 0);
}

#[gpui::test]
fn esc_that_went_up_just_in_time_does_not_close(cx: &mut TestAppContext) {
    let mut desk = Desk::new(cx);
    desk.write(|s| s.key_down(crate::keys::ESC, None, when()));
    desk.wait(1977);
    // The window has just looked, and rests until after the two seconds.
    desk.book.write(|s| s.key_down(0x1e, None, when()));
    desk.cx.run_until_parked();
    desk.book.write(|s| s.key_up(crate::keys::ESC, when()));
    desk.cx.executor().advance_clock(Duration::from_millis(4));
    desk.cx.run_until_parked();
    assert!(!desk.view.update(desk.cx, |v, _| v.leaving));
    desk.wait(100);
    assert_eq!(desk.cx.windows().len(), 1);
}

/// Every view is drawn, with all sizes of window.
#[gpui::test]
fn all_of_it_is_drawn(cx: &mut TestAppContext) {
    for look in [
        "start",
        "keyboard",
        "keyboard,fine",
        "keyboard,list",
        "mouse",
        "mouse,list",
        "pad",
        "pad,other",
        "pad,list",
        "pad,none",
    ] {
        let book = Book::default();
        crate::demo::fill(&book, look);
        let (_, cx) = cx.add_window_view(|window, cx| {
            View::new(book, Tools::default(), Some(look), window, cx)
        });
        for (w, h) in [(800., 560.), (940., 620.), (2560., 1400.), (300., 200.)] {
            cx.simulate_resize(gpui::size(px(w), px(h)));
            cx.run_until_parked();
        }
    }
}
