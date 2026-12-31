//! What a screen reader reads out by itself: one text, which it is told of when that changes and then asks for.
//!
//! It asks a little later, so what happened stays until it could be read, and what comes meanwhile waits. Where the person is
//! now, such as the value the keyboard is at, waits for that as well, but only the last of it, and not for ever: nobody wants to
//! hear the others.
//! When more comes than can be read out, the oldest of what waits is given up, and it is said how many those were.

use std::collections::VecDeque;
use std::time::Duration;

use gpui::SharedString;

use crate::words;

/// News stay so long after they were drawn.
pub const NEWS_STAY: Duration = Duration::from_millis(500);
/// What is read out in one go is not longer, unless a single thing is.
const AT_ONCE: usize = 600;
/// So much waits at most, which is read out in ten seconds or so. Half of it is left when it is more.
const WAITING: usize = 20 * AT_ONCE;
/// Where the person is waits for so many that are read out after it, and is then read out with the next.
const AFTER: usize = 3;

#[derive(Default)]
pub struct Aloud {
    /// The text there is.
    said: SharedString,
    /// The last thing in it, whole.
    last: String,
    /// What was drawn of it last, so that a screen reader has it.
    drawn: SharedString,
    /// There are news in it that were not drawn yet.
    has_news: bool,
    /// News were drawn and stay for now.
    stays: bool,
    /// When they and all that wait have stayed they are to be gone.
    is_over: bool,
    news: VecDeque<String>,
    /// So many before these were given up, and that was not said yet.
    given_up: usize,
    /// Only while news are there or about to be, and how many have been read out since.
    now: Option<String>,
    waited: usize,
}

impl Aloud {
    pub fn said(&self) -> &SharedString {
        &self.said
    }

    /// Something happened.
    pub fn news(&mut self, words: &str) {
        let waits = self.stays || !self.news.is_empty() || !self.adds(words);
        if waits && self.news.back().is_none_or(|last| last != words) {
            self.news.push_back(words.to_owned());
            self.gives_up();
        }
        self.has_news |= !self.stays;
    }

    fn gives_up(&mut self) {
        let mut long: usize = self.news.iter().map(String::len).sum();
        if long <= WAITING {
            return;
        }
        // The newest is never one of them.
        while long > WAITING / 2 && self.news.len() > 1 {
            long -= self.news.pop_front().map_or(0, |n| n.len());
            self.given_up += 1;
        }
    }

    /// That is where the person is now.
    pub fn now(&mut self, words: &str) {
        if self.stays || self.has_news {
            // The newest waits for as long as the first of them would have.
            if self.now.replace(words.to_owned()).is_none() {
                self.waited = 0;
            }
        } else if !self.adds(words) {
            self.last = words.to_owned();
            self.says(words.to_owned());
        }
    }

    /// Something that was read out, or waits for it, is not true any more, and is not to be found there later by whoever looks. All
    /// news stay for their time all the same: there may be others with it.
    pub fn clears(&mut self) {
        if self.stays || self.has_news {
            self.is_over = true;
        } else if self.said == self.drawn {
            self.said = SharedString::default();
            self.last.clear();
        }
    }

    /// Puts it behind what was not drawn yet, or in the place of what was. Whether there is room for it.
    fn adds(&mut self, words: &str) -> bool {
        if self.said == self.drawn || self.said.is_empty() {
            self.says(words.to_owned());
        } else if self.last != words {
            let said = self.said.trim_end();
            if said.len() + words.len() >= AT_ONCE {
                return false;
            }
            self.says(format!("{said} {words}"));
        }
        self.last = words.to_owned();
        true
    }

    fn says(&mut self, mut text: String) {
        // The same once more is something new to say, which another program only sees by another text.
        if self.drawn == text {
            text.push(' ');
        }
        self.said = text.into();
    }

    /// It is drawn as it is now. Whether [`Aloud::goes_on`] is to be called after [`NEWS_STAY`].
    pub fn is_drawn(&mut self) -> bool {
        if self.said == self.drawn {
            return false;
        }
        self.drawn = self.said.clone();
        // While others stay there are none, and those stay for as long as they were to.
        let begins = std::mem::take(&mut self.has_news);
        self.stays |= begins;
        begins
    }

