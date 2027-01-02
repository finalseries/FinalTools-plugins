//! What is under a point of a window: from the window itself to the smallest control, each within the one before.
//!
//! A program is asked for the parts of one control at a time, and only of those the pointer is over, since a page can have tens
//! of thousands. What it said is kept for as long as the screen is looked at: the picture stands still, and so does this.

/// In the dots of the whole desktop, which may begin left of zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    pub fn height(&self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }

    pub fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    pub fn area(&self) -> i64 {
        if self.is_empty() {
            return 0;
        }
        i64::from(self.width()) * i64::from(self.height())
    }

    pub fn has(&self, x: i32, y: i32) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }

    /// The part of it that is in `other` too, which may be empty.
    pub fn within(&self, other: &Rect) -> Rect {
        Rect {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }
}

/// What a program says of one control.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub rect: Rect,
    /// UI Automation's number for the kind of control.
    pub kind: i32,
    pub name: String,
    /// What is typed in it.
    pub value: String,
    /// It is a box for a password.
    pub secret: bool,
    /// The program says that it cannot be seen.
    pub away: bool,
}

pub trait Source {
    type Node;
    /// The parts of it, in the program's order. None when the program did not answer: it is asked again.
    fn parts(&mut self, of: &Self::Node) -> Option<Vec<(Self::Node, Facts)>>;
}

struct Seen<N> {
    node: N,
    facts: Facts,
    parent: Option<usize>,
    parts: Option<Vec<usize>>,
    /// Those of its parts that are scrolled away or cannot be seen. They have no place, but what is in one can stick out of it
    /// and be seen: a list whose heading is scrolled away can be in that heading.
    out: Vec<usize>,
}

pub struct Tree<S: Source> {
    source: S,
    all: Vec<Seen<S::Node>>,
}

/// So many questions for one point at most: a program with more layers than that is left at what was found.
const QUESTIONS: usize = 96;
/// Into so many that are scrolled away it is looked: a long page has thousands.
const OUT: usize = 8;

impl<S: Source> Tree<S> {
    pub fn new(source: S, window: S::Node, facts: Facts) -> Self {
        let root = Seen {
            node: window,
            facts,
            parent: None,
            parts: None,
            out: Vec::new(),
        };
        Tree {
            source,
            all: vec![root],
        }
    }

    pub fn facts(&self, at: usize) -> &Facts {
        &self.all[at].facts
    }

    pub fn node(&self, at: usize) -> &S::Node {
        &self.all[at].node
    }

    pub fn source(&mut self) -> &mut S {
        &mut self.source
    }

    /// How many controls are known by now.
    pub fn known(&self) -> usize {
        self.all.len()
    }

