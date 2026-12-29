//! The pictures of a document that are there, and which are wanted next. Only those that are seen and those near them are
//! kept, however many there are: one that is far away is read again when somebody comes back to it, and if its file is gone by
//! then, that is said in its place.
//!
//! All of them together have a fixed room. What is seen comes first. If that alone is too much, the largest is made smaller,
//! and if it still is, some are not shown and say why. The text is there in any case.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use preview_image::still::{fit, Want};
use safe_read::{Answer, Ask, Failed};

use crate::document::Document;
use crate::picture::names;
use crate::shot::{ask, Shot, Why};

/// No more pictures of a document are looked at. Each time there is one counts.
pub(crate) const MOST: usize = 200;
/// What those that are there may take together, with those that are asked for, in bytes.
const HOLD: u64 = 96 << 20;
/// What the other process leaves free besides: the document's own text is in both.
const SPARE: u64 = 8 << 20;
/// The most dots of one. The first is all of a very large screen, and the others are for when there is not enough room.
const DOTS: [u64; 3] = [8_300_000, 1_600_000, 400_000];
/// So long the window has the same width before all that is seen is made anew for it.
const STILL: Duration = Duration::from_millis(150);

/// What is seen where a picture is to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Says {
    /// That there is one, for it is not known yet what comes of it.
    Waits,
    /// The picture, and what is to be known of it.
    Shown(Option<String>),
    Not(Why),
}

#[derive(Clone, Debug)]
enum State {
    Waits,
    Known {
        /// As it is in the file.
        whole: (u32, u32),
        note: Option<String>,
        /// It is smaller than there is room for in the document.
        is_less: bool,
    },
    Not(Why),
}

/// A file, however often it is in the document.
#[derive(Debug)]
struct File {
    /// Where it is, as the document says.
    at: String,
    state: State,
    /// Which of [`DOTS`] it may have.
    level: usize,
    /// It took too much memory, and is tried once more with nothing else around.
    is_alone: bool,
    /// How large it was made, where that is not what one would think.
    made: HashMap<(u32, usize), (u32, u32)>,
}

/// A picture that is there, for a width.
#[derive(Debug)]
struct Held {
    file: u32,
    wide: u32,
    level: usize,
    shot: Shot,
    /// When it was drawn last.
    used: Cell<u64>,
}

/// A picture that is to be drawn where there is so much room, in dots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Need {
    pub picture: u32,
    pub wide: u32,
    /// It is seen, and not only near that.
    pub is_seen: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Shots {
    files: Vec<File>,
    /// Which file each picture is, or why it is none.
    of: Vec<Option<u32>>,
    not: Vec<Option<Why>>,
    held: Vec<Held>,
    /// What was drawn last wants these, the most urgent first.
    needs: RefCell<Vec<Need>>,
    /// Since when that is, if nothing was done about it yet.
    news: Cell<Option<Instant>>,
    asked: Vec<(Ask, Want, u32, usize)>,
    /// How large the squares are behind what can be seen through.
    square: Cell<u32>,
    clock: Cell<u64>,
    /// What [`Shots::says`] says is something else than it was.
    is_news: bool,
    /// Nothing more comes, for that reason.
    over: Option<Why>,
}

fn dots((w, h): (u32, u32)) -> u64 {
    u64::from(w) * u64::from(h)
}

impl Shots {
    pub fn new(document: &Document) -> Shots {
        let mut shots = Shots::default();
        let mut known = HashMap::new();
        for (n, picture) in document.pictures.iter().enumerate() {
            let named = match names(&picture.at) {
                _ if n >= MOST => Err(Why::Many),
                Ok(names) => Ok(names),
                Err(refused) => Err(refused.into()),
            };
            let (file, why) = match named {
                Ok(names) => {
                    let next = shots.files.len() as u32;
                    let file = *known.entry(names).or_insert(next);
                    if file == next {
                        shots.files.push(File {
                            at: picture.at.clone(),
                            state: State::Waits,
                            level: 0,
                            is_alone: false,
                            made: HashMap::new(),
                        });
                    }
                    (Some(file), None)
                }
                Err(why) => (None, Some(why)),
            };
            shots.of.push(file);
            shots.not.push(why);
        }
        shots
    }

