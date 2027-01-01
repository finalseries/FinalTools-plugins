//! Which key and which button of a pad is which button of the console, and what is held now.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use lang::{tr, trf};
use mgba_core::button;
use windows::Win32::UI::Input::XboxController::*;

use crate::win::{is_down, written};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    A,
    B,
    L,
    R,
    Start,
    Select,
    /// Not of the console: the game goes on faster while it is held.
    Fast,
}

impl Button {
    pub const ALL: [Button; 11] = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::A,
        Button::B,
        Button::L,
        Button::R,
        Button::Start,
        Button::Select,
        Button::Fast,
    ];

    /// What it is kept by.
    fn id(self) -> &'static str {
        match self {
            Button::Up => "up",
            Button::Down => "down",
            Button::Left => "left",
            Button::Right => "right",
            Button::A => "a",
            Button::B => "b",
            Button::L => "l",
            Button::R => "r",
            Button::Start => "start",
            Button::Select => "select",
            Button::Fast => "fast",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Button::Up => tr!("上", "Up"),
            Button::Down => tr!("下", "Down"),
            Button::Left => tr!("左", "Left"),
            Button::Right => tr!("右", "Right"),
            Button::A => "A",
            Button::B => "B",
            Button::L => tr!("左肩键", "L"),
            Button::R => tr!("右肩键", "R"),
            Button::Start => tr!("开始", "Start"),
            Button::Select => tr!("选择", "Select"),
            Button::Fast => tr!("按住快进", "Fast-forward (hold)"),
        }
    }

    /// What mGBA calls it.
    fn bit(self) -> u16 {
        match self {
            Button::Up => button::UP,
            Button::Down => button::DOWN,
            Button::Left => button::LEFT,
            Button::Right => button::RIGHT,
            Button::A => button::A,
            Button::B => button::B,
            Button::L => button::L,
            Button::R => button::R,
            Button::Start => button::START,
            Button::Select => button::SELECT,
            Button::Fast => 0,
        }
    }

    fn key(self) -> u32 {
        match self {
            Button::Left => 0x25,
            Button::Up => 0x26,
            Button::Right => 0x27,
            Button::Down => 0x28,
            Button::A => u32::from(b'X'),
            Button::B => u32::from(b'Z'),
            Button::L => u32::from(b'Q'),
            Button::R => u32::from(b'W'),
            Button::Start => 0x0d,
            Button::Select => 0xa1,
            Button::Fast => 0x09,
        }
    }

    fn pad(self) -> u32 {
        match self {
            Button::Up => XINPUT_GAMEPAD_DPAD_UP.0.into(),
            Button::Down => XINPUT_GAMEPAD_DPAD_DOWN.0.into(),
            Button::Left => XINPUT_GAMEPAD_DPAD_LEFT.0.into(),
            Button::Right => XINPUT_GAMEPAD_DPAD_RIGHT.0.into(),
            Button::A => XINPUT_GAMEPAD_A.0.into(),
            Button::B => XINPUT_GAMEPAD_B.0.into(),
            Button::L => XINPUT_GAMEPAD_LEFT_SHOULDER.0.into(),
            Button::R => XINPUT_GAMEPAD_RIGHT_SHOULDER.0.into(),
            Button::Start => XINPUT_GAMEPAD_START.0.into(),
            Button::Select => XINPUT_GAMEPAD_BACK.0.into(),
            Button::Fast => RIGHT_TRIGGER,
        }
    }
}

/// The triggers, which XInput says apart from the buttons.
pub const LEFT_TRIGGER: u32 = 1 << 16;
pub const RIGHT_TRIGGER: u32 = 1 << 17;
/// How far a stick or a trigger is moved until it counts.
const FAR: i16 = 14_000;
const PULLED: u8 = 90;

/// Those the person chose, by [`Button::id`]. The others are as they come.
pub type Chosen = BTreeMap<String, u32>;

/// A keyboard or a pad: a number for each button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys([u32; 11]);

impl Keys {
    pub fn keyboard(chosen: &Chosen) -> Keys {
        Keys::new(chosen, Button::key, |key| {
            (1..=0xfe).contains(&key) && !is_ours(key as u16)
        })
    }

    pub fn pad(chosen: &Chosen) -> Keys {
        Keys::new(chosen, Button::pad, |key| {
            key.is_power_of_two() && key < LEFT_TRIGGER || key == RIGHT_TRIGGER
        })
    }

    fn new(chosen: &Chosen, own: fn(Button) -> u32, good: impl Fn(u32) -> bool) -> Keys {
        Keys(Button::ALL.map(|b| {
            let chosen = chosen.get(b.id()).copied();
            chosen.filter(|key| good(*key)).unwrap_or(own(b))
        }))
    }

    pub fn of(&self, button: Button) -> u32 {
        self.0[button as usize]
    }

