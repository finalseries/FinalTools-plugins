//! Windows' display configuration: what each monitor is and how it is driven, its refresh rate, HDR, and the screens off.

use std::time::Duration;

use lang::Text;
use windows::core::{w, PCWSTR};
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo, GetDisplayConfigBufferSizes,
    QueryDisplayConfig, DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
    DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
    DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY, QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, LUID, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, EnumDisplaySettingsExW, CDS_TEST, CDS_TYPE, CDS_UPDATEREGISTRY,
    DEVMODEW, DISP_CHANGE_SUCCESSFUL, DM_INTERLACED, ENUM_CURRENT_SETTINGS,
    ENUM_DISPLAY_SETTINGS_FLAGS, ENUM_DISPLAY_SETTINGS_MODE,
};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, SC_MONITORPOWER, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_SYSCOMMAND,
};

use crate::edid::{self, Spec};

/// How often it is asked again when a monitor came between two questions.
const TRIES: usize = 3;
/// A key let go or a hand that leaves the mouse would wake the screens at once.
const HANDS_OFF: Duration = Duration::from_millis(800);
/// More than any EDID has.
const MAX_EDID: usize = 32 * 1024;

/// A monitor that is on.
#[derive(Clone, Default, PartialEq)]
pub struct Target {
    /// Windows said all this just now. Otherwise it is what was known of the monitor there.
    pub sure: bool,
    /// The part of the desktop it shows, such as `\\.\DISPLAY1`.
    pub device: Vec<u16>,
    adapter: LUID,
    id: u32,
    pub model: Option<String>,
    pub path: Option<String>,
    pub built_in: bool,
    pub link: Option<Text>,
    pub spec: Spec,
    /// Width, height and refresh rate.
    pub now: (u32, u32, u32),
    /// The refresh rates it has at this resolution, from the lowest.
    pub rates: Vec<u32>,
    /// Whether it is on. None for one that cannot.
    pub hdr: Option<bool>,
}

/// The monitors that are on. What is long to ask and does not change is taken from `known`, unless `anew`. None when
/// Windows does not say; one of which it does not say is as it was `known`. Either may pass, and does not mean that a
/// monitor is gone.
pub fn targets(known: &[Target], anew: bool) -> Option<Vec<Target>> {
    let old = if anew { &[] } else { known };
    let one = |p: &DISPLAYCONFIG_PATH_INFO| {
        let device = shown(p);
        if let Some(target) = device.clone().and_then(|d| target(p, d, old)) {
            return Some((target, true));
        }
        let of = (p.targetInfo.adapterId, p.targetInfo.id);
        let mut target = known.iter().find(|t| (t.adapter, t.id) == of)?.clone();
        target.sure = false;
        let placed = device.is_some();
        target.device = device.unwrap_or(target.device);
        Some((target, placed))
    };
    let paths = (0..TRIES).find_map(|_| paths())?;
    Some(settled(paths.iter().filter_map(one).collect()))
}

/// The monitors, each with whether Windows said now which part of the desktop it shows. One of which it did not is not
/// left where another one is by now.
fn settled(all: Vec<(Target, bool)>) -> Vec<Target> {
    let placed = all.iter().filter(|(_, placed)| *placed);
    let taken: Vec<Vec<u16>> = placed.map(|(t, _)| t.device.clone()).collect();
    let settle = |(mut target, placed): (Target, bool)| {
        if !placed && taken.contains(&target.device) {
            target.device.clear();
        }
        target
    };
    all.into_iter().map(settle).collect()
}

fn paths() -> Option<Vec<DISPLAYCONFIG_PATH_INFO>> {
    let (mut count, mut modes) = (0, 0);
    let which = QDC_ONLY_ACTIVE_PATHS;
    // SAFETY: both numbers are there for the call.
    let sized = unsafe { GetDisplayConfigBufferSizes(which, &mut count, &mut modes) };
    if sized != ERROR_SUCCESS {
        return None;
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); count as usize];
    let mut about = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
    let (to, modes_to) = (paths.as_mut_ptr(), about.as_mut_ptr());
    // SAFETY: each list has as many places as its number says.
    let told = unsafe { QueryDisplayConfig(which, &mut count, to, &mut modes, modes_to, None) };
    paths.truncate(count as usize);
    (told == ERROR_SUCCESS).then_some(paths)
}

/// A question to the display configuration, or an order.
///
/// # Safety
/// It is `repr(C)`, begins with a `DISPLAYCONFIG_DEVICE_INFO_HEADER`, may have any bits after it, and is as long as
/// Windows has it for `KIND`.
unsafe trait Packet: Default {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE;
}

/// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO`.
#[repr(C)]
#[derive(Default)]
struct Colour {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    /// From the lowest: whether it can, whether it is on, for a wide gamut only, forbidden.
    bits: u32,
    encoding: i32,
    depth: u32,
}

/// `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2`, since Windows 11 24H2, which tells HDR from a wide gamut.
#[repr(C)]
#[derive(Default)]
struct Colour2 {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    /// The fourth says that a policy forbids it, the fifth that it can HDR, the sixth that the person turned it on.
    bits: u32,
    encoding: i32,
    depth: u32,
    mode: i32,
}

/// `DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE`.
#[repr(C)]
#[derive(Default)]
struct SetColour {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    on: u32,
}

/// `DISPLAYCONFIG_SET_HDR_STATE`, since Windows 11 24H2.
#[repr(C)]
#[derive(Default)]
struct SetHdr {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    on: u32,
}

// SAFETY: for each, the structure of that name in `wingdi.h`.
unsafe impl Packet for DISPLAYCONFIG_SOURCE_DEVICE_NAME {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
}
// SAFETY: as above.
unsafe impl Packet for DISPLAYCONFIG_TARGET_DEVICE_NAME {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
}
// SAFETY: as above.
unsafe impl Packet for Colour {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
}
// SAFETY: as above.
unsafe impl Packet for Colour2 {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(15);
}
// SAFETY: as above.
unsafe impl Packet for SetColour {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE;
}
// SAFETY: as above.
unsafe impl Packet for SetHdr {
    const KIND: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(16);
}

fn headed<T: Packet>(
    packet: &mut T,
    adapter: LUID,
    id: u32,
) -> *mut DISPLAYCONFIG_DEVICE_INFO_HEADER {
    let header = (&raw mut *packet).cast();
    let about = DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: T::KIND,
        size: size_of::<T>() as u32,
        adapterId: adapter,
        id,
    };
    // SAFETY: a `Packet` begins with its header, and this is the only way to it.
    unsafe { *header = about };
    header
}

fn ask<T: Packet>(adapter: LUID, id: u32) -> Option<T> {
    let mut packet = T::default();
    let header = headed(&mut packet, adapter, id);
    // SAFETY: the header says which kind it is and how long, and the pointer is to the whole.
    let told = unsafe { DisplayConfigGetDeviceInfo(header) };
    (told == 0).then_some(packet)
}

fn order<T: Packet>(mut packet: T, adapter: LUID, id: u32) -> bool {
    let header = headed(&mut packet, adapter, id);
    // SAFETY: as in `ask`.
    unsafe { DisplayConfigSetDeviceInfo(header) == 0 }
}

/// The part of the desktop it shows.
fn shown(path: &DISPLAYCONFIG_PATH_INFO) -> Option<Vec<u16>> {
    let source = &path.sourceInfo;
    let shown: DISPLAYCONFIG_SOURCE_DEVICE_NAME = ask(source.adapterId, source.id)?;
    Some(until_nul(&shown.viewGdiDeviceName).to_vec())
}

fn target(path: &DISPLAYCONFIG_PATH_INFO, device: Vec<u16>, old: &[Target]) -> Option<Target> {
    let info = &path.targetInfo;
    let name: DISPLAYCONFIG_TARGET_DEVICE_NAME = ask(info.adapterId, info.id)?;
    let path = words(&name.monitorDevicePath);
    let current = mode(&device, ENUM_CURRENT_SETTINGS);
    let now = current.map_or((0, 0, 0), |m| {
        (m.dmPelsWidth, m.dmPelsHeight, m.dmDisplayFrequency)
    });
    let same = |o: &&Target| o.path == path && o.device == device;
    let known = old.iter().find(same);
    let built_in = [
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
    ];
    Some(Target {
        sure: true,
        adapter: info.adapterId,
        id: info.id,
        model: words(&name.monitorFriendlyDeviceName),
        built_in: built_in.contains(&name.outputTechnology),
        link: link(name.outputTechnology),
        spec: match known {
            Some(old) => old.spec.clone(),
            None => path.as_deref().and_then(spec).unwrap_or_default(),
        },
        rates: match known {
            Some(old) if old.now == now => old.rates.clone(),
            _ => rates(&device, now),
        },
        hdr: hdr(info.adapterId, info.id),
        device,
        path,
        now,
    })
}

