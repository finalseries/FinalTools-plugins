//! What may go to the recycle bin. When in doubt it may not.
//!
//! The rules look at names only, never at the disk: a short name (`PROGRA~1`), a link or a drive made by `subst` hides
//! what is behind it. So whoever asks learns the real path first, as [`crate::desktop`] does.

use std::path::{Path, PathBuf};

use lang::Text;

#[cfg(test)]
mod tests;

// Asks Windows for its folders.
#[allow(unsafe_code)]
mod places;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// After one question.
    Allowed,
    /// After a question that says what may stop working, for this reason (a short sentence for the person).
    Careful(Text),
    /// Never, for this reason (the same).
    Never(Text),
}

/// The places of this computer the rules are about. The tests have others.
#[derive(Clone, Debug, Default)]
pub struct Places {
    pub windows: Vec<PathBuf>,
    pub programs: Vec<PathBuf>,
    pub program_data: Vec<PathBuf>,
    /// `AppData\Local`, `AppData\LocalLow`, `AppData\Roaming` and the folder for temporary files, wherever they are now.
    pub local: Vec<PathBuf>,
    pub local_low: Vec<PathBuf>,
    pub roaming: Vec<PathBuf>,
    pub temp: Vec<PathBuf>,
    /// The folder of all profiles, `C:\Users`.
    pub profiles: Option<PathBuf>,
    pub profile: Option<PathBuf>,
    /// 桌面, 文档, 下载 and the like, wherever the person moved them, and the folders a provider syncs.
    pub personal: Vec<PathBuf>,
    /// The folder FinalTools and this plug-in run from, and their data.
    pub own: Vec<PathBuf>,
}

impl Places {
    pub fn of_this_computer() -> Places {
        places::of_this_computer()
    }
}

/// By the path as it really is on the disk: the caller asks right before it acts, too.
pub fn verdict(path: &Path, places: &Places) -> Verdict {
    let at = match Parts::of(path) {
        Ok(at) => at,
        Err(why) => return Verdict::Never(why),
    };
    let places = Known::of(places);
    if let Some(why) = never(&at, &places) {
        return Verdict::Never(why);
    }
    careful(&at, &places).map_or(Verdict::Allowed, Verdict::Careful)
}

// Why never.
const NOT_A_PATH: Text = Text::new(
    "这不是普通的磁盘路径，不能删除。",
    "This isn’t a regular path on a drive. It can’t be deleted.",
);
const BAD_NAME: Text = Text::new(
    "它的名称不合 Windows 的规则，没办法可靠地移到回收站。",
    "Its name doesn’t follow the rules of Windows, so moving it to the Recycle Bin isn’t reliable.",
);
pub(crate) const NETWORK: Text = Text::new(
    "这是网络上的位置，没有回收站，不能在这里删除。",
    "This is a network location without a Recycle Bin. It can’t be deleted here.",
);
const DRIVE: Text = Text::new(
    "这是整个磁盘，不能删除。",
    "This is an entire drive. It can’t be deleted.",
);
const WINDOWS: Text = Text::new(
    "这是 Windows 的系统文件夹，不能删除。",
    "This is a Windows system folder. It can’t be deleted.",
);
const WINDOWS_FILE: Text = Text::new(
    "这是 Windows 要用的系统文件，不能删除。",
    "Windows needs this system file. It can’t be deleted.",
);
const WINDOWS_PART: Text = Text::new(
    "这是 Windows 自带的部分，不能删除。",
    "This is part of Windows. It can’t be deleted.",
);
const STORE_APPS: Text = Text::new(
    "这里是应用商店的应用，不能直接删除。请到系统设置里卸载。",
    "Microsoft Store apps are kept here and can’t be deleted directly. Uninstall them in Settings.",
);
const ALL_PROGRAMS: Text = Text::new(
    "已安装的程序都在这个文件夹里，不能整个删除。",
    "Installed apps are in this folder. It can’t be deleted as a whole.",
);
const ALL_DATA: Text = Text::new("很多程序的数据都在这个文件夹里，不能整个删除。可以打开它，挑里面的内容。", "Many apps keep their data in this folder. It can’t be deleted as a whole, but you can open it and choose items inside.");
const ALL_PROFILES: Text = Text::new(
    "所有用户的文件都在这个文件夹里，不能整个删除。",
    "All users’ files are in this folder. It can’t be deleted as a whole.",
);
const A_PROFILE: Text = Text::new(
    "这是用户的个人文件夹，不能整个删除。",
    "This is a user’s personal folder. It can’t be deleted as a whole.",
);
const OTHERS: Text = Text::new(
    "这是其他用户的文件，不能删除。",
    "This belongs to another user. It can’t be deleted.",
);
const PERSONAL: Text = Text::new("这是你的个人文件夹，不能整个删除。可以打开它，挑里面的内容。", "This is one of your personal folders. It can’t be deleted as a whole, but you can open it and choose items inside.");
const ACCOUNT: Text = Text::new(
    "这是你的 Windows 账号的设置文件，不能删除。",
    "This file holds the settings of your Windows account. It can’t be deleted.",
);
const KEYS: Text = Text::new(
    "这里有解开你的密码和证书要用的密钥，不能删除。",
    "This holds the keys that unlock your passwords and certificates. It can’t be deleted.",
);
const OWN: Text = Text::new(
    "这是 FinalTools 自己的文件夹，不能在这里删除。",
    "This folder belongs to FinalTools. It can’t be deleted here.",
);
const HOLDS: Text = Text::new(
    "里面有系统、程序或个人文件夹，不能整个删除。",
    "There are system, app, or personal folders inside. It can’t be deleted as a whole.",
);

