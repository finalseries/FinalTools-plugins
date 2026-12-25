//! What is kept from one time to the next, in the plug-in's own folder: the panel and the window both read it there. What
//! the person chose is one file and what was fetched is another, since the window may be open for days and is not to undo
//! what was chosen in the panel meanwhile.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::history::Span;
use crate::money::{by_code, COMMON, COMMON_COINS};
use crate::typed::Money;

/// More in common use would be no choice any more.
pub const MAX_COMMON: usize = 20;
/// With one there would be nothing to go to.
pub const MIN_COMMON: usize = 2;

const CHOSEN: &str = "chosen.json";
const FETCHED: &str = "fetched.json";
const ASK: &str = "ask.txt";
const TAKEN: &str = "ask.taken.txt";
/// Longer than anything that is typed.
const MAX_ASK: usize = 1000;

/// What the person chose.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    /// The currencies in common use. The first is the person's own.
    pub common: Vec<Money>,
    pub span: Span,
    /// The plug-in opens its own window, not the panel.
    pub window: bool,
}

impl Chosen {
    /// For one who has chosen nothing. `own` is the currency of the person's region.
    pub fn new(own: Option<&str>) -> Chosen {
        let all = own.into_iter().chain(COMMON).chain(COMMON_COINS);
        Chosen {
            common: unique(all.filter_map(by_code)),
            span: Span::Month,
            window: false,
        }
    }

    fn to_json(&self) -> Value {
        let common: Vec<&str> = self.common.iter().map(|c| c.code).collect();
        json!({ "common": common, "span": self.span.id(), "window": self.window })
    }

    /// Of version 0.1 there is the list alone, which has no coins: they are new to it, and put at its end.
    fn from_json(kept: &Value) -> Option<Chosen> {
        let codes = kept["common"].as_array()?.iter().filter_map(Value::as_str);
        let mut common = unique(codes.filter_map(by_code));
        if common.len() < MIN_COMMON {
            return None;
        }
        let window = kept["window"].as_bool();
        if window.is_none() {
            let coins = COMMON_COINS.into_iter().filter_map(by_code);
            common = unique(common.into_iter().chain(coins));
        }
        let span = kept["span"].as_str().and_then(Span::of_id);
        Some(Chosen {
            common,
            span: span.unwrap_or(Span::Month),
            window: window.unwrap_or(false),
        })
    }

    pub fn put_first(&mut self, money: Money) {
        if let Some(at) = self.common.iter().position(|c| *c == money) {
            self.common[..=at].rotate_right(1);
        }
    }

    pub fn remove(&mut self, money: Money) {
        if self.common.len() > MIN_COMMON {
            self.common.retain(|c| *c != money);
        }
    }

    pub fn add(&mut self, money: Money) {
        if self.common.len() < MAX_COMMON && !self.common.contains(&money) {
            self.common.push(money);
        }
    }
}

fn unique(all: impl Iterator<Item = Money>) -> Vec<Money> {
    let mut out = Vec::new();
    for one in all {
        if !out.contains(&one) && out.len() < MAX_COMMON {
            out.push(one);
        }
    }
    out
}

