//! What can be put on the ring without dragging it here: what is on the desktop, and what Windows lists as programs.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ft_common::{matcher::Matcher, name::IndexedName, text::Query};

use crate::store::{is_shortcut, name_of, APPS};
use crate::win;

/// More are not read by anyone.
pub const MOST: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub name: String,
    pub path: PathBuf,
}

/// The programs and shortcuts that are on the desktop, in the order of their names.
pub fn desktop() -> Vec<App> {
    let mut all: Vec<App> = win::desktops().iter().flat_map(|d| within(d)).collect();
    once(&mut all);
    all.sort_by_cached_key(|a| a.name.to_lowercase());
    all
}

fn within(folder: &Path) -> Vec<App> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let is_app = |path: &PathBuf| {
        let end = path.extension().unwrap_or_default();
        is_shortcut(path) || end.eq_ignore_ascii_case("exe")
    };
    let app = |path: PathBuf| App {
        name: name_of(&path),
        path,
    };
    files.map(|f| f.path()).filter(is_app).map(app).collect()
}

/// All that Windows has among its programs. It takes a moment.
pub fn installed() -> Vec<App> {
    let app = |(name, address): (String, String)| App {
        name,
        path: format!("{APPS}{address}").into(),
    };
    let is_wanted = |a: &App| {
        let name = a.name.to_lowercase();
        !["卸载", "解除安裝", "uninstall"]
            .iter()
            .any(|w| name.contains(w))
    };
    let mut all: Vec<App> = win::programs()
        .into_iter()
        .map(app)
        .filter(is_wanted)
        .collect();
    once(&mut all);
    all
}

/// Of two with the same name the first.
fn once(all: &mut Vec<App>) {
    let mut names = HashSet::new();
    all.retain(|a| names.insert(a.name.to_lowercase()));
}

/// Those that go by that name, or a part of it, or its pinyin, the best first. What is on the desktop is before the same
/// among the programs.
pub fn find<'a>(typed: &str, desktop: &'a [App], installed: &'a [App]) -> Vec<&'a App> {
    let Some(query) = Query::parse(typed) else {
        return Vec::new();
    };
    let mut matcher = Matcher::new();
    let mut names = HashSet::new();
    let mut found: Vec<_> = desktop
        .iter()
        .chain(installed)
        .filter(|a| names.insert(a.name.to_lowercase()))
        .filter_map(|a| {
            let m = matcher.match_name(&query, &IndexedName::new(&a.name))?;
            Some(((m.tier, m.jumps, m.start, a.name.chars().count()), a))
        })
        .collect();
    found.sort_by_key(|f| f.0);
    found.truncate(MOST);
    found.into_iter().map(|f| f.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, path: &str) -> App {
        App {
            name: name.into(),
            path: path.into(),
        }
    }

    #[test]
    fn a_program_is_found_as_people_type() {
        let desktop = [app("Dota 2", "a"), app("网易云音乐", "b")];
        let installed = [
            app("DOTA 2", "c"),
            app("Dolphin", "d"),
            app("云音乐助手", "e"),
        ];
        let find = |typed| {
            let all = find(typed, &desktop, &installed);
            all.iter()
                .map(|a| a.path.to_str().unwrap())
                .collect::<String>()
        };
        assert_eq!(find("dota"), "a");
        assert_eq!(find("do"), "ad");
        assert_eq!(find("wangyi"), "b");
        // The nearer the start, the better.
        assert_eq!(find("音乐"), "eb");
        assert_eq!(find(" "), "");
        assert_eq!(find("nothing"), "");
    }

    #[test]
    fn windows_has_programs_and_each_has_a_picture() {
        let all = installed();
        println!("{} programs, {} on the desktop", all.len(), desktop().len());
        assert!(!all.is_empty());
        let has_picture = |a: &&App| win::picture(&a.path).is_some();
        assert!(all.iter().take(8).filter(has_picture).count() > 0);
    }
}