// Why with care.
const PROGRAM: Text = Text::new("这是已安装程序的文件夹，删掉后程序可能打不开。建议到系统设置里卸载。", "This folder belongs to an installed app, which might not open without it. Uninstall the app in Settings instead.");
const GAME: Text = Text::new("这是游戏平台安装的游戏，删掉后要重新下载。建议在游戏平台里卸载。", "This game was installed by a game store. If you delete it, you’ll have to download it again. Uninstall it in the store’s app instead.");
const SHARED_DATA: Text = Text::new(
    "这是程序共用的数据，删掉后有些程序可能出错或丢失设置。",
    "Apps share this data. Without it, some might not work correctly or might lose their settings.",
);
const INSTALLERS: Text = Text::new("这是程序的安装包，删掉后可能没办法修复、更新或卸载那些程序。", "These are the installers of your apps. Without them, you might not be able to repair, update, or uninstall those apps.");
const DATA: Text = Text::new("这是程序的数据，删掉后程序的设置、登录状态或保存的内容可能丢失。", "This is an app’s data. If you delete it, you might lose the app’s settings, its saved content, or your sign-in.");
const CACHE: Text = Text::new("这像是程序的缓存，删掉后程序可能要重新下载或变慢一阵。请先关掉那个程序。", "This looks like an app’s cache. Without it, the app might download things again or be slow for a while. Quit the app first.");
const DOT: Text = Text::new("这是程序存放设置的地方，里面可能有登录信息或密钥，删掉后可能要重新设置。", "An app keeps its settings here, possibly with sign-in details or keys. If you delete it, you might have to set up the app again.");
const GIT: Text = Text::new("这是 Git 仓库的记录，删掉后提交历史和没推送的内容都会丢失。", "This is the record of a Git repository. If you delete it, you’ll lose the commit history and everything that hasn’t been pushed.");
/// For what a provider such as OneDrive or Dropbox syncs. Public, for the panel to tell it from the others.
pub const CLOUD: Text = Text::new("这里由网盘同步：移走后，云端和其他设备上也会删除；没有下载到这台电脑的文件可能还原不了。", "A cloud service syncs this. Moving it also deletes it in the cloud and on your other devices, and files that aren’t downloaded to this PC might not be restorable.");
const PUBLIC: Text = Text::new(
    "这是这台电脑的所有用户共用的，其他人也会看不到它。",
    "All users of this PC share this. It will be gone for them, too.",
);
const OLD_WINDOWS: Text = Text::new("这是 Windows 升级用的文件，删掉后不能退回旧版本。建议到系统设置的“存储”里清理。", "These files are from a Windows upgrade. Without them, you can’t go back to the earlier version. Clean them up in Settings, under Storage, instead.");
const BY_WINDOWS: Text = Text::new(
    "这是 Windows 的组件建立的文件夹，删掉后有些功能可能出错。",
    "A Windows component created this folder. Without it, some features might not work correctly.",
);
const BACKUP: Text = Text::new(
    "这是 Windows 的备份，删掉后就不能用它还原了。",
    "This is a Windows backup. If you delete it, you can’t restore from it anymore.",
);
const OTHER_USERS: Text = Text::new("这里可能有另一个 Windows 或其他用户的文件，请先确认不需要了。", "This might contain another copy of Windows or other users’ files. Make sure you don’t need it.");

