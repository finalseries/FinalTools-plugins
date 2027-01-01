//! Only product and version fields. Do not read machine identifiers or display device paths.
#![allow(unsafe_code)]

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Globalization::{
    GetUserDefaultLocaleName, GetUserDefaultUILanguage, LCIDToLocaleName,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::{IsProcessorFeaturePresent, PF_VIRT_FIRMWARE_ENABLED};
use windows::Win32::System::Time::{GetDynamicTimeZoneInformation, DYNAMIC_TIME_ZONE_INFORMATION};

use super::registry::{self, LM};
use super::{firmware, hardware, monitors, product, public, Hardware, Inventory};
use crate::metrics::outside::{Outside, SHORT};
use crate::processes::copy::Names;
use crate::startup::item::Awake;
use crate::words;

fn string(key: PCWSTR, name: PCWSTR) -> Option<Outside> {
    let mut data = [0u16; 256];
    let mut bytes = size_of_val(&data) as u32;
    // SAFETY: the keys are constant strings, the buffer holds the stated number of bytes.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let end = data.iter().position(|&x| x == 0)?;
    let text = String::from_utf16_lossy(&data[..end]);
    let text = text.trim();
    (!text.is_empty()
        && !matches!(
            text.to_ascii_lowercase().as_str(),
            "default string" | "to be filled by o.e.m." | "base board product name" | "unknown"
        ))
    .then(|| Outside::of(text, SHORT))
}

pub(super) fn read() -> Hardware {
    let os = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let bios = w!(r"HARDWARE\DESCRIPTION\System\BIOS");
    Hardware {
        edition: string(os, w!("EditionID")),
        version: string(os, w!("DisplayVersion")),
        board: string(bios, w!("BaseBoardProduct")),
        bios: string(bios, w!("BIOSVersion")),
    }
}

pub(super) fn minutes() -> u64 {
    // SAFETY: no arguments.
    unsafe { GetTickCount64() / 60_000 }
}

fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut data = 0u32;
    let mut bytes = 4;
    // SAFETY: the writable DWORD and its size live through the call.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast()),
            Some(&mut bytes),
        )
    };
    (result == ERROR_SUCCESS && bytes == 4).then_some(data)
}

