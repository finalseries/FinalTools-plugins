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
    /// FinalTools has the keyboard, and this window in its panel.
    holds: Rc<Cell<bool>>,
    /// What FinalTools was told: whether all keys are the test's.
    told: Rc<RefCell<Vec<bool>>>,
    /// How often it was asked to come to the front.
    came: Rc<Cell<u32>>,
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
        Desk::open(false, cx)
    }

    /// In FinalTools' panel, which did not put it there yet.
    fn in_panel(cx: &mut TestAppContext) -> Desk<'_> {
        Desk::open(true, cx)
    }

    fn open(in_panel: bool, cx: &mut TestAppContext) -> Desk<'_> {
        let (book, world) = (Book::default(), World::default());
        let (front, shaken) = (world.front.clone(), world.shaken.clone());
        let tools = Tools {
            front: Rc::new(move |_, on| front.set(Some(on))),
            shake: Rc::new(move |slot, side| shaken.borrow_mut().push((slot, side))),
            panel: in_panel.then(|| {
                let (holds, told, came) =
                    (world.holds.clone(), world.told.clone(), world.came.clone());
                Panel {
                    holds: Rc::new(move |_| holds.get()),
                    tell: Rc::new(move |keys| told.borrow_mut().push(keys)),
                    come: Rc::new(move || came.set(came.get() + 1)),
                }
            }),
        };
        let own = book.clone();
        let (view, cx) = cx.add_window_view(|window, cx| View::new(own, tools, None, window, cx));
        let size = if in_panel { PANEL } else { (940., 620.) };
        cx.simulate_resize(gpui::size(px(size.0), px(size.1)));
        if !in_panel {
            cx.update(|window, _| window.activate_window());
        }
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

    fn over_control(&mut self, x: f32, y: f32) -> bool {
        let scale = self.cx.update(|window, _| window.scale_factor());
        self.book.over_control(x * scale, y * scale)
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

    fn locked(&mut self) -> bool {
        self.view.update(self.cx, |v, _| v.locked)
    }

    /// A key that FinalTools tells of.
    fn key(&mut self, key: &str, held: bool) {
        let key = Event::Key {
            key: key.into(),
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            held,
        };
        self.view
            .update_in(self.cx, |v, window, cx| v.pressed(&key, window, cx));
        self.wait(20);
    }

    fn holds(&mut self, holds: bool) {
        self.world.holds.set(holds);
        self.wait(120);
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
    assert!(desk.over_control(PAD_TAB.0, PAD_TAB.1));
    assert!(!desk.over_control(COPY.0, COPY.1));
    assert!(!desk.over_control(DESK.0, DESK.1));
    desk.click(PAD_TAB.0, PAD_TAB.1);
    assert_eq!(desk.device(), Some(Device::Pad));
    assert_eq!(desk.title(), "还没有接上手柄");
    // Nothing to copy, and so no button: it is a click like any other.
    desk.click(COPY.0, COPY.1);
    assert_eq!(desk.device(), Some(Device::Mouse));
    desk.write(|s| s.key_down(0x12, None, when()));
    for (x, y) in [LIST, COPY, AGAIN] {
        assert!(desk.over_control(x, y));
    }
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
    assert!(desk.over_control(138., 455.));
    desk.book.vibrated(2, false);
    desk.wait(20);
    assert_eq!(
        desk.view.update(desk.cx, |v, _| (v.shakes, v.failed_shake)),
        (0, Some(PadId::Xbox(2)))
    );
    desk.book.vibrated(2, true);
    desk.wait(20);
    assert_eq!(
        desk.view.update(desk.cx, |v, _| (v.shakes, v.failed_shake)),
        (1, None)
    );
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

#[gpui::test]
fn in_the_panel_it_listens_once_finaltools_has_put_it_there(cx: &mut TestAppContext) {
    let mut desk = Desk::in_panel(cx);
    assert!(desk.locked());
    assert_eq!(*desk.world.told.borrow(), [true]);
    desk.wait(500);
    assert_eq!(desk.world.front.get(), None, "it is not to be seen yet");
    desk.holds(true);
    assert_eq!(desk.world.front.get(), Some(true));
    desk.write(|s| s.key_down(0x1e, None, when()));
    assert_eq!(desk.device(), Some(Device::Keyboard));
    // Another program is gone to.
    desk.holds(false);
    assert_eq!(desk.world.front.get(), Some(false));
    assert!(!desk.locked());
    assert_eq!(*desk.world.told.borrow(), [true, false]);
    assert_eq!(desk.title(), "测过的都正常");
    // It does not take the keyboard again by itself.
    desk.holds(true);
    assert!(!desk.locked());
    desk.key("enter", true);
    assert!(!desk.locked(), "one that is held is no answer");
    desk.key("enter", false);
    assert!(desk.locked());
    desk.wait(200);
    assert_eq!(desk.world.front.get(), Some(true));
    assert_eq!(desk.device(), Some(Device::Keyboard), "it goes on there");
}

#[gpui::test]
fn it_gives_up_when_finaltools_does_not_come(cx: &mut TestAppContext) {
    let mut desk = Desk::in_panel(cx);
    for _ in 0..250 {
        desk.wait(15);
    }
    assert!(!desk.locked());
    assert_eq!(desk.title(), "还没有测过什么");
    assert_ne!(desk.world.front.get(), Some(true));
}

#[gpui::test]
fn in_the_panel_esc_that_is_held_gives_the_keyboard_back(cx: &mut TestAppContext) {
    use crate::keys::ESC;
    let mut desk = Desk::in_panel(cx);
    desk.holds(true);
    desk.write(|s| s.key_down(ESC, None, when()));
    desk.write(|s| s.key_up(ESC, when()));
    assert!(desk.locked());
    desk.write(|s| s.key_down(ESC, None, when()));
    desk.wait(2100);
    assert!(desk.locked(), "not while it is held");
    let under = desk.view.update(desk.cx, |v, _| v.headline().under);
    assert_eq!(under, "松开，就解锁");
    desk.write(|s| s.key_up(ESC, when()));
    assert!(!desk.locked());
    assert_eq!(desk.world.front.get(), Some(false));
    assert_eq!(desk.cx.windows().len(), 1);
    // What came late shows nothing any more, and neither does a click.
    desk.write(|s| s.wheel(120, when()));
    desk.click(DESK.0, DESK.1);
    assert_eq!(desk.device(), Some(Device::Keyboard));
    // One that no finger pressed comes by FinalTools.
    desk.key("enter", false);
    assert!(desk.locked());
    desk.key("escape", false);
    assert!(!desk.locked());
}

#[gpui::test]
fn in_the_panel_the_lock_and_the_buttons_can_be_pressed(cx: &mut TestAppContext) {
    const LOCK: (f32, f32) = (60., 25.);
    let foot = |x: f32| (x + 40., 555.);
    let mut desk = Desk::in_panel(cx);
    desk.holds(true);
    desk.write(|s| s.key_down(0x1e, None, when()));
    desk.write(|s| s.key_up(0x1e, when()));
    desk.click(LOCK.0, LOCK.1);
    assert!(!desk.locked());
    assert_eq!(
        desk.device(),
        Some(Device::Keyboard),
        "no test of the mouse"
    );
    // Beside the buttons.
    desk.click(DESK.0, DESK.1);
    assert_eq!(desk.world.came.get(), 1);
    let copy = foot(COPY.0);
    desk.click(copy.0, copy.1);
    let copied = desk.cx.read_from_clipboard().and_then(|c| c.text());
    assert!(copied.unwrap().contains("【键盘】"));
    assert!(!desk.locked());
    let go_on = foot(LIST.0 - 10.);
    desk.click(go_on.0, go_on.1);
    assert!(desk.locked() && !desk.list());
    assert_eq!(desk.world.came.get(), 2, "it has the keyboard again");
    desk.wait(200);
    desk.click(LOCK.0, LOCK.1);
    let again = foot(AGAIN.0 - 4.);
    desk.click(again.0, again.1);
    assert!(desk.locked());
    assert_eq!(desk.device(), None);
    assert!(!desk.book.read().keys.seen(0x1e));
}

#[test]
fn the_paths_of_the_lock_are_whole() {
    for path in [RING, LOCK, SHUT, OPEN] {
        assert!(crate::svg::tests::is_whole(path), "{path}");
    }
}

/// Every view is drawn, with all sizes of window.
#[gpui::test]
fn all_of_it_is_drawn(cx: &mut TestAppContext) {
    for look in LOOKS {
        draw(look, cx);
    }
}

/// What [`crate::demo`] can show.
const LOOKS: [&str; 14] = [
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
    "start,panel",
    "keyboard,panel",
    "open,panel",
    "open,fine,panel",
];

fn draw(look: &'static str, cx: &mut TestAppContext) {
    let book = Book::default();
    crate::demo::fill(&book, look);
    let tools = Tools {
        panel: look.contains("panel").then(Panel::default),
        ..Tools::default()
    };
    let (_, cx) = cx.add_window_view(|window, cx| View::new(book, tools, Some(look), window, cx));
    for (w, h) in [
        (800., 560.),
        (940., 620.),
        PANEL,
        (2560., 1400.),
        (300., 200.),
    ] {
        cx.simulate_resize(gpui::size(px(w), px(h)));
        cx.run_until_parked();
    }
}

#[gpui::test]
fn all_of_it_is_in_english_too(cx: &mut TestAppContext) {
    use crate::{demo, keys, say};
    lang::with(Lang::En, || {
        for look in LOOKS {
            let book = Book::default();
            demo::fill(&book, look);
            let state = &book.read();
            let all = {
                let of = |d| {
                    let (head, rows) = (say::headline(d, state), say::rows(d, state));
                    let rows = rows.iter().map(|r| format!("{} / {}", r.name, r.under));
                    format!(
                        "{} / {}\n{}",
                        head.title,
                        head.under,
                        rows.collect::<Vec<_>>().join("\n")
                    )
                };
                let results = say::results(state);
                let ends = format!("{} / {}", results.title, results.under);
                [Device::ALL.map(of).join("\n"), ends, say::text(state)].join("\n")
            };
            assert!(!lang::has_chinese(&all), "{look}: {all}");
            draw(look, cx);
        }
        let says = |look: &str| {
            let book = Book::default();
            demo::fill(&book, look);
            say::text(&book.read())
        };
        let keyboard = says("keyboard");
        for text in [
            "[Keyboard] E key sometimes registers twice (",
            " presses, 2 extra, only 18 ms apart)",
            "Not in the picture: Volume Up)",
            "\nMost keys held at once: ",
        ] {
            assert!(keyboard.contains(text), "{text} in {keyboard}");
        }
        let mouse = says("mouse");
        for text in [
            "Back button: Check (12 presses, 1 extra, ",
            "Right button: OK (11 clicks)",
            "Scroll wheel: OK (18 up, 15 down)",
        ] {
            assert!(mouse.contains(text), "{text} in {mouse}");
        }
        assert!(says("pad").contains("Right stick button"));
        assert_eq!(keys::other(0xe030, 0xaf), "Volume Up");
        assert_eq!(keys::other(0xe0ab, 0xff), "Key E0AB");
        let names = KEYS.iter().map(|k| keys::name(k.code)).collect::<String>();
        assert!(!lang::has_chinese(&names), "{names}");
    });
}