fn link(how: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> Option<Text> {
    Some(match how {
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI => Text::same("HDMI"),
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL => Text::same("DisplayPort"),
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL => Text::same("USB4"),
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI => Text::same("DVI"),
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15 => Text::same("VGA"),
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST => Text::new("无线投屏", "Wireless display"),
        _ => return None,
    })
}

/// The EDID, which Windows keeps in the registry by the monitor's path: `\\?\DISPLAY#AUS27FE#5&27…#{…}`.
fn spec(path: &str) -> Option<Spec> {
    let mut parts = path.split('#').skip(1);
    let (kind, one) = (parts.next()?, parts.next()?);
    let key = format!(r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{kind}\{one}\Device Parameters");
    let key = wide(&key);
    let mut bytes = vec![0u8; MAX_EDID];
    let mut size = MAX_EDID as u32;
    // SAFETY: the name ends with a nul, and `size` says how much room there is.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(key.as_ptr()),
            w!("EDID"),
            RRF_RT_REG_BINARY,
            None,
            Some(bytes.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let read = (read == ERROR_SUCCESS).then_some(size as usize)?;
    edid::read(bytes.get(..read)?)
}

fn mode(device: &[u16], which: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let device = ended(device);
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let flags = ENUM_DISPLAY_SETTINGS_FLAGS(0);
    // SAFETY: the name ends with a nul, and `mode` says how long it is.
    let told = unsafe { EnumDisplaySettingsExW(PCWSTR(device.as_ptr()), which, &mut mode, flags) };
    told.as_bool().then_some(mode)
}

fn rates(device: &[u16], (wide, tall, now): (u32, u32, u32)) -> Vec<u32> {
    let all = (0..).map_while(|n| mode(device, ENUM_DISPLAY_SETTINGS_MODE(n)));
    let fits = all.filter(|m| {
        // SAFETY: for a display it is this part of the union that Windows fills.
        let flags = unsafe { m.Anonymous2.dmDisplayFlags };
        (m.dmPelsWidth, m.dmPelsHeight) == (wide, tall) && flags & DM_INTERLACED.0 == 0
    });
    whole(fits.map(|m| m.dmDisplayFrequency).collect(), now)
}

/// In order, each once. Of two such as 59 and 60, which are 59.94 and 60, the one above, unless the other is on.
fn whole(mut rates: Vec<u32>, now: u32) -> Vec<u32> {
    // 0 and 1 stand for whatever the hardware does.
    rates.retain(|r| *r > 1);
    rates.sort_unstable();
    rates.dedup();
    let all = rates.clone();
    rates.retain(|r| *r == now || !(all.contains(&(r + 1)) && r % 10 == 9));
    rates
}

/// Drives a part of the desktop at `rate`, with the rest as it is: until the person signs out, or for good with `keep`.
pub fn set_rate(device: &[u16], rate: u32, keep: bool) -> bool {
    let Some(mut mode) = mode(device, ENUM_CURRENT_SETTINGS) else {
        return false;
    };
    mode.dmDisplayFrequency = rate;
    let device = ended(device);
    let change = |how: CDS_TYPE| {
        // SAFETY: the name ends with a nul, and `mode` is as Windows gave it, but for a number.
        let done = unsafe {
            ChangeDisplaySettingsExW(PCWSTR(device.as_ptr()), Some(&mode), None, how, None)
        };
        done == DISP_CHANGE_SUCCESSFUL
    };
    change(CDS_TEST)
        && change(if keep {
            CDS_UPDATEREGISTRY
        } else {
            CDS_TYPE(0)
        })
}

fn hdr(adapter: LUID, id: u32) -> Option<bool> {
    if let Some(colour) = ask::<Colour2>(adapter, id) {
        let (forbidden, can, on) = (colour.bits & 8, colour.bits & 16, colour.bits & 32);
        return (can != 0 && forbidden == 0).then_some(on != 0);
    }
    let colour: Colour = ask(adapter, id)?;
    let (can, on, forbidden) = (colour.bits & 1, colour.bits & 2, colour.bits & 8);
    (can != 0 && forbidden == 0).then_some(on != 0)
}

impl Target {
    pub fn set_hdr(&self, on: bool) -> bool {
        let on = u32::from(on);
        let (new, old) = (Default::default(), Default::default());
        // The older order would turn on a wide gamut where there is the newer one.
        if ask::<Colour2>(self.adapter, self.id).is_some() {
            order(SetHdr { header: new, on }, self.adapter, self.id)
        } else {
            order(SetColour { header: old, on }, self.adapter, self.id)
        }
    }
}

/// All of them, until a key or the mouse.
pub fn screens_off(ready: impl FnOnce(bool)) {
    const OFF: LPARAM = LPARAM(2);
    let (x, y, size) = (0, 0, 0);
    // SAFETY: a window of a class of Windows' own, made, used and destroyed on this thread and never shown. What it is
    // told is what Windows does with it for every window.
    unsafe {
        let (none, plain) = (WINDOW_EX_STYLE(0), WINDOW_STYLE(0));
        let made = CreateWindowExW(
            none,
            w!("STATIC"),
            None,
            plain,
            x,
            y,
            size,
            size,
            None,
            None,
            None,
            None,
        );
        ready(made.is_ok());
        if let Ok(window) = made {
            std::thread::sleep(HANDS_OFF);
            DefWindowProcW(window, WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), OFF);
            let _ = DestroyWindow(window);
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn ended(name: &[u16]) -> Vec<u16> {
    name.iter().copied().chain([0]).collect()
}

pub fn until_nul(wide: &[u16]) -> &[u16] {
    wide.split(|c| *c == 0).next().unwrap_or_default()
}

/// None when there are none. A monitor may say anything of itself, and the host refuses control characters.
fn words(wide: &[u16]) -> Option<String> {
    let text = String::from_utf16_lossy(until_nul(wide));
    let plain: String = text.chars().filter(|c| !c.is_control()).collect();
    let plain = plain.trim();
    (!plain.is_empty()).then(|| plain.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_monitor_says_of_itself_is_made_plain() {
        let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(
            words(&wide(" XG27\u{7}ACS \0rest")).as_deref(),
            Some("XG27ACS")
        );
        assert_eq!(words(&wide("\0rest")), None);
        assert_eq!(words(&[]), None);
        assert_eq!(until_nul(&wide("ab")), wide("ab"));
    }

    #[test]
    fn one_that_is_not_sure_is_not_put_beside_another() {
        let on = |device: u16| Target {
            device: vec![device],
            ..Target::default()
        };
        let devices = |all| {
            settled(all)
                .into_iter()
                .map(|t| t.device)
                .collect::<Vec<_>>()
        };
        let (one, none) = (vec![1], vec![]);
        assert_eq!(
            devices(vec![(on(1), true), (on(1), false)]),
            [one.clone(), none]
        );
        assert_eq!(devices(vec![(on(1), true), (on(1), true)]), [&one[..]; 2]);
        assert_eq!(devices(vec![(on(2), true), (on(1), false)])[1], one);
    }

    #[test]
    fn the_rates_are_each_there_once() {
        let own = vec![144, 60, 59, 120, 60, 119, 100, 0, 1];
        assert_eq!(whole(own.clone(), 144), [60, 100, 120, 144]);
        assert_eq!(whole(own, 59), [59, 60, 100, 120, 144]);
        assert_eq!(whole(vec![59], 60), [59]);
    }

    /// Looks at the monitors there are, if any, and changes nothing: the rate they have is only tried on paper.
    #[test]
    fn the_monitors_here_say_what_they_are() {
        // GitHub's machines may not say.
        let first = targets(&[], true).unwrap_or_default();
        for t in &first {
            println!(
                "{:?} {:?} {:?} {:?} {:?} hdr {:?}",
                t.model, t.link, t.spec, t.now, t.rates, t.hdr
            );
            // The one that is on may be none to choose, as where every other line is left out.
            assert!(t.rates.is_sorted() && t.rates.iter().all(|r| *r > 1));
        }
        assert!(targets(&first, false).unwrap_or_default() == first);
        assert!(!set_rate(&wide(r"\\.\NONE"), 60, false));
    }

    /// Goes to another refresh rate for some seconds and back, and HDR on and off, on the first monitor here.
    #[test]
    #[ignore = "the screen goes dark for some seconds, four times"]
    fn the_first_monitor_here_takes_a_rate_and_hdr() {
        let wait = || std::thread::sleep(Duration::from_secs(4));
        let first = || targets(&[], true).unwrap().swap_remove(0);
        let was = first();
        let before = was.now.2;
        if let Some(other) = was.rates.iter().rev().find(|r| **r != before) {
            assert!(set_rate(&was.device, *other, false));
            wait();
            let there = first().now.2;
            assert!(set_rate(&was.device, before, false));
            wait();
            println!("{before} -> {there} -> {}", first().now.2);
            assert_eq!((there, first().now.2), (*other, before));
        }
        if let Some(on) = was.hdr {
            assert!(was.set_hdr(!on));
            wait();
            let there = first().hdr;
            assert!(first().set_hdr(on));
            wait();
            println!("hdr {on} -> {there:?} -> {:?}", first().hdr);
            assert_eq!((there, first().hdr), (Some(!on), Some(on)));
        }
    }
}
