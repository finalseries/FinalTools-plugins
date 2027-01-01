//! Present device descriptions and network link properties, never addresses or device identifiers.
#![allow(unsafe_code)]

use super::library::function;
use super::{detail, public, Inventory, Rows};
use crate::processes::copy::Names;
use crate::words;
use gpui::SharedString;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows::core::{s, w, GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::*;
use windows::Win32::Foundation::{DEVPROPKEY, HANDLE, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::NetworkManagement::WiFi::*;

fn text(buf: &[u16]) -> String {
    String::from_utf16_lossy(buf.split(|n| *n == 0).next().unwrap_or_default())
        .trim()
        .to_owned()
}

fn property(node: u32, key: &DEVPROPKEY) -> Option<String> {
    let mut buf = [0u16; 512];
    let mut len = size_of_val(&buf) as u32;
    let mut kind = DEVPROPTYPE::default();
    // SAFETY: the output buffer holds len bytes, all pointers live through the call.
    let status = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            key,
            &mut kind,
            Some(buf.as_mut_ptr().cast()),
            &mut len,
            0,
        )
    };
    if status != CR_SUCCESS || kind != DEVPROP_TYPE_STRING {
        return None;
    }
    let name = text(&buf);
    (!name.is_empty()).then_some(name)
}

/// The day a driver is of.
fn driver_day(node: u32) -> Option<SharedString> {
    let (mut ticks, mut len) = (0_u64, size_of::<u64>() as u32);
    let mut kind = DEVPROPTYPE::default();
    let key = &DEVPKEY_Device_DriverDate;
    let to = Some((&raw mut ticks).cast());
    // SAFETY: a FILETIME is as long as that, and its type is looked at before it is used.
    let status = unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, to, &mut len, 0) };
    let is = status == CR_SUCCESS && kind == DEVPROP_TYPE_FILETIME && ticks > 0;
    let text = is.then(|| crate::time::text(crate::time::since_1970(ticks)))?;
    Some(text.split(' ').next()?.to_owned().into())
}

/// What Windows has to say against a device, by its number.
fn problem(node: u32) -> Option<u32> {
    let (mut status, mut problem) = (Default::default(), Default::default());
    // SAFETY: two places that outlive the call.
    let read = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) };
    (read == CR_SUCCESS && status.0 & DN_HAS_PROBLEM.0 != 0).then_some(problem.0)
}

fn is_version(text: &str) -> bool {
    text.split('.').all(|n| n.parse::<u32>().is_ok())
}

/// Those drivers that did not come with Windows, and what does not work.
fn driver(node: u32, names: &Names, all: &mut BTreeSet<[SharedString; 5]>, info: &mut Inventory) {
    let get = |key| property(node, key);
    // That of the driver and not the one of the device, which a person may have given it.
    let name = get(&DEVPKEY_Device_DriverDesc).or_else(|| get(&DEVPKEY_Device_DeviceDesc));
    let name = name.map_or_else(|| words::SYS_UNKNOWN_DEVICE.text(), |n| public(&n, names));
    let class = get(&DEVPKEY_Device_Class).unwrap_or_default();
    if let Some(number) = problem(node) {
        let what = match number {
            1 | 18 | 28 => words::SYS_PROBLEM_DRIVER,
            10 | 43 => words::SYS_PROBLEM_STOPPED,
            22 => words::SYS_PROBLEM_OFF,
            _ => words::SYS_PROBLEM,
        };
        let code = words::SYS_CODE.with(&[&number.to_string()]);
        let row = vec![
            name.clone(),
            public(&class, names),
            detail(&what.text(), &code),
        ];
        info.problems.push(row);
    }
    let Some(maker) = get(&DEVPKEY_Device_DriverProvider) else {
        return;
    };
    if maker == "Microsoft" {
        info.of_windows += 1;
        return;
    }
    let version = get(&DEVPKEY_Device_DriverVersion).filter(|v| is_version(v));
    all.insert([
        name,
        public(&class, names),
        public(&maker, names),
        version.unwrap_or_default().into(),
        driver_day(node).unwrap_or_default(),
    ]);
}

fn pcie(node: u32, pid: u32) -> Option<u32> {
    // The PCI bus driver publishes these link properties in pciprop.h.
    let key = DEVPROPKEY {
        fmtid: GUID::from_u128(0x3ab22e31_8264_4b4e_9af5_a8d2d8e33e62),
        pid,
    };
    let mut kind = DEVPROPTYPE::default();
    let mut n = 0u32;
    let mut len = 4;
    // SAFETY: a single DWORD, checked against the returned type and length.
    let status = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &key,
            &mut kind,
            Some((&raw mut n).cast()),
            &mut len,
            0,
        )
    };
    (status == CR_SUCCESS && kind == DEVPROP_TYPE_UINT32 && len == 4).then_some(n)
}

