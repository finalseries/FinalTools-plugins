//! What is kept from one time to the next, in the plug-in's own folder: what the person chose is one file and what
//! was fetched is another.

use std::fs;
use std::path::{Path, PathBuf};

use lang::Lang;
use serde_json::{json, Value};

use crate::history::Span;
use crate::money::{by_code, COMMON, COMMON_COINS, COMMON_ENGLISH};
use crate::typed::Money;

/// More in common use would be no choice any more.
pub const MAX_COMMON: usize = 20;
/// With one there would be nothing to go to.
pub const MIN_COMMON: usize = 2;

const CHOSEN: &str = "chosen.json";
const FETCHED: &str = "fetched.json";

/// What the person chose.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    /// The currencies in common use. The first is the person's own.
    pub common: Vec<Money>,
    pub span: Span,
    /// The line is large, in the place of the other currencies. Before 0.3.0 it was whether the plug-in had a window of its
    /// own, whose main thing that line was, and it is kept under that name.
    pub large: bool,
    /// An amount without a currency is in the person's own one and not in the next. So it began, and was kept with the list:
    /// it goes on until another is put first.
    pub outward: bool,
}

impl Chosen {
    /// For one who has chosen nothing. `own` is the currency of the person's region. It is not kept before something is
    /// chosen, and what is kept is the same in every language.
    pub fn new(own: Option<&str>) -> Chosen {
        let lang = lang::current();
        let common = match lang {
            Lang::Zh => COMMON,
            Lang::En => COMMON_ENGLISH,
        };
        let all = own.into_iter().chain(common).chain(COMMON_COINS);
        let common = unique(all.filter_map(by_code));
        // Dollars are what others are told in, so in English who has them begins with what they are in euros.
        let outward = lang == Lang::En && common[0].code == "USD";
        Chosen {
            common,
            span: Span::Month,
            large: false,
            outward,
        }
    }

    /// From which into which it is until one is typed.
    pub fn start(&self) -> (Money, Money) {
        let (own, next) = (self.common[0], self.common[1]);
        match self.outward {
            true => (own, next),
            false => (next, own),
        }
    }

    fn to_json(&self) -> Value {
        let common: Vec<&str> = self.common.iter().map(|c| c.code).collect();
        json!({ "common": common, "span": self.span.id(), "window": self.large, "outward": self.outward })
    }

    /// Of version 0.1 there is the list alone, which has no coins: they are new to it, and put at its end.
    fn from_json(kept: &Value) -> Option<Chosen> {
        let codes = kept["common"].as_array()?.iter().filter_map(Value::as_str);
        let mut common = unique(codes.filter_map(by_code));
        if common.len() < MIN_COMMON {
            return None;
        }
        let large = kept["window"].as_bool();
        if large.is_none() {
            let coins = COMMON_COINS.into_iter().filter_map(by_code);
            common = unique(common.into_iter().chain(coins));
        }
        let span = kept["span"].as_str().and_then(Span::of_id);
        Some(Chosen {
            common,
            span: span.unwrap_or(Span::Month),
            large: large.unwrap_or(false),
            outward: kept["outward"].as_bool().unwrap_or(false),
        })
    }

    pub fn put_first(&mut self, money: Money) {
        if let Some(at) = self.common.iter().position(|c| *c == money) {
            self.common[..=at].rotate_right(1);
            self.outward &= at == 0;
        }
    }