    /// Whether anything may ever be shown.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// What is seen in place of each picture now.
    pub fn says(&self) -> Vec<Says> {
        let of = |(file, not): (&Option<u32>, &Option<Why>)| {
            let Some(file) = file else {
                return Says::Not(not.unwrap_or(Why::NotAllowed));
            };
            match &self.files[*file as usize].state {
                State::Waits => Says::Waits,
                State::Not(why) => Says::Not(*why),
                State::Known { note, is_less, .. } => {
                    let less = is_less.then(|| "为节省内存，已缩小显示".to_string());
                    let notes: Vec<_> = note.iter().cloned().chain(less).collect();
                    Says::Shown((!notes.is_empty()).then(|| notes.join("；")))
                }
            }
        };
        self.of.iter().zip(&self.not).map(of).collect()
    }

    /// Whether that is something else since this was asked last.
    pub fn is_news(&mut self) -> bool {
        std::mem::take(&mut self.is_news)
    }

    fn file(&self, picture: u32) -> Option<u32> {
        *self.of.get(picture as usize)?
    }

    /// A picture that is not as wide as the room is the same in any wider one.
    fn width(&self, file: u32, wide: u32) -> u32 {
        match self.files[file as usize].state {
            State::Known { whole, .. } => wide.min(whole.0),
            _ => wide,
        }
        .max(1)
    }

    /// How large a picture is seen where there is so much room, in dots. None as long as that is not known.
    pub fn size(&self, picture: u32, wide: u32) -> Option<(u32, u32)> {
        let n = self.file(picture)?;
        let file = &self.files[n as usize];
        let State::Known { whole, .. } = file.state else {
            return None;
        };
        let wide = self.width(n, wide);
        let made = file.made.get(&(wide, file.level)).copied();
        Some(made.unwrap_or_else(|| fit(whole, wide, DOTS[file.level])))
    }

    /// Whether it may be seen, now or later.
    pub fn may_come(&self, picture: u32) -> bool {
        let file = self.file(picture);
        let state = file.map(|file| &self.files[file as usize].state);
        matches!(state, Some(State::Waits | State::Known { .. }))
    }

    fn find(&self, file: u32, wide: u32) -> Option<usize> {
        let level = self.files[file as usize].level;
        let is_it = |held: &Held| (held.file, held.wide, held.level) == (file, wide, level);
        self.held.iter().position(is_it)
    }

    /// The picture for that room, or as it was for another one until it is there.
    pub fn get(&self, picture: u32, wide: u32) -> Option<&Shot> {
        let file = self.file(picture)?;
        let exact = self.find(file, self.width(file, wide));
        let other = || {
            let all = self.held.iter().enumerate();
            let all = all.filter(|(_, held)| held.file == file);
            all.max_by_key(|(_, held)| held.wide).map(|(n, _)| n)
        };
        let held = &self.held[exact.or_else(other)?];
        self.clock.set(self.clock.get() + 1);
        held.used.set(self.clock.get());
        Some(&held.shot)
    }

    /// These are seen now, or near that, and what is behind them has squares of that size.
    pub fn saw(&self, needs: Vec<Need>, square: u32, now: Instant) {
        if *self.needs.borrow() == needs && self.square.get() == square {
            return;
        }
        *self.needs.borrow_mut() = needs;
        self.square.set(square);
        self.news.set(Some(now));
    }

    /// What is wanted now, if that may be something else than before.
    pub fn wants(&mut self, now: Instant) -> Option<Vec<Ask>> {
        self.news.get().filter(|_| self.is_time(now))?;
        self.news.set(None);
        let asked = self.plan();
        if let Some(why) = self.over {
            // They are never going to be there.
            for (_, _, file, _) in asked {
                self.not(file, why);
            }
            return None;
        }
        self.asked = asked;
        Some(self.asked.iter().map(|(ask, ..)| ask.clone()).collect())
    }

