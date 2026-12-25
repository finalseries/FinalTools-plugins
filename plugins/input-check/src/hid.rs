//! The pads that XInput does not know, by what they say of themselves: every HID device brings a description of its reports,
//! and Windows reads them by it. It tells which buttons there are, but not which is where, so they have only numbers.

use std::ffi::c_void;

use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::UI::Input::{
    GetRawInputDeviceInfoW, RAW_INPUT_DEVICE_INFO_COMMAND, RIDI_DEVICENAME, RIDI_PREPARSEDDATA,
};

use crate::state::{button, Parts, Report};

/// The pages and the numbers of the HID usage tables.
const GENERIC: u16 = 0x01;
const BUTTONS: u16 = 0x09;
const HAT: u16 = 0x39;
/// X, Y, Z, Rx, Ry, Rz.
const AXES: std::ops::RangeInclusive<u16> = 0x30..=0x35;

/// What one number in a report goes from and to.
#[derive(Clone, Copy, Debug)]
struct Span {
    usage: u16,
    low: i32,
    high: i32,
    bits: u16,
}

impl Span {
    /// From -1 to 1.
    fn both(&self, value: u32) -> f32 {
        self.one(value) * 2. - 1.
    }

    /// From 0 to 1.
    fn one(&self, value: u32) -> f32 {
        // A number that may be below zero comes without the bits above its own.
        let value = match self.low < 0 && (1..32).contains(&self.bits) {
            true => ((value << (32 - self.bits)) as i32) >> (32 - self.bits),
            false => value as i32,
        };
        let (low, high) = (f64::from(self.low), f64::from(self.high));
        ((f64::from(value) - low) / (high - low)).clamp(0., 1.) as f32
    }
}

/// Which of the four directions a hat points to, as buttons.
fn hat(span: &Span, value: u32) -> u64 {
    use button::{DOWN, LEFT, RIGHT, UP};
    // Eight directions from the top, clockwise; anything else is none. A few have four.
    let Some(turn) = (value as i32).checked_sub(span.low) else {
        return 0;
    };
    let eighth = match span.high - span.low {
        3 => turn * 2,
        _ => turn,
    };
    if turn > span.high - span.low {
        return 0;
    }
    let down: &[u8] = match eighth {
        0 => &[UP],
        1 => &[UP, RIGHT],
        2 => &[RIGHT],
        3 => &[RIGHT, DOWN],
        4 => &[DOWN],
        5 => &[DOWN, LEFT],
        6 => &[LEFT],
        7 => &[LEFT, UP],
        _ => &[],
    };
    down.iter().fold(0, |all, b| all | 1 << b)
}

/// Which axes are the sticks and which the triggers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Axes {
    sticks: [Option<(u16, u16)>; 2],
    triggers: Option<(u16, u16)>,
}

fn axes(has: impl Fn(u16) -> bool) -> Axes {
    let pair = |a, b| (has(a) && has(b)).then_some((a, b));
    let (z, r) = (pair(0x32, 0x35), pair(0x33, 0x34));
    Axes {
        // Most have the right stick at Z and Rz and, as Sony's, the triggers at Rx and Ry. Nintendo's has it at Rx and Ry.
        sticks: [pair(0x30, 0x31), z.or(r)],
        triggers: z.and(r),
    }
}

/// How to read one kind of pad.
pub struct Reader {
    /// Windows' own form of the description. In eights, as it is read by more than bytes.
    about: Vec<u64>,
    spans: Vec<Span>,
    axes: Axes,
    parts: Parts,
    last: Report,
}

/// What Windows knows of a device, in pieces of `T`.
fn info<T: Copy + Default>(device: HANDLE, what: RAW_INPUT_DEVICE_INFO_COMMAND) -> Option<Vec<T>> {
    let mut size = 0;
    // SAFETY: with no place to write, only the size is written.
    unsafe { GetRawInputDeviceInfoW(Some(device), what, None, &mut size) };
    if size == 0 || size > 1 << 20 {
        return None;
    }
    // A name is counted in letters and the rest in bytes. This is enough for either.
    let mut data = vec![T::default(); size as usize + 1];
    let to = data.as_mut_ptr().cast::<c_void>();
    // SAFETY: the room is at least as large as the size that was asked for.
    let got = unsafe { GetRawInputDeviceInfoW(Some(device), what, Some(to), &mut size) };
    (got != u32::MAX && got > 0).then_some(data)
}