fn link(node: u32, pid: u32) -> Option<String> {
    let generation = pcie(node, pid)?;
    let width = pcie(node, pid + 1)?;
    ((1..=7).contains(&generation) && (1..=32).contains(&width))
        .then(|| format!("PCIe {generation}.0 ×{width}"))
}

fn present() -> Option<Vec<u16>> {
    let flag = CM_GETIDLIST_FILTER_PRESENT;
    for _ in 0..3 {
        let mut length = 0;
        // SAFETY: no filter, CM writes a size followed by a bounded MULTI_SZ.
        unsafe {
            if CM_Get_Device_ID_List_SizeW(&mut length, PCWSTR::null(), flag) != CR_SUCCESS
                || length > 4_194_304
            {
                return None;
            }
            let mut data = vec![0; length as usize];
            match CM_Get_Device_ID_ListW(PCWSTR::null(), &mut data, flag) {
                CR_BUFFER_SMALL => continue,
                CR_SUCCESS => return Some(data),
                _ => return None,
            }
        }
    }
    None
}

pub(super) fn devices(names: &Names, info: &mut Inventory) {
    let Some(ids) = present() else {
        return;
    };
    let mut counts = BTreeMap::new();
    let mut drivers = BTreeSet::new();
    for id in ids
        .split_inclusive(|v| *v == 0)
        .filter(|id| id.len() > 1 && id.last() == Some(&0))
    {
        let mut node = 0;
        // SAFETY: id ends with NUL and is used only for this lookup.
        if unsafe { CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) }
            != CR_SUCCESS
        {
            continue;
        }
        driver(node, names, &mut drivers, info);
        let get = |key| property(node, key);
        let Some(class) = get(&DEVPKEY_Device_Class) else {
            continue;
        };
        let class = class.to_ascii_lowercase();
        if !matches!(
            class.as_str(),
            "display"
                | "computeaccelerator"
                | "neuralprocessor"
                | "scsiadapter"
                | "net"
                | "securitydevices"
                | "audioendpoint"
                | "media"
                | "keyboard"
                | "mouse"
                | "bluetooth"
                | "camera"
                | "image"
                | "printer"
                | "printqueue"
                | "hidclass"
                | "xnausb"
                | "xboxperipheral"
                | "usbdevice"
                | "usb"
        ) {
            continue;
        }
        // PCI often reports the same generic VGA description for every display adapter.
        let (first, fallback) = if matches!(
            class.as_str(),
            "display" | "net" | "scsiadapter" | "computeaccelerator"
        ) {
            (
                &DEVPKEY_Device_DriverDesc,
                &DEVPKEY_Device_BusReportedDeviceDesc,
            )
        } else {
            (
                &DEVPKEY_Device_BusReportedDeviceDesc,
                &DEVPKEY_Device_DriverDesc,
            )
        };
        let Some(name) = get(&DEVPKEY_Device_FriendlyName)
            .or_else(|| get(first))
            .or_else(|| get(fallback))
        else {
            continue;
        };
        if name.contains('\\') || name.starts_with('@') {
            continue;
        }
        let clean = public(&name, names);
        if text(id).starts_with("PCI") {
            if let Some(now) = link(node, 9) {
                let most = link(node, 11).unwrap_or_default();
                info.links.push((clean.clone(), now.into(), most.into()));
            }
        }
        let radio = class == "bluetooth"
            && (text(id).starts_with("USB")
                || get(&DEVPKEY_Device_Service).is_some_and(|v| v.eq_ignore_ascii_case("BTHUSB")));
        let clean = if radio || matches!(class.as_str(), "computeaccelerator" | "neuralprocessor") {
            let mut device = clean;
            if let Some(maker) = get(&DEVPKEY_Device_Manufacturer).filter(|s| {
                !s.contains(['\\', '@']) && !name.to_lowercase().contains(&s.to_lowercase())
            }) {
                device = detail(&device, &public(&maker, names));
            }
            if let Some(version) = get(&DEVPKEY_Device_DriverVersion).filter(|v| is_version(v)) {
                device = detail(&device, &words::SYS_DEVICE_DRIVER.with(&[&version]));
            }
            device
        } else {
            clean
        };
        let label = match class.as_str() {
            "computeaccelerator" | "neuralprocessor" => {
                info.cpu.push((words::SYS_NPU.text(), clean));
                continue;
            }
            "bluetooth" if radio => words::SYS_RADIO,
            "display" => continue,
            "securitydevices" => {
                let key = text(id).to_ascii_uppercase();
                if key.starts_with(r"ACPI\MSFT0101\") || key.starts_with(r"ACPI\PNP0C31\") {
                    info.tpm.get_or_insert(clean);
                }
                continue;
            }
            "audioendpoint" if text(id).contains("{0.0.1.") => words::SYS_AUDIO_IN,
            "audioendpoint" => words::SYS_AUDIO_OUT,
            "media" => words::SYS_SOUND,
            "keyboard" => words::SYS_KEYBOARD,
            "mouse" => words::SYS_MOUSE,
            "bluetooth" => words::SYS_BLUETOOTH,
            "camera" | "image" => words::SYS_CAMERA,
            "printer" | "printqueue" => words::SYS_PRINTER,
            "xnausb" | "xboxperipheral" => words::SYS_PAD,
            "hidclass"
                if get(&DEVPKEY_Device_Service)
                    .is_some_and(|s| s.eq_ignore_ascii_case("HidGame"))
                    || name.to_ascii_lowercase().contains("game controller")
                    || name.contains(&*words::SYS_PAD.text()) =>
            {
                words::SYS_PAD
            }
            "usbdevice" => words::SYS_USB,
            "usb" if get(&DEVPKEY_Device_BusReportedDeviceDesc).is_some() => words::SYS_USB,
            _ => continue,
        };
        *counts.entry((label.text(), clean)).or_insert(0usize) += 1;
    }
    info.drivers = drivers.into_iter().map(Vec::from).collect();
    for ((label, name), count) in counts {
        let value = if count > 1 {
            words::SYS_MULTIPLE.with(&[&name, &count.to_string()])
        } else {
            name
        };
        match info.peripherals.last_mut().filter(|(of, _)| *of == label) {
            Some((_, all)) => all.push(value),
            None => info.peripherals.push((label, vec![value])),
        }
    }
}

