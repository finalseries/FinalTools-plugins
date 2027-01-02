//! Discovery and validation of local external music sources under `<plugin-data>/sources/<id>/source.json`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use lang::Lang;
use serde::Deserialize;

/// Folder under the plug-in's data folder where external sources live.
pub const SOURCES_DIR: &str = "sources";
/// Manifest file inside each external source's folder.
pub const MANIFEST: &str = "source.json";
/// Optional user-configured Python path inside an external source's folder.
pub const PYTHON_FILE: &str = "python.txt";

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
struct RawManifest {
    name: String,
    en: Option<String>,
    detail: Option<String>,
    detail_en: Option<String>,
    command: Vec<String>,
    env: BTreeMap<String, String>,
    python: Option<bool>,
    actions: Vec<RawAction>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
struct RawAction {
    id: String,
    label: String,
    en: Option<String>,
    detail: Option<String>,
    detail_en: Option<String>,
    mode: Option<String>,
    terminal: Option<Vec<String>>,
    timeout_secs: Option<u64>,
}

/// One custom action declared by an external source for the settings page or menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionSpec {
    pub id: String,
    pub label: String,
    pub en: Option<String>,
    pub detail: Option<String>,
    pub detail_en: Option<String>,
    pub kind: ActionKind,
    pub timeout_secs: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionKind {
    /// Invokes `<command> <mode> --root <dir>` and expects JSON `{ok, data: {message}}`.
    Mode(String),
    /// Opens a console window running this command.
    Terminal(Vec<String>),
}

/// Lightweight description of an action for UI layers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionSummary {
    pub id: String,
    pub label: String,
    pub en: Option<String>,
    pub detail: Option<String>,
    pub detail_en: Option<String>,
    pub terminal: bool,
}

impl ActionSummary {
    pub fn display_label(&self) -> &str {
        match (lang::current(), self.en.as_deref()) {
            (Lang::En, Some(en)) if !en.is_empty() => en,
            _ => &self.label,
        }
    }

    pub fn display_detail(&self) -> Option<&str> {
        match lang::current() {
            Lang::En => self
                .detail_en
                .as_deref()
                .filter(|s| !s.is_empty())
                .or_else(|| self.detail.as_deref().filter(|s| !s.is_empty())),
            Lang::Zh => self.detail.as_deref().filter(|s| !s.is_empty()),
        }
    }
}

/// One validated external music source on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceSpec {
    pub id: String,
    pub dir: PathBuf,
    pub data_dir: PathBuf,
    pub name: String,
    pub en: Option<String>,
    pub detail: Option<String>,
    pub detail_en: Option<String>,
    pub command: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub python: bool,
    pub actions: Vec<ActionSpec>,
}

impl SourceSpec {
    pub fn summary(&self) -> SourceSummary {
        SourceSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            en: self.en.clone(),
            detail: self.detail.clone(),
            detail_en: self.detail_en.clone(),
            python: self.python,
            actions: self
                .actions
                .iter()
                .map(|a| ActionSummary {
                    id: a.id.clone(),
                    label: a.label.clone(),
                    en: a.en.clone(),
                    detail: a.detail.clone(),
                    detail_en: a.detail_en.clone(),
                    terminal: matches!(a.kind, ActionKind::Terminal(_)),
                })
                .collect(),
        }
    }

    pub fn display_name(&self) -> &str {
        match (lang::current(), self.en.as_deref()) {
            (Lang::En, Some(en)) if !en.is_empty() => en,
            _ => &self.name,
        }
    }

    pub fn expand(&self, raw: &str) -> String {
        raw.replace("${DIR}", &self.dir.to_string_lossy())
            .replace("${DATA}", &self.data_dir.to_string_lossy())
    }
}

/// Lightweight description of an external source for `Player`, `Board`, and `page`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceSummary {
    pub id: String,
    pub name: String,
    pub en: Option<String>,
    pub detail: Option<String>,
    pub detail_en: Option<String>,
    pub python: bool,
    pub actions: Vec<ActionSummary>,
}