pub fn name(device: HANDLE) -> Option<String> {
    let name = info::<u16>(device, RIDI_DEVICENAME)?;
    let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
    Some(String::from_utf16_lossy(&name[..end]))
}

impl Reader {
    /// `None` for one that XInput has, and for one with nothing on it that is known here.
    pub fn new(device: HANDLE) -> Option<Reader> {
        if name(device)?.to_uppercase().contains("IG_") {
            return None;
        }
        let about = info::<u64>(device, RIDI_PREPARSEDDATA)?;
        let data = PHIDP_PREPARSED_DATA(about.as_ptr() as isize);
        let mut caps = HIDP_CAPS::default();
        // SAFETY: the data is what Windows gave for this device and lives longer than the calls; the lists have the room
        // that the counts say.
        let (values, buttons) = unsafe {
            HidP_GetCaps(data, &mut caps).ok().ok()?;
            let mut count = caps.NumberInputValueCaps;
            let mut values = vec![HIDP_VALUE_CAPS::default(); count.into()];
            if count > 0 {
                HidP_GetValueCaps(HidP_Input, values.as_mut_ptr(), &mut count, data)
                    .ok()
                    .ok()?;
                values.truncate(count.into());
            }
            let mut count = caps.NumberInputButtonCaps;
            let mut buttons = vec![HIDP_BUTTON_CAPS::default(); count.into()];
            if count > 0 {
                HidP_GetButtonCaps(HidP_Input, buttons.as_mut_ptr(), &mut count, data)
                    .ok()
                    .ok()?;
                buttons.truncate(count.into());
            }
            (values, buttons)
        };
        let mut spans = Vec::new();
        for value in values.iter().filter(|v| v.UsagePage == GENERIC) {
            // SAFETY: which of the two it is, is what `IsRange` says. Both are numbers.
            let (first, last) = unsafe {
                match value.IsRange != 0 {
                    true => (
                        value.Anonymous.Range.UsageMin,
                        value.Anonymous.Range.UsageMax,
                    ),
                    false => (
                        value.Anonymous.NotRange.Usage,
                        value.Anonymous.NotRange.Usage,
                    ),
                }
            };
            let bits = value.BitSize;
            let (low, mut high) = (value.LogicalMin, value.LogicalMax);
            // 65535 is told as -1 by many.
            if high <= low && (1..=31).contains(&bits) {
                high = (1 << bits) - 1;
            }
            let known = |u: &u16| AXES.contains(u) || *u == HAT;
            if high > low {
                spans.extend((first..=last).filter(known).map(|usage| Span {
                    usage,
                    low,
                    high,
                    bits,
                }));
            }
        }
        let most = buttons.iter().filter(|b| b.UsagePage == BUTTONS);
        // SAFETY: as above.
        let most = most.map(|b| unsafe {
            match b.IsRange != 0 {
                true => b.Anonymous.Range.UsageMax,
                false => b.Anonymous.NotRange.Usage,
            }
        });
        let axes = axes(|usage| spans.iter().any(|s| s.usage == usage));
        let parts = Parts {
            buttons: most.max().unwrap_or(0).min(button::MOST.into()) as u8,
            cross: spans.iter().any(|s| s.usage == HAT),
            sticks: axes.sticks.map(|s| s.is_some()),
            triggers: axes.triggers.is_some(),
        };
        let nothing = parts.buttons == 0 && axes == Axes::default();
        (!nothing).then_some(Reader {
            about,
            spans,
            axes,
            parts,
            last: Report::default(),
        })
    }

    pub fn parts(&self) -> Parts {
        self.parts
    }

    fn value(&self, usage: u16, report: &[u8]) -> Option<(&Span, u32)> {
        let span = self.spans.iter().find(|s| s.usage == usage)?;
        let data = PHIDP_PREPARSED_DATA(self.about.as_ptr() as isize);
        let mut value = 0;
        // SAFETY: the data is this device's, and the report is read within its length.
        let told = unsafe {
            HidP_GetUsageValue(HidP_Input, GENERIC, None, usage, &mut value, data, report)
        };
        told.is_ok().then_some((span, value))
    }