/// A path taken apart: the drive, and the names below it.
#[derive(Clone, Debug)]
pub(crate) struct Parts {
    pub(crate) drive: char,
    names: Vec<String>,
    /// The names as they are compared.
    folded: Vec<String>,
}

impl PartialEq for Parts {
    fn eq(&self, other: &Parts) -> bool {
        self.drive == other.drive && self.folded == other.folded
    }
}

impl Parts {
    /// Of an absolute path on a drive with a letter, or why it is none that may go anywhere.
    pub(crate) fn of(path: &Path) -> Result<Parts, Text> {
        // A name that is not valid Unicode could be mistaken for another one.
        let text = path.to_str().ok_or(BAD_NAME)?.replace('/', r"\");
        let text = match text.strip_prefix(r"\\?\") {
            Some(rest) if rest.to_ascii_uppercase().starts_with(r"UNC\") => return Err(NETWORK),
            Some(rest) => rest,
            None if text.starts_with(r"\\.\") => return Err(NOT_A_PATH),
            None if text.starts_with(r"\\") => return Err(NETWORK),
            None => &text,
        };
        // `C:` alone is the folder the program happens to be in, and `\\?\C:` the drive as a device.
        let (drive, rest) = text.split_once(r":\").ok_or(NOT_A_PATH)?;
        let drive = match drive.as_bytes() {
            [letter] if letter.is_ascii_alphabetic() => letter.to_ascii_uppercase() as char,
            _ => return Err(NOT_A_PATH),
        };
        let names: Vec<String> = rest
            .split('\\')
            .filter(|name| !name.is_empty() && *name != ".")
            .map(str::to_owned)
            .collect();
        for name in &names {
            // What `..` leads to is not known without the disk: the name before it may be a link.
            if name == ".." {
                return Err(NOT_A_PATH);
            }
            if !is_usual(name) {
                return Err(BAD_NAME);
            }
        }
        let folded = names.iter().map(|name| fold(name)).collect();
        Ok(Parts {
            drive,
            names,
            folded,
        })
    }

    /// `C:\a\b`.
    pub(crate) fn path(&self) -> PathBuf {
        format!(r"{}:\{}", self.drive, self.names.join(r"\")).into()
    }

    /// `\\?\C:\a\b`: Windows takes it as it is, however long it is.
    pub(crate) fn verbatim(&self) -> PathBuf {
        format!(r"\\?\{}:\{}", self.drive, self.names.join(r"\")).into()
    }

    /// The folder it is in; a drive is in itself.
    pub(crate) fn parent(&self) -> Parts {
        let upto = self.names.len().saturating_sub(1);
        Parts {
            drive: self.drive,
            names: self.names[..upto].to_vec(),
            folded: self.folded[..upto].to_vec(),
        }
    }

    /// It is `place` or in it.
    fn within(&self, place: &Parts) -> bool {
        self.below(place).is_some()
    }

    /// The names below `place`, none for the place itself.
    fn below(&self, place: &Parts) -> Option<&[String]> {
        (self.drive == place.drive)
            .then(|| self.folded.strip_prefix(place.folded.as_slice()))
            .flatten()
    }
}

/// Explorer, and what it calls, can handle a thing with this name. It cuts dots and spaces off the end and then means
/// another file, a colon begins the name of a stream, and `NUL` is a device.
fn is_usual(name: &str) -> bool {
    const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    let upper = fold(name);
    let numbered = |port: &str| {
        upper.strip_prefix(port).is_some_and(|n| {
            let mut n = n.chars();
            n.next().is_some_and(|n| "123456789¹²³".contains(n)) && n.next().is_none()
        })
    };
    !name.ends_with(['.', ' '])
        && !name.contains(|c| c < ' ' || r#":*?"<>|"#.contains(c))
        && !DEVICES.contains(&upper.as_str())
        && !numbered("COM")
        && !numbered("LPT")
}

/// Upper case letter by letter, as the file system compares: a letter never becomes two.
fn fold(name: &str) -> String {
    name.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        })
        .collect()
}

/// [`Places`], taken apart. A place that is no path on a drive protects nothing: nothing off the drives may go anyway.
struct Known {
    windows: Vec<Parts>,
    programs: Vec<Parts>,
    program_data: Vec<Parts>,
    local: Vec<Parts>,
    local_low: Vec<Parts>,
    roaming: Vec<Parts>,
    temp: Vec<Parts>,
    profiles: Option<Parts>,
    profile: Option<Parts>,
    personal: Vec<Parts>,
    own: Vec<Parts>,
}

impl Known {
    fn of(places: &Places) -> Known {
        let one = |path: &PathBuf| Parts::of(path).ok();
        let all = |paths: &[PathBuf]| paths.iter().filter_map(one).collect();
        Known {
            windows: all(&places.windows),
            programs: all(&places.programs),
            program_data: all(&places.program_data),
            local: all(&places.local),
            local_low: all(&places.local_low),
            roaming: all(&places.roaming),
            temp: all(&places.temp),
            profiles: places.profiles.as_ref().and_then(one),
            profile: places.profile.as_ref().and_then(one),
            personal: all(&places.personal),
            own: all(&places.own),
        }
    }

    fn each(&self) -> impl Iterator<Item = &Parts> {
        self.windows
            .iter()
            .chain(&self.programs)
            .chain(&self.program_data)
            .chain(&self.local)
            .chain(&self.local_low)
            .chain(&self.roaming)
            .chain(&self.temp)
            .chain(&self.profiles)
            .chain(&self.profile)
            .chain(&self.personal)
            .chain(&self.own)
    }

    /// The names below a folder of programs. A second Windows, or programs moved to another drive, have it at that
    /// drive's root.
    fn in_programs<'a>(&self, at: &'a Parts) -> Option<&'a [String]> {
        let usual = [
            "PROGRAM FILES",
            "PROGRAM FILES (X86)",
            "PROGRAM FILES (ARM)",
        ];
        below_any(at, &self.programs, &usual)
    }

    fn in_program_data<'a>(&self, at: &'a Parts) -> Option<&'a [String]> {
        below_any(at, &self.program_data, &["PROGRAMDATA"])
    }

    /// The names below `AppData` as they would be in its usual place: `LOCAL`, `LOCALLOW` or `ROAMING` first.
    fn in_app_data(&self, at: &Parts) -> Option<Vec<String>> {
        let moved = [
            ("LOCAL", &self.local),
            ("LOCALLOW", &self.local_low),
            ("ROAMING", &self.roaming),
        ];
        // One of them may have been moved into another: the one that is nearest is meant.
        let all = moved.iter().flat_map(|(name, places)| {
            let below = places.iter().filter_map(|place| at.below(place));
            below.map(move |below| (*name, below))
        });
        if let Some((name, below)) = all.min_by_key(|(_, below)| below.len()) {
            let first = [name.to_owned()];
            return Some(first.iter().chain(below).cloned().collect());
        }
        match self.in_profile(at)?.split_first()? {
            (first, rest) if first == "APPDATA" => Some(rest.to_vec()),
            _ => None,
        }
    }

    fn in_profile<'a>(&self, at: &'a Parts) -> Option<&'a [String]> {
        at.below(self.profile.as_ref()?)
    }

    /// The names below the folder of all profiles, for what is not in the person's own.
    fn in_others<'a>(&self, at: &'a Parts) -> Option<&'a [String]> {
        if self.in_profile(at).is_some() {
            return None;
        }
        at.below(self.profiles.as_ref()?)
    }
}