    pub fn remove(&mut self, money: Money) {
        if self.common.len() > MIN_COMMON {
            self.outward &= self.common[0] != money;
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

    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.0
    }

    fn read(&self, name: &str) -> Option<Value> {
        serde_json::from_slice(&fs::read(self.0.join(name)).ok()?).ok()
    }

    /// Whole or not at all: the program may be ended at any time.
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
    fn chosen_before(record: &[u8]) -> Option<Chosen> {
        Chosen::from_json(&serde_json::from_slice(record).ok()?)
    }

    /// What the person chose, or what one has who chose nothing in the region of `own`. `record` is what a version that did
    /// not have a folder gave FinalTools to keep. With whether that is to be let go of: it is in the folder by now, or no good.
    pub fn begin(&self, record: Option<&[u8]>, own: Option<&str>) -> (Chosen, bool) {
        let kept = self.chosen();
        let record = record.filter(|r| !r.is_empty());
        let before = record.filter(|_| kept.is_none());
        let before = before.and_then(Folder::chosen_before);
        let done = before.as_ref().is_none_or(|b| self.keep_chosen(b));
        let chosen = before.or(kept).unwrap_or(Chosen::new(own));
        (chosen, record.is_some() && done)
    }

    pub fn keep_chosen(&self, chosen: &Chosen) -> bool {
        self.write(CHOSEN, chosen.to_json().to_string().as_bytes())
    }

    pub fn fetched(&self) -> Value {
        self.read(FETCHED).unwrap_or_default()
    }

    pub fn keep_fetched(&self, fetched: &impl serde::Serialize) -> bool {
        serde_json::to_vec(fetched).is_ok_and(|bytes| self.write(FETCHED, &bytes))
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
    fn failed_saves_leave_the_previous_file_and_can_be_retried() {
        let folder = Temporary::new();
        let old = json!({"past": {}});
        assert!(folder.0.keep_fetched(&old));

        // A tuple cannot be a JSON object key.
        let invalid = std::collections::BTreeMap::from([((1, 2), 3)]);
        assert!(!folder.0.keep_fetched(&invalid));
        assert_eq!(folder.0.fetched(), old);

        let temp = folder
            .0
            .path()
            .join(format!("{FETCHED}.{}.new", std::process::id()));
        fs::create_dir(&temp).unwrap();
        let new = json!({"rates": null, "prices": null, "past": {}});
        assert!(!folder.0.keep_fetched(&new));
        assert_eq!(folder.0.fetched(), old);
        fs::remove_dir(temp).unwrap();
        assert!(folder.0.keep_fetched(&new));
        assert_eq!(folder.0.fetched(), new);
    }

    #[test]
    fn what_was_chosen_is_there_again() {
        let folder = Temporary::new();
        assert_eq!(folder.0.chosen(), None);
        let mut chosen = Chosen::new(Some("THB"));
        assert_eq!(codes(&chosen)[..3], ["THB", "CNY", "USD"]);
        assert_eq!(codes(&chosen)[8..], COMMON_COINS);
        assert_eq!(Chosen::new(Some("???")).common[0].code, "CNY");
        (chosen.large, chosen.span) = (true, Span::Year);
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
    fn who_chose_nothing_has_what_suits_the_language() {
        let list = |own| {
            let chosen = Chosen::new(own);
            let list = chosen.common.iter().filter(|c| !c.is_coin());
            let list: Vec<_> = list.map(|c| c.code).collect();
            let (from, to) = chosen.start();
            (list.join(" "), format!("{} {}", from.code, to.code))
        };
        let is = |list: &str, start: &str| (list.to_string(), start.to_string());
        assert_eq!(list(None), is("CNY USD EUR JPY HKD GBP TWD", "USD CNY"));
        let dollars = is("USD CNY EUR JPY HKD GBP TWD", "CNY USD");
        assert_eq!(list(Some("USD")), dollars);
        lang::with(Lang::En, || {
            let dollars = is("USD EUR GBP JPY CAD AUD CNY", "USD EUR");
            assert_eq!(list(Some("USD")), dollars);
            assert_eq!(list(None), dollars);
            let pounds = is("GBP USD EUR JPY CAD AUD CNY", "USD GBP");
            assert_eq!(list(Some("GBP")), pounds);
        });
    }

    #[test]
    fn another_language_leaves_what_was_chosen_as_it_is() {
        let folder = Temporary::new();
        let begin = || folder.0.begin(None, Some("USD")).0;
        let english = || lang::with(Lang::En, begin);
        // Nothing is written for one who chose nothing.
        assert_ne!(begin(), english());
        assert_eq!(folder.0.chosen(), None);

        let chosen = begin();
        assert!(folder.0.keep_chosen(&chosen));
        let file = || fs::read(folder.0.path().join(CHOSEN)).unwrap();
        let before = file();
        let same = english();
        assert_eq!(same, chosen);
        let start = lang::with(Lang::En, || same.start());
        assert_eq!((start.0.code, start.1.code), ("CNY", "USD"));
        assert_eq!(file(), before);
    }

    #[test]
    fn the_direction_is_kept_with_the_list() {
        let folder = Temporary::new();
        let start = || {
            let [zh, en] = [Lang::Zh, Lang::En].map(|lang| {
                let chosen = lang::with(lang, || folder.0.begin(None, Some("USD")).0);
                let (from, to) = chosen.start();
                [from.code, to.code]
            });
            assert_eq!(zh, en, "it is the same in both");
            en
        };
        // As it is in the file of one who had these two in front before.
        let old = r#"{"common":["USD","EUR","GBP"],"span":"month","window":false}"#;
        fs::write(folder.0.path().join(CHOSEN), old).unwrap();
        assert_eq!(start(), ["EUR", "USD"]);

        // The first thing that is kept does not turn it round.
        let mut chosen = lang::with(Lang::En, || Chosen::new(Some("USD")));
        chosen.span = Span::Year;
        let keep = |chosen: &Chosen| assert!(folder.0.keep_chosen(chosen));
        keep(&chosen);
        assert_eq!(start(), ["USD", "EUR"]);
        chosen.remove(by_code("EUR").unwrap());
        keep(&chosen);
        assert_eq!(start(), ["USD", "GBP"]);
        // Another that is first is gone to, and so is this one once it was put there.
        for (first, both) in [("JPY", ["USD", "JPY"]), ("USD", ["JPY", "USD"])] {
            chosen.put_first(by_code(first).unwrap());
            keep(&chosen);
            assert_eq!(start(), both);
        }
        let mut chosen = lang::with(Lang::En, || Chosen::new(Some("USD")));
        chosen.remove(by_code("USD").unwrap());
        assert_eq!(chosen.start().1.code, "EUR");
    }

    #[test]
    fn the_list_of_the_version_before_gets_the_coins() {
        let old = br#"{"common":["TWD","JPY"],"rates":{}}"#;
        let chosen = Folder::chosen_before(old).unwrap();
        assert_eq!(codes(&chosen)[..3], ["TWD", "JPY", "BTC"]);
        assert!(!chosen.large);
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
}
