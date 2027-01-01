//! The rows of a list that is read again and again: in what order they are, which of them are looked for, which one the
//! person has chosen and where the keyboard is. A row is known by what it stands for, never by where it is (SM-REQ-708, 828).

use std::cmp::Ordering;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::processes::table::Go;

/// What a list can be of.
pub trait Listable: Clone {
    type Key: Clone + Eq + Hash + Ord;
    /// By what it can be put in order.
    type Field: Copy + Eq;
    type Order: Ord;
    /// What is looked for.
    type Query: PartialEq;
    /// By what some of them belong together.
    type Group: Eq + Hash;

    fn key(&self) -> &Self::Key;

    /// Where it is by that. None of what has no value is before anything that has one, whatever the order (SM-REQ-410).
    fn order(&self, by: Self::Field) -> Option<Self::Order>;

    /// Those of one group are together, in the same order as if they were all there is. None: it is by itself.
    fn group(&self) -> Option<Self::Group> {
        None
    }

    /// Where all of a group are by that: where the first of them is, unless it is what they come to.
    fn order_of(all: &[&Self], by: Self::Field) -> Option<Self::Order> {
        all.first()?.order(by)
    }

    /// Which of two that look the same is first, so that they stay where they are from one time to the next.
    fn settle(&self, other: &Self) -> Ordering {
        self.key().cmp(other.key())
    }

    fn is_found(&self, query: &Self::Query) -> bool;

    /// How many it stands for.
    fn times(&self) -> usize {
        1
    }
}

#[derive(Clone, Debug)]
pub struct Listed<R> {
    pub row: R,
    /// It stays until the rows may move again (SM-REQ-413).
    pub is_gone: bool,
}

impl<R: Listable> Listed<R> {
    pub fn key(&self) -> &R::Key {
        self.row.key()
    }
}

/// Why nothing is chosen any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    Gone,
    Unseen,
}

/// A key that is pressed right after the rows have moved was meant for those that were still to be seen.
pub const LATE: Duration = Duration::from_millis(50);

struct Before<R> {
    until: Instant,
    rows: Arc<Vec<Listed<R>>>,
    at: usize,
}

pub struct Table<R: Listable> {
    by: R::Field,
    falling: bool,
    query: Option<R::Query>,
    /// All there are, found or not.
    all: Vec<R>,
    /// Counts are for `all` and the current query, even while the rows stay in place.
    counts: OnceLock<(usize, usize)>,
    rows: Arc<Vec<Listed<R>>>,
    before: Option<Before<R>>,
    chosen: Option<R::Key>,
    at: usize,
    at_key: Option<R::Key>,
}

impl<R: Listable> Table<R> {
    pub fn new(by: R::Field, falling: bool) -> Table<R> {
        Table {
            by,
            falling,
            query: None,
            all: Vec::new(),
            counts: OnceLock::new(),
            rows: Arc::default(),
            before: None,
            chosen: None,
            at: 0,
            at_key: None,
        }
    }

    pub fn rows(&self) -> &Arc<Vec<Listed<R>>> {
        &self.rows
    }

    /// All there are, whatever is looked for.
    pub fn all(&self) -> &[R] {
        &self.all
    }

    pub fn order(&self) -> (R::Field, bool) {
        (self.by, self.falling)
    }

    pub fn chosen(&self) -> Option<&R::Key> {
        self.chosen.as_ref()
    }

    /// The chosen one as it is now. None also while it is not known whether it is there.
    pub fn chosen_row(&self) -> Option<&R> {
        self.find(self.chosen.as_ref()?)
    }