/// The names below one of the places, or below one of these folders at a drive's root.
fn below_any<'a>(at: &'a Parts, places: &[Parts], usual: &[&str]) -> Option<&'a [String]> {
    let place = places.iter().find_map(|place| at.below(place));
    place.or_else(|| match at.folded.split_first() {
        Some((first, rest)) if usual.contains(&first.as_str()) => Some(rest),
        _ => None,
    })
}

/// `names` are those of `path`, which is written with `\`.
fn is(names: &[String], path: &str) -> bool {
    names.iter().map(String::as_str).eq(path.split('\\'))
}

/// `names` are in `path` or are it.
fn is_in(names: &[String], path: &str) -> bool {
    let mut names = names.iter();
    path.split('\\')
        .all(|part| names.next().is_some_and(|name| name == part))
}

fn never(at: &Parts, places: &Known) -> Option<Text> {
    let Some((first, rest)) = at.folded.split_first() else {
        return Some(DRIVE);
    };
    if places.windows.iter().any(|place| at.within(place)) {
        return Some(WINDOWS);
    }
    if let Some(why) = never_at_a_root(first, rest) {
        return Some(why);
    }
    // A drive may be in a folder instead of having a letter: these are at its root then.
    let system = ["$RECYCLE.BIN", "SYSTEM VOLUME INFORMATION"];
    if rest.iter().any(|name| system.contains(&name.as_str())) {
        return Some(WINDOWS);
    }
    if places.own.iter().any(|place| at.within(place)) {
        return Some(OWN);
    }
    let name = at.folded.last()?;
    // The registry of an account, in use or of another Windows.
    if name.starts_with("NTUSER.DAT") || name.starts_with("USRCLASS.DAT") {
        return Some(ACCOUNT);
    }
    if places.profiles.as_ref() == Some(at) {
        return Some(ALL_PROFILES);
    }
    if places.profile.as_ref() == Some(at) {
        return Some(A_PROFILE);
    }
    if places.personal.contains(at) {
        return Some(PERSONAL);
    }
    if places.temp.contains(at) {
        return Some(ALL_DATA);
    }
    let app_data = places.in_app_data(at);
    if let Some(why) = app_data.and_then(|names| never_in_app_data(&names)) {
        return Some(why);
    }
    if let Some(why) = places.in_programs(at).and_then(never_in_programs) {
        return Some(why);
    }
    if let Some(why) = places.in_program_data(at).and_then(never_in_program_data) {
        return Some(why);
    }
    if let Some(why) = places.in_others(at).and_then(never_in_others) {
        return Some(why);
    }
    if let Some(why) = places.in_profile(at).and_then(never_in_profile) {
        return Some(why);
    }
    // Last, so that what has a reason of its own gives that one.
    places.each().any(|place| place.within(at)).then_some(HOLDS)
}