/// The plug-in's folder.
#[derive(Clone, Debug)]
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(path: &Path) -> Folder {
        Folder(path.into())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    fn read(&self, name: &str) -> Option<Value> {
        serde_json::from_slice(&fs::read(self.0.join(name)).ok()?).ok()
    }

    /// Whole or not at all: the other process may read it at any time.
    fn write(&self, name: &str, bytes: &[u8]) -> bool {
        let new = self.0.join(format!("{name}.{}.new", std::process::id()));
        let done = fs::write(&new, bytes).and_then(|()| fs::rename(&new, self.0.join(name)));
        if done.is_err() {
            let _ = fs::remove_file(new);
        }
        done.is_ok()
    }

    pub fn chosen(&self) -> Option<Chosen> {
        Chosen::from_json(&self.read(CHOSEN)?)
    }

    /// What was kept by a version that gave it to FinalTools.
    pub fn chosen_before(record: &[u8]) -> Option<Chosen> {
        Chosen::from_json(&serde_json::from_slice(record).ok()?)
    }

    pub fn keep_chosen(&self, chosen: &Chosen) -> bool {
        self.write(CHOSEN, chosen.to_json().to_string().as_bytes())
    }

    pub fn fetched(&self) -> Value {
        self.read(FETCHED).unwrap_or_default()
    }

    pub fn keep_fetched(&self, fetched: &Value) -> bool {
        self.write(FETCHED, fetched.to_string().as_bytes())
    }

    /// For the window: what was typed in FinalTools, and whether its theme is the dark one. It takes it once.
    pub fn put_ask(&self, text: &str, dark: bool) -> bool {
        let text: String = text.chars().take(MAX_ASK).collect();
        let theme = if dark { "dark" } else { "light" };
        self.write(ASK, format!("{theme}\n{text}").as_bytes())
    }

    pub fn take_ask(&self) -> Option<(String, bool)> {
        // The panel may put another one there at any time, which is not to go with this one. One that could not be read the
        // last time is still there, until there is a newer one.
        let taken = self.0.join(TAKEN);
        let _ = fs::rename(self.0.join(ASK), &taken);
        let ask = fs::read_to_string(&taken).ok()?;
        fs::remove_file(taken).ok()?;
        let (theme, text) = ask.split_once('\n')?;
        Some((text.into(), theme == "dark"))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A folder that goes when it is dropped.
    pub struct Temporary(pub Folder);

    impl Temporary {
        pub fn new() -> Temporary {
            use std::sync::atomic::{AtomicU32, Ordering};
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "ft-currency-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let path = std::env::temp_dir().join(name);
            fs::create_dir_all(&path).unwrap();
            Temporary(Folder(path))
        }
    }

    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0 .0);
        }
    }

    fn codes(chosen: &Chosen) -> Vec<&str> {
        chosen.common.iter().map(|c| c.code).collect()
    }

    #[test]
    fn what_was_chosen_is_there_again() {
        let folder = Temporary::new();
        assert_eq!(folder.0.chosen(), None);
        let mut chosen = Chosen::new(Some("THB"));
        assert_eq!(codes(&chosen)[..3], ["THB", "CNY", "USD"]);
        assert_eq!(codes(&chosen)[8..], COMMON_COINS);
        assert_eq!(Chosen::new(Some("???")).common[0].code, "CNY");
        (chosen.window, chosen.span) = (true, Span::Year);
        chosen.put_first(by_code("ETH").unwrap());
        assert!(folder.0.keep_chosen(&chosen));
        assert_eq!(folder.0.chosen(), Some(chosen));
        for broken in ["", "no json", r#"{"common":["USD","USD"]}"#] {
            fs::write(folder.0.path().join(CHOSEN), broken).unwrap();
            assert_eq!(folder.0.chosen(), None);
        }
        let all = fs::read_dir(folder.0.path()).unwrap().count();
        assert_eq!(all, 1, "nothing is left beside it");
    }

    #[test]
    fn the_list_of_the_version_before_gets_the_coins() {
        let old = br#"{"common":["TWD","JPY"],"rates":{}}"#;
        let chosen = Folder::chosen_before(old).unwrap();
        assert_eq!(codes(&chosen)[..3], ["TWD", "JPY", "BTC"]);
        assert!(!chosen.window);
        assert_eq!(Folder::chosen_before(b"no json"), None);
    }

    #[test]
    fn the_lists_ends_are_kept_to() {
        let mut chosen = Chosen::new(None);
        for money in crate::money::all() {
            chosen.add(money);
            chosen.add(money);
        }
        assert_eq!(chosen.common.len(), MAX_COMMON);
        for money in crate::money::all() {
            chosen.remove(money);
        }
        assert_eq!(chosen.common.len(), MIN_COMMON);
    }

    #[test]
    fn a_question_that_cannot_be_read_yet_is_there_the_next_time() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = Temporary::new();
        folder.0.put_ask("1", false);
        fs::rename(folder.0.path().join(ASK), folder.0.path().join(TAKEN)).unwrap();
        let mut alone = fs::OpenOptions::new();
        let alone = alone.read(true).share_mode(0);
        let held = alone.open(folder.0.path().join(TAKEN)).unwrap();
        assert_eq!(folder.0.take_ask(), None);
        drop(held);
        assert_eq!(folder.0.take_ask(), Some(("1".into(), false)));

        folder.0.put_ask("2", false);
        fs::rename(folder.0.path().join(ASK), folder.0.path().join(TAKEN)).unwrap();
        folder.0.put_ask("3", true);
        assert_eq!(folder.0.take_ask(), Some(("3".into(), true)), "the newer");
        assert_eq!(folder.0.take_ask(), None);
    }

    #[test]
    fn a_question_is_taken_once() {
        let folder = Temporary::new();
        assert!(folder.0.put_ask("1.5万日元", true));
        assert_eq!(folder.0.take_ask(), Some(("1.5万日元".into(), true)));
        assert_eq!(folder.0.take_ask(), None);
        assert_eq!(fs::read_dir(folder.0.path()).unwrap().count(), 0);
        // None is lost, however the two are at it.
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let late = || std::time::Instant::now() > end;
        let last = std::thread::scope(|s| {
            s.spawn(|| {
                for n in 0..300 {
                    while !folder.0.put_ask(&n.to_string(), false) && !late() {}
                }
            });
            let mut last = None;
            while last.as_deref() != Some("299") && !late() {
                last = folder.0.take_ask().map(|(text, _)| text).or(last);
            }
            last
        });
        assert_eq!(last.as_deref(), Some("299"));
        let nowhere = Folder::new(Path::new("Z:\\no such folder"));
        assert!(!nowhere.put_ask("1", false) && nowhere.take_ask().is_none());
    }
}