/// Whether Windows itself runs on top of a hypervisor, as it does for some of its guards. It then says that there is none
/// to be had.
fn is_guest() -> bool {
    #[cfg(target_arch = "x86_64")]
    return std::arch::x86_64::__cpuid(1).ecx >> 31 == 1;
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// Which one it is among those of its maker, and the program inside it.
fn processor(names: &Names, info: &mut Inventory) {
    let key = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
    for (label, field) in [
        (words::SYS_CPU_ID, "Identifier"),
        (words::SYS_MADE_BY, "VendorIdentifier"),
    ] {
        if let Some(text) = registry::string(LM, key, field) {
            info.cpu.push((label.text(), public(&text, names)));
        }
    }
    let revision = registry::bytes::<8>(LM, key, "Update Revision");
    let revision = revision.map(u64::from_le_bytes).filter(|n| *n > 0);
    if let Some(n) = revision {
        // Intel's is in the upper half, and AMD's in the lower.
        let n = if n >> 32 > 0 { n >> 32 } else { n };
        info.cpu
            .push((words::SYS_MICROCODE.text(), format!("0x{n:X}").into()));
    }
}

pub(super) fn inventory(names: &Names, awake: &Awake) -> Inventory {
    let mut info = Inventory::default();
    let os = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let bios = w!(r"HARDWARE\DESCRIPTION\System\BIOS");
    for (label, name) in [
        (words::SYS_MAKER, w!("BaseBoardManufacturer")),
        (words::SYS_BOARD_VERSION, w!("BaseBoardVersion")),
        (words::SYS_BIOS_VENDOR, w!("BIOSVendor")),
        (words::SYS_BIOS_DATE, w!("BIOSReleaseDate")),
    ] {
        if let Some(s) = string(bios, name) {
            let text = product(&s, names);
            let text = match label {
                words::SYS_BIOS_DATE => super::day(&text),
                _ => text,
            };
            info.board.push((label.text(), text));
        }
    }
    if let Some(seconds) = number(os, w!("InstallDate")).filter(|n| *n > 0) {
        let time = crate::system::local(i64::from(seconds) * 1000);
        info.system
            .push((words::SYS_INSTALL.text(), crate::time::text(time).into()));
    }
    info.revision = number(os, w!("UBR"));
    if let (Some(major), Some(minor)) = (
        number(os, w!("CurrentMajorVersionNumber")),
        number(os, w!("CurrentMinorVersionNumber")),
    ) {
        let build = crate::system::build();
        let revision = info.revision.map(|n| format!(".{n}")).unwrap_or_default();
        info.system.push((
            words::SYS_KERNEL.text(),
            format!("Windows NT {major}.{minor}.{build}{revision}").into(),
        ));
    }
    processor(names, &mut info);
    // Report instruction sets usable by this process, including the OS support needed for AVX.
    #[cfg(target_arch = "x86_64")]
    {
        let features = [
            ("SSE2", is_x86_feature_detected!("sse2")),
            ("SSE3", is_x86_feature_detected!("sse3")),
            ("SSSE3", is_x86_feature_detected!("ssse3")),
            ("SSE4.1", is_x86_feature_detected!("sse4.1")),
            ("SSE4.2", is_x86_feature_detected!("sse4.2")),
            ("AES", is_x86_feature_detected!("aes")),
            ("AVX", is_x86_feature_detected!("avx")),
            ("AVX2", is_x86_feature_detected!("avx2")),
            ("AVX-512F", is_x86_feature_detected!("avx512f")),
            ("FMA", is_x86_feature_detected!("fma")),
            ("BMI1", is_x86_feature_detected!("bmi1")),
            ("BMI2", is_x86_feature_detected!("bmi2")),
            ("SHA", is_x86_feature_detected!("sha")),
        ];
        let names = features
            .into_iter()
            .filter(|(_, yes)| *yes)
            .map(|(name, _)| name)
            .map(Into::into);
        info.isa = names.collect();
    }
    // SAFETY: the feature query takes a constant and no pointers.
    let virt = unsafe { IsProcessorFeaturePresent(PF_VIRT_FIRMWARE_ENABLED) }.as_bool();
    info.cpu.push((
        words::SYS_VIRTUALIZATION.text(),
        match (is_guest(), virt) {
            (true, _) => words::SYS_HYPERVISOR,
            (_, true) => words::ON,
            _ => words::OFF,
        }
        .text(),
    ));
    if let Some(caches) = crate::metrics::sys::chip::caches() {
        for (i, size) in caches.into_iter().enumerate().filter(|(_, v)| *v > 0) {
            info.caches.push((
                words::SYS_CACHE.with(&[&(i + 1).to_string()]),
                crate::performance::units::bytes(size as f64),
            ));
        }
    }
    let mut boot = FirmwareTypeUnknown;
    let mut locale = [0; 85];
    let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: each output is sized for the corresponding API. The firmware read is a copy held by Windows.
    unsafe {
        if GetFirmwareType(&mut boot).is_ok() {
            let mode = if boot == FirmwareTypeUefi {
                "UEFI".into()
            } else if boot == FirmwareTypeBios {
                "BIOS".into()
            } else {
                words::UNAVAILABLE.text()
            };
            info.boot = Some(mode);
        }
        let len = LCIDToLocaleName(u32::from(GetUserDefaultUILanguage()), Some(&mut locale), 0);
        if len > 1 {
            info.system.push((
                words::SYS_LANGUAGE.text(),
                String::from_utf16_lossy(&locale[..len as usize - 1]).into(),
            ));
        }
        let len = GetUserDefaultLocaleName(&mut locale);
        if len > 1 {
            info.system.push((
                words::SYS_LANG.text(),
                String::from_utf16_lossy(&locale[..len as usize - 1]).into(),
            ));
        }
        if GetDynamicTimeZoneInformation(&mut zone) != u32::MAX {
            let end = zone
                .TimeZoneKeyName
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(0);
            if end > 0 {
                info.system.push((
                    words::SYS_ZONE.text(),
                    public(
                        &String::from_utf16_lossy(&zone.TimeZoneKeyName[..end]),
                        names,
                    ),
                ));
            }
        }
        if GetSystemPowerStatus(&mut power).is_ok() && power.ACLineStatus <= 1 {
            info.power.push((
                words::SYS_POWER.text(),
                if power.ACLineStatus == 1 {
                    words::SYS_AC
                } else {
                    words::SYS_DC
                }
                .text(),
            ));
            if power.ACLineStatus == 0 && power.BatteryLifeTime != u32::MAX {
                let minutes = power.BatteryLifeTime / 60;
                info.power.push((
                    words::SYS_BATTERY_TIME.text(),
                    words::SYS_REMAINING
                        .with(&[&(minutes / 60).to_string(), &(minutes % 60).to_string()]),
                ));
            }
        }
        let len = GetSystemFirmwareTable(RSMB, 0, None);
        if (8..=4 * 1024 * 1024).contains(&len) {
            let mut raw = vec![0; len as usize];
            if GetSystemFirmwareTable(RSMB, 0, Some(&mut raw)) == len {
                firmware::read(&raw, names, &mut info);
            }
        }
    }
    let secure = number(
        w!(r"SYSTEM\CurrentControlSet\Control\SecureBoot\State"),
        w!("UEFISecureBootEnabled"),
    );
    info.is_secure = secure.map(|n| n == 1);
    let look = crate::system::Look::now();
    let theme = |light: bool| {
        if look.contrast.is_some() {
            words::SYS_CONTRAST
        } else if light {
            words::APPEARANCE_LIGHT
        } else {
            words::APPEARANCE_DARK
        }
        .text()
    };
    info.looks = vec![
        (words::SYS_APPS.text(), theme(!look.dark)),
        (
            words::SYS_TASKBAR.text(),
            theme(crate::system::is_taskbar_light()),
        ),
        (
            words::SYS_TEXT.text(),
            format!("{:.0}%", look.text * 100.).into(),
        ),
    ];
    monitors::read(names, &mut info.monitors);
    hardware::devices(names, &mut info);
    hardware::links(names, &mut info);
    super::offline::read(names, &mut info);
    super::software::read(names, &mut info);
    super::programs::read(names, &mut info);
    super::sensors::read(&mut info.sensors);
    info.crashes = super::events::read(names);
    super::running::read(names, awake, &mut info);
    info
}