/// Windows' own at the root of any drive: another drive may start the computer, or have another Windows.
fn never_at_a_root(first: &str, rest: &[String]) -> Option<Text> {
    match first {
        "WINDOWS"
        | "SYSTEM VOLUME INFORMATION"
        | "$RECYCLE.BIN"
        | "RECYCLER"
        | "RECOVERY"
        | "BOOT"
        | "EFI"
        | "CONFIG.MSI"
        | "DOCUMENTS AND SETTINGS" => Some(WINDOWS),
        "WINDOWSAPPS" | "WPSYSTEM" | "WUDOWNLOADCACHE" => Some(STORE_APPS),
        "BOOTNXT" | "BOOTSECT.BAK" | "PAGEFILE.SYS" | "HIBERFIL.SYS" | "SWAPFILE.SYS" => {
            Some(WINDOWS_FILE)
        }
        _ if is_an_upgrade(first) => None,
        // `$WinREAgent`, `$SysReset`, and the file system's own `$MFT` and `$Extend`.
        _ if first.starts_with('$') => Some(WINDOWS),
        _ if rest.is_empty()
            && (first.starts_with("BOOTMGR") || first.starts_with("DUMPSTACK.LOG")) =>
        {
            Some(WINDOWS_FILE)
        }
        _ => None,
    }
}

/// What an upgrade of Windows leaves at the root of its drive.
fn is_an_upgrade(first: &str) -> bool {
    first == "WINDOWS.OLD"
        || first.starts_with("WINDOWS.OLD.")
        || first == "$WINDOWS.~BT"
        || first == "$WINDOWS.~WS"
        || first == "$GETCURRENT"
}

fn never_in_programs(names: &[String]) -> Option<Text> {
    const WITH_WINDOWS: [&str; 12] = [
        "INTERNET EXPLORER",
        "WINDOWS DEFENDER",
        "WINDOWS DEFENDER ADVANCED THREAT PROTECTION",
        "WINDOWS MAIL",
        "WINDOWS MEDIA PLAYER",
        "WINDOWS MULTIMEDIA PLATFORM",
        "WINDOWS NT",
        "WINDOWS PHOTO VIEWER",
        "WINDOWS PORTABLE DEVICES",
        "WINDOWS SECURITY",
        "WINDOWS SIDEBAR",
        "WINDOWSPOWERSHELL",
    ];
    match names {
        [] => Some(ALL_PROGRAMS),
        [one] if one == "COMMON FILES" => Some(ALL_PROGRAMS),
        [first, ..] if first == "WINDOWSAPPS" || first == "MODIFIABLEWINDOWSAPPS" => {
            Some(STORE_APPS)
        }
        [first, ..] if WITH_WINDOWS.contains(&first.as_str()) => Some(WINDOWS_PART),
        _ => None,
    }
}