    /// The news have been there long enough. Whether there is something else to be drawn.
    pub fn goes_on(&mut self) -> bool {
        self.stays = false;
        let goes_on = self.given_up > 0 || !self.news.is_empty();
        if let Some(now) = self.now.take_if(|_| goes_on) {
            self.waited += 1;
            // Before all the others, so that there is room for it. They come next, however few of them have room beside it.
            if self.waited > AFTER && self.adds(&now) {
                self.has_news = true;
            } else {
                self.now = Some(now);
            }
        }
        if self.given_up > 0 {
            let many = self.given_up.to_string();
            if self.adds(&words::NEWS_GIVEN_UP.with(&[&many])) {
                self.given_up = 0;
            }
            // Without room for it now it is the first of the next time, and nothing that came after those is read out before.
            self.has_news = true;
        }
        while self.given_up == 0 {
            let Some(words) = self.news.pop_front() else {
                break;
            };
            if !self.adds(&words) {
                // It is the first of the next time.
                self.news.push_front(words);
                break;
            }
            self.has_news = true;
        }
        if !self.has_news {
            if std::mem::take(&mut self.is_over) {
                self.clears();
            }
            if let Some(now) = self.now.take() {
                self.now(&now);
            }
        }
        self.said != self.drawn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What there is once it was drawn.
    fn drawn(aloud: &mut Aloud) -> String {
        aloud.is_drawn();
        aloud.said().to_string()
    }

    fn after(aloud: &mut Aloud) -> String {
        aloud.goes_on();
        drawn(aloud)
    }

    #[test]
    fn news_stay_and_what_comes_meanwhile_follows() {
        let mut aloud = Aloud::default();
        aloud.news("one");
        assert!(aloud.is_drawn());
        aloud.news("two");
        aloud.news("three");
        aloud.news("three");
        assert!(!aloud.is_drawn());
        assert_eq!(aloud.said(), "one");
        assert!(aloud.goes_on());
        assert!(aloud.is_drawn(), "those are news as well");
        assert_eq!(aloud.said(), "two three");
        assert!(!aloud.goes_on());
        // The same once more is new.
        aloud.news("two three");
        assert_eq!(drawn(&mut aloud), "two three ");
        aloud.news("two three");
        assert_eq!(after(&mut aloud), "two three");
    }

    #[test]
    fn where_the_person_is_takes_the_place_of_where_they_were() {
        let mut aloud = Aloud::default();
        for value in ["1", "2", "3"] {
            aloud.now(value);
            assert!(!aloud.is_drawn(), "nothing waits for it");
            assert_eq!(aloud.said(), value);
        }
        // Only the last of those that came while news stayed, and it holds nothing up.
        aloud.news("done");
        assert!(aloud.is_drawn());
        for value in ["4", "5", "6"] {
            aloud.now(value);
        }
        assert_eq!(drawn(&mut aloud), "done");
        assert!(aloud.goes_on());
        assert!(!aloud.is_drawn());
        assert_eq!(aloud.said(), "6");
        aloud.now("7");
        assert_eq!(drawn(&mut aloud), "7");
        // Before the news were drawn, and with more news behind it.
        aloud.news("done");
        aloud.now("8");
        assert_eq!(drawn(&mut aloud), "done");
        aloud.now("9");
        aloud.news("more");
        assert_eq!(after(&mut aloud), "more");
        assert_eq!(after(&mut aloud), "9");
    }

    #[test]
    fn one_that_ends_as_another_is_not_the_same() {
        let mut aloud = Aloud::default();
        aloud.news("not done");
        aloud.news("done");
        assert_eq!(drawn(&mut aloud), "not done done");
        aloud.news("not done");
        aloud.news("done");
        assert_eq!(after(&mut aloud), "not done done ");
    }

    #[test]
    fn what_is_too_much_for_once_comes_next() {
        let long = |n: usize| format!("{n}{}", "x".repeat(AT_ONCE / 2));
        for is_drawn in [false, true] {
            let mut aloud = Aloud::default();
            aloud.news("first");
            if is_drawn {
                assert_eq!(drawn(&mut aloud), "first");
            }
            (0..4).for_each(|n| aloud.news(&long(n)));
            aloud.news("last");
            let mut all = vec![drawn(&mut aloud)];
            while aloud.goes_on() {
                all.push(drawn(&mut aloud));
            }
            assert!(all.iter().all(|a| a.len() < AT_ONCE), "{all:?}");
            let wanted: Vec<_> = (0..4).map(long).collect();
            let wanted = format!("first {} last", wanted.join(" "));
            assert_eq!(all.join(" "), wanted);
        }
        // A single one is never too long.
        let mut aloud = Aloud::default();
        aloud.news("first");
        aloud.news(&"y".repeat(AT_ONCE * 2));
        assert_eq!(drawn(&mut aloud), "first");
        assert_eq!(after(&mut aloud).len(), AT_ONCE * 2);
    }

    #[test]
    fn many_short_news_are_all_read_out() {
        let mut aloud = Aloud::default();
        aloud.news("first");
        assert_eq!(drawn(&mut aloud), "first");
        let all: Vec<_> = (0..500).map(|n| format!("news {n}")).collect();
        all.iter().for_each(|one| aloud.news(one));
        let mut heard = Vec::new();
        while aloud.goes_on() {
            heard.push(drawn(&mut aloud));
        }
        assert_eq!(heard.join(" "), all.join(" "));
    }

    #[test]
    fn what_is_over_is_gone_once_it_has_stayed() {
        let mut aloud = Aloud::default();
        // Before it was drawn, and after: whatever is with it can be read out.
        for is_drawn in [false, true] {
            aloud.news("done");
            aloud.news("broken");
            if is_drawn {
                aloud.is_drawn();
            }
            aloud.clears();
            assert_eq!(drawn(&mut aloud).trim(), "done broken");
            assert!(aloud.goes_on());
            assert!(!aloud.is_drawn(), "nothing new stays");
            assert!(aloud.said().is_empty());
        }
        // Once it has stayed it is gone at once, and is heard again.
        aloud.news("broken");
        assert_eq!(drawn(&mut aloud), "broken");
        assert!(!aloud.goes_on());
        aloud.clears();
        assert_eq!(drawn(&mut aloud), "");
        aloud.news("broken");
        assert_eq!(drawn(&mut aloud), "broken");
        // Again while the first stays, and while it waits itself: both are heard, and gone when all have stayed.
        aloud.clears();
        aloud.news("broken");
        assert_eq!(after(&mut aloud), "broken ");
        aloud.news("other");
        aloud.news("broken");
        aloud.clears();
        assert_eq!(after(&mut aloud), "other broken");
        assert_eq!(after(&mut aloud), "");
        assert!(!aloud.goes_on());
    }

    #[test]
    fn long_news_come_after_what_is_over() {
        let long = "x".repeat(AT_ONCE * 2);
        for is_over_first in [false, true] {
            let mut aloud = Aloud::default();
            aloud.news("broken");
            aloud.is_drawn();
            if is_over_first {
                aloud.clears();
                aloud.news(&long);
            } else {
                aloud.news(&long);
                aloud.clears();
            }
            assert!(aloud.goes_on());
            assert!(aloud.is_drawn());
            assert_eq!(aloud.said(), &*long);
        }
        // Gone, and not drawn since.
        let mut aloud = Aloud::default();
        aloud.now("1");
        aloud.is_drawn();
        aloud.clears();
        aloud.news(&long);
        assert!(aloud.is_drawn());
        assert_eq!(aloud.said(), &*long);
    }

    #[test]
    fn where_the_person_is_never_waits_without_news() {
        let mut aloud = Aloud::default();
        aloud.now(&"x".repeat(AT_ONCE - 10));
        aloud.now(&"y".repeat(10));
        aloud.now("7");
        assert!(!aloud.is_drawn());
        assert!(aloud.said().ends_with(" 7"), "{}", aloud.said());
        assert!(!aloud.goes_on());
        aloud.now("8");
        assert_eq!(drawn(&mut aloud), "8");
    }

    #[test]
    fn what_waits_does_not_grow_without_end() {
        let mut aloud = Aloud::default();
        (0..10_000).for_each(|n| aloud.news(&format!("news {n}")));
        assert!(aloud.said().len() < AT_ONCE && waits(&aloud) <= WAITING);
        let first = drawn(&mut aloud);
        let mut heard = Vec::new();
        while aloud.goes_on() {
            heard.push(drawn(&mut aloud));
        }
        // How many are missing is said before those that came after them.
        let heard = heard.join(" ");
        let (missing, rest) = heard.split_once(" news ").unwrap();
        let read = first.split(" news ").count() + rest.split(" news ").count();
        let expected = words::NEWS_GIVEN_UP.with(&[&(10_000 - read).to_string()]);
        assert_eq!(missing, expected.as_str());
        assert!(rest.ends_with("news 9999"));
        // The same again and again is one of them.
        aloud.news(&"x".repeat(AT_ONCE));
        (0..500).for_each(|_| aloud.news("last"));
        aloud.is_drawn();
        assert_eq!(after(&mut aloud), "last");
    }

    /// More comes than is read out, although all is drawn at once.
    #[test]
    fn what_comes_too_fast_is_said_to_be_missing_and_nothing_waits_for_ever() {
        let mut aloud = Aloud::default();
        let long = |n: usize| format!("<{n}>{}", "x".repeat(AT_ONCE / 2));
        let (mut heard, mut count) = (String::new(), 0);
        for _ in 0..1000 {
            for _ in 0..2 {
                aloud.news(&long(count));
                count += 1;
            }
            aloud.now("[here]");
            assert!(waits(&aloud) <= WAITING);
            aloud.is_drawn();
            aloud.goes_on();
            heard.push_str(&drawn(&mut aloud));
            heard.push(' ');
        }
        assert!(
            heard.contains("[here]"),
            "where the person is waits for all of it"
        );
        while aloud.goes_on() {
            heard.push_str(&drawn(&mut aloud));
            heard.push(' ');
        }
        // Each was read out once or is one of those that are said to be missing.
        let mark = words::NEWS_GIVEN_UP.with(&["|"]);
        let (before, after) = mark.split_once('|').unwrap();
        let missing = heard.split(before).skip(1);
        let missing = missing.map(|m| m.split(after).next().unwrap().parse::<usize>().unwrap());
        let missing: usize = missing.sum();
        let read: Vec<_> = (0..count)
            .filter(|n| heard.contains(&format!("<{n}>")))
            .collect();
        assert!(
            missing > 0 && read.len() + missing >= count - 1,
            "{missing} {}",
            read.len()
        );
        assert!(read.len() + missing <= count);
        assert_eq!(read.last(), Some(&(count - 1)));
    }

    /// They come one by one, so that none of them is ever too much.
    #[test]
    fn where_the_person_is_does_not_wait_for_ever_for_short_news() {
        let mut aloud = Aloud::default();
        aloud.news("news");
        drawn(&mut aloud);
        let mut before = 0;
        for n in 0..100 {
            aloud.news(&format!("news {n}"));
            // It goes on to somewhere else all the while.
            aloud.now(&format!("[at {n}]"));
            let heard = after(&mut aloud);
            assert!(heard.contains(&format!("news {n}")), "{heard}");
            match heard.contains(&format!("[at {n}]")) {
                true => before = 0,
                false => before += 1,
            }
            assert!(before <= AFTER, "{n}");
        }
        // The last of it is there at the end, and only once.
        aloud.now("[here]");
        aloud.news("last");
        assert_eq!(after(&mut aloud).trim(), "last");
        assert_eq!(after(&mut aloud), "[here]");
        assert!(!aloud.goes_on());
    }

    /// It has no room beside what else is said, and neither is lost for that.
    #[test]
    fn long_news_and_a_long_place_of_the_person_both_come() {
        let long = |n: usize| format!("<{n}>{}", "x".repeat(AT_ONCE));
        let here = "h".repeat(AT_ONCE - 10);
        let mut aloud = Aloud::default();
        aloud.news("first");
        drawn(&mut aloud);
        aloud.now("[here]");
        (0..=AFTER).for_each(|n| aloud.news(&long(n)));
        let mut heard = String::new();
        // As long as it asks to be called again, and no longer.
        for _ in 0..20 {
            aloud.goes_on();
            if !aloud.is_drawn() {
                break;
            }
            heard.push_str(aloud.said());
        }
        heard.push_str(aloud.said());
        assert!(heard.contains("[here]") && heard.contains(&long(AFTER)));
        // More is given up in each round, and that is said as well.
        let mut before = 0;
        let mut given_up = 0;
        for round in 0..50 {
            (0..21).for_each(|n| aloud.news(&long(1000 + round * 21 + n)));
            aloud.now(&here);
            let heard = after(&mut aloud);
            before = if heard.contains(&here) { 0 } else { before + 1 };
            assert!(before <= AFTER, "{round}");
            let mark = words::NEWS_GIVEN_UP.with(&["|"]);
            given_up += usize::from(heard.contains(mark.split_once('|').unwrap().1));
        }
        assert!(given_up > 0);
        assert!(waits(&aloud) <= WAITING);
    }

    /// Beside a long place of the person there is room for a short one of what waits, and not for how many are missing.
    #[test]
    fn nothing_after_those_that_are_missing_is_read_out_before_that_is_said() {
        let long = |n: usize| format!("<{n}>{}", "x".repeat(AT_ONCE));
        let here = "h".repeat(AT_ONCE - 10);
        let mut aloud = Aloud::default();
        aloud.news("first");
        drawn(&mut aloud);
        aloud.now(&here);
        for n in 0..AFTER {
            aloud.news(&long(n));
            assert!(!after(&mut aloud).contains(&here));
        }
        (0..11).for_each(|n| aloud.news(&long(100 + n)));
        aloud.news("[short]");
        (0..9).for_each(|n| aloud.news(&long(200 + n)));
        assert!(aloud.given_up > 0 && aloud.news.iter().any(|n| n == "[short]"));
        let mut heard = Vec::new();
        while aloud.goes_on() {
            heard.push(drawn(&mut aloud));
        }
        assert_eq!(heard[0].trim(), here);
        let missing = words::NEWS_GIVEN_UP.with(&["11"]);
        assert!(heard[1].starts_with(missing.as_str()), "{heard:?}");
        let all = heard.join(" ");
        assert_eq!(all.matches("[short]").count(), 1);
        assert!((0..9).all(|n| all.contains(&long(200 + n))));
    }

    fn waits(aloud: &Aloud) -> usize {
        aloud.news.iter().map(String::len).sum()
    }
}