// SAFETY: T must match the requested output or its prefix and allow every bit pattern.
type WlanOpen = unsafe extern "system" fn(u32, *const c_void, *mut u32, *mut HANDLE) -> u32;
type WlanQuery = unsafe extern "system" fn(
    HANDLE,
    *const GUID,
    WLAN_INTF_OPCODE,
    *const c_void,
    *mut u32,
    *mut *mut c_void,
    *mut WLAN_OPCODE_VALUE_TYPE,
) -> u32;
type WlanClose = unsafe extern "system" fn(HANDLE, *const c_void) -> u32;
type WlanFree = unsafe extern "system" fn(*const c_void);

unsafe fn wlan<T: Copy>(guid: &GUID, op: WLAN_INTF_OPCODE) -> Option<T> {
    let mut handle = HANDLE::default();
    let (mut version, mut len, mut data) = (0, 0, std::ptr::null_mut());
    // SAFETY: both callers request only integer records. Check length and copy before freeing.
    unsafe {
        let wlan = w!("wlanapi.dll");
        let open: WlanOpen = function(wlan, s!("WlanOpenHandle"))?;
        let query: WlanQuery = function(wlan, s!("WlanQueryInterface"))?;
        let close: WlanClose = function(wlan, s!("WlanCloseHandle"))?;
        let free: WlanFree = function(wlan, s!("WlanFreeMemory"))?;
        if open(2, null(), &mut version, &mut handle) != 0 {
            return None;
        }
        let status = query(handle, guid, op, null(), &mut len, &mut data, null_mut());
        close(handle, null());
        if status != 0 || data.is_null() {
            return None;
        }
        let pair = (len as usize >= size_of::<T>()).then(|| data.cast::<T>().read_unaligned());
        free(data);
        pair
    }
}