fn never_in_program_data(names: &[String]) -> Option<Text> {
    const WITH_WINDOWS: [&str; 18] = [
        r"MICROSOFT\CRYPTO",
        r"MICROSOFT\DIAGNOSIS",
        r"MICROSOFT\DRM",
        r"MICROSOFT\IDENTITYCRL",
        r"MICROSOFT\NETWORK",
        r"MICROSOFT\PROTECT",
        r"MICROSOFT\SEARCH",
        r"MICROSOFT\VAULT",
        r"MICROSOFT\WINDOWS",
        r"MICROSOFT\WINDOWS DEFENDER",
        r"MICROSOFT\WINDOWS DEFENDER ADVANCED THREAT PROTECTION",
        r"MICROSOFT\WINDOWS NT",
        r"MICROSOFT\WINDOWS SECURITY HEALTH",
        // Links to where these were once.
        "APPLICATION DATA",
        "START MENU",
        "TEMPLATES",
        "USOPRIVATE",
        "USOSHARED",
    ];
    if names.is_empty() || is(names, "MICROSOFT") || is(names, "PACKAGES") {
        return Some(ALL_DATA);
    }
    WITH_WINDOWS
        .iter()
        .any(|path| is_in(names, path))
        .then_some(WINDOWS_PART)
}

/// `names` are below the folder of all profiles.
fn never_in_others(names: &[String]) -> Option<Text> {
    const COMMON: [&str; 8] = [
        "ACCOUNTPICTURES",
        "DESKTOP",
        "DOCUMENTS",
        "DOWNLOADS",
        "LIBRARIES",
        "MUSIC",
        "PICTURES",
        "VIDEOS",
    ];
    match names {
        // The caller knows the folder itself.
        [] => Some(ALL_PROFILES),
        [_] => Some(A_PROFILE),
        [who, what] if who == "PUBLIC" && COMMON.contains(&what.as_str()) => Some(PERSONAL),
        [who, ..] if who == "PUBLIC" => None,
        _ => Some(OTHERS),
    }
}

/// `names` are below the person's own profile.
fn never_in_profile(names: &[String]) -> Option<Text> {
    match names {
        [] => Some(A_PROFILE),
        [one] if one.starts_with("NTUSER.") => Some(ACCOUNT),
        _ => None,
    }
}

/// `names` are below `AppData`, as [`Known::in_app_data`] has them.
fn never_in_app_data(names: &[String]) -> Option<Text> {
    // Themselves: what is in them is told apart.
    const WHOLE: [&str; 13] = [
        "LOCAL",
        r"LOCAL\MICROSOFT",
        r"LOCAL\MICROSOFT\WINDOWS",
        r"LOCAL\PACKAGES",
        r"LOCAL\PROGRAMS",
        r"LOCAL\TEMP",
        "LOCALLOW",
        r"LOCALLOW\MICROSOFT",
        "ROAMING",
        r"ROAMING\MICROSOFT",
        r"ROAMING\MICROSOFT\WINDOWS",
        r"ROAMING\MICROSOFT\WINDOWS\START MENU",
        r"ROAMING\MICROSOFT\WINDOWS\START MENU\PROGRAMS",
    ];
    // In `Microsoft` of any of the three, with all in them: without these no saved password can be read again.
    const SECRET: [&str; 5] = [
        "CREDENTIALS",
        "CRYPTO",
        "PROTECT",
        "SYSTEMCERTIFICATES",
        "VAULT",
    ];
    match names {
        [] => Some(ALL_DATA),
        _ if WHOLE.iter().any(|path| is(names, path)) => Some(ALL_DATA),
        [_, by, what, ..] if by == "MICROSOFT" && SECRET.contains(&what.as_str()) => Some(KEYS),
        _ if is_in(names, r"LOCAL\MICROSOFT\WINDOWSAPPS") => Some(STORE_APPS),
        _ => None,
    }
}

