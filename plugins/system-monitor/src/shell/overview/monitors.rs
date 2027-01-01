//! Active paths, colour capabilities and the physical dimensions cached by Windows.
#![allow(unsafe_code)]
use windows::core::{s, w, BOOL, HSTRING, PCWSTR};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, POINT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

use gpui::SharedString;

use super::library::function;
use super::{public, Rows};
use crate::processes::copy::Names;
use crate::words;

#[repr(C)]
#[derive(Default)]
struct ColorInfo {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    flags: u32,
    encoding: i32,
    depth: u32,
    mode: i32,
}

fn text(buf: &[u16]) -> String {
    String::from_utf16_lossy(buf.split(|n| *n == 0).next().unwrap_or_default())
}

/// One that is on, and what can be said of it.
#[derive(Default)]
pub(super) struct Monitor {
    pub name: SharedString,
    /// From corner to corner.
    pub inches: Option<f64>,
    pub size: Option<SharedString>,
    pub rate: Option<SharedString>,
    pub link: &'static str,
    pub rows: Rows,
}

/// What the screen says of itself, as Windows keeps it. It has a serial number, too, which is not looked at.
fn edid(path: &str) -> Option<[u8; 128]> {
    let mut parts = path.split('#').skip(1);
    let (model, device) = (parts.next()?, parts.next()?);
    let key = HSTRING::from(format!(
        r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{model}\{device}\Device Parameters"
    ));
    let mut bytes = [0u8; 4096];
    let mut size = bytes.len() as u32;
    // SAFETY: Windows can write up to size bytes into this buffer.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &key,
            w!("EDID"),
            RRF_RT_REG_BINARY,
            None,
            Some(bytes.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let edid: [u8; 128] = *bytes.first_chunk()?;
    let sum = edid.iter().copied().fold(0u8, u8::wrapping_add);
    (status == ERROR_SUCCESS && size >= 128 && sum == 0).then_some(edid)
}

pub(super) fn about(edid: &[u8; 128], monitor: &mut Monitor) {
    let (x, y) = (edid[21], edid[22]);
    if x > 0 && y > 0 {
        let inches = f64::from(x).hypot(f64::from(y)) / 2.54;
        monitor.inches = Some(inches);
        let text = words::SYS_INCH.with(&[&format!("{inches:.1}"), &x.to_string(), &y.to_string()]);
        monitor.rows.push((words::SYS_SIZE.text(), text));
    }
    // The first way of being driven is the one it is made for, unless it is none at all.
    if edid[54] != 0 || edid[55] != 0 {
        let of = |low: usize, high: usize| u32::from(edid[low]) | u32::from(edid[high] & 0xf0) << 4;
        let (wide, high) = (of(56, 58), of(59, 61));
        let text = words::OVERVIEW_SIZE.with(&[&wide.to_string(), &high.to_string()]);
        monitor.rows.push((words::SYS_NATIVE.text(), text));
    }
    if edid[17] > 0 {
        let year = 1990 + u32::from(edid[17]);
        monitor
            .rows
            .push((words::SYS_MADE_IN.text(), year.to_string().into()));
    }
}

type Count = unsafe extern "system" fn(HMONITOR, *mut u32) -> BOOL;
type Physical = unsafe extern "system" fn(HMONITOR, u32, *mut PHYSICAL_MONITOR) -> BOOL;
type Bright = unsafe extern "system" fn(HANDLE, *mut u32, *mut u32, *mut u32) -> i32;
type Done = unsafe extern "system" fn(u32, *const PHYSICAL_MONITOR) -> BOOL;

fn brightness(monitor: HMONITOR) -> Option<u32> {
    let mut count = 0;
    let mut physical = [PHYSICAL_MONITOR::default()];
    // SAFETY: only query a one-to-one mapping. Release the monitor even on a failed read.
    unsafe {
        let dxva = w!("dxva2.dll");
        let many: Count = function(dxva, s!("GetNumberOfPhysicalMonitorsFromHMONITOR"))?;
        let get: Physical = function(dxva, s!("GetPhysicalMonitorsFromHMONITOR"))?;
        let bright: Bright = function(dxva, s!("GetMonitorBrightness"))?;
        let done: Done = function(dxva, s!("DestroyPhysicalMonitors"))?;
        many(monitor, &mut count).ok().ok()?;
        if count != 1 {
            return None;
        }
        get(monitor, 1, physical.as_mut_ptr()).ok().ok()?;
        let (mut low, mut now, mut high) = (0, 0, 0);
        let ok = bright(physical[0].hPhysicalMonitor, &mut low, &mut now, &mut high);
        let _ = done(1, physical.as_ptr());
        if ok == 0 || high <= low || !(low..=high).contains(&now) {
            return None;
        }
        Some((100 * u64::from(now - low) / u64::from(high - low)) as u32)
    }
}

pub(super) fn read(names: &Names, all: &mut Vec<Monitor>) {
    let (mut count, mut modes) = (0, 0);
    let flags = QDC_ONLY_ACTIVE_PATHS;
    // SAFETY: both sizes are outputs, and the two arrays are allocated accordingly.
    if unsafe { GetDisplayConfigBufferSizes(flags, &mut count, &mut modes) } != ERROR_SUCCESS {
        return;
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); count as usize];
    let mut list = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
    if unsafe {
        QueryDisplayConfig(
            flags,
            &mut count,
            paths.as_mut_ptr(),
            &mut modes,
            list.as_mut_ptr(),
            None,
        )
    } != ERROR_SUCCESS
    {
        return;
    }
    for (i, path) in paths.iter().take(count as usize).enumerate() {
        let to = &path.targetInfo;
        let from = &path.sourceInfo;
        let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: to.adapterId,
                id: to.id,
            },
            ..Default::default()
        };
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: from.adapterId,
                id: from.id,
            },
            ..Default::default()
        };
        let mut color = ColorInfo {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(15),
                size: size_of::<ColorInfo>() as u32,
                adapterId: to.adapterId,
                id: to.id,
            },
            ..Default::default()
        };
        // SAFETY: each header is first in its repr(C) packet and describes its exact size and type.
        let (named, found, colored) = unsafe {
            (
                DisplayConfigGetDeviceInfo(&mut name.header) == 0,
                DisplayConfigGetDeviceInfo(&mut source.header) == 0,
                DisplayConfigGetDeviceInfo(&mut color.header) == 0,
            )
        };
        let model = text(&name.monitorFriendlyDeviceName);
        let mut monitor = Monitor {
            name: match named && !model.is_empty() {
                true => public(&model, names),
                false => words::SYS_MONITOR.with(&[&(i + 1).to_string()]),
            },
            ..Monitor::default()
        };
        if let Some(edid) = named
            .then(|| edid(&text(&name.monitorDevicePath)))
            .flatten()
        {
            about(&edid, &mut monitor);
        }
        let rows = &mut monitor.rows;
        let link = match to.outputTechnology {
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI => "HDMI",
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL => "DisplayPort",
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED => "eDP",
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL => "USB · DisplayPort",
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI => "DVI",
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15 => "VGA",
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST => "Miracast",
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS => "LVDS",
            _ => "",
        };
        if !link.is_empty() {
            rows.push((words::SYS_LINK.text(), link.into()));
        }
        monitor.link = link;
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // SAFETY: the source name is terminated by Windows, and mode has dmSize bytes.
        if found
            && unsafe {
                EnumDisplaySettingsW(
                    PCWSTR(source.viewGdiDeviceName.as_ptr()),
                    ENUM_CURRENT_SETTINGS,
                    &mut mode,
                )
            }
            .as_bool()
        {
            let (x, y) = (mode.dmPelsWidth.to_string(), mode.dmPelsHeight.to_string());
            let hz = to.refreshRate;
            let rate = if hz.Denominator > 0 && hz.Numerator > 0 {
                f64::from(hz.Numerator) / f64::from(hz.Denominator)
            } else {
                f64::from(mode.dmDisplayFrequency)
            };
            let size = words::OVERVIEW_SIZE.with(&[&x, &y]);
            rows.push((words::SYS_RESOLUTION.text(), size.clone()));
            monitor.size = Some(size);
            if rate > 1. {
                let rate = format!("{rate:.2}");
                let rate = rate.trim_end_matches('0').trim_end_matches('.');
                let rate = SharedString::from(format!("{rate} Hz"));
                rows.push((words::SYS_RATE.text(), rate.clone()));
                monitor.rate = Some(rate);
            }
            // SAFETY: a monitor turned by a quarter says so here.
            let turned = unsafe { mode.Anonymous1.Anonymous2.dmDisplayOrientation };
            if turned != DMDO_DEFAULT {
                rows.push((
                    words::SYS_TURNED.text(),
                    format!("{}\u{b0}", turned.0 * 90).into(),
                ));
            }
            // SAFETY: for display settings the position member of the union applies.
            let pos = unsafe { mode.Anonymous1.Anonymous2.dmPosition };
            let mut dpi = 96;
            let mut dy = 96;
            // SAFETY: point is passed by value and both output pointers remain valid.
            unsafe {
                let monitor = MonitorFromPoint(POINT { x: pos.x, y: pos.y }, MONITOR_DEFAULTTONULL);
                if !monitor.is_invalid() {
                    rows.push((
                        words::SYS_BRIGHT.text(),
                        brightness(monitor).map_or_else(
                            || words::SYS_BRIGHT_MISSING.text(),
                            |n| format!("{n}%").into(),
                        ),
                    ));
                }
                if !monitor.is_invalid()
                    && GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dy).is_ok()
                {
                    rows.push((
                        words::SYS_SCALE.text(),
                        format!("{}%", dpi * 100 / 96).into(),
                    ));
                }
            }
        }
        if colored {
            let hdr = if color.flags & 16 == 0 {
                words::SYS_UNSUPPORTED
            } else if color.flags & 32 != 0 {
                words::ON
            } else {
                words::OFF
            };
            rows.push(("HDR".into(), hdr.text()));
            if color.depth > 0 {
                rows.push((
                    words::SYS_DEPTH.text(),
                    format!("{} bit", color.depth).into(),
                ));
            }
        }
        all.push(monitor);
    }
}