pub(super) fn wireless(guid: &GUID, rows: &mut Rows) {
    // SAFETY: current_connection returns a WLAN_CONNECTION_ATTRIBUTES record.
    let Some(attr) =
        (unsafe { wlan::<WLAN_CONNECTION_ATTRIBUTES>(guid, wlan_intf_opcode_current_connection) })
    else {
        rows.push((words::SYS_WIFI_NAME.text(), words::UNAVAILABLE.text()));
        return;
    };
    let a = attr.wlanAssociationAttributes;
    if let Some(bytes) = a.dot11Ssid.ucSSID.get(..a.dot11Ssid.uSSIDLength as usize) {
        let name = crate::metrics::outside::Outside::of(&String::from_utf8_lossy(bytes), 32);
        rows.push((words::SYS_WIFI_NAME.text(), name.shown().into()));
    }
    rows.push((
        "BSSID".into(),
        a.dot11Bssid
            .iter()
            .map(|n| format!("{n:02X}"))
            .collect::<Vec<_>>()
            .join(":")
            .into(),
    ));
    let secure = attr.wlanSecurityAttributes.bSecurityEnabled.as_bool();
    rows.push((
        words::SYS_WIFI_SECURITY.text(),
        if secure {
            words::SYS_PROTECTED
        } else {
            words::SYS_OPEN_NET
        }
        .text(),
    ));
}

// Windows 11 24H2's location-independent query, including the first link when available.
fn quality(guid: &GUID) -> Option<gpui::SharedString> {
    const REALTIME: WLAN_INTF_OPCODE = WLAN_INTF_OPCODE(19);
    // SAFETY: six DWORDs followed by the first link's padded ID, MHz, bandwidth and RSSI.
    let q = unsafe { wlan::<[u32; 10]>(guid, REALTIME) }?;
    let (phy, signal) = (q[0], q[1]);
    let mode = match phy {
        4 => "802.11a",
        5 => "802.11b",
        6 => "802.11g",
        7 => "Wi-Fi 4",
        8 => "Wi-Fi 5",
        10 => "Wi-Fi 6",
        11 => "Wi-Fi 7",
        _ => "Wi-Fi",
    };
    let text = (signal <= 100).then(|| words::SYS_WIFI.with(&[mode, &signal.to_string()]))?;
    if q[5] > 0 && (2000..=7200).contains(&q[7]) {
        Some(detail(
            &text,
            &words::SYS_RADIO_LINK.with(&[
                &q[7].to_string(),
                &q[8].to_string(),
                &(q[9] as i32).to_string(),
            ]),
        ))
    } else {
        Some(text)
    }
}

/// One that is connected.
pub(super) struct Adapter {
    pub name: SharedString,
    pub is_wireless: bool,
    /// How fast it is connected, in bits a second.
    pub speed: Option<u64>,
    pub rows: Rows,
}

pub(super) fn bits(of: u64) -> SharedString {
    match of {
        1_000_000_000.. => format!("{} Gbps", of as f64 / 1e9).into(),
        _ => format!("{} Mbps", of as f64 / 1e6).into(),
    }
}

pub(super) fn links(names: &Names, info: &mut Inventory) {
    let mut table = std::ptr::null_mut();
    // SAFETY: Windows returns NumEntries contiguous rows. Copy only non-identifying fields, then release.
    let links = unsafe {
        if GetIfTable2(&mut table) != NO_ERROR || table.is_null() {
            return;
        }
        let data: &[MIB_IF_ROW2] = std::slice::from_raw_parts(
            (&raw const (*table).Table).cast(),
            (*table).NumEntries as usize,
        );
        let result = data
            .iter()
            .filter(|r| r.InterfaceAndOperStatusFlags._bitfield & 1 != 0)
            .map(|r| {
                (
                    text(&r.Description),
                    r.OperStatus == IfOperStatusUp,
                    r.Type,
                    r.InterfaceGuid,
                    r.ReceiveLinkSpeed,
                    r.TransmitLinkSpeed,
                )
            })
            .collect::<Vec<_>>();
        FreeMibTable(table.cast());
        result
    };
    for (name, active, kind, id, down, up) in links {
        let name = public(&name, names);
        if !active {
            info.unused_adapters.push(name);
            continue;
        }
        let is_known = |n: u64| n > 0 && n != u64::MAX;
        let speed = (is_known(down) && is_known(up)).then_some(down);
        let is_wireless = kind == IF_TYPE_IEEE80211;
        let mut rows = Rows::new();
        if speed.is_some() {
            let text = match down == up {
                true => bits(down),
                false => words::SYS_DUPLEX.with(&[&bits(down), &bits(up)]),
            };
            rows.push((words::SYS_LINK_SPEED.text(), text));
        }
        if is_wireless {
            rows.push((
                "Wi-Fi".into(),
                quality(&id).unwrap_or_else(|| words::UNAVAILABLE.text()),
            ));
        }
        info.adapters.push(Adapter {
            name,
            is_wireless,
            speed,
            rows,
        });
    }
}