    /// Gives `button` another key. The one that had it gets the old one: no key is two buttons.
    pub fn set(&mut self, button: Button, key: u32) {
        let old = self.of(button);
        if let Some(other) = self.0.iter_mut().find(|k| **k == key) {
            *other = old;
        }
        self.0[button as usize] = key;
    }

    pub fn chosen(&self, own: &Keys) -> Chosen {
        let changed = Button::ALL
            .into_iter()
            .filter(|b| self.of(*b) != own.of(*b));
        changed.map(|b| (b.id().into(), self.of(b))).collect()
    }

    fn held(&self, down: impl Fn(u32) -> bool) -> Held {
        let mut held = Held::default();
        for button in Button::ALL {
            if down(self.of(button)) {
                held.buttons |= button.bit();
                held.fast |= button == Button::Fast;
            }
        }
        held
    }
}

/// What is held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub buttons: u16,
    pub fast: bool,
    pub pause: bool,
}

/// A key that is never a button: Esc is the way out, those with Windows on them are Windows', Alt opens menus and ends programs,
/// and the pointer's are no keys. Shift and Ctrl are told by their side.
fn is_ours(key: u16) -> bool {
    matches!(key, 0..=0x06 | 0x10..=0x12 | 0x14..=0x1f | 0x2c | 0x5b..=0x5f | 0x90..=0x91 | 0xa4..=0xb7 | 0xe5..)
}

/// What is said of a key.
pub fn key_name(key: u32) -> String {
    let name = match key {
        0x08 => tr!("退格", "Backspace"),
        0x09 => "Tab",
        0x0d => "Enter",
        0x20 => tr!("空格", "Space"),
        0x21 => "PgUp",
        0x22 => "PgDn",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "←",
        0x26 => "↑",
        0x27 => "→",
        0x28 => "↓",
        0x2d => "Ins",
        0x2e => "Del",
        0xa0 => tr!("左 Shift", "Left Shift"),
        0xa1 => tr!("右 Shift", "Right Shift"),
        0xa2 => tr!("左 Ctrl", "Left Ctrl"),
        0xa3 => tr!("右 Ctrl", "Right Ctrl"),
        0x60..=0x69 => return trf!("小键盘 {}", "Numpad {}", key - 0x60),
        0x70..=0x87 => return format!("F{}", key - 0x6f),
        _ => {
            let letter = written(key as u16);
            return letter.map_or(trf!("键 {key}", "Key {key}"), |c| {
                c.to_uppercase().collect()
            });
        }
    };
    name.into()
}

pub fn pad_name(key: u32) -> &'static str {
    const TRIGGER: u32 = RIGHT_TRIGGER;
    match key {
        0x0001 => "↑",
        0x0002 => "↓",
        0x0004 => "←",
        0x0008 => "→",
        0x0010 => tr!("菜单", "Menu"),
        0x0020 => tr!("视图", "View"),
        0x0040 => tr!("左摇杆", "Left Stick"),
        0x0080 => tr!("右摇杆", "Right Stick"),
        0x0100 => "LB",
        0x0200 => "RB",
        0x1000 => "A",
        0x2000 => "B",
        0x4000 => "X",
        0x8000 => "Y",
        TRIGGER => "RT",
        _ => "?",
    }
}

/// The key that is pressed now, for a button that wants another one.
pub fn pressed() -> Option<u32> {
    (0x07..0xe5)
        .find(|key| !is_ours(*key) && is_down(*key))
        .map(u32::from)
}

/// The pads. To ask for one that is not there takes long, and is not done often.
#[derive(Default)]
pub struct Pads {
    there: [bool; XUSER_MAX_COUNT as usize],
    looked: Option<Instant>,
}

const LOOK: Duration = Duration::from_secs(2);

impl Pads {
    /// Which buttons of any of them are down, the left stick counting as the cross. None without a pad.
    pub fn down(&mut self) -> Option<u32> {
        let look = self.looked.is_none_or(|at| at.elapsed() > LOOK);
        if look {
            self.looked = Some(Instant::now());
        }
        let mut down = None;
        for slot in 0..self.there.len() {
            if !self.there[slot] && !look {
                continue;
            }
            let mut state = XINPUT_STATE::default();
            // SAFETY: the structure outlives the call.
            self.there[slot] = unsafe { XInputGetState(slot as u32, &mut state) } == 0;
            if self.there[slot] {
                down = Some(down.unwrap_or(0) | all_down(&state.Gamepad));
            }
        }
        down
    }
}

