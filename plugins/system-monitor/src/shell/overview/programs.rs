//! What is installed, what programs need to run, and how Windows is set up. All of it is what was registered: no program is
//! started or asked.
use std::collections::BTreeSet;

use gpui::SharedString;

use super::registry::{is_there, number, string, subkeys, CU, LM};
use super::{is_day, public, Inventory, Rows};
use crate::processes::copy::Names;
use crate::services;
use crate::words::{self, Word};

const UNINSTALL: [&str; 2] = [
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
];
const PACKAGES: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

/// `20261230` as people write it.
fn day(of: &str) -> String {
    let part = |at: std::ops::Range<usize>| of.get(at)?.parse::<u32>().ok();
    let parts = (of.len() == 8).then(|| Some((part(0..4)?, part(4..6)?, part(6..8)?)));
    match parts.flatten() {
        // Some programs have the minutes where the month is to be.
        Some((year, month, day)) if is_day(month, day) => format!("{year}-{month:02}-{day:02}"),
        _ => String::new(),
    }
}

/// By name, each version once: one program is often there for 32 and for 64 bits.
fn installed(names: &Names) -> Vec<Vec<SharedString>> {
    let mut all = BTreeSet::new();
    for (root, path) in [(LM, UNINSTALL[0]), (LM, UNINSTALL[1]), (CU, UNINSTALL[0])] {
        for id in subkeys(root, path, 4096) {
            let key = format!(r"{path}\{id}");
            let Some(name) = string(root, &key, "DisplayName") else {
                continue;
            };
            // Parts and updates of others, which Windows does not list either.
            if number(root, &key, "SystemComponent") == Some(1)
                || string(root, &key, "ParentKeyName").is_some()
            {
                continue;
            }
            let text = |field| string(root, &key, field).unwrap_or_default();
            all.insert((
                name.to_lowercase(),
                name,
                text("DisplayVersion"),
                text("Publisher"),
                day(&text("InstallDate")),
            ));
        }
    }
    let mut out: Vec<Vec<SharedString>> = Vec::new();
    for (_, name, version, maker, day) in all {
        let row = vec![
            // Some have two spaces within, which would be drawn as marks.
            public(
                &name.split_whitespace().collect::<Vec<_>>().join(" "),
                names,
            ),
            super::version(&version, names),
            public(&maker, names),
            day.into(),
        ];
        let is_same = |last: &Vec<SharedString>| last[..2] == row[..2];
        if !out.last().is_some_and(is_same) {
            out.push(row);
        }
    }
    out
}

/// The name and the version in `Name_1.2.3_x64_part_publisher`. None of what is only for one size of the screen or one
/// language.
pub fn package(id: &str) -> Option<(String, String)> {
    let mut parts = id.split('_');
    let (name, version, _, part) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (part.is_empty() && !name.is_empty()).then(|| (name.to_owned(), version.to_owned()))
}

fn packages(names: &Names) -> Vec<Vec<SharedString>> {
    let all: BTreeSet<_> = subkeys(CU, PACKAGES, 4096)
        .iter()
        .filter_map(|id| package(id))
        .collect();
    all.into_iter()
        .map(|(name, version)| vec![public(&name, names), version.into()])
        .collect()
}

/// The versions in the folders of .NET.
fn dotnet(rows: &mut Rows) {
    let Some(root) = std::env::var_os("ProgramFiles") else {
        return;
    };
    let root = std::path::Path::new(&root).join("dotnet");
    for (label, folder) in [
        (".NET", r"shared\Microsoft.NETCore.App"),
        (".NET Desktop", r"shared\Microsoft.WindowsDesktop.App"),
        ("ASP.NET Core", r"shared\Microsoft.AspNetCore.App"),
        (".NET SDK", "sdk"),
    ] {
        let Ok(all) = std::fs::read_dir(root.join(folder)) else {
            continue;
        };
        let mut all: Vec<String> = all
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.starts_with(|c: char| c.is_ascii_digit()))
            .collect();
        all.sort();
        if !all.is_empty() {
            rows.push((label.into(), all.join(" · ").into()));
        }
    }
}

/// By the numbers Microsoft gives them.
fn framework(release: u32) -> &'static str {
    match release {
        533_320.. => "4.8.1",
        528_040.. => "4.8",
        461_808.. => "4.7.2",
        461_308.. => "4.7.1",
        460_798.. => "4.7",
        394_802.. => "4.6.2",
        _ => "4.x",
    }
}