    /// Something is there in place of all that is seen, so that it can wait until the window stays as wide as it is.
    fn has_others(&self) -> bool {
        let needs = self.needs.borrow();
        let mut lacks = needs.iter().filter_map(|need| {
            let file = self.file(need.picture)?;
            let is_not = matches!(self.files[file as usize].state, State::Not(_));
            let is_there = self.find(file, self.width(file, need.wide)).is_some();
            (need.is_seen && !is_not && !is_there).then_some(file)
        });
        let mut any = false;
        let all = lacks.all(|file| {
            any = true;
            self.held.iter().any(|held| held.file == file)
        });
        any && all
    }

    fn is_time(&self, now: Instant) -> bool {
        self.due().is_some_and(|due| due <= now)
    }

    /// When there is something to be asked for.
    pub fn due(&self) -> Option<Instant> {
        let since = self.news.get()?;
        Some(if self.has_others() {
            since + STILL
        } else {
            since
        })
    }

    /// Whether something is still to come.
    pub fn waits(&self) -> bool {
        !self.asked.is_empty()
    }

    fn not(&mut self, file: u32, why: Why) {
        self.files[file as usize].state = State::Not(why);
        self.held.retain(|held| held.file != file);
        self.is_news = true;
    }

    /// Lets go of what there is no room for, and finds what is to be asked for.
    fn plan(&mut self) -> Vec<(Ask, Want, u32, usize)> {
        let needs = self.needs.borrow().clone();
        loop {
            if let Some(alone) = self.alone(&needs) {
                return vec![alone];
            }
            let (mut used, mut keeps, mut asks) = (0, vec![false; self.held.len()], Vec::new());
            let mut is_full = false;
            for need in &needs {
                let Some(n) = self.file(need.picture) else {
                    continue;
                };
                let wide = self.width(n, need.wide);
                let file = &self.files[n as usize];
                let bytes = match (&file.state, self.find(n, wide)) {
                    (State::Not(_), _) => continue,
                    (_, Some(at)) if keeps[at] => continue,
                    (_, Some(at)) => self.held[at].shot.bytes(),
                    _ if file.is_alone || asks.contains(&(n, wide)) => continue,
                    (State::Known { .. }, None) => {
                        dots(self.size(need.picture, wide).unwrap_or_default()) * 4
                    }
                    (State::Waits, None) => {
                        // It may be as large as it may be, so what there is room for is all it may have.
                        let free = (HOLD - used) / 4;
                        let level = (file.level..DOTS.len()).find(|n| DOTS[*n] <= free);
                        // Most take less than that: those that are asked for may leave room enough for this one.
                        let is_as_wanted = |level: &usize| *level == file.level;
                        let may_be_less = need.is_seen && asks.is_empty();
                        let level = level.filter(|level| may_be_less || is_as_wanted(level));
                        let Some(level) = level else {
                            is_full = need.is_seen;
                            break;
                        };
                        self.files[n as usize].level = level;
                        DOTS[level] * 4
                    }
                };
                if used + bytes > HOLD {
                    is_full = need.is_seen;
                    break;
                }
                used += bytes;
                match self.find(n, wide) {
                    Some(at) => keeps[at] = true,
                    None => asks.push((n, wide)),
                }
            }
            if is_full && asks.is_empty() && self.lessen(&needs) {
                continue;
            }
            self.let_go(keeps, used);
            let square = self.square.get();
            let spare = HOLD + SPARE;
            let asks = asks.into_iter();
            return asks
                .map(|(n, wide)| self.ask_for(n, wide, spare, square))
                .collect();
        }
    }

    fn ask_for(&self, n: u32, wide: u32, spare: u64, square: u32) -> (Ask, Want, u32, usize) {
        let file = &self.files[n as usize];
        let dots = DOTS[file.level];
        let want = Want { wide, dots, spare };
        (ask(&file.at, &want, square), want, n, file.level)
    }