fn all_down(pad: &XINPUT_GAMEPAD) -> u32 {
    let mut down = u32::from(pad.wButtons.0);
    let (x, y) = (pad.sThumbLX, pad.sThumbLY);
    // Aslant is both when it is well aslant, so that one way alone is easy to hold.
    let is =
        |along: i16, across: i16| along > FAR && i32::from(along) * 2 > i32::from(across).abs();
    let minus = |v: i16| v.saturating_neg();
    for (is, button) in [
        (is(y, x), XINPUT_GAMEPAD_DPAD_UP),
        (is(minus(y), x), XINPUT_GAMEPAD_DPAD_DOWN),
        (is(minus(x), y), XINPUT_GAMEPAD_DPAD_LEFT),
        (is(x, y), XINPUT_GAMEPAD_DPAD_RIGHT),
    ] {
        if is {
            down |= u32::from(button.0);
        }
    }
    if pad.bLeftTrigger > PULLED {
        down |= LEFT_TRIGGER;
    }
    if pad.bRightTrigger > PULLED {
        down |= RIGHT_TRIGGER;
    }
    down
}

/// The keyboard and the pads together.
pub struct Hands {
    pub keyboard: Keys,
    pub pad: Keys,
    pads: Pads,
}

impl Hands {
    pub fn new(keyboard: Keys, pad: Keys) -> Hands {
        Hands {
            keyboard,
            pad,
            pads: Pads::default(),
        }
    }

    pub fn held(&mut self) -> Held {
        let keys = self.keyboard.held(|key| is_down(key as u16));
        let down = self.pads.down().unwrap_or(0);
        let pad = self.pad.held(|key| down & key != 0);
        Held {
            buttons: keys.buttons | pad.buttons,
            fast: keys.fast || pad.fast,
            pause: down & LEFT_TRIGGER != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_key_is_two_buttons() {
        for own in [Keys::keyboard(&Chosen::new()), Keys::pad(&Chosen::new())] {
            let mut keys = own;
            keys.set(Button::A, own.of(Button::B));
            assert_eq!(keys.of(Button::A), own.of(Button::B));
            assert_eq!(keys.of(Button::B), own.of(Button::A));
            for button in Button::ALL {
                let same = Button::ALL
                    .iter()
                    .filter(|b| keys.of(**b) == keys.of(button));
                assert_eq!(same.count(), 1);
            }
        }
    }

    #[test]
    fn only_what_was_changed_is_kept() {
        let own = Keys::keyboard(&Chosen::new());
        let mut keys = own;
        assert!(keys.chosen(&own).is_empty());
        keys.set(Button::A, b'K'.into());
        let chosen = keys.chosen(&own);
        assert_eq!(chosen.len(), 1);
        assert_eq!(Keys::keyboard(&chosen), keys);
        // Esc is the way out, whatever the file says.
        assert_eq!(Keys::keyboard(&[("a".into(), 0x1b)].into()), own);
        let pad = Keys::pad(&Chosen::new());
        assert_eq!(Keys::pad(&[("a".into(), LEFT_TRIGGER)].into()), pad);
    }

    #[test]
    fn what_is_held_is_what_the_console_hears() {
        let keys = Keys::keyboard(&Chosen::new());
        let held = keys.held(|key| [0x26, u32::from(b'X'), 0x09].contains(&key));
        assert_eq!(held.buttons, button::UP | button::A);
        assert!(held.fast);
        assert_eq!(keys.held(|_| false), Held::default());
    }

    #[test]
    fn a_stick_is_the_cross() {
        let pad = |x, y| {
            all_down(&XINPUT_GAMEPAD {
                sThumbLX: x,
                sThumbLY: y,
                ..Default::default()
            })
        };
        assert_eq!(pad(0, 0), 0);
        assert_eq!(pad(32767, 0), 8);
        assert_eq!(pad(-32768, 3000), 4);
        assert_eq!(pad(23000, 23000), 8 | 1);
        assert_eq!(pad(0, -32768), 2);
        assert_eq!(pad(9000, -9000), 0);
    }

    #[test]
    fn keys_have_names() {
        let keys = Keys::keyboard(&Chosen::new());
        let names = lang::with(lang::Lang::Zh, || Button::ALL.map(|b| key_name(keys.of(b))));
        assert_eq!(names[..4], ["↑", "↓", "←", "→"]);
        assert_eq!(names[8..], ["Enter", "右 Shift", "Tab"]);
        let pad = Keys::pad(&Chosen::new());
        let names = lang::with(lang::Lang::Zh, || Button::ALL.map(|b| pad_name(pad.of(b))));
        assert_eq!(names[4..], ["A", "B", "LB", "RB", "菜单", "视图", "RT"]);
    }

    #[test]
    fn keys_and_buttons_have_english_names_too() {
        lang::with(lang::Lang::En, || {
            let keys = (1..0xff)
                .map(key_name)
                .chain((0..18).map(|n| pad_name(1 << n).into()));
            let all: Vec<_> = keys.chain(Button::ALL.map(|b| b.name().into())).collect();
            let all = all.join(" ");
            assert!(!lang::has_chinese(&all), "{all}");
            assert_eq!(
                [0x20, 0xa1, 0x63].map(key_name),
                ["Space", "Right Shift", "Numpad 3"]
            );
        });
    }
}
