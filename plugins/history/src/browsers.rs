//! Which browsers there are, and where each keeps its history.
//!
//! Nearly every browser is Chromium or Firefox underneath, and keeps its files as that does: what differs is the folder.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Chromium,
    Firefox,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Browser {
    pub name: &'static str,
    pub engine: Engine,
    /// Where its profiles are.
    data: Place,
    /// Its program, in one of the folders that programs are installed in.
    exe: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// In `%LOCALAPPDATA%`.
    Local(&'static str),
    /// In `%APPDATA%`.
    Roaming(&'static str),
}

const fn chromium(name: &'static str, data: &'static str, exe: &'static str) -> Browser {
    Browser {
        name,
        engine: Engine::Chromium,
        data: Place::Local(data),
        exe,
    }
}

const fn opera(name: &'static str, data: &'static str, exe: &'static str) -> Browser {
    Browser {
        name,
        engine: Engine::Chromium,
        data: Place::Roaming(data),
        exe,
    }
}

const fn firefox(name: &'static str, data: &'static str, exe: &'static str) -> Browser {
    Browser {
        name,
        engine: Engine::Firefox,
        data: Place::Roaming(data),
        exe,
    }
}

/// Of two that have a page at the same moment the first is shown: a browser that took over the history of another comes
/// after it.
#[rustfmt::skip]
pub static BROWSERS: &[Browser] = &[
    chromium("Chrome", r"Google\Chrome\User Data", r"Google\Chrome\Application\chrome.exe"),
    chromium("Edge", r"Microsoft\Edge\User Data", r"Microsoft\Edge\Application\msedge.exe"),
    firefox("Firefox", r"Mozilla\Firefox", r"Mozilla Firefox\firefox.exe"),
    chromium("Brave", r"BraveSoftware\Brave-Browser\User Data", r"BraveSoftware\Brave-Browser\Application\brave.exe"),
    chromium("Vivaldi", r"Vivaldi\User Data", r"Vivaldi\Application\vivaldi.exe"),
    opera("Opera", r"Opera Software\Opera Stable", r"Opera\opera.exe"),
    opera("Opera GX", r"Opera Software\Opera GX Stable", r"Opera GX\opera.exe"),
    chromium("夸克", r"Quark\User Data", r"Quark\quark.exe"),
    chromium("ego lite", r"Citro Labs\ego lite\User Data", r"Citro Labs\ego lite\Application\ego.exe"),
    chromium("Yandex", r"Yandex\YandexBrowser\User Data", r"Yandex\YandexBrowser\Application\browser.exe"),
    chromium("Chromium", r"Chromium\User Data", r"Chromium\Application\chrome.exe"),
    chromium("Chrome Beta", r"Google\Chrome Beta\User Data", r"Google\Chrome Beta\Application\chrome.exe"),
    chromium("Chrome Dev", r"Google\Chrome Dev\User Data", r"Google\Chrome Dev\Application\chrome.exe"),
    chromium("Chrome Canary", r"Google\Chrome SxS\User Data", r"Google\Chrome SxS\Application\chrome.exe"),
    chromium("Edge Beta", r"Microsoft\Edge Beta\User Data", r"Microsoft\Edge Beta\Application\msedge.exe"),
    chromium("Edge Dev", r"Microsoft\Edge Dev\User Data", r"Microsoft\Edge Dev\Application\msedge.exe"),
    chromium("Edge Canary", r"Microsoft\Edge SxS\User Data", r"Microsoft\Edge SxS\Application\msedge.exe"),
    firefox("Zen", "zen", r"Zen Browser\zen.exe"),
    firefox("LibreWolf", "librewolf", r"LibreWolf\librewolf.exe"),
    firefox("Waterfox", "Waterfox", r"Waterfox\waterfox.exe"),
];

/// One profile of a browser: a history of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub browser: &'static Browser,
    /// The profile's, as the person sees it in the browser.
    pub profile: String,
    /// The database.
    pub file: PathBuf,
    /// The browser's program, if it was found: its icon stands for the browser.
    pub exe: Option<PathBuf>,
}

/// The folders to look in.
pub struct Folders {
    pub local: PathBuf,
    pub roaming: PathBuf,
    pub programs: Vec<PathBuf>,
}

impl Folders {
    /// The person's.
    pub fn own() -> Folders {
        let of = |name| std::env::var_os(name).map(PathBuf::from);
        let local = of("LOCALAPPDATA").unwrap_or_default();
        let programs = [of("ProgramFiles"), of("ProgramFiles(x86)")];
        let own = [local.clone(), local.join("Programs")];
        Folders {
            roaming: of("APPDATA").unwrap_or_default(),
            programs: programs.into_iter().flatten().chain(own).collect(),
            local,
        }
    }

    /// Every profile that has a history, in the order of [`BROWSERS`].
    pub fn sources(&self) -> Vec<Source> {
        BROWSERS.iter().flat_map(|b| self.of(b)).collect()
    }

    fn of(&self, browser: &'static Browser) -> Vec<Source> {
        let data = match browser.data {
            Place::Local(path) => self.local.join(path),
            Place::Roaming(path) => self.roaming.join(path),
        };
        let exes = self.programs.iter().map(|p| p.join(browser.exe));
        let exe = exes.into_iter().find(|exe| exe.is_file());
        let found = match browser.engine {
            Engine::Chromium => chromium_profiles(&data),
            Engine::Firefox => firefox_profiles(&data),
        };
        let source = |(profile, file)| Source {
            browser,
            profile,
            file,
            exe: exe.clone(),
        };
        found.into_iter().map(source).collect()
    }
}

type Found = (String, PathBuf);

/// Every folder in `data` with a history. `Local State` has the names the person gave them.
fn chromium_profiles(data: &Path) -> Vec<Found> {
    let mut found = Vec::new();
    // An older Opera has its only profile right there.
    let only = data.join("History");
    if only.is_file() {
        found.push((String::new(), only));
    }
    let Ok(folders) = fs::read_dir(data) else {
        return found;
    };
    let folders = folders
        .flatten()
        .filter_map(|f| f.file_name().into_string().ok());
    let mut folders: Vec<String> = folders
        .filter(|f| !matches!(f.as_str(), "Guest Profile" | "System Profile"))
        .filter(|f| data.join(f).join("History").is_file())
        .collect();
    folders.sort_by_key(|f| (f != "Default", f.len(), f.clone()));
    let state = fs::read(data.join("Local State")).unwrap_or_default();
    let state: Value = serde_json::from_slice(&state).unwrap_or_default();
    found.extend(folders.into_iter().map(|folder| {
        let name = state["profile"]["info_cache"][&folder]["name"].as_str();
        let name = name.filter(|n| !n.trim().is_empty()).unwrap_or(&folder);
        (name.to_string(), data.join(&folder).join("History"))
    }));
    found
}

/// The ones `profiles.ini` lists.
fn firefox_profiles(data: &Path) -> Vec<Found> {
    let ini = fs::read_to_string(data.join("profiles.ini")).unwrap_or_default();
    let mut found = Vec::new();
    for section in ini
        .split("\n[")
        .filter(|s| s.trim_start_matches('[').starts_with("Profile"))
    {
        let value = |key: &str| {
            let mut lines = section.lines().filter_map(|l| l.split_once('='));
            lines.find(|(k, _)| k.trim() == key).map(|(_, v)| v.trim())
        };
        let Some(path) = value("Path") else { continue };
        let folder = match value("IsRelative") {
            Some("0") => PathBuf::from(path),
            _ => data.join(path.replace('/', "\\")),
        };
        let file = folder.join("places.sqlite");
        if file.is_file() {
            let name = value("Name").unwrap_or(path).to_string();
            found.push((name, file));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn folders(at: &Path) -> Folders {
        Folders {
            local: at.join("local"),
            roaming: at.join("roaming"),
            programs: vec![at.join("programs"), at.join("local")],
        }
    }

    #[test]
    fn every_profile_with_a_history_is_found_under_the_name_the_person_gave_it() {
        let folder = Folder::new();
        let data = folder.path().join(r"local\Google\Chrome\User Data");
        for profile in ["Profile 10", "Default", "Profile 2", "System Profile"] {
            folder.write(&data.join(profile).join("History"), b"");
        }
        fs::create_dir_all(data.join("Profile 3")).unwrap();
        let names =
            r#"{"profile":{"info_cache":{"Default":{"name":"工作"},"Profile 2":{"name":" "}}}}"#;
        folder.write(&data.join("Local State"), names.as_bytes());
        let exe = folder
            .path()
            .join(r"local\Google\Chrome\Application\chrome.exe");
        folder.write(&exe, b"");

        let found = folders(folder.path()).sources();
        let names: Vec<&str> = found.iter().map(|s| s.profile.as_str()).collect();
        assert_eq!(names, ["工作", "Profile 2", "Profile 10"]);
        assert_eq!(found[1].file, data.join(r"Profile 2\History"));
        assert!(found
            .iter()
            .all(|s| s.browser.name == "Chrome" && s.exe.as_ref() == Some(&exe)));
    }

    #[test]
    fn what_is_broken_or_missing_is_no_profile_or_keeps_its_folder_s_name() {
        let folder = Folder::new();
        assert_eq!(folders(folder.path()).sources(), []);
        let data = folder.path().join(r"local\Microsoft\Edge\User Data");
        folder.write(&data.join(r"Default\History"), b"");
        folder.write(&data.join("Local State"), b"{ not json");
        let found = folders(folder.path()).sources();
        assert_eq!(
            (found[0].profile.as_str(), &found[0].exe),
            ("Default", &None)
        );
    }

    #[test]
    fn an_opera_without_profile_folders_has_one() {
        let folder = Folder::new();
        let data = folder.path().join(r"roaming\Opera Software\Opera Stable");
        folder.write(&data.join("History"), b"");
        let found = folders(folder.path()).sources();
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn firefox_lists_its_profiles_itself() {
        let folder = Folder::new();
        let data = folder.path().join(r"roaming\Mozilla\Firefox");
        let away = folder.path().join("away");
        folder.write(&data.join(r"Profiles\a.default\places.sqlite"), b"");
        let ini = "[Install1]\r\nDefault=Profiles/a.default\r\n\r\n[Profile1]\r\nName=own\r\nIsRelative=1\r\nPath=Profiles/a.default\r\n\r\n[Profile0]\r\nName=empty\r\nIsRelative=1\r\nPath=Profiles/b\r\n\r\n[General]\r\nVersion=2\r\n";
        folder.write(&data.join("profiles.ini"), ini.as_bytes());
        let found = folders(folder.path()).sources();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].profile, "own");

        folder.write(&away.join("places.sqlite"), b"");
        let ini = format!(
            "{ini}[Profile2]\r\nName=away\r\nIsRelative=0\r\nPath={}\r\n",
            away.display()
        );
        folder.write(&data.join("profiles.ini"), ini.as_bytes());
        let found = folders(folder.path()).sources();
        assert_eq!(found[1].file, away.join("places.sqlite"));
    }
}