    /// Begins anew at the window if `at`, or one in it that takes up the same place or none, has no parts and is of a kind that
    /// `may` have some later: a browser has no page to tell of until it was asked for the first time, and then it puts another
    /// in the place of what it told of. What was found keeps its number. Whether it begins anew.
    pub fn ask_again(&mut self, at: usize, may: impl Fn(i32) -> bool) -> bool {
        let place = self.all[at].facts.rect;
        let mut open = vec![at];
        while let Some(one) = open.pop() {
            let one = &self.all[one];
            match &one.parts {
                Some(parts) if !parts.is_empty() || !one.out.is_empty() => {
                    let same = |rect: Rect| rect == place || rect.is_empty();
                    open.extend(parts.iter().filter(|p| same(self.all[**p].facts.rect)));
                }
                _ if may(one.facts.kind) => {
                    self.all[0].parts = None;
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    /// The window and what is in it there, the smallest last. `going` is asked before each question to the program: a pointer
    /// that has moved on wants another answer. None when it was told not to go on.
    pub fn at(&mut self, x: i32, y: i32, going: impl Fn() -> bool) -> Option<Vec<usize>> {
        let mut best = 0;
        let mut open = vec![0];
        let (mut asked, mut looked) = (0, None);
        // Only where there is nothing else is it looked for in those that are scrolled away.
        let (mut out, mut left) = (Vec::new(), OUT);
        loop {
            let one = match open.pop() {
                Some(one) => one,
                None => {
                    if looked != Some(best) {
                        looked = Some(best);
                        out.clone_from(&self.all[best].out);
                    }
                    match out.pop() {
                        Some(one) if left > 0 => {
                            left -= 1;
                            one
                        }
                        _ => break,
                    }
                }
            };
            let parts = match &self.all[one].parts {
                Some(parts) => parts.clone(),
                None if asked == QUESTIONS => continue,
                None => {
                    if !going() {
                        return None;
                    }
                    asked += 1;
                    self.ask(one)
                }
            };
            for part in parts {
                let facts = &self.all[part].facts;
                if facts.rect.is_empty() {
                    // One that is only there to hold others has no size of its own.
                    open.push(part);
                } else if facts.rect.has(x, y) {
                    open.push(part);
                    // Of two over each other the smaller is what is meant: what holds both says nothing of their order.
                    if facts.rect.area() <= self.all[best].facts.rect.area() {
                        best = part;
                    }
                }
            }
        }
        Some(self.levels(best))
    }

    fn ask(&mut self, one: usize) -> Vec<usize> {
        // What is in a box for a password says what is typed there, and need not say that it is secret.
        if self.all[one].facts.secret {
            self.all[one].parts = Some(Vec::new());
            return Vec::new();
        }
        let Some(said) = self.source.parts(&self.all[one].node) else {
            return Vec::new();
        };
        let window = self.all[0].facts.rect;
        let (mut parts, mut out) = (Vec::with_capacity(said.len()), Vec::new());
        for (node, mut facts) in said {
            let whole = facts.rect;
            facts.rect = whole.within(&window);
            if facts.away || (facts.rect.is_empty() && !whole.is_empty()) {
                facts.rect = Rect::default();
                out.push(self.all.len());
            } else {
                parts.push(self.all.len());
            }
            self.all.push(Seen {
                node,
                facts,
                parent: Some(one),
                parts: None,
                out: Vec::new(),
            });
        }
        self.all[one].out = out;
        self.all[one].parts = Some(parts.clone());
        parts
    }

    /// What is written in the control `of` and what is in it, `most` characters of it, in the program's order: as far as it is
    /// in `place` too and can be `seen` there. `going` is asked before each question to the program.
    pub fn texts(
        &mut self,
        of: usize,
        place: &Rect,
        most: usize,
        seen: impl Fn(&Rect) -> bool,
        going: impl Fn() -> bool,
    ) -> Vec<String> {
        let mut texts: Vec<String> = Vec::new();
        let (mut open, mut left) = (vec![of], most);
        // What is in those that are scrolled away comes last.
        let (mut out, mut opened) = (Vec::new(), 0);
        while let Some(one) = open.pop().or_else(|| out.pop()) {
            let facts = &self.all[one].facts;
            let part = facts.rect.within(place);
            if !facts.rect.is_empty() && part.is_empty() {
                continue;
            }
            let is_seen = !part.is_empty() && seen(&part);
            // Neither what is typed in it nor what a program may say beside that.
            if facts.secret {
                continue;
            }
            for text in [&facts.name, &facts.value] {
                let text = text.trim();
                // A button's name is said once more by the text that is in it.
                let said = texts.last().is_some_and(|last| last.contains(text));
                if text.is_empty() || said || !is_seen {
                    continue;
                }
                let text: String = text.chars().take(left).collect();
                left -= text.chars().count();
                texts.push(text);
                if left == 0 {
                    return texts;
                }
            }
            let parts = match &self.all[one].parts {
                Some(parts) => parts.clone(),
                None if going() => self.ask(one),
                None => continue,
            };
            open.extend(parts.into_iter().rev());
            let more = OUT.saturating_sub(opened);
            opened += self.all[one].out.len().min(more);
            out.extend(self.all[one].out.iter().take(more));
        }
        texts
    }

    /// From the window to `last`. Of several that take up the same place there is one: the one with a name, and of those
    /// the innermost. A box for a password is never left out for what it is in.
    fn levels(&self, last: usize) -> Vec<usize> {
        let mut up = vec![last];
        while let Some(parent) = self.all[up[up.len() - 1]].parent {
            up.push(parent);
        }
        let mut levels: Vec<usize> = Vec::new();
        for one in up {
            let facts = &self.all[one].facts;
            if facts.rect.is_empty() {
                continue;
            }
            match levels.last_mut() {
                Some(below) if self.all[*below].facts.rect == facts.rect => {
                    let below_is = &self.all[*below].facts;
                    if below_is.name.is_empty() && !below_is.secret && !facts.name.is_empty() {
                        *below = one;
                    }
                }
                _ => levels.push(one),
            }
        }
        levels.reverse();
        levels
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::HashMap;

    use super::*;

    /// A program whose controls are numbers.
    #[derive(Default)]
    struct App {
        parts: HashMap<u32, Vec<(u32, Facts)>>,
        asked: Vec<u32>,
        silent: bool,
    }

    impl Source for App {
        type Node = u32;

        fn parts(&mut self, of: &u32) -> Option<Vec<(u32, Facts)>> {
            self.asked.push(*of);
            (!self.silent).then(|| self.parts.get(of).cloned().unwrap_or_default())
        }
    }

    fn facts(left: i32, top: i32, right: i32, bottom: i32, name: &str) -> Facts {
        Facts {
            rect: Rect {
                left,
                top,
                right,
                bottom,
            },
            name: name.into(),
            ..Facts::default()
        }
    }

    fn app(parts: &[(u32, u32, Facts)]) -> Tree<App> {
        let mut app = App::default();
        for (of, one, facts) in parts {
            app.parts
                .entry(*of)
                .or_default()
                .push((*one, facts.clone()));
        }
        Tree::new(app, 0, facts(0, 0, 1000, 1000, "window"))
    }

    fn names(tree: &Tree<App>, levels: &[usize]) -> Vec<String> {
        levels.iter().map(|l| tree.facts(*l).name.clone()).collect()
    }

    #[test]
    fn the_smallest_is_found_and_what_it_is_in() {
        let mut tree = app(&[
            (0, 1, facts(0, 0, 500, 1000, "left")),
            (0, 2, facts(500, 0, 1000, 1000, "right")),
            (2, 3, facts(600, 100, 700, 150, "button")),
            (3, 4, facts(620, 110, 680, 140, "word")),
        ]);
        let levels = tree.at(650, 120, || true).unwrap();
        assert_eq!(names(&tree, &levels), ["window", "right", "button", "word"]);
        // What is beside the pointer is not asked, and nothing is asked twice.
        assert_eq!(tree.source().asked, [0, 2, 3, 4]);
        let levels = tree.at(601, 101, || true).unwrap();
        assert_eq!(names(&tree, &levels), ["window", "right", "button"]);
        assert_eq!(tree.source().asked.len(), 4);
    }

    /// A program may say anything.
    #[test]
    fn a_place_that_is_none_is_empty() {
        let odd = facts(100, 100, i32::MIN, 200, "").rect;
        assert!(odd.is_empty() && odd.area() == 0);
        let all = facts(i32::MIN, 0, i32::MAX, 1, "").rect;
        assert!(!all.is_empty() && all.area() > 0);
    }

    #[test]
    fn one_without_a_size_is_looked_into_and_is_no_level() {
        let mut tree = app(&[
            (0, 1, facts(0, 0, 0, 0, "holder")),
            (1, 2, facts(10, 10, 50, 50, "button")),
        ]);
        let levels = tree.at(20, 20, || true).unwrap();
        assert_eq!(names(&tree, &levels), ["window", "button"]);
    }

    #[test]
    fn of_those_in_the_same_place_there_is_one_and_it_has_a_name() {
        let mut tree = app(&[
            (0, 1, facts(10, 10, 50, 50, "")),
            (1, 2, facts(10, 10, 50, 50, "Save")),
            (2, 3, facts(10, 10, 50, 50, "")),
        ]);
        let levels = tree.at(20, 20, || true).unwrap();
        assert_eq!(names(&tree, &levels), ["window", "Save"]);
    }

    #[test]
    fn what_is_scrolled_away_is_not_there_and_what_sticks_out_is_cut() {
        let mut away = facts(0, 0, 900, 900, "away");
        away.away = true;
        let mut tree = app(&[
            (0, 1, away),
            (0, 2, facts(0, 2000, 900, 2100, "below")),
            (0, 3, facts(100, 900, 200, 1400, "long")),
        ]);
        let levels = tree.at(150, 950, || true).unwrap();
        assert_eq!(names(&tree, &levels), ["window", "long"]);
        assert_eq!(tree.facts(levels[1]).rect.bottom, 1000);
        // Nor is it asked about.
        assert_eq!(tree.source().asked, [0, 3]);
    }

    /// As a music player has it: the songs are in the heading over them, and that is scrolled away.
    #[test]
    fn what_sticks_out_of_one_that_is_scrolled_away_is_found() {
        let mut heading = facts(0, -900, 900, -100, "heading");
        heading.away = true;
        let mut title = facts(0, -900, 900, -800, "title");
        title.away = true;
        let all = [
            (0, 1, facts(0, 100, 900, 1000, "")),
            (1, 2, heading),
            (2, 3, title),
            (2, 4, facts(0, 100, 900, 1000, "songs")),
            (4, 5, facts(0, 200, 900, 250, "Blue")),
        ];
        let mut tree = app(&all);
        let levels = tree.at(50, 220, || true).unwrap();
        assert_eq!(names(&tree, &levels), ["window", "songs", "Blue"]);
        let place = tree.facts(0).rect;
        let texts = app(&all).texts(0, &place, 1_000, |_| true, || true);
        assert_eq!(texts, ["window", "songs", "Blue"]);

        // Of a page that is long there is an end to it.
        let mut long: Vec<_> = (1..500)
            .map(|n| (0, n, facts(0, 2000, 900, 2100, "")))
            .collect();
        long.push((0, 500, facts(0, 0, 900, 900, "text")));
        let mut tree = app(&long);
        tree.at(950, 950, || true).unwrap();
        assert_eq!(tree.source().asked.len(), 1 + OUT);
        assert_eq!(tree.at(50, 50, || true).unwrap().len(), 2);
        assert_eq!(tree.source().asked.len(), 2 + OUT);
    }

    #[test]
    fn a_pointer_that_moved_on_stops_it_and_a_program_that_was_silent_is_asked_again() {
        let mut tree = app(&[(0, 1, facts(0, 0, 500, 500, "page"))]);
        assert_eq!(tree.at(1, 1, || false), None);
        assert!(tree.source().asked.is_empty());
        tree.source().silent = true;
        assert_eq!(tree.at(1, 1, || true), Some(vec![0]));
        tree.source().silent = false;
        assert_eq!(tree.at(1, 1, || true).unwrap().len(), 2);
    }

    /// As Chrome does it: what it told of stays empty, and another is beside it. The page has no name at first, so that what it
    /// is in stands for both.
    #[test]
    fn a_page_that_was_not_there_yet_is_looked_for_again() {
        let mut tree = app(&[
            (0, 1, facts(0, 30, 1000, 1000, "tab")),
            (1, 2, facts(0, 30, 1000, 1000, "")),
            (2, 5, facts(0, 0, 0, 0, "")),
        ]);
        let first = tree.at(10, 50, || true).unwrap();
        assert_eq!(names(&tree, &first), ["window", "tab"]);
        let page = (3, facts(0, 30, 1000, 999, "page"));
        tree.source().parts.insert(1, vec![page]);
        let button = (4, facts(0, 40, 50, 60, "button"));
        tree.source().parts.insert(3, vec![button]);
        assert!(!tree.ask_again(first[1], |kind| kind != 0));
        assert_eq!(tree.at(10, 50, || true).unwrap(), first);
        assert!(tree.ask_again(first[1], |_| true));
        let levels = tree.at(10, 50, || true).unwrap();
        assert_eq!(names(&tree, &levels), ["window", "tab", "page", "button"]);
        // What was chosen before is still what it was.
        assert_eq!(names(&tree, &first), ["window", "tab"]);
        assert!(!tree.ask_again(levels[1], |_| true));
    }

    #[test]
    fn a_program_with_no_end_of_layers_is_left() {
        struct Deep;
        impl Source for Deep {
            type Node = i32;
            fn parts(&mut self, of: &i32) -> Option<Vec<(i32, Facts)>> {
                Some(vec![(of + 1, facts(0, 0, 9_000 - of, 9_000, ""))])
            }
        }
        let mut tree = Tree::new(Deep, 0, facts(0, 0, 9_001, 9_000, ""));
        assert_eq!(tree.at(1, 1, || true).unwrap().len(), QUESTIONS + 1);
    }

    #[test]
    fn texts_are_what_is_written_there_but_no_password() {
        let mut secret = facts(0, 200, 100, 220, "Password");
        secret.value = "hunter2".into();
        secret.secret = true;
        let mut typed = facts(0, 300, 100, 320, "Name");
        typed.value = "Ada".into();
        let all = [
            (0, 1, facts(0, 0, 100, 100, "Save")),
            (1, 2, facts(0, 0, 100, 100, "Save")),
            (0, 3, secret.clone()),
            (3, 4, facts(0, 200, 100, 220, "hunter2")),
            (0, 5, typed),
            (0, 6, facts(0, 800, 100, 820, "far below")),
        ];
        let place = Rect {
            left: 0,
            top: 0,
            right: 1000,
            bottom: 500,
        };
        let mut tree = app(&all);
        let texts = tree.texts(0, &place, 1_000, |_| true, || true);
        assert_eq!(texts, ["window", "Save", "Name", "Ada"]);
        assert!(!tree.source().asked.contains(&3));
        let mut tree = app(&all);
        assert_eq!(
            tree.texts(0, &place, 8, |_| true, || true),
            ["window", "Sa"]
        );
        // What another window lies over is not read.
        let texts = app(&all).texts(0, &place, 1_000, |r| r.top < 300, || true);
        assert_eq!(texts, ["window", "Save"]);
        let (mut tree, left) = (app(&all), Cell::new(1));
        let texts = tree.texts(0, &place, 1_000, |_| true, || left.replace(0) > 0);
        assert_eq!(texts, ["window", "Save", "Name", "Ada"]);
        assert_eq!(tree.source().asked, [0]);
    }

    #[test]
    fn nothing_in_a_box_for_a_password_is_found() {
        let mut secret = facts(0, 200, 100, 220, "");
        secret.secret = true;
        let mut away = facts(0, 2000, 100, 2020, "");
        away.secret = true;
        let mut tree = app(&[
            (0, 1, facts(0, 200, 100, 220, "Sign in")),
            (1, 2, secret),
            (2, 3, facts(0, 200, 100, 220, "hunter2")),
            (2, 4, facts(10, 205, 90, 215, "hunter2")),
            (0, 5, away),
            (5, 6, facts(0, 400, 100, 420, "hunter2")),
        ]);
        let levels = tree.at(50, 210, || true).unwrap();
        let last = levels[levels.len() - 1];
        assert!(tree.facts(last).secret);
        let place = tree.facts(0).rect;
        assert!(tree
            .texts(last, &place, 1_000, |_| true, || true)
            .is_empty());
        let levels = tree.at(50, 410, || true).unwrap();
        assert_eq!(names(&tree, &levels), ["window"]);
        assert_eq!(tree.source().asked, [0, 1]);
    }
}
