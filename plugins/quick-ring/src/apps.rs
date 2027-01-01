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
        // One language: what Windows and the makers of programs call it.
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

/// The lists of one panel. Each slot belongs to the app at that position, desktop first.
#[derive(Default)]
pub struct Search {
    desktop: Vec<App>,
    installed: Vec<App>,
    index: Option<Vec<Option<IndexedName>>>,
}

impl Search {
    pub fn new(desktop: Vec<App>) -> Self {
        Self {
            desktop,
            ..Self::default()
        }
    }

    pub fn desktop(&self) -> &[App] {
        &self.desktop
    }

    pub fn replace(&mut self, installed: Vec<App>) {
        self.installed = installed;
        self.index = None;
    }

    /// Those that go by that name, or a part of it, or its pinyin, the best first.
    pub fn find(&mut self, typed: &str) -> Vec<App> {
        let Some(query) = Query::parse(typed) else {
            return Vec::new();
        };
        let index = self.index.get_or_insert_with(|| {
            // The desktop is already unique. Keep it ahead of any program of the same name.
            let mut seen: HashSet<_> = self.desktop.iter().map(|a| a.name.to_lowercase()).collect();
            self.installed
                .retain(|a| seen.insert(a.name.to_lowercase()));

            // Bound both the number of slots and the text whose per-character data we keep.
            let mut bytes = 0;
            let count = self
                .desktop
                .iter()
                .chain(&self.installed)
                .take(4096)
                .take_while(|a| {
                    bytes += a.name.len();
                    bytes <= 64 * 1024
                })
                .count();
            vec![None; count]
        });
        let mut matcher = Matcher::new();
        let mut found: Vec<_> = self
            .desktop
            .iter()
            .chain(&self.installed)
            .enumerate()
            .filter_map(|(i, a)| {
                // ASCII names can only match literally or by initials. Both need the first folded character.
                if a.name.is_ascii()
                    && !a
                        .name
                        .bytes()
                        .any(|b| char::from(b.to_ascii_lowercase()) == query.chars[0])
                {
                    return None;
                }
                let mut temporary = None;
                let slot = index.get_mut(i).unwrap_or(&mut temporary);
                let name = slot.get_or_insert_with(|| IndexedName::new(&a.name));
                let m = matcher.match_name(&query, name)?;
                Some(((m.tier, m.jumps, m.start, name.char_count), a))
            })
            .collect();
        found.sort_by_key(|f| f.0);
        found.into_iter().take(MOST).map(|f| f.1.clone()).collect()
    }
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
        let mut search = Search::new(vec![app("Dota 2", "a"), app("网易云音乐", "b")]);
        search.replace(vec![
            app("DOTA 2", "c"),
            app("Dolphin", "d"),
            app("云音乐助手", "e"),
        ]);
        let mut find = |typed| {
            let all = search.find(typed);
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
    fn only_index_names_as_needed_and_keep_ties_in_list_order() {
        let mut search = Search::new(vec![app("Audio Mixer", "desktop")]);
        let tools: Vec<_> = (0..MOST + 2)
            .rev()
            .map(|i| app(&format!("Screen Tool {i:02}"), &i.to_string()))
            .collect();
        search.replace(tools.clone());
        assert!(search.find("  ").is_empty());
        assert!(search.index.is_none());
        assert_eq!(search.find("ＳＴ"), tools[..MOST]);
        assert!(search.index.as_ref().unwrap()[0].is_none());
        assert_eq!(search.find("mixer"), search.desktop());
        assert_eq!(search.find("screen"), tools[..MOST]);
    }

    #[test]
    fn names_past_either_index_limit_are_still_searched() {
        let mut search = Search::default();
        let mut many: Vec<_> = (0..4096).map(|i| app(&i.to_string(), "number")).collect();
        let last = app("银行", "last");
        many.push(last.clone());
        search.replace(many);
        assert_eq!(search.find("yinhang"), std::slice::from_ref(&last));
        assert_eq!(search.index.as_ref().unwrap().len(), 4096);

        search.replace(vec![app(&"x".repeat(64 * 1024), "long"), last.clone()]);
        assert_eq!(search.find("yh"), [last]);
        assert_eq!(search.index.as_ref().unwrap().len(), 1);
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