    /// One that takes too much memory beside others has all there is for once, but for what is seen.
    fn alone(&mut self, needs: &[Need]) -> Option<(Ask, Want, u32, usize)> {
        let mut seen = needs.iter().filter(|need| need.is_seen);
        let (n, wide) = seen.find_map(|need| {
            let n = self.file(need.picture)?;
            let file = &self.files[n as usize];
            let is_it = file.is_alone && !matches!(file.state, State::Not(_));
            let wide = self.width(n, need.wide);
            (is_it && self.find(n, wide).is_none()).then_some((n, wide))
        })?;
        let seen: Vec<_> = needs.iter().filter(|need| need.is_seen).collect();
        let keeps = self.held.iter().map(|held| {
            seen.iter().any(|need| {
                let file = self.file(need.picture);
                file == Some(held.file) && self.width(held.file, need.wide) == held.wide
            })
        });
        let keeps: Vec<_> = keeps.collect();
        let mut keeps = keeps.into_iter();
        self.held.retain(|_| keeps.next().unwrap_or(false));
        let spare = self.bytes() + SPARE;
        Some(self.ask_for(n, wide, spare, self.square.get()))
    }

    /// Makes the largest that is seen smaller. False if there is nothing more to be done.
    fn lessen(&mut self, needs: &[Need]) -> bool {
        let seen = needs.iter().filter(|need| need.is_seen);
        let all = seen.filter_map(|need| {
            let n = self.file(need.picture)?;
            let size = self.size(need.picture, need.wide)?;
            Some((dots(size), n))
        });
        // Of two that are as large, the first stays as it is.
        let Some((size, n)) = all.max_by_key(|(size, n)| (*size, *n)) else {
            return false;
        };
        let file = &mut self.files[n as usize];
        let smaller = (file.level + 1..DOTS.len()).find(|n| DOTS[*n] < size);
        match smaller {
            Some(level) => {
                file.level = level;
                self.held.retain(|held| held.file != n);
            }
            None => self.not(n, Why::Memory),
        }
        true
    }

    /// Keeps those, and of the others the ones that were seen last, as far as there is room beside `used`.
    fn let_go(&mut self, keeps: Vec<bool>, mut used: u64) {
        let mut others: Vec<_> = (0..self.held.len()).filter(|n| !keeps[*n]).collect();
        others.sort_by_key(|n| std::cmp::Reverse(self.held[*n].used.get()));
        let mut keeps = keeps;
        for n in others {
            let bytes = self.held[n].shot.bytes();
            if used + bytes > HOLD {
                break;
            }
            used += bytes;
            keeps[n] = true;
        }
        let mut keeps = keeps.into_iter();
        self.held.retain(|_| keeps.next().unwrap_or(false));
    }

    /// In bytes, all that are there.
    pub fn bytes(&self) -> u64 {
        self.held.iter().map(|held| held.shot.bytes()).sum()
    }

    /// What came. Whether anything is seen otherwise for it.
    pub fn hear(&mut self, answer: Answer, now: Instant) -> bool {
        let Answer { ask, parts, failed } = answer;
        let is_it = |(asked, ..): &(Ask, Want, u32, usize)| Some(asked) == ask.as_ref();
        let Some(at) = self.asked.iter().position(is_it) else {
            return false;
        };
        let (_, want, n, level) = self.asked.remove(at);
        // There may be room for the next one now.
        self.news.set(self.news.get().or(Some(now)));
        let shot = match failed {
            None => Shot::of(parts, &want),
            Some(Failed::Late) => Err(Why::Late),
            Some(Failed::Memory) => Err(Why::Memory),
            Some(Failed::Broke) => Err(Why::Broke),
        };
        let file = &mut self.files[n as usize];
        let shot = match shot {
            Ok(shot) => shot,
            Err(Why::Memory) if !file.is_alone => {
                file.is_alone = true;
                return false;
            }
            Err(why) => {
                self.not(n, why);
                return true;
            }
        };
        // It may be needed again, and the next time it may come to more once more.
        file.is_alone = false;
        let is_other = match file.state {
            State::Known { whole, .. } => whole != shot.whole,
            _ => true,
        };
        if is_other {
            // Somebody wrote another one there since.
            file.made.clear();
            self.held.retain(|held| held.file != n);
        }
        let file = &mut self.files[n as usize];
        let wide = want.wide.min(shot.whole.0).max(1);
        if shot.size != fit(shot.whole, wide, DOTS[level]) {
            file.made.insert((wide, level), shot.size);
        }
        let note = shot.note();
        let is_less = shot.size.0 < fit(shot.whole, wide, u64::MAX).0;
        let is_same = match &file.state {
            State::Known {
                note: before,
                is_less: was,
                ..
            } => (before, *was) == (&note, is_less),
            _ => false,
        };
        self.is_news |= !is_same;
        file.state = State::Known {
            whole: shot.whole,
            note,
            is_less,
        };
        self.held
            .retain(|held| (held.file, held.wide, held.level) != (n, wide, level));
        self.clock.set(self.clock.get() + 1);
        self.held.push(Held {
            file: n,
            wide,
            level,
            shot,
            used: self.clock.clone(),
        });
        true
    }

