//! What there is to show of the open folder. It is asked of the scan once for each change of it: with many thousand files in a
//! folder that takes long enough to be felt at each key.

use std::collections::{HashMap, HashSet};

use super::order::{Inside, Orders};
use super::rings::{colour, slices, Extra, Open};
use super::source::{Entry, Id, Kind, Reading};
use super::state::ROWS;
use ft_plugin_guest::core::ui::Slice;

/// Entries of a folder a name is looked for in.
const SEARCHED: usize = 50_000;

/// What the scan said, by which one sees whether it says more now: nothing in a folder changes without the folder.
type At = Option<(Entry, bool)>;

#[derive(Default)]
pub struct Shot {
    at: At,
    /// The open folder.
    pub entry: Option<Entry>,
    pub inside: Inside,
    pub extras: Vec<Extra>,
    /// What it and the extras are together.
    pub whole: u64,
    pub slices: Vec<Slice>,
    orders: Orders,
    hues: HashMap<Id, u8>,
    /// Folders whose colours are final.
    coloured: HashSet<Id>,
    /// All that is in it, while a name is looked for.
    all: Vec<Entry>,
    all_at: At,
    text: String,
    /// Matches for the list, plus one to tell whether there are more.
    pub found: Vec<Entry>,
}

impl Shot {
    /// It is all asked anew the next time.
    pub fn forget(&mut self) {
        (self.at, self.all_at) = (None, None);
    }

    pub fn take(
        &mut self,
        reading: &dyn Reading,
        open: Id,
        extras: impl FnOnce() -> Vec<Extra>,
        name: impl Fn(&Entry) -> String,
    ) {
        // Before what is in it: what comes in between is seen the next time.
        let done = reading.progress().done;
        let Some(entry) = reading.entry(open) else {
            return;
        };
        let at = Some((entry.clone(), done));
        if self.at == at {
            return;
        }
        self.at = at;
        self.inside = self.orders.inside(reading, open, true, done);
        self.extras = extras();
        let beside: u64 = self.extras.iter().map(|e| e.size).sum();
        self.whole = entry.size.saturating_add(beside);
        self.entry = Some(entry);
        let open = Open {
            reading,
            id: open,
            inside: &self.inside,
            whole: self.whole,
            extras: &self.extras,
            done,
        };
        let afresh = done && self.coloured.insert(open.id);
        colour(&open, &mut self.hues, afresh);
        self.slices = slices(&open, &mut self.orders, &self.hues, name);
        self.orders.next();
    }

    /// Looks for what has `text` in its name. To be called after [`Shot::take`].
    pub fn find(&mut self, reading: &dyn Reading, text: &str, name: impl Fn(&Entry) -> String) {
        if text.is_empty() {
            (self.all, self.found, self.all_at) = (Vec::new(), Vec::new(), None);
            return;
        }
        let Some((entry, done)) = self.at.as_ref().filter(|_| self.all_at != self.at) else {
            if self.text != text {
                self.pick(text, name);
            }
            return;
        };
        let all = reading.children(entry.id, SEARCHED);
        self.all = if *done {
            all
        } else {
            self.orders.calm(entry.id, all)
        };
        self.all_at = self.at.clone();
        self.pick(text, name);
    }

    fn pick(&mut self, text: &str, name: impl Fn(&Entry) -> String) {
        let has = |e: &&Entry| {
            e.kind != Kind::Small && !super::order::is_nothing(e) && {
                name(e).to_lowercase().contains(text)
            }
        };
        self.found = self
            .all
            .iter()
            .filter(has)
            .take(ROWS + 1)
            .cloned()
            .collect();
        self.text = text.into();
    }
}