impl SourceSummary {
    pub fn display_name(&self) -> &str {
        match (lang::current(), self.en.as_deref()) {
            (Lang::En, Some(en)) if !en.is_empty() => en,
            _ => &self.name,
        }
    }

    pub fn display_detail(&self) -> Option<&str> {
        match lang::current() {
            Lang::En => self
                .detail_en
                .as_deref()
                .filter(|s| !s.is_empty())
                .or_else(|| self.detail.as_deref().filter(|s| !s.is_empty())),
            Lang::Zh => self.detail.as_deref().filter(|s| !s.is_empty()),
        }
    }
}

/// Valid folder/source IDs: 1..=32 ASCII lowercase letters, digits, `-`, or `_`,
/// starting with an ASCII letter or digit, and not colliding with built-in sources.
pub fn valid_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'_')
    {
        return false;
    }
    !matches!(id, "roon" | "youtube" | "external")
}

fn valid_action_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 32
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'_')
}

pub(crate) fn is_python_token(token: &str) -> bool {
    let lower = token.trim().to_ascii_lowercase();
    matches!(lower.as_str(), "python" | "python3" | "python.exe")
}

fn parse_one(id: String, dir: PathBuf, data_dir: PathBuf) -> Option<SourceSpec> {
    let bytes = fs::read(dir.join(MANIFEST)).ok()?;
    let raw: RawManifest = serde_json::from_slice(&bytes).ok()?;
    let name = raw.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 32 {
        return None;
    }
    if raw.command.is_empty() || raw.command[0].trim().is_empty() {
        return None;
    }
    let python = raw.python.unwrap_or_else(|| {
        raw.command
            .first()
            .is_some_and(|first| is_python_token(first))
    });
    let mut actions = Vec::new();
    for action in raw.actions {
        if !valid_action_id(&action.id) || action.label.trim().is_empty() {
            continue;
        }
        if actions.iter().any(|seen: &ActionSpec| seen.id == action.id) {
            continue;
        }
        let kind = match (action.mode, action.terminal) {
            (Some(mode), None) if !mode.trim().is_empty() => ActionKind::Mode(mode.trim().into()),
            (None, Some(cmd)) if !cmd.is_empty() && !cmd[0].trim().is_empty() => {
                ActionKind::Terminal(cmd)
            }
            _ => continue,
        };
        actions.push(ActionSpec {
            id: action.id,
            label: action.label.trim().into(),
            en: action
                .en
                .map(|s| s.trim().into())
                .filter(|s: &String| !s.is_empty()),
            detail: action
                .detail
                .map(|s| s.trim().into())
                .filter(|s: &String| !s.is_empty()),
            detail_en: action
                .detail_en
                .map(|s| s.trim().into())
                .filter(|s: &String| !s.is_empty()),
            kind,
            timeout_secs: action.timeout_secs,
        });
    }
    Some(SourceSpec {
        id,
        dir,
        data_dir,
        name,
        en: raw
            .en
            .map(|s| s.trim().into())
            .filter(|s: &String| !s.is_empty()),
        detail: raw
            .detail
            .map(|s| s.trim().into())
            .filter(|s: &String| !s.is_empty()),
        detail_en: raw
            .detail_en
            .map(|s| s.trim().into())
            .filter(|s: &String| !s.is_empty()),
        command: raw.command,
        env: raw.env,
        python,
        actions,
    })
}

