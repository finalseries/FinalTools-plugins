//! Registration data only. Do not start shells, load graphics drivers or instantiate codecs.
#![allow(unsafe_code)]
use super::registry::{number, string, strings, subkeys};
use super::{public, Inventory, Rows};
use crate::processes::copy::Names;
use crate::words;
use gpui::SharedString;
use std::collections::BTreeSet;
use windows::Win32::Graphics::Gdi::LOGFONTW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(super) fn drivers(values: &[String]) -> String {
    values
        .iter()
        .map(|s| basename(s))
        .filter(|s| !s.is_empty() && *s != "<>")
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join(", ")
}

fn basename(value: &str) -> &str {
    value
        .trim()
        .trim_end_matches(',')
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .trim_matches('"')
}
/// Of each card that Windows has a driver for, what there is to know of that, by the name the driver gives it.
fn cards(names: &Names, all: &mut Vec<(SharedString, Rows)>) {
    let lm = HKEY_LOCAL_MACHINE;
    let video = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    for id in subkeys(lm, video, 256) {
        let path = format!(r"{video}\{id}");
        let (true, Some(name)) = (id.parse::<u32>().is_ok(), string(lm, &path, "DriverDesc"))
        else {
            continue;
        };
        let mut rows = Rows::new();
        for (label, field) in [
            (words::SYS_DRIVER.text(), "DriverVersion"),
            (words::SYS_DRIVER_DAY.text(), "DriverDate"),
            (words::SYS_MADE_BY.text(), "ProviderName"),
            ("VBIOS".into(), "HardwareInformation.BiosString"),
        ] {
            let text = string(lm, &path, field).map(|text| match field {
                "DriverDate" => super::day(&text),
                "DriverVersion" => super::version(&text, names),
                // Of some it is written in front.
                "HardwareInformation.BiosString" => {
                    super::version(text.trim_start_matches("Version").trim(), names)
                }
                _ => public(&text, names),
            });
            rows.extend(text.map(|text| (label, text)));
        }
        for (api, key) in [
            ("Direct3D", "UserModeDriverName"),
            ("OpenGL", "OpenGLDriverName"),
            ("Vulkan", "VulkanDriverName"),
            ("OpenCL", "OpenCLDriverName"),
        ] {
            let files = strings(lm, &path, key).map(|items| drivers(&items));
            if let Some(files) = files.filter(|s| !s.is_empty()) {
                rows.push((api.into(), public(&files, names)));
            }
        }
        let card = (public(&name, names), rows);
        if !all.contains(&card) {
            all.push(card);
        }
    }
}

fn codecs(names: &Names, info: &mut Inventory) {
    let lm = HKEY_LOCAL_MACHINE;
    let base = r"SOFTWARE\Classes\MediaFoundation\Transforms";
    for (label, id) in [
        (words::SYS_VIDEO_DEC, "d6c02d4b-6833-45b4-971a-05a4b04bab91"),
        (words::SYS_VIDEO_ENC, "f79eac7d-e545-4387-bdee-d647d7bde42a"),
        (words::SYS_AUDIO_DEC, "9ea73fb4-ef7a-4559-8d5d-719d8f0426c7"),
        (words::SYS_AUDIO_ENC, "91c64bd0-f91e-4d8c-9276-db248279d975"),
    ] {
        let ids = subkeys(lm, &format!(r"{base}\Categories\{id}"), 512);
        let codecs = ids
            .iter()
            .filter_map(|key| string(lm, &format!(r"{base}\{key}"), ""))
            .collect::<BTreeSet<_>>();
        let codecs = codecs.iter().map(|name| public(name, names)).collect();
        info.codecs.push((label, codecs));
    }
}