    /// Nothing comes any more. What is there stays, and what is not says why.
    pub fn end(&mut self, why: Why, now: Instant) {
        if self.over.replace(why).is_none() {
            self.news.set(Some(now));
            for (_, _, file, _) in std::mem::take(&mut self.asked) {
                self.not(file, why);
            }
        }
    }

    pub fn is_over(&self) -> bool {
        self.over.is_some()
    }
}

/// The parts of a picture, each with the rows it has.
pub(crate) fn rows(shot: &Shot) -> impl Iterator<Item = (u32, u32, &Arc<[u8]>)> {
    let row = shot.size.0 as usize * 4;
    shot.parts.iter().scan(0, move |y, part| {
        let (from, rows) = (*y, (part.len() / row) as u32);
        *y += rows;
        Some((from, rows, part))
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::read;
    use crate::shot::tests::{refused, said};

    /// The window's side without the window, and what the other process says.
    struct Test {
        shots: Shots,
        now: Instant,
        asks: Vec<Ask>,
    }

    impl Test {
        fn new(text: &str) -> Test {
            let by = Instant::now() + Duration::from_secs(10);
            let document = read(text, text.len() as u64, by).unwrap();
            Test {
                shots: Shots::new(&document),
                now: Instant::now(),
                asks: Vec::new(),
            }
        }

        /// So many different ones.
        fn of(count: usize) -> Test {
            Test::new(
                &(0..count)
                    .map(|n| format!("![]({n}.png)\n"))
                    .collect::<String>(),
            )
        }

        fn saw(&mut self, seen: &[u32], near: &[u32], wide: u32) {
            let need = |is_seen| {
                move |n: &u32| Need {
                    picture: *n,
                    wide,
                    is_seen,
                }
            };
            let needs = seen
                .iter()
                .map(need(true))
                .chain(near.iter().map(need(false)));
            self.now += STILL;
            self.shots.saw(needs.collect(), 8, self.now);
            self.now += STILL;
            self.ask();
        }

        fn ask(&mut self) {
            if let Some(asks) = self.shots.wants(self.now) {
                self.asks = asks;
            }
        }

        /// Which files are asked for.
        fn asked(&self) -> Vec<u32> {
            self.shots.asked.iter().map(|(_, _, n, _)| *n).collect()
        }

        fn answer(&mut self, parts: Vec<Arc<[u8]>>, failed: Option<Failed>) -> bool {
            let ask = Some(self.asks.remove(0));
            let answer = Answer { ask, parts, failed };
            let is_other = self.shots.hear(answer, self.now);
            self.ask();
            is_other
        }

        /// The first of them is so large in its file.
        fn came(&mut self, whole: (u32, u32)) {
            let (_, want, ..) = self.shots.asked[0];
            assert!(self.answer(said(whole, fit(whole, want.wide, want.dots), false), None));
        }

        fn there(&self) -> Vec<u32> {
            self.shots.held.iter().map(|held| held.file).collect()
        }
    }

    #[test]
    fn only_what_may_be_shown_is_ever_asked_for() {
        let text = "![](a.png)![](http://a/b.png)![](../c.png)![](./a.png)![](d%20e.png)";
        let mut test = Test::new(text);
        let (web, not) = (Says::Not(Why::Web), Says::Not(Why::NotAllowed));
        let waits = Says::Waits;
        assert_eq!(
            test.shots.says(),
            [waits.clone(), web, not, waits.clone(), waits]
        );
        // The same file is asked for once.
        test.saw(&[0, 1, 2, 3, 4], &[], 100);
        assert_eq!(test.asked(), [0, 1]);
        test.came((50, 40));
        assert_eq!(
            (test.shots.size(0, 100), test.shots.size(3, 80)),
            (Some((50, 40)), Some((50, 40)))
        );
        assert!(!test.shots.may_come(1) && test.shots.may_come(3));
    }

    #[test]
    fn each_time_there_is_one_counts_up_to_the_limit() {
        let mut test = Test::new(&"![](a.png)\n".repeat(MOST + 1));
        let says = test.shots.says();
        assert_eq!(says[MOST - 1], Says::Waits);
        assert_eq!(says[MOST], Says::Not(Why::Many));
        // Those that are not allowed count as well.
        let text = "![](http://a/b)\n".repeat(MOST) + "![](a.png)";
        assert_eq!(Test::new(&text).shots.says()[MOST], Says::Not(Why::Many));
        assert!(Test::new(&text).shots.is_empty());
        test.saw(&[MOST as u32], &[], 100);
        assert!(test.asked().is_empty());
    }

    #[test]
    fn what_is_seen_comes_first_and_what_is_far_away_is_let_go_of() {
        let mut test = Test::of(100);
        // Of 8 MB each when they are 1,000 wide.
        for n in 0..40 {
            test.saw(&[n], &[n + 1], 1_000);
            assert_eq!(
                test.asked().first().copied(),
                (n == 0).then_some(0).or(Some(n + 1))
            );
            while !test.asks.is_empty() {
                test.came((4_000, 8_000));
            }
            assert!(test.shots.bytes() <= HOLD, "{n}");
            assert!(test.there().contains(&n) && test.there().contains(&(n + 1)));
        }
        assert!(test.there().len() >= 8, "{:?}", test.there());
        // Back at the beginning they are read again, and as long as that takes they are as large as they were.
        assert!(!test.there().contains(&0));
        assert_eq!(test.shots.size(0, 1_000), Some((1_000, 2_000)));
        assert!(test.shots.get(0, 1_000).is_none());
        test.saw(&[0], &[], 1_000);
        assert_eq!(test.asked(), [0]);
        assert!(!test.shots.is_news() || !test.shots.is_news());
        assert!(test.answer(refused(Why::NotFound), None));
        assert_eq!(test.shots.says()[0], Says::Not(Why::NotFound));
        assert!(test.shots.is_news());
        test.saw(&[1], &[], 1_000);
        test.saw(&[0], &[], 1_000);
        assert!(test.asked().is_empty(), "it is not asked for again");
    }

    #[test]
    fn however_many_large_ones_are_seen_they_have_the_same_room() {
        let mut test = Test::of(150);
        let all: Vec<u32> = (0..150).collect();
        test.saw(&all, &[], 4_000);
        let mut count = 0;
        while !test.asks.is_empty() {
            test.came((8_000, 8_000));
            // With all that may come before anything else is asked for.
            let asked = test.shots.asked.iter().map(|(_, want, n, _)| {
                let known = test.shots.size(*n, want.wide).map(dots);
                known.unwrap_or(want.dots) * 4
            });
            assert!(test.shots.bytes() + asked.sum::<u64>() <= HOLD);
            count += 1;
            assert!(count < 1_000, "it comes to an end");
        }
        let says = test.shots.says();
        let shown = says
            .iter()
            .filter(|says| matches!(says, Says::Shown(Some(_))))
            .count();
        let not = says
            .iter()
            .filter(|says| **says == Says::Not(Why::Memory))
            .count();
        assert_eq!(shown + not, 150, "each is there, or says why it is not");
        assert!(shown >= 50, "{shown}");
        // Small ones all are.
        let mut test = Test::of(150);
        test.saw(&all, &[], 4_000);
        while !test.asks.is_empty() {
            test.came((300, 200));
        }
        assert!(test
            .shots
            .says()
            .iter()
            .all(|says| *says == Says::Shown(None)));
        assert_eq!(test.there().len(), 150);
    }

    #[test]
    fn those_there_is_room_for_are_not_made_smaller_for_what_was_not_known() {
        let mut test = Test::of(5);
        test.saw(&[0, 1, 2, 3, 4], &[], 2_400);
        // One may have 33 MB, so that there is room for three as long as nobody knows.
        assert_eq!(test.asked(), [0, 1, 2]);
        while !test.asks.is_empty() {
            test.came((6_000, 4_000));
        }
        assert_eq!(test.there().len(), 5);
        assert_eq!(test.shots.says(), vec![Says::Shown(None); 5]);
    }

    #[test]
    fn one_that_takes_too_much_is_tried_once_more_alone() {
        for fails in [false, true] {
            let mut test = Test::of(3);
            test.saw(&[0, 1], &[2], 1_000);
            test.came((1_000, 1_000));
            assert_eq!(test.asked(), [1, 2]);
            assert!(!test.answer(Vec::new(), Some(Failed::Memory)));
            assert_eq!(test.asked(), [1], "and nothing else meanwhile");
            let spare = test.shots.asked[0].1.spare;
            assert!(spare < 16 << 20, "{spare}");
            assert_eq!(test.there(), [0], "what is seen stays");
            if fails {
                assert!(test.answer(refused(Why::Memory), None));
                assert_eq!(test.shots.says()[1], Says::Not(Why::Memory));
            } else {
                test.came((1_000, 500));
                assert_eq!(test.shots.says()[1], Says::Shown(None));
            }
            assert_eq!(test.asked(), [2]);
        }
    }

    #[test]
    fn another_width_waits_until_the_window_is_still() {
        let mut test = Test::of(2);
        test.saw(&[0], &[], 800);
        test.came((2_000, 1_000));
        let needs = |wide| {
            vec![Need {
                picture: 0,
                wide,
                is_seen: true,
            }]
        };
        for wide in [810, 820, 830] {
            test.now += STILL / 2;
            test.shots.saw(needs(wide), 8, test.now);
            assert!(test.shots.wants(test.now).is_none());
            assert_eq!(test.shots.size(0, wide), Some((wide, wide / 2)));
            let shot = test.shots.get(0, wide).unwrap();
            assert_eq!(
                shot.size,
                (800, 400),
                "the one that is there is seen for now"
            );
        }
        test.now = test.shots.due().unwrap();
        test.ask();
        assert_eq!(test.shots.asked[0].1.wide, 830);
        test.came((2_000, 1_000));
        assert_eq!(test.shots.get(0, 830).unwrap().size, (830, 415));
        // One that is not as wide as that is the same one.
        test.saw(&[1], &[], 800);
        test.came((300, 100));
        test.saw(&[1], &[], 400);
        assert!(test.asked().is_empty());
    }

    #[test]
    fn whatever_goes_wrong_says_what() {
        for (parts, failed, why) in [
            (Vec::new(), Some(Failed::Late), Why::Late),
            (Vec::new(), Some(Failed::Broke), Why::Broke),
            (Vec::new(), None, Why::Broke),
            (refused(Why::Online), None, Why::Online),
        ] {
            let mut test = Test::of(1);
            test.saw(&[0], &[], 800);
            assert!(test.answer(parts, failed));
            assert_eq!(test.shots.says(), [Says::Not(why)]);
        }
        let mut test = Test::of(3);
        test.saw(&[0, 1], &[], 800);
        test.came((20, 20));
        test.shots.end(Why::Changed, test.now);
        test.ask();
        let not = Says::Not(Why::Changed);
        let shown = Says::Shown(None);
        assert_eq!(test.shots.says(), [shown, not.clone(), Says::Waits]);
        test.saw(&[2], &[], 800);
        assert_eq!(test.shots.says()[2], not);
    }

    #[test]
    fn what_is_smaller_than_it_would_be_or_still_says_so() {
        let mut test = Test::of(3);
        test.saw(&[0], &[], 2_000);
        // Higher than anybody has room for.
        test.came((2_000, 12_000));
        let Says::Shown(Some(note)) = test.shots.says()[0].clone() else {
            panic!("it does not say so");
        };
        assert!(note.contains("缩小"), "{note}");
        let (w, h) = test.shots.size(0, 2_000).unwrap();
        assert!(w < 2_000 && dots((w, h)) <= DOTS[0]);
        test.saw(&[1], &[], 2_000);
        test.answer(said((30, 20), (30, 20), true), None);
        let Says::Shown(Some(note)) = test.shots.says()[1].clone() else {
            panic!("it does not say so");
        };
        assert!(note.contains("静态画面"), "{note}");
    }
}