/// For what [`never`] let through.
fn careful(at: &Parts, places: &Known) -> Option<Text> {
    let has = |name: &str| at.folded.iter().any(|n| n == name);
    if has(".GIT") {
        return Some(GIT);
    }
    // Before OneDrive: its own program keeps its data here.
    if let Some(names) = places.in_app_data(at) {
        return careful_in_app_data(&names);
    }
    if places.in_programs(at).is_some() {
        return Some(PROGRAM);
    }
    if let Some(names) = places.in_program_data(at) {
        let installers = is_in(names, "PACKAGE CACHE");
        return Some(if installers { INSTALLERS } else { SHARED_DATA });
    }
    if places.in_others(at).is_some() {
        return Some(PUBLIC);
    }
    let first = at.folded.first()?;
    let of_windows = places.windows.iter().any(|w| w.drive == at.drive);
    let left_behind = of_windows && places.in_profile(at).is_none();
    if let Some(why) = careful_at_a_root(first, at.folded.len(), left_behind) {
        return Some(why);
    }
    if has("STEAMAPPS") || has("STEAMLIBRARY") {
        return Some(GAME);
    }
    // Of another Windows, or a copy.
    if has("APPDATA") {
        return Some(DATA);
    }
    let own = places.in_profile(at).unwrap_or_default().first();
    let mut personal = places.personal.iter();
    if is_synced(first)
        || own.is_some_and(|name| is_synced(name))
        || personal.any(|p| p.folded.last().is_some_and(|name| is_synced(name)) && at.within(p))
    {
        return Some(CLOUD);
    }
    own.is_some_and(|name| name.starts_with('.')).then_some(DOT)
}

/// The name a provider gives its folder. Windows is asked too, but not every provider tells it.
fn is_synced(name: &str) -> bool {
    // One language: the names the providers give.
    const NAMES: [&str; 11] = [
        "GOOGLE DRIVE",
        "MY DRIVE",
        "我的云端硬盘",
        "ICLOUDDRIVE",
        "ICLOUDPHOTOS",
        "BOX",
        "MEGA",
        "NEXTCLOUD",
        "NUTSTORE",
        "SYNOLOGYDRIVE",
        "坚果云",
    ];
    NAMES.contains(&name) || name.starts_with("ONEDRIVE") || name.starts_with("DROPBOX")
}

/// `left_behind`: it is on the drive of this Windows, and yet not in the person's profile.
fn careful_at_a_root(first: &str, depth: usize, left_behind: bool) -> Option<Text> {
    match first {
        _ if is_an_upgrade(first) => Some(OLD_WINDOWS),
        "XBOXGAMES" => Some(GAME),
        "PERFLOGS" | "INETPUB" | "MSOCACHE" | "ONEDRIVETEMP" => Some(BY_WINDOWS),
        "WINDOWSIMAGEBACKUP" | "FILEHISTORY" => Some(BACKUP),
        // Not this Windows' own, which `never` knows. Where that once was, what is left of it. On other drives whole
        // profiles only: people also keep their files in such a folder.
        "USERS" if left_behind || depth <= 2 => Some(OTHER_USERS),
        _ => None,
    }
}

/// `names` are below `AppData`, as [`Known::in_app_data`] has them.
fn careful_in_app_data(names: &[String]) -> Option<Text> {
    // Made to be thrown away: what is in use there cannot be moved.
    const SAFE: [&str; 3] = [r"LOCAL\TEMP", r"LOCAL\CRASHDUMPS", r"LOCAL\D3DSCACHE"];
    // Of Chromium and most others. Some programs keep what they cannot get again in a folder called so.
    const CACHES: [&str; 8] = [
        "CACHE",
        "CACHES",
        "CACHE_DATA",
        "CACHEDDATA",
        "CODE CACHE",
        "GPUCACHE",
        "INETCACHE",
        "SHADERCACHE",
    ];
    if SAFE.iter().any(|path| is_in(names, path)) {
        return None;
    }
    if is_in(names, r"LOCAL\PROGRAMS") {
        return Some(PROGRAM);
    }
    if is_in(names, r"LOCAL\PACKAGE CACHE") {
        return Some(INSTALLERS);
    }
    let cache = names.iter().any(|name| CACHES.contains(&name.as_str()));
    Some(if cache { CACHE } else { DATA })
}