    pub fn find(&self, key: &R::Key) -> Option<&R> {
        self.all.iter().find(|r| r.key() == key)
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn row_at(&self) -> Option<&Listed<R>> {
        self.rows.get(self.at)
    }

    pub fn is_looking(&self) -> bool {
        self.query.is_some()
    }

    /// How many were found of how many.
    pub fn count(&self) -> (usize, usize) {
        // While the rows stay in place we skip arranging them. Search only if a count is needed.
        *self.counts.get_or_init(|| {
            let total = self.all.iter().map(R::times).sum();
            let found = self.query.as_ref().map_or(total, |query| {
                self.all
                    .iter()
                    .filter(|r| r.is_found(query))
                    .map(R::times)
                    .sum()
            });
            (found, total)
        })
    }

    /// What there is now. While the person is at the rows they stay where they are, with what is in them now. Of what
    /// `is_unknown` says, nobody knows at the moment whether it is there: it is not taken for gone.
    pub fn take(
        &mut self,
        all: Vec<R>,
        is_unknown: impl Fn(&R::Key) -> bool,
        is_still: bool,
        now: Instant,
    ) -> Option<Lost> {
        self.all = all;
        if is_still && !self.rows.is_empty() {
            self.counts.take();
            let new: HashMap<&R::Key, &R> = self.all.iter().map(|r| (r.key(), r)).collect();
            let rows = self.rows.iter().filter_map(|was| match new.get(was.key()) {
                Some(row) => Some(Listed {
                    row: (*row).clone(),
                    is_gone: false,
                }),
                // Nothing old is shown as if it was of now.
                None if is_unknown(was.key()) => None,
                None => Some(Listed {
                    row: was.row.clone(),
                    is_gone: true,
                }),
            });
            let rows: Vec<_> = rows.collect();
            match rows.len() == self.rows.len() {
                true => {
                    self.rows = Arc::new(rows);
                    self.put_keyboard_back();
                }
                // Others are where some have been, as when all are put in order.
                false => self.move_to(rows, now),
            }
        } else {
            self.arrange(now);
        }
        self.follow(is_unknown)
    }

    /// Lets go of what was chosen, and says nothing of it.
    pub fn choose_none(&mut self) {
        self.chosen = None;
    }

    pub fn look_for(&mut self, query: Option<R::Query>, now: Instant) -> Option<Lost> {
        if self.query == query {
            return None;
        }
        self.query = query;
        self.arrange(now);
        self.follow(|_| true)
    }

    /// By this column, in that direction.
    pub fn sort(&mut self, by: R::Field, falling: bool, now: Instant) {
        if (self.by, self.falling) != (by, falling) {
            (self.by, self.falling) = (by, falling);
            self.arrange(now);
        }
    }

    /// Lets go of what was chosen when it is not there, or not to be seen because of a search. Never for another.
    fn follow(&mut self, is_unknown: impl Fn(&R::Key) -> bool) -> Option<Lost> {
        let chosen = self.chosen.as_ref()?;
        let lost = match (self.chosen_row(), &self.query) {
            (None, _) if is_unknown(chosen) => return None,
            (None, _) => Lost::Gone,
            (Some(row), Some(query)) if !row.is_found(query) => Lost::Unseen,
            _ => return None,
        };
        self.chosen = None;
        Some(lost)
    }

    fn arranged(&mut self) -> Vec<Listed<R>> {
        let mut found = 0;
        let mut total = 0;
        let shown = self.all.iter().filter_map(|row| {
            let times = row.times();
            total += times;
            if self.query.as_ref().is_some_and(|q| !row.is_found(q)) {
                return None;
            }
            found += times;
            Some((row.order(self.by), row))
        });
        let mut all: Vec<_> = shown.collect();
        self.counts = OnceLock::from((found, total));
        let first = |a: &Option<R::Order>, b: &Option<R::Order>| match (a, b) {
            (Some(a), Some(b)) if self.falling => b.cmp(a),
            (Some(a), Some(b)) => a.cmp(b),
            (a, b) => b.is_some().cmp(&a.is_some()),
        };
        all.sort_by(|(a, one), (b, other)| first(a, b).then_with(|| one.settle(other)));
        let listed = |row: &R| Listed {
            row: row.clone(),
            is_gone: false,
        };
        // Where there are no groups they are in order already.
        if all.iter().all(|(_, row)| row.group().is_none()) {
            return all.into_iter().map(|(_, row)| listed(row)).collect();
        }
        let mut groups: Vec<Vec<&R>> = Vec::with_capacity(all.len());
        let mut places: HashMap<R::Group, usize> = HashMap::new();
        for (_, row) in all {
            let place = row
                .group()
                .map(|group| *places.entry(group).or_insert(groups.len()));
            match place.and_then(|place| groups.get_mut(place)) {
                Some(group) => group.push(row),
                None => groups.push(vec![row]),
            }
        }
        let orders = groups.iter().map(|group| R::order_of(group, self.by));
        let orders: Vec<_> = orders.collect();
        let mut all: Vec<_> = orders.into_iter().zip(groups).collect();
        all.sort_by(|(a, _), (b, _)| first(a, b));
        let all = all.into_iter().flat_map(|(_, group)| group);
        all.map(listed).collect()
    }

    fn arrange(&mut self, now: Instant) {
        let rows = self.arranged();
        self.move_to(rows, now);
    }

    fn move_to(&mut self, rows: Vec<Listed<R>>, now: Instant) {
        let was = self.rows.iter().map(|r| r.key());
        let is_moved = rows.iter().map(|r| r.key()).ne(was);
        let before = std::mem::replace(&mut self.rows, Arc::new(rows));
        if !is_moved {
            // What was there before they last moved is still what the person may have seen.
            return self.put_keyboard_back();
        }
        let until = now + LATE;
        if self.before.as_ref().is_none_or(|b| b.until != until) {
            self.before = Some(Before {
                until,
                rows: before,
                at: self.at,
            });
        }
        self.put_keyboard_back();
    }

    /// The keyboard stays with what it was at, or is at what is in its place.
    fn put_keyboard_back(&mut self) {
        let place = self.at_key.as_ref().and_then(|key| self.place_of(key));
        let last = self.rows.len().saturating_sub(1);
        self.at = place.unwrap_or(self.at.min(last));
        self.at_key = self.row_at().map(|r| r.key().clone());
    }

    fn place_of(&self, key: &R::Key) -> Option<usize> {
        self.rows.iter().position(|r| r.key() == key)
    }

    /// A row was pressed: `key` is what was drawn there. Whether it could be chosen.
    pub fn press(&mut self, key: &R::Key) -> bool {
        self.chosen = None;
        let Some(place) = self.place_of(key) else {
            return false;
        };
        let seen = self.before.as_mut();
        let was = seen.and_then(|before| {
            let was = before.rows.iter().position(|r| r.key() == key)?;
            before.at = was;
            Some(was)
        });
        if was.is_none() {
            // Who came to it has seen the rows as they are now.
            self.before = None;
        }
        self.at = place;
        self.at_key = Some(key.clone());
        if !self.rows[place].is_gone {
            self.chosen = Some(key.clone());
        }
        self.follow(|_| false).is_none() && self.chosen.is_some()
    }

    fn seen(&self, now: Instant) -> (&Arc<Vec<Listed<R>>>, usize) {
        match &self.before {
            Some(before) if now < before.until => (&before.rows, before.at),
            _ => (&self.rows, self.at),
        }
    }

    /// What a key is for that is pressed at `now`.
    pub fn key_seen(&self, now: Instant) -> Option<R::Key> {
        let (rows, at) = self.seen(now);
        rows.get(at).map(|r| r.key().clone())
    }

    /// Moves the keyboard, and chooses the row it comes to. Whether that could be chosen; None when there is no row.
    pub fn go(&mut self, go: Go, now: Instant) -> Option<bool> {
        let (seen, at) = self.seen(now);
        let last = seen.len().checked_sub(1)?;
        let to = match go {
            Go::By(n) => at.saturating_add_signed(n).min(last),
            Go::First => 0,
            Go::Last => last,
        };
        let key = seen[to].key().clone();
        Some(self.press(&key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum By {
        Name,
        Number,
    }

    /// Its name, its number if it has one, and how many it stands for.
    #[derive(Clone, Debug)]
    struct One(&'static str, Option<u32>, usize);

    impl Listable for One {
        type Key = &'static str;
        type Field = By;
        type Order = (u32, &'static str);
        type Query = &'static str;
        type Group = char;

        fn key(&self) -> &&'static str {
            &self.0
        }

        fn order(&self, by: By) -> Option<(u32, &'static str)> {
            match by {
                By::Name => Some((0, self.0)),
                By::Number => self.1.map(|n| (n, "")),
            }
        }

        /// Those whose names begin with the same capital letter.
        fn group(&self) -> Option<char> {
            self.0.chars().next().filter(char::is_ascii_uppercase)
        }

        fn order_of(all: &[&One], by: By) -> Option<(u32, &'static str)> {
            match by {
                By::Name => all.first()?.order(by),
                By::Number => Some((all.iter().filter_map(|one| one.1).sum(), "")),
            }
        }

        fn is_found(&self, query: &&'static str) -> bool {
            self.0.contains(query)
        }

        fn times(&self) -> usize {
            self.2
        }
    }

    fn four() -> Vec<One> {
        let of = |(name, number)| One(name, number, 1);
        [("d", Some(1)), ("b", None), ("c", Some(2)), ("a", Some(1))]
            .map(of)
            .to_vec()
    }

    fn table(all: Vec<One>, now: Instant) -> Table<One> {
        let mut table = Table::new(By::Name, false);
        table.take(all, |_| false, false, now);
        table
    }

    fn names(table: &Table<One>) -> String {
        table.rows().iter().map(|r| r.row.0).collect()
    }

    #[test]
    fn what_has_no_value_is_last_and_the_same_stay_in_their_order() {
        let now = Instant::now();
        let mut table = table(four(), now);
        assert_eq!(names(&table), "abcd");
        table.sort(By::Name, true, now);
        assert_eq!(names(&table), "dcba");
        table.sort(By::Number, false, now);
        assert_eq!(names(&table), "adcb");
        table.sort(By::Number, true, now);
        assert_eq!(names(&table), "cadb");
    }

    #[test]
    fn those_that_belong_together_stay_so_whatever_the_order() {
        let now = Instant::now();
        let of = |(name, number)| One(name, Some(number), 1);
        let all = [("A1", 4), ("B1", 5), ("A2", 3), ("c", 2), ("B2", 1)];
        let mut table = table(all.map(of).to_vec(), now);
        assert_eq!(names(&table), "A1A2B1B2c");
        // By what they come to, and not by the largest among them.
        table.sort(By::Number, true, now);
        assert_eq!(names(&table), "A1A2B1B2c");
        table.sort(By::Number, false, now);
        assert_eq!(names(&table), "cB2B1A2A1");
        table.look_for(Some("2"), now);
        assert_eq!(names(&table), "B2A2");
    }

    #[test]
    fn what_is_chosen_goes_with_it_and_never_to_another() {
        let mut now = Instant::now();
        let mut table = table(four(), now);
        assert!(table.press(&"b"));
        let without = || four().into_iter().filter(|o| o.0 != "b").collect();
        // Nobody could say whether it is there.
        assert_eq!(table.take(Vec::new(), |_| true, false, now), None);
        assert_eq!((table.chosen(), table.rows().len()), (Some(&"b"), 0));
        assert!(table.chosen_row().is_none());
        assert_eq!(table.take(four(), |_| false, false, now), None);
        assert!(table.chosen_row().is_some());
        let lost = table.take(without(), |_| false, false, now);
        assert_eq!((lost, table.chosen()), (Some(Lost::Gone), None));
        now += LATE;
        assert_eq!(table.go(Go::First, now), Some(true));
        assert_eq!(table.look_for(Some("d"), now), Some(Lost::Unseen));
        assert_eq!(table.chosen(), None);
    }

    #[test]
    fn while_the_person_is_at_the_rows_they_stay_and_what_is_in_them_does_not() {
        let now = Instant::now();
        let mut table = table(four(), now);
        let new = vec![One("d", Some(9), 1), One("a", None, 1), One("0", None, 1)];
        table.take(new.clone(), |key| *key == "c", true, now);
        assert_eq!(names(&table), "abd", "nobody knows of c");
        assert_eq!(table.rows()[2].row.1, Some(9));
        assert!(table.rows()[1].is_gone);
        assert!(!table.press(&"b"));
        assert_eq!(table.chosen(), None);
        table.take(new, |_| false, false, now);
        assert_eq!(names(&table), "0ad");
    }

    #[test]
    fn a_key_right_after_rows_went_while_they_stay_is_for_what_was_there() {
        let start = Instant::now();
        let mut table = table(four(), start);
        let now = start + LATE * 2;
        assert_eq!(table.go(Go::First, now), Some(true));
        // Nobody knows of b any more, so c is where it was.
        let left = four().into_iter().filter(|o| o.0 != "b").collect();
        table.take(left, |key| *key == "b", true, now);
        assert_eq!(names(&table), "acd");
        table.go(Go::By(1), now + LATE / 2);
        assert_eq!(table.chosen(), None, "b cannot be chosen any more");
        table.go(Go::By(1), now + LATE * 2);
        assert_eq!(table.chosen(), Some(&"c"));
    }

    #[test]
    fn a_key_right_after_the_rows_moved_is_for_what_was_there() {
        let start = Instant::now();
        let mut table = table(four(), start);
        let now = start + LATE * 2;
        assert_eq!(table.go(Go::First, now), Some(true));
        let mut more = four();
        more.push(One("aa", None, 1));
        table.take(more, |_| false, false, now);
        table.go(Go::By(1), now + LATE / 2);
        assert_eq!(table.chosen(), Some(&"b"));
    }

    #[test]
    fn rows_that_stay_where_they_are_do_not_hide_that_they_moved_a_moment_ago() {
        let start = Instant::now();
        let mut table = table(four(), start);
        let now = start + LATE * 2;
        assert_eq!(table.go(Go::First, now), Some(true));
        let mut more = four();
        more.push(One("aa", None, 1));
        table.take(more.clone(), |_| false, false, now);
        more[1].1 = Some(9);
        table.take(more, |_| false, false, now + LATE / 4);
        assert_eq!(table.find(&"b").unwrap().1, Some(9));
        table.go(Go::By(1), now + LATE / 2);
        assert_eq!(table.chosen(), Some(&"b"));
    }

    #[test]
    fn one_row_may_stand_for_several() {
        let now = Instant::now();
        let mut table = table(vec![One("a", None, 3), One("b", None, 1)], now);
        assert_eq!(table.count(), (4, 4));
        table.look_for(Some("a"), now);
        assert_eq!((table.count(), table.rows().len()), ((3, 4), 1));
        table.take(
            vec![One("a", None, 2), One("b", None, 5)],
            |_| false,
            false,
            now,
        );
        assert_eq!(table.count(), (2, 7));
        table.look_for(Some("b"), now);
        assert_eq!(table.count(), (5, 7));
        table.look_for(None, now);
        assert_eq!(table.count(), (7, 7));
    }

    #[test]
    fn while_rows_stay_in_place_only_the_new_reading_counts() {
        let now = Instant::now();
        let mut table = table(vec![One("aa", None, 3), One("ab", None, 2)], now);
        table.look_for(Some("a"), now);
        assert_eq!(table.count(), (5, 5));
        assert_eq!(table.go(Go::Last, now + LATE), Some(true));

        let new = vec![One("ac", None, 4), One("b", None, 3)];
        let lost = table.take(new, |key| *key == "aa", true, now + LATE);
        assert_eq!(lost, Some(Lost::Gone));
        assert_eq!(names(&table), "ab");
        assert!(table.rows()[0].is_gone);
        assert_eq!(table.count(), (4, 7));
        table.look_for(Some("a"), now + LATE);
        assert_eq!(table.count(), (4, 7));

        table.sort(By::Name, true, now + LATE);
        assert_eq!(names(&table), "ac");
        assert_eq!(table.count(), (4, 7));
        table.take(Vec::new(), |_| true, true, now + LATE);
        assert_eq!(table.count(), (0, 0));
    }
}