fn tools(names: &Names, rows: &mut Rows) {
    if let Some(n) = number(
        LM,
        r"SOFTWARE\Microsoft\NET Framework Setup\NDP\v4\Full",
        "Release",
    ) {
        rows.push((".NET Framework".into(), framework(n).into()));
    }
    dotnet(rows);
    let wow = r"SOFTWARE\WOW6432Node\Microsoft";
    for (label, root, path, field) in [
        (
            "Windows PowerShell",
            LM,
            r"SOFTWARE\Microsoft\PowerShell\3\PowerShellEngine".to_owned(),
            "PowerShellVersion",
        ),
        (
            "WebView2",
            LM,
            format!(r"{wow}\EdgeUpdate\Clients\{{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}}"),
            "pv",
        ),
        (
            "Git",
            LM,
            r"SOFTWARE\GitForWindows".to_owned(),
            "CurrentVersion",
        ),
        ("Node.js", LM, r"SOFTWARE\Node.js".to_owned(), "Version"),
        (
            "Java",
            LM,
            r"SOFTWARE\JavaSoft\JDK".to_owned(),
            "CurrentVersion",
        ),
        (
            "Visual C++ x64",
            LM,
            r"SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64".to_owned(),
            "Version",
        ),
        (
            "Visual C++ x86",
            LM,
            format!(r"{wow}\VisualStudio\14.0\VC\Runtimes\x86"),
            "Version",
        ),
        (
            "DirectX",
            LM,
            r"SOFTWARE\Microsoft\DirectX".to_owned(),
            "Version",
        ),
    ] {
        if let Some(version) = string(root, &path, field) {
            rows.push((label.into(), super::version(&version, names)));
        }
    }
    let core = r"SOFTWARE\Microsoft\PowerShellCore\InstalledVersions";
    for id in subkeys(LM, core, 16) {
        if let Some(v) = string(LM, &format!(r"{core}\{id}"), "SemanticVersion") {
            rows.push(("PowerShell".into(), public(&v, names)));
        }
    }
    let mut python = BTreeSet::new();
    for root in [LM, CU] {
        python.extend(subkeys(root, r"SOFTWARE\Python\PythonCore", 64));
    }
    if !python.is_empty() {
        let all: Vec<_> = python.into_iter().collect();
        rows.push(("Python".into(), public(&all.join(" · "), names)));
    }
    let wsl = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    for id in subkeys(CU, wsl, 32) {
        let key = format!(r"{wsl}\{id}");
        if let Some(name) = string(CU, &key, "DistributionName") {
            let version = number(CU, &key, "Version").unwrap_or(1);
            rows.push((format!("WSL {version}").into(), public(&name, names)));
        }
    }
}

/// How Windows is set. What is only written when it is not as usual is left out when it is not there.
fn features(info: &mut Inventory) {
    let control = r"SYSTEM\CurrentControlSet\Control";
    let on = |is: bool| if is { words::ON } else { words::OFF }.text();
    for (label, root, path, field, yes) in [
        (
            words::SYS_VBS,
            LM,
            format!(r"{control}\DeviceGuard"),
            "EnableVirtualizationBasedSecurity",
            1,
        ),
        (
            words::SYS_HVCI,
            LM,
            format!(r"{control}\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity"),
            "Enabled",
            1,
        ),
        (
            words::SYS_HAGS,
            LM,
            format!(r"{control}\GraphicsDrivers"),
            "HwSchMode",
            2,
        ),
        (
            words::SYS_GAME_MODE,
            CU,
            r"Software\Microsoft\GameBar".to_owned(),
            "AutoGameModeEnabled",
            1,
        ),
        (
            words::SYS_FAST_START,
            LM,
            format!(r"{control}\Session Manager\Power"),
            "HiberbootEnabled",
            1,
        ),
        (
            words::SYS_UAC,
            LM,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System".to_owned(),
            "EnableLUA",
            1,
        ),
        (
            words::SYS_LONG_PATHS,
            LM,
            format!(r"{control}\FileSystem"),
            "LongPathsEnabled",
            1,
        ),
        (
            words::SYS_DEVELOPER,
            LM,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock".to_owned(),
            "AllowDevelopmentWithoutDevLicense",
            1,
        ),
        (
            words::SYS_REMOTE,
            LM,
            format!(r"{control}\Terminal Server"),
            "fDenyTSConnections",
            0,
        ),
        (
            words::SYS_PROXY,
            CU,
            r"Software\Microsoft\Windows\CurrentVersion\Internet Settings".to_owned(),
            "ProxyEnable",
            1,
        ),
    ] {
        let to = match label {
            words::SYS_VBS | words::SYS_HVCI | words::SYS_UAC => &mut info.secure,
            _ => &mut info.features,
        };
        to.extend(number(root, &path, field).map(|n| (label.text(), on(n == yes))));
    }
    let waits = [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
    ]
    .iter()
    .any(|path| is_there(LM, path));
    let waits = if waits { words::SYS_YES } else { words::SYS_NO };
    info.features
        .push((words::SYS_RESTART.text(), waits.text()));
}