pub(super) fn read(names: &Names, info: &mut Inventory) {
    let lm = HKEY_LOCAL_MACHINE;
    let cu = HKEY_CURRENT_USER;
    let os = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    if let Some(build) = string(lm, os, "BuildLabEx") {
        info.system
            .push((words::SYS_BUILD_LAB.text(), public(&build, names)));
    }
    let rows = &mut info.software;
    for (key, root, path, field) in [
        (
            words::SYS_DESKTOP_SHELL,
            lm,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon",
            "Shell",
        ),
        (
            words::SYS_SHELL,
            lm,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            "ComSpec",
        ),
        (words::SYS_CURSOR, cu, r"Control Panel\Cursors", ""),
    ] {
        if let Some(s) = string(root, path, field) {
            rows.push((key.text(), public(basename(&s), names)));
        }
    }
    let editor = string(
        cu,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.txt\UserChoice",
        "ProgId",
    )
    .or_else(|| string(HKEY_CLASSES_ROOT, ".txt", ""));
    let browser = string(
        cu,
        r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice",
        "ProgId",
    );
    for (label, id) in [(words::SYS_EDITOR, editor), (words::SYS_BROWSER, browser)] {
        let Some(id) = id else { continue };
        let key = format!(r"{id}\Application");
        let name = string(HKEY_CLASSES_ROOT, &key, "ApplicationName")
            .filter(|v| !v.starts_with('@'))
            .or_else(|| {
                string(HKEY_CLASSES_ROOT, &key, "AppUserModelID")
                    .map(|id| id.split('_').next().unwrap_or_default().to_owned())
            })
            .unwrap_or(id);
        rows.push((label.text(), public(basename(&name), names)));
    }
    let term = string(cu, r"Console\%%Startup", "DelegationTerminal");
    let value = match term.as_deref().map(str::to_ascii_lowercase).as_deref() {
        Some("{e12c8888-a9e7-4bff-bc41-3adc22140d73}") => "Windows Terminal".into(),
        Some("{46d492d8-5179-569a-a714-21c6ef2b108a}") => "Windows Console Host".into(),
        None | Some("{00000000-0000-0000-0000-000000000000}") => words::SYS_DEFAULT.text(),
        _ => words::SYS_OTHER.text(),
    };
    rows.push((words::SYS_TERMINAL.text(), value));
    // These are the legacy console defaults. A graphical plugin has no parent terminal.
    if let Some(face) = string(cu, "Console", "FaceName") {
        let face = if face == "__DefaultTTFont__" {
            words::SYS_DEFAULT.text()
        } else {
            public(&face, names)
        };
        rows.push((words::SYS_CONSOLE_FONT.text(), face));
    }
    let console = |name: &str| number(cu, "Console", name);
    if let Some(size) = console("WindowSize") {
        rows.push((
            words::SYS_CONSOLE_SIZE.text(),
            format!("{} \u{d7} {}", size & 65535, size >> 16).into(),
        ));
    }
    if let Some(colors) = console("ScreenColors") {
        let rgb = |i: u32| {
            console(&format!("ColorTable{i:02}")).map(|c| format!("#{:06X}", c.swap_bytes() >> 8))
        };
        if let (Some(fg), Some(bg)) = (rgb(colors & 15), rgb(colors >> 4 & 15)) {
            rows.push((
                words::SYS_CONSOLE_COLOR.text(),
                words::SYS_CONSOLE_PALETTE.with(&[&fg, &bg]),
            ));
        }
    }
    let mut font = LOGFONTW::default();
    // SAFETY: the icon-title query takes a LOGFONTW of exactly this size.
    if unsafe {
        SystemParametersInfoW(
            SPI_GETICONTITLELOGFONT,
            size_of::<LOGFONTW>() as u32,
            Some((&raw mut font).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok()
    {
        let s = String::from_utf16_lossy(
            font.lfFaceName
                .split(|v| *v == 0)
                .next()
                .unwrap_or_default(),
        );
        info.looks.push((words::SYS_FONT.text(), public(&s, names)));
    }
    // SAFETY: both parameters are system metric constants.
    let (x, y) = unsafe {
        (
            GetSystemMetrics(SM_CXICONSPACING),
            GetSystemMetrics(SM_CYICONSPACING),
        )
    };
    let icons = format!("{x} \u{d7} {y} px").into();
    info.looks.push((words::SYS_ICONS.text(), icons));
    cards(names, &mut info.cards);
    codecs(names, info);
}
