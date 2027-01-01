//! Which browsers there are, and where each keeps its history.
//!
//! Nearly every browser is Chromium or Firefox underneath, and keeps its files as that does: what differs is the folder.

use std::fs;
use std::path::{Path, PathBuf};

use lang::Text;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Chromium,
    Firefox,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Browser {
    pub name: Text,
    pub engine: Engine,
    /// Where its profiles are.
    data: Place,
}

#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// In `%LOCALAPPDATA%`.
    Local(&'static str),
    /// In `%APPDATA%`.
    Roaming(&'static str),
}

const fn chromium(name: &'static str, data: &'static str) -> Browser {
    Browser {
        name: Text::same(name),
        engine: Engine::Chromium,
        data: Place::Local(data),
    }
}

const fn opera(name: &'static str, data: &'static str) -> Browser {
    Browser {
        name: Text::same(name),
        engine: Engine::Chromium,
        data: Place::Roaming(data),
    }
}

const fn firefox(name: &'static str, data: &'static str) -> Browser {
    Browser {
        name: Text::same(name),
        engine: Engine::Firefox,
        data: Place::Roaming(data),
    }
}

/// Of two that have a page at the same moment the first is shown: a browser that took over the history of another comes
/// after it.
#[rustfmt::skip]
pub static BROWSERS: &[Browser] = &[
    chromium("Chrome", r"Google\Chrome\User Data"),
    chromium("Edge", r"Microsoft\Edge\User Data"),
    firefox("Firefox", r"Mozilla\Firefox"),
    chromium("Brave", r"BraveSoftware\Brave-Browser\User Data"),
    chromium("Vivaldi", r"Vivaldi\User Data"),
    opera("Opera", r"Opera Software\Opera Stable"),
    opera("Opera GX", r"Opera Software\Opera GX Stable"),
    Browser { name: Text::new("夸克", "Quark"), ..chromium("Quark", r"Quark\User Data") },
    chromium("ego lite", r"Citro Labs\ego lite\User Data"),
    chromium("Yandex", r"Yandex\YandexBrowser\User Data"),
    chromium("Chromium", r"Chromium\User Data"),
    chromium("Chrome Beta", r"Google\Chrome Beta\User Data"),
    chromium("Chrome Dev", r"Google\Chrome Dev\User Data"),
    chromium("Chrome Canary", r"Google\Chrome SxS\User Data"),
    chromium("Edge Beta", r"Microsoft\Edge Beta\User Data"),
    chromium("Edge Dev", r"Microsoft\Edge Dev\User Data"),
    chromium("Edge Canary", r"Microsoft\Edge SxS\User Data"),
    firefox("Zen", "zen"),
    firefox("LibreWolf", "librewolf"),
    firefox("Waterfox", "Waterfox"),
];

/// One profile of a browser: a history of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub browser: &'static Browser,
    /// The profile's, as the person sees it in the browser.
    pub profile: String,
    /// The database.
    pub file: PathBuf,
}

impl Source {
    /// The database with the pictures of the sites, beside the history.
    pub fn icons(&self) -> PathBuf {
        self.file.with_file_name(match self.browser.engine {
            Engine::Chromium => "Favicons",
            Engine::Firefox => "favicons.sqlite",
        })
    }
}

/// The folders to look in.
pub struct Folders {
    pub local: PathBuf,
    pub roaming: PathBuf,
}

impl Folders {
    /// The person's.
    pub fn own() -> Folders {
        let of = |name| std::env::var_os(name).map(PathBuf::from);
        Folders {
            local: of("LOCALAPPDATA").unwrap_or_default(),
            roaming: of("APPDATA").unwrap_or_default(),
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
        let found = match browser.engine {
            Engine::Chromium => chromium_profiles(&data),
            Engine::Firefox => firefox_profiles(&data),
        };
        let source = |(profile, file)| Source {
            browser,
            profile,
            file,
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

        let found = folders(folder.path()).sources();
        let names: Vec<&str> = found.iter().map(|s| s.profile.as_str()).collect();
        assert_eq!(names, ["工作", "Profile 2", "Profile 10"]);
        assert_eq!(found[1].file, data.join(r"Profile 2\History"));
        assert_eq!(found[1].icons(), data.join(r"Profile 2\Favicons"));
        assert!(found.iter().all(|s| s.browser.name == "Chrome"));
    }

    #[test]
    fn what_is_broken_or_missing_is_no_profile_or_keeps_its_folder_s_name() {
        let folder = Folder::new();
        assert_eq!(folders(folder.path()).sources(), []);
        let data = folder.path().join(r"local\Microsoft\Edge\User Data");
        folder.write(&data.join(r"Default\History"), b"");
        folder.write(&data.join("Local State"), b"{ not json");
        let found = folders(folder.path()).sources();
        assert_eq!(found[0].profile, "Default");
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