/// The numbers Microsoft gives to what it mends, each once.
fn updates() -> Vec<SharedString> {
    let path = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\Packages";
    let all = subkeys(LM, path, 100_000);
    let number = |id: &String| {
        let rest = id.strip_prefix("Package_for_")?;
        let (kb, _) = rest.split_once('~')?;
        kb.starts_with("KB").then(|| kb.to_owned())
    };
    let all: BTreeSet<String> = all.iter().filter_map(number).collect();
    all.into_iter().map(Into::into).collect()
}

const CENTRE: &str = r"SOFTWARE\Microsoft\Security Center\Provider";

/// What the programs of one kind have told Windows' Security Center: whether each is on, and then whether it is up to date.
/// The best of them counts. None when there is none, when what one says cannot be read and might be better, and when the
/// Security Center does not run: then it is what it last knew.
pub fn guard(runs: Option<bool>, states: &[Option<u32>]) -> Option<Word> {
    let one = |state: u32| match (state >> 12 & 0xf, state >> 4 & 0xf) {
        (1, 0) => words::SYS_HEALTH_GOOD,
        (2, _) => words::SYS_HEALTH_RESTS,
        _ => words::SYS_HEALTH_POOR,
    };
    let all: Vec<_> = states.iter().map(|state| state.map(one)).collect();
    let order = [
        Some(words::SYS_HEALTH_GOOD),
        None,
        Some(words::SYS_HEALTH_RESTS),
        Some(words::SYS_HEALTH_POOR),
    ];
    let best = order.into_iter().find(|word| all.contains(word)).flatten();
    best.filter(|_| runs == Some(true))
}

/// Windows' own firewall: it is to run, and to be on for each kind of network. None when one of that is not known, and none
/// is known to be off.
pub fn own_firewall(runs: Option<bool>, kinds: [Option<u32>; 3]) -> Option<Word> {
    let all = kinds.map(|on| on.map(|on| on == 1));
    match runs {
        Some(false) => Some(words::SYS_HEALTH_POOR),
        _ if all.contains(&Some(false)) => Some(words::SYS_HEALTH_POOR),
        Some(true) if all == [Some(true); 3] => Some(words::SYS_HEALTH_GOOD),
        _ => None,
    }
}

/// Whether what guards this computer is on. Windows' own library for it (wscapi) loads one for the network (urlmon), so it is
/// read where the Security Center keeps it.
fn guards(rows: &mut Rows) {
    let running = services::running();
    let runs = |name: &str| {
        let name: Vec<u16> = name.encode_utf16().collect();
        Some(running.as_ref()?.contains(&services::key(&name)))
    };
    let told = |kind| {
        let path = format!(r"{CENTRE}\{kind}");
        let ids = subkeys(LM, &path, 64).into_iter();
        let states = ids.map(|id| number(LM, &format!(r"{path}\{id}"), "STATE"));
        guard(runs("wscsvc"), &states.collect::<Vec<_>>())
    };
    // What an organisation has set counts before what was set here, which has another name for one.
    let kinds = [
        ("Domain", "Domain"),
        ("Private", "Standard"),
        ("Public", "Public"),
    ];
    let kinds = kinds.map(|(rule, own)| {
        let rule = format!(r"SOFTWARE\Policies\Microsoft\WindowsFirewall\{rule}Profile");
        let own = format!(
            r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\{own}Profile"
        );
        let on = |path: &str| number(LM, path, "EnableFirewall");
        on(&rule).or_else(|| on(&own))
    });
    let other = told("Fw").filter(|word| *word == words::SYS_HEALTH_GOOD);
    let firewall = other.or_else(|| own_firewall(runs("mpssvc"), kinds));
    for (label, word) in [
        (words::SYS_ANTIVIRUS, told("Av")),
        (words::SYS_FIREWALL, firewall),
    ] {
        rows.push((label.text(), word.unwrap_or(words::UNAVAILABLE).text()));
    }
}

pub(super) fn read(names: &Names, info: &mut Inventory) {
    info.programs = installed(names);
    info.packages = packages(names);
    tools(names, &mut info.tools);
    features(info);
    guards(&mut info.secure);
    info.updates = updates();
}
