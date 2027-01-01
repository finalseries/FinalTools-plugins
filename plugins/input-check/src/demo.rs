//! Made-up devices, for work on the window and for the store's pictures.

use std::f32::consts::PI;
use std::time::{Duration, Instant};

use crate::book::Book;
use crate::keys::{ESC, KEYS};
use crate::state::{button, Battery, Button, Pad, PadId, Parts, Report, State, When};

struct Hand {
    began: Instant,
    ms: f32,
}

impl Hand {
    fn after(&mut self, ms: f32) -> When {
        self.ms += ms;
        When {
            at: self.began + Duration::from_secs_f32(self.ms / 1000.),
            tick: self.ms as u32,
        }
    }
}

/// `look` is a device, and after it with `,` between them: `fine` for one without faults, `other` for a pad that is no
/// Xbox pad, `list` for the list. `open` is what is seen once the keyboard was given back, and `panel` as it is in FinalTools.
pub fn fill(book: &Book, look: &str) {
    let has = |what: &str| look.split(',').any(|w| w == what);
    let began = Instant::now() - Duration::from_secs(60);
    let mut hand = Hand { began, ms: 0. };
    book.write(|s| {
        if has("start") {
            s.pad_came(Pad::xbox(0));
        } else if has("none") {
        } else if has("keyboard") {
            keyboard(s, &mut hand, has("fine"));
        } else if has("mouse") {
            mouse(s, &mut hand, has("fine"));
        } else if has("pad") {
            pad(s, &mut hand, has("fine"), has("other"));
        } else if has("open") {
            keyboard(s, &mut hand, has("fine"));
            mouse(s, &mut hand, has("fine"));
            if has("fine") {
                pad(s, &mut hand, true, false);
            }
        }
        true
    });
}

fn keyboard(s: &mut State, hand: &mut Hand, fine: bool) {
    let left = [0x35, 0x28, 0x2b, 0x1c, 0xe038, 0xe05c, 0xe05d, 0xe01d];
    for key in KEYS.iter() {
        let tried = key.code == ESC || key.x < 15. && key.y > 1. && !left.contains(&key.code);
        if fine || tried {
            s.key_down(key.code, None, hand.after(100.));
            s.key_up(key.code, hand.after(50.));
        }
    }
    if fine {
        return;
    }
    for gap in [
        100., 18., 100., 100., 22., 100., 100., 100., 100., 100., 100., 100., 100.,
    ] {
        s.key_down(0x12, None, hand.after(gap));
        s.key_up(0x12, hand.after(50.));
    }
    for code in [0x2c, 0x2d, 0x2e, 0x2f, 0x30, 0x31] {
        s.key_down(code, None, hand.after(20.));
    }
    for code in [0x2c, 0x2d, 0x2e, 0x2f, 0x30, 0x31] {
        s.key_up(code, hand.after(20.));
    }
    for (code, name) in [
        (0xe030, Some("音量 +".into())),
        (0x1e, None),
        (0x1f, None),
        (0x20, None),
    ] {
        s.key_down(code, name, hand.after(50.));
        if code == 0xe030 {
            s.key_up(code, hand.after(50.));
        }
    }
}

fn mouse(s: &mut State, hand: &mut Hand, fine: bool) {
    let times = [
        (Button::Right, 11),
        (Button::Middle, 4),
        (Button::Back, 11),
        (Button::Left, 34),
    ];
    for (button, times) in times {
        for _ in 0..times {
            s.button(button, true, hand.after(100.));
            s.button(button, false, hand.after(50.));
        }
    }
    if !fine {
        s.button(Button::Back, true, hand.after(100.));
        s.button(Button::Back, false, hand.after(50.));
        s.button(Button::Back, true, hand.after(9.));
        s.button(Button::Back, false, hand.after(50.));
    }
    for n in 0..33 {
        s.wheel(if n < 18 { 120 } else { -120 }, hand.after(150.));
    }
    for n in 0..4200 {
        // Now and then it is moved too slowly for a report each time.
        let slow = (n / 100) % 9 == 4 && n % 5 == 0;
        s.moved(1, hand.after(if slow { 2. } else { 1. }));
    }
    s.button(Button::Left, true, hand.after(100.));
}

fn pad(s: &mut State, hand: &mut Hand, fine: bool, other: bool) {
    let id = match other {
        true => PadId::Other(1),
        false => PadId::Xbox(0),
    };
    let parts = Parts {
        buttons: 14,
        cross: true,
        sticks: [true; 2],
        triggers: true,
    };
    s.pad_came(match other {
        true => Pad::new(id, parts),
        false => Pad::xbox(0),
    });
    let left = [button::MENU, button::VIEW, button::RS];
    let of = button::OTHER;
    let buttons: Vec<u8> = match (other, fine) {
        (true, _) => (0..4).chain(of..of + 9).collect(),
        (false, true) => (0..button::COUNT).collect(),
        (false, false) => (0..button::COUNT).filter(|b| !left.contains(b)).collect(),
    };
    for button in buttons {
        for buttons in [1 << button, 0] {
            let report = Report {
                buttons,
                ..Default::default()
            };
            s.pad_says(id, report, 1, hand.after(60.));
        }
    }
    for n in 0..=1500 {
        let a = n as f32 / 4.;
        let round = |o: f32| {
            let r = a.to_radians();
            let far = 1.
                + 0.026 * (4. * r + PI).cos()
                + 0.02 * (r + o).cos()
                + 0.012 * (3. * r + o).cos();
            (far * r.cos(), far * r.sin())
        };
        let report = Report {
            sticks: [round(0.7), round(2.4)],
            triggers: [1., if fine { 1. } else { 0. }],
            ..Default::default()
        };
        s.pad_says(id, report, 1, hand.after(1.));
    }
    let mut rest = Report::default();
    if !fine {
        rest.sticks[1] = (0.0735, 0.0427);
    }
    for _ in 0..4000 {
        s.pad_says(id, rest, 1, hand.after(1.));
    }
    rest.buttons = 1 << if other { of } else { button::A };
    rest.sticks[0] = (0.42, -0.5);
    rest.triggers[0] = 0.65;
    s.pad_says(id, rest, 1, hand.after(1.));
    if !other {
        s.battery(id, Battery::Level(3));
    }
}