    /// What a report says. One of another kind than those with the buttons says nothing, and what was before stays.
    pub fn read(&mut self, report: &mut [u8]) -> Option<Report> {
        let mut says = self.last;
        let mut any = false;
        if self.parts.buttons > 0 {
            let data = PHIDP_PREPARSED_DATA(self.about.as_ptr() as isize);
            let mut down = [0u16; 128];
            let mut count = down.len() as u32;
            // SAFETY: the data is this device's, the list has the room that is told, and the report is read within its
            // length.
            let told = unsafe {
                HidP_GetUsages(
                    HidP_Input,
                    BUTTONS,
                    None,
                    down.as_mut_ptr(),
                    &mut count,
                    data,
                    report,
                )
            };
            if told.is_ok() {
                any = true;
                let known = 1..=u16::from(self.parts.buttons);
                let down = down[..count as usize].iter().filter(|b| known.contains(b));
                let cross = says.buttons & 0xf;
                says.buttons = down.fold(cross, |all, b| {
                    all | 1 << (b - 1 + u16::from(button::OTHER))
                });
            }
        }
        if let Some((span, value)) = self.value(HAT, report) {
            any = true;
            says.buttons = says.buttons & !0xf | hat(span, value);
        }
        for (stick, pair) in says.sticks.iter_mut().zip(self.axes.sticks) {
            let Some((x, y)) = pair else { continue };
            if let (Some((x, a)), Some((y, b))) = (self.value(x, report), self.value(y, report)) {
                any = true;
                *stick = (x.both(a), y.both(b));
            }
        }
        if let Some((left, right)) = self.axes.triggers {
            for (trigger, usage) in says.triggers.iter_mut().zip([left, right]) {
                if let Some((span, value)) = self.value(usage, report) {
                    *trigger = span.one(value);
                }
            }
        }
        self.last = says;
        any.then_some(says)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(low: i32, high: i32, bits: u16) -> Span {
        let usage = 0x30;
        Span {
            usage,
            low,
            high,
            bits,
        }
    }

    #[test]
    fn numbers_of_all_kinds() {
        let byte = span(0, 255, 8);
        assert_eq!((byte.both(0), byte.both(255)), (-1., 1.));
        assert!(byte.both(128).abs() < 0.01);
        let signed = span(-32768, 32767, 16);
        assert_eq!(signed.both(0x8000), -1.);
        assert_eq!(signed.both(0x7fff), 1.);
        assert!(signed.both(0).abs() < 0.001);
        assert_eq!(span(0, 65535, 16).one(65535), 1.);
    }

    #[test]
    fn hats_point() {
        let eight = span(0, 7, 4);
        assert_eq!(hat(&eight, 0), 1 << button::UP);
        assert_eq!(hat(&eight, 3), 1 << button::RIGHT | 1 << button::DOWN);
        assert_eq!((hat(&eight, 8), hat(&eight, 15)), (0, 0));
        let from_one = span(1, 8, 4);
        assert_eq!((hat(&from_one, 0), hat(&from_one, 1)), (0, 1 << button::UP));
        assert_eq!(hat(&span(0, 3, 4), 2), 1 << button::DOWN);
    }

    #[test]
    fn axes_of_the_usual_pads() {
        let of = |has: &'static [u16]| axes(|u| has.contains(&u));
        let sony = of(&[0x30, 0x31, 0x32, 0x33, 0x34, 0x35]);
        assert_eq!(sony.sticks[1], Some((0x32, 0x35)));
        assert_eq!(sony.triggers, Some((0x33, 0x34)));
        let nintendo = of(&[0x30, 0x31, 0x33, 0x34]);
        assert_eq!(nintendo.sticks[1], Some((0x33, 0x34)));
        assert_eq!(nintendo.triggers, None);
        assert_eq!(of(&[0x30, 0x31]).sticks, [Some((0x30, 0x31)), None]);
    }
}