/// Scans `<folder>/sources/*/source.json` and returns all valid external sources sorted by ID.
pub fn discover(folder: &Path) -> Vec<SourceSpec> {
    let root = folder.join(SOURCES_DIR);
    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !valid_id(name) {
            continue;
        }
        if let Some(spec) = parse_one(name.into(), path, folder.to_path_buf()) {
            found.push(spec);
        }
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

/// Returns lightweight summaries of all discovered external sources.
pub fn summaries(folder: &Path) -> Vec<SourceSummary> {
    discover(folder).iter().map(SourceSpec::summary).collect()
}

/// Picks the requested external source if present, or falls back to the first discovered one.
pub fn resolve(folder: &Path, wanted: Option<&str>) -> Option<SourceSpec> {
    let all = discover(folder);
    if let Some(wanted) = wanted {
        if let Some(found) = all.iter().find(|s| s.id == wanted) {
            return Some(found.clone());
        }
    }
    all.into_iter().next()
}

/// Reads the user-configured Python path for an external source, or empty when auto-detected.
pub fn python_text(folder: &Path, id: &str) -> String {
    if !valid_id(id) {
        return String::new();
    }
    fs::read_to_string(folder.join(SOURCES_DIR).join(id).join(PYTHON_FILE))
        .map(|text| text.trim().trim_matches('"').trim().to_string())
        .unwrap_or_default()
}

/// Saves the user-configured Python path for an external source, or removes it when empty.
pub fn set_python(folder: &Path, id: &str, path: &str) -> bool {
    if !valid_id(id) {
        return false;
    }
    let dir = folder.join(SOURCES_DIR).join(id);
    if !dir.is_dir() {
        return false;
    }
    let file = dir.join(PYTHON_FILE);
    let path = path.trim().trim_matches('"').trim();
    if path.is_empty() {
        return match fs::remove_file(&file) {
            Ok(()) => true,
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        };
    }
    fs::write(&file, path).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    #[test]
    fn valid_ids_are_safe_and_never_collide() {
        assert!(valid_id("local-library"));
        assert!(valid_id("navidrome_1"));
        assert!(!valid_id(""));
        assert!(!valid_id("roon"));
        assert!(!valid_id("youtube"));
        assert!(!valid_id("external"));
        assert!(!valid_id("../escape"));
        assert!(!valid_id("Upper"));
        assert!(!valid_id("-leading"));
    }

    #[test]
    fn discovers_and_validates_sources_in_order() {
        let folder = Folder::new();
        let sources = folder.0.join(SOURCES_DIR);
        fs::create_dir_all(sources.join("b-source")).unwrap();
        fs::create_dir_all(sources.join("a-source")).unwrap();
        fs::create_dir_all(sources.join("broken")).unwrap();
        fs::create_dir_all(sources.join("roon")).unwrap();
        fs::write(
            sources.join("b-source").join(MANIFEST),
            r#"{"name":"本地曲库","en":"Local Library","command":["python","provider.py"],"actions":[{"id":"check","label":"测试","en":"Test","mode":"check"}]}"#,
        )
        .unwrap();
        fs::write(
            sources.join("a-source").join(MANIFEST),
            r#"{"name":"Navidrome","command":["navidrome-bridge.exe"]}"#,
        )
        .unwrap();
        fs::write(sources.join("broken").join(MANIFEST), r#"{"name":""}"#).unwrap();
        fs::write(
            sources.join("roon").join(MANIFEST),
            r#"{"name":"Clash","command":["x"]}"#,
        )
        .unwrap();

        let all = discover(&folder.0);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].id, "a-source");
        assert!(!all[0].python);
        assert_eq!(all[1].id, "b-source");
        assert!(all[1].python);
        assert_eq!(all[1].actions.len(), 1);
        assert_eq!(all[1].display_name(), "本地曲库");
        lang::with(Lang::En, || {
            assert_eq!(all[1].display_name(), "Local Library");
            assert_eq!(all[1].summary().actions[0].display_label(), "Test");
        });
        assert_eq!(resolve(&folder.0, Some("b-source")).unwrap().id, "b-source");
        assert_eq!(resolve(&folder.0, Some("missing")).unwrap().id, "a-source");

        assert!(set_python(
            &folder.0,
            "b-source",
            r#" "C:\Python\python.exe" "#
        ));
        assert_eq!(
            python_text(&folder.0, "b-source"),
            r#"C:\Python\python.exe"#
        );
        assert!(set_python(&folder.0, "b-source", ""));
        assert_eq!(python_text(&folder.0, "b-source"), "");
    }
}
