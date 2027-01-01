use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::*;
use crate::between::ToWindow;
use crate::disk::Folder;
use crate::history::keeper::Keeper;
use crate::history::segment::tests::{about, minute};
use crate::history::segment::Segment;
use crate::history::shelf::name;
use crate::history::{Minute, FOLDER};
use crate::originals::KEPT;
use crate::settings::store::{State, Store};
use crate::settings::{HISTORY, ITEMS, KEEP};
use crate::shell::tests::{
    at, drawn, in_english, in_english_but, in_time, key, press, tab_to, Stage,
};
use crate::shell::{Question, Start};

/// The window and the other process, of which only the keeper of the history is there.
struct Both<'a> {
    stage: Stage,
    shell: Entity<Shell>,
    cx: &'a mut VisualTestContext,
    keeper: Keeper,
    told: Receiver<Told>,
    may_write: bool,
}

/// `count` minutes of one run.
fn record(folder: &Folder, count: u32) {
    let folder = folder.path().join(FOLDER);
    std::fs::create_dir_all(&folder).unwrap();
    for first in (0..count).step_by(60) {
        let mut segment = Segment::new(about(first.into()));
        (first..count.min(first + 60)).for_each(|n| segment.push(one(n)));
        std::fs::write(folder.join(name(first.into())), segment.bytes()).unwrap();
    }
}

fn one(n: u32) -> Minute {
    let mut one = minute(n);
    one.time.before = None;
    one
}

fn settings(stage: &Stage, of: &[(usize, usize)]) {
    let mut store = Store::open(stage.folder(), &ITEMS, false);
    store.save(&of.iter().copied().collect(), 0).unwrap();
}

impl<'a> Both<'a> {
    fn new(stage: Stage, page: Page, cx: &'a mut TestAppContext) -> Both<'a> {
        let (to, told) = channel();
        let keeper = Keeper::new(stage.folder(), move |t| drop(to.send(t)));
        let (shell, cx) = stage.start_with(cx, |start: &mut Start| {
            if let Some(frame) = &mut start.frame {
                frame.page = page.key().into();
            }
        });
        let mut both = Both {
            stage,
            shell,
            cx,
            keeper,
            told,
            may_write: true,
        };
        both.go_on();
        both
    }

    /// What either has to say comes to the other, until neither says anything.
    fn go_on(&mut self) {
        loop {
            self.cx.run_until_parked();
            for ask in self.stage.said_of_history() {
                self.keeper.ask(ask, self.may_write, Instant::now());
            }
            let told: Vec<Told> = self.told.try_iter().collect();
            if told.is_empty() {
                return;
            }
            for told in told {
                let letter = Letter::Resident(ToWindow::History(told));
                self.shell
                    .update_in(self.cx, |s, window, cx| s.take(letter, window, cx));
            }
        }
    }

    #[track_caller]
    fn until(&mut self, is: impl Fn(&Shell) -> bool) {
        let comes = in_time(|| {
            self.go_on();
            self.shell.update(self.cx, |s, _| is(s))
        });
        assert!(comes, "it did not come");
    }

    fn press(&mut self, name: &str) {
        press(&self.shell, self.cx, name);
        self.go_on();
    }

    fn see<T>(&mut self, of: impl FnOnce(&mut Shell) -> T) -> T {
        self.shell.update(self.cx, |s, _| of(s))
    }

    fn has(&mut self, name: &str) -> bool {
        let names = self.see(|s| s.controls.borrow().names());
        names.iter().any(|n| n == name)
    }

    fn asked(&mut self) -> Option<Asked> {
        self.see(|s| match s.asking.as_ref().map(|a| a.question.clone()) {
            Some(Question::History(asked)) => Some(asked),
            Some(other) => panic!("{other:?}"),
            None => None,
        })
    }

    /// Reads it, and then says yes.
    fn agree(&mut self) {
        drawn(&self.shell, self.cx);
        std::thread::sleep(Duration::from_millis(550));
        press(&self.shell, self.cx, "confirm");
        self.go_on();
    }

    fn put(&mut self, minute: Minute) {
        self.keeper
            .put(minute, None, self.may_write, Instant::now());
        self.go_on();
    }

    fn word(&mut self) -> String {
        self.see(|s| s.history.word.to_string())
    }

    fn kept(&self, item: usize) -> usize {
        match Store::open(self.stage.folder(), &ITEMS, false).state() {
            State::Ready(ready) => ready.values[item],
            other => panic!("{other:?}"),
        }
    }

    fn files(&self) -> usize {
        let folder = self.stage.folder().path().join(FOLDER);
        match std::fs::read_dir(&folder) {
            Ok(all) => all.count(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
            Err(e) => panic!("{}: {e}", folder.display()),
        }
    }

    fn count(&mut self) -> u64 {
        self.see(|s| {
            s.history
                .now
                .as_ref()
                .and_then(|n| n.all)
                .map_or(0, |a| a.count())
        })
    }
}

fn is_seen(shell: &Shell) -> bool {
    shell.history.seen.is_some()
}

#[gpui::test]
fn it_is_off_until_it_is_switched_on_and_nothing_is_asked(cx: &mut TestAppContext) {
    let mut both = Both::new(Stage::new(), Page::History, cx);
    both.until(|s| s.history.is_read);
    assert!(both.asked().is_none());
    assert_eq!(both.files(), 0);
    assert_eq!((both.kept(HISTORY), both.kept(KEEP)), (0, 1));
    both.press("history-settings");
    assert_eq!(at(&both.shell, both.cx), "history-0");
    both.press("history-1");
    both.until(|s| !s.settings.has_changes());
    assert_eq!(both.kept(HISTORY), 1);
    assert!(both.keeper.is_on());
    let plan = both.see(|s| s.settings.plan());
    assert_eq!(
        plan.keep,
        Some(720 * 60),
        "the usual one is written with it"
    );
    both.put(one(0));
    assert_eq!((both.files(), both.count()), (1, 1));
    both.press("history-0");
    both.until(|s| !s.settings.has_changes());
    assert!(!both.keeper.is_on());
    assert_eq!(both.count(), 1);
}

/// SM-EDGE-1006: said in the settings it counts there, and is asked again on the other page.
#[gpui::test]
fn that_the_disk_may_be_woken_counts_until_the_page_is_left(cx: &mut TestAppContext) {
    let both = Both::new(Stage::new(), Page::Settings, cx);
    both.shell.update_in(both.cx, |s, window, cx| {
        for (here, there) in [
            (Page::Settings, Page::History),
            (Page::History, Page::Settings),
        ] {
            s.wake_for_history(cx);
            s.begin_or_end_looking(window, cx);
            assert_eq!(s.history.is_let, Some(here));
            s.go(there, window, cx);
            assert_eq!(s.history.is_let, None);
        }
    });
}

#[gpui::test]
fn each_minute_is_found_and_told_with_what_was_busiest(cx: &mut TestAppContext) {
    let stage = Stage::new();
    record(&stage.folder(), 300);
    let mut both = Both::new(stage, Page::History, cx);
    both.until(is_seen);
    let shown = both.see(|s| s.history.shown());
    assert_eq!(shown, (0, 300));
    both.press("history-span-0");
    assert_eq!(both.see(|s| s.history.shown()), (240, 300));
    both.press("history-earlier");
    assert_eq!(both.see(|s| s.history.shown()), (180, 240));
    both.press("history-earliest");
    assert_eq!(both.see(|s| s.history.shown()), (0, 60));
    // With the keyboard from there to the last one before, and it goes with it.
    both.see(|s| s.controls.get_mut().brings());
    tab_to(&both.shell, both.cx, CURVES);
    both.cx.simulate_keystrokes("home");
    assert_eq!(both.see(|s| s.history.chosen), Some(Spot::Minute(0)));
    for n in 1..=70 {
        both.cx.simulate_keystrokes("right");
        assert_eq!(both.see(|s| s.history.chosen), Some(Spot::Minute(n)));
        let (first, end) = both.see(|s| s.history.shown());
        assert!((first..end).contains(&n), "{n} is in {first}..{end}");
    }
    both.until(|s| matches!(&s.history.busiest, Some((at, Ok(_))) if *at >= 60));
    let text = both.see(|s| {
        let lines = s.history_text();
        lines
            .iter()
            .map(super::super::values::spoken)
            .collect::<Vec<_>>()
    });
    let text = text.join("\n");
    assert!(
        text.contains("过去的记录") && text.contains("平均 27%，最大 100%"),
        "{text}"
    );
    assert!(
        text.contains("a.exe") && text.contains("第 1 次开机"),
        "{text}"
    );
    assert!(text.contains("有 2 个进程没有计入"), "{text}");
    // Another item, at the same minute.
    both.press("history-item-1");
    both.until(is_seen);
    assert_eq!(both.see(|s| s.history.chosen), Some(Spot::Minute(70)));
    let lines = both.see(|s| {
        s.spot_lines()
            .iter()
            .map(super::super::values::spoken)
            .collect::<Vec<_>>()
    });
    assert!(
        lines.iter().any(|l| l.contains("总量 16.0 GB")),
        "{lines:?}"
    );
    // The other page has nothing of it.
    both.press("page-performance");
    assert!(both.see(|s| s.history.viewer.is_none() && s.history.seen.is_none()));
    // Back there the minute is chosen still, and what was busiest is read again.
    both.press("page-history");
    both.until(|s| matches!(&s.history.busiest, Some((70, Ok(_)))));
    assert_eq!(both.see(|s| s.history.chosen), Some(Spot::Minute(70)));
}

/// It was begun anew while another page was there: the place that was chosen is another minute by now.
#[gpui::test]
fn what_was_chosen_of_another_history_is_not_chosen_in_this_one(cx: &mut TestAppContext) {
    let stage = Stage::new();
    record(&stage.folder(), 300);
    let folder = stage.folder();
    let mut both = Both::new(stage, Page::History, cx);
    both.until(is_seen);
    both.press("history-earliest");
    let shell = both.shell.clone();
    shell.update(both.cx, |s, cx| s.choose_spot(Spot::Minute(70), cx));
    both.until(|s| matches!(&s.history.busiest, Some((70, Ok(_)))));
    let of = both.see(|s| s.history.viewers);
    let old = both.see(|s| s.history.index.clone());
    both.press("page-performance");
    for first in (0..300).step_by(60) {
        let mut other = Segment::new(about(first));
        other.about.salt = [9; 16];
        (first..first + 60).for_each(|n| other.push(one(n as u32)));
        let file = folder.path().join(FOLDER).join(name(first));
        std::fs::write(file, other.bytes()).unwrap();
    }
    both.press("page-history");
    // What the one before still had to say comes only now.
    let late = Letter::History(of, Got::Seen(old, None));
    let update =
        |s: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| s.take(late, window, cx);
    both.shell.update_in(both.cx, update);
    assert!(both.see(|s| s.history.index.salt() != Some(about(0).salt)));
    both.until(is_seen);
    let history = both.see(|s| (s.history.chosen, s.history.end, s.history.busiest.is_none()));
    assert_eq!(history, (None, None, true));
    assert_eq!(both.word(), *words::HISTORY_GONE.text());
}

/// What could not be read for a moment is read again with the next that comes.
#[gpui::test]
fn the_busiest_that_could_not_be_read_are_tried_again(cx: &mut TestAppContext) {
    let stage = Stage::new();
    settings(&stage, &[(HISTORY, 1), (KEEP, 1)]);
    record(&stage.folder(), 65);
    let mut both = Both::new(stage, Page::History, cx);
    both.until(is_seen);
    let shell = both.shell.clone();
    shell.update(both.cx, |s, cx| s.choose_spot(Spot::Minute(5), cx));
    both.until(|s| matches!(&s.history.busiest, Some((5, Ok(_)))));
    both.see(|s| s.history.busiest = Some((5, Err(Bad::Busy(Failure::InUse)))));
    both.put(one(65));
    both.until(|s| matches!(&s.history.busiest, Some((5, Ok(_)))));
}

/// The minute that is chosen is in a file that is damaged while the page is there, and is whole again later.
#[gpui::test]
fn what_is_chosen_is_lost_with_its_file_and_there_again_with_it(cx: &mut TestAppContext) {
    let stage = Stage::new();
    record(&stage.folder(), 180);
    let folder = stage.folder().path().join(FOLDER);
    let mut both = Both::new(stage, Page::History, cx);
    let shell = both.shell.clone();
    both.until(is_seen);
    let reads = |both: &mut Both| {
        both.see(|s| s.history.viewer.as_ref().unwrap().want(Want::New));
    };
    let is_locked = |s: &Shell| s.history.now.as_ref().is_some_and(|n| n.place.is_locked());
    // Each time it is damaged the other process looks at it again. Of the last file it is not known then how far it went, and
    // the minute that was chosen is chosen again all the same.
    for (number, place, lost) in [(60, 70, 70), (60, 71, 71), (120, 170, 120)] {
        let file = folder.join(name(number));
        let whole = std::fs::read(&file).unwrap();
        shell.update(both.cx, |s, cx| s.choose_spot(Spot::Minute(place), cx));
        let has_busiest = move |s: &Shell| matches!(&s.history.busiest, Some((_, Ok(all))) if all.first == number);
        both.until(has_busiest);
        std::fs::write(&file, b"nothing of it").unwrap();
        reads(&mut both);
        both.until(|s| s.history.chosen == Some(Spot::Lost(lost)) && is_locked(s));
        // Once more as it is, and it is not forgotten.
        reads(&mut both);
        both.until(|s| s.history.chosen == Some(Spot::Lost(lost)));
        assert!(both.see(|s| s.history.busiest.is_none() && s.history.is_doubted));
        assert!(!both.see(|s| s.history_text()).is_empty());
        std::fs::write(&file, &whole).unwrap();
        both.keeper
            .ask(Ask::Look { again: true }, true, Instant::now());
        both.until(|s| s.history.chosen == Some(Spot::Minute(place)) && has_busiest(s));
        assert!(!both.see(|s| s.history.is_doubted) && !both.see(|s| is_locked(s)));
    }
    assert_ne!(both.word(), *words::HISTORY_GONE.text());
}

#[test]
fn what_is_chosen_is_told_by_what_can_be_read_now() {
    let temp = crate::disk::tests::Temp::new();
    let folder = Folder::new(&temp.0);
    record(&folder, 180);
    let of = |number| temp.0.join(FOLDER).join(name(number));
    let index = || Index::now(&folder);
    let whole = index();
    std::fs::write(of(120), b"nothing of it").unwrap();
    let ends_badly = index();
    std::fs::remove_file(of(60)).unwrap();
    let between = index();
    for (spot, index, is) in [
        (Spot::Minute(70), &whole, Some(Spot::Minute(70))),
        (Spot::Before(70), &whole, Some(Spot::Before(70))),
        (Spot::Lost(70), &whole, Some(Spot::Minute(70))),
        (Spot::Minute(180), &whole, None),
        // How many there were in the last one is not known.
        (Spot::Minute(170), &ends_badly, Some(Spot::Lost(120))),
        (Spot::Minute(70), &ends_badly, Some(Spot::Minute(70))),
        (Spot::Lost(70), &between, Some(Spot::Lost(70))),
        (Spot::Minute(70), &between, None),
    ] {
        assert_eq!(is_now(spot, index), is, "{spot:?}");
    }
}

/// The hour that is written now has more minutes than when it was read which were the busiest.
#[gpui::test]
fn the_busiest_of_a_minute_that_came_since_are_read(cx: &mut TestAppContext) {
    let stage = Stage::new();
    settings(&stage, &[(HISTORY, 1), (KEEP, 1)]);
    record(&stage.folder(), 65);
    let mut both = Both::new(stage, Page::History, cx);
    both.until(is_seen);
    let shell = both.shell.clone();
    shell.update(both.cx, |s, cx| s.choose_spot(Spot::Minute(64), cx));
    both.until(|s| matches!(&s.history.busiest, Some((64, Ok(_)))));
    both.put(one(65));
    both.until(|s| s.history.index.range().1 == 66);
    shell.update(both.cx, |s, cx| s.choose_spot(Spot::Minute(65), cx));
    both.until(|s| matches!(&s.history.busiest, Some((65, Ok(all))) if all.tops.len() == 6));
}

#[gpui::test]
fn what_comes_moves_only_what_ends_with_the_newest(cx: &mut TestAppContext) {
    let stage = Stage::new();
    settings(&stage, &[(HISTORY, 1), (KEEP, 0)]);
    record(&stage.folder(), 168 * 60);
    let mut both = Both::new(stage, Page::History, cx);
    both.until(is_seen);
    let last = 168 * 60;
    let ends = move |end| move |s: &Shell| s.history.index.range().1 == end && is_seen(s);
    both.press("history-span-0");
    both.put(one(last as u32));
    both.until(ends(last + 1));
    assert_eq!(both.see(|s| s.history.shown()), (last - 59, last + 1));
    assert_eq!(
        both.see(|s| s.history.index.range().0),
        1,
        "the oldest has gone"
    );
    // The person is at the oldest one that is left, and it goes.
    both.press("history-earliest");
    let shell = both.shell.clone();
    shell.update(both.cx, |s, cx| s.choose_spot(Spot::Minute(1), cx));
    both.put(one(last as u32 + 1));
    both.until(ends(last + 2));
    assert_eq!(both.see(|s| s.history.chosen), None);
    assert_eq!(both.word(), *words::HISTORY_GONE.text());
    // One that stays is chosen still, and to be seen where it was.
    both.press("history-newest");
    both.press("history-earlier");
    let chosen = Spot::Minute(last - 90);
    shell.update(both.cx, |s, cx| s.choose_spot(chosen, cx));
    let shown = both.see(|s| s.history.shown());
    both.put(one(last as u32 + 2));
    both.until(ends(last + 3));
    assert_eq!(both.see(|s| s.history.chosen), Some(chosen));
    assert_eq!(both.see(|s| s.history.shown()), shown);
}

#[gpui::test]
fn a_smaller_range_is_asked_about_and_kept_before_anything_goes(cx: &mut TestAppContext) {
    let stage = Stage::new();
    settings(&stage, &[(HISTORY, 1), (KEEP, 1)]);
    record(&stage.folder(), 170 * 60 + 5);
    let mut both = Both::new(stage, Page::Settings, cx);
    both.until(|s| s.history.now.as_ref().is_some_and(|n| n.all.is_some()));
    for how in ["enter", "space", "escape"] {
        both.press("history_hours-0");
        let Some(Asked::Delete { held, sets, .. }) = both.asked() else {
            panic!("it is asked");
        };
        assert_eq!(
            (held.stretch.count(), held.stays, sets),
            (125, 168 * 60, Some(0))
        );
        assert_eq!(at(&both.shell, both.cx), "cancel");
        drawn(&both.shell, both.cx);
        key(both.cx, how);
        both.go_on();
        assert!(both.asked().is_none());
        assert_eq!((both.kept(KEEP), both.count()), (1, 170 * 60 + 5));
    }
    // It cannot be kept: nothing goes, and nothing is left to be kept later.
    both.press("history_hours-0");
    both.stage.is_full(true);
    both.agree();
    both.until(|s| !s.history_is_busy());
    assert_eq!((both.kept(KEEP), both.count()), (1, 170 * 60 + 5));
    assert!(both.word().contains("没有改变"), "{}", both.word());
    assert!(!both.see(|s| s.settings.has_changes()));
    both.stage.is_full(false);
    // Three more come while the person reads.
    both.press("history_hours-0");
    (0..3).for_each(|n| both.put(one(170 * 60 + 5 + n)));
    assert_eq!(both.count(), 170 * 60 + 8);
    both.agree();
    both.until(|s| !s.history_is_busy());
    assert_eq!((both.kept(KEEP), both.count()), (0, 168 * 60 + 3));
    assert_eq!(
        both.word(),
        "已删除较旧的 2 小时 5 分钟，留下 168 小时 3 分钟"
    );
    // A larger one is not asked about.
    both.press("history_hours-2");
    both.until(|s| !s.history_is_busy());
    assert_eq!((both.kept(KEEP), both.count()), (2, 168 * 60 + 3));
}

/// Nobody has chosen a range yet. The one that is shown counts, and a smaller one is asked about too.
#[gpui::test]
fn the_first_choice_of_a_smaller_range_is_asked_about(cx: &mut TestAppContext) {
    let stage = Stage::new();
    settings(&stage, &[(HISTORY, 1)]);
    record(&stage.folder(), 170 * 60);
    let mut both = Both::new(stage, Page::Settings, cx);
    both.until(|s| s.history.now.as_ref().is_some_and(|n| n.all.is_some()));
    assert_eq!(both.see(|s| s.settings.plan().keep), None);
    both.press("history_hours-0");
    let Some(Asked::Delete { held, sets, .. }) = both.asked() else {
        panic!("it is asked");
    };
    assert_eq!((held.stretch.count(), sets), (120, Some(0)));
    both.cx.simulate_keystrokes("escape");
    both.go_on();
    assert_eq!(both.count(), 170 * 60);
    assert_eq!(both.see(|s| s.settings.plan().keep), None);
}

#[gpui::test]
fn what_is_over_waits_for_the_person_and_can_be_let_be(cx: &mut TestAppContext) {
    let stage = Stage::new();
    // On, and nobody has said for how long.
    settings(&stage, &[(HISTORY, 1)]);
    record(&stage.folder(), 722 * 60);
    let mut both = Both::new(stage, Page::History, cx);
    both.until(is_seen);
    assert!(both.has("history-over") && both.has("history-widen"));
    assert!(both.asked().is_none());
    both.put(one(722 * 60));
    assert_eq!(both.count(), 722 * 60 + 1);
    both.press("history-over");
    let Some(Asked::Delete { sets, held, .. }) = both.asked() else {
        panic!("it is asked");
    };
    assert_eq!((sets, held.stretch.count()), (Some(1), 121));
    let words = both.asked().unwrap().words();
    assert!(words[1].contains("保存为你的选择"), "{words:?}");
    assert_eq!(words[2], "删除较旧的 2 小时 1 分钟");
    both.cx.simulate_keystrokes("escape");
    both.go_on();
    both.press("history-widen");
    both.until(|s| !s.history_is_busy());
    assert_eq!((both.kept(KEEP), both.count()), (2, 722 * 60 + 1));
    assert!(!both.has("history-over"));
}

#[gpui::test]
fn all_goes_but_what_came_meanwhile(cx: &mut TestAppContext) {
    let stage = Stage::new();
    settings(&stage, &[(HISTORY, 1), (KEEP, 1)]);
    record(&stage.folder(), 130);
    let mut both = Both::new(stage, Page::History, cx);
    both.until(is_seen);
    both.press("history-clear");
    let words = both.asked().unwrap().words();
    assert_eq!(words[2], "清除全部 2 小时 10 分钟");
    (130..133).for_each(|n| both.put(one(n)));
    both.agree();
    both.until(|s| !s.history_is_busy() && s.history.index.range() == (130, 133));
    assert_eq!(
        (both.count(), both.word()),
        (3, words::HISTORY_CLEARED.text().to_string())
    );
}

#[gpui::test]
fn one_that_is_damaged_is_locked_and_begun_anew_when_the_person_says_so(cx: &mut TestAppContext) {
    let stage = Stage::new();
    settings(&stage, &[(HISTORY, 1), (KEEP, 1)]);
    let folder = stage.folder();
    let file = folder.path().join(FOLDER).join(name(60));
    record(&folder, 240);
    std::fs::write(&file, b"nothing of it").unwrap();
    let mut both = Both::new(stage, Page::History, cx);
    both.until(|s| is_seen(s) && s.history.now.as_ref().is_some_and(|n| n.place.is_locked()));
    // The rest can be looked at, and where it is damaged is said.
    let pieces = both.see(|s| s.history.seen.as_ref().map(|s| s.track.pieces.len()));
    assert_eq!(pieces, Some(3));
    both.press("history-clear");
    assert!(both.asked().is_none(), "it cannot be cleared");
    for n in 1..=3 {
        both.press("history-restart");
        assert!(both.asked().is_none());
        both.until(|s| !s.history_is_busy() && s.history.index.is_empty());
        assert!(
            both.word().contains(&format!("history-{n:06}")),
            "{}",
            both.word()
        );
        record(&folder, 240);
        std::fs::write(&file, b"nothing of it").unwrap();
        both.keeper
            .ask(Ask::Look { again: true }, true, Instant::now());
        both.until(|s| s.history.now.as_ref().is_some_and(|n| n.place.is_locked()));
    }
    // The fourth costs the oldest.
    both.press("history-restart");
    let Some(Asked::Restart { oldest, count, .. }) = both.asked() else {
        panic!("it is asked");
    };
    assert_eq!(
        (oldest.len(), &*oldest[0].name, count),
        (1, "history-000001", 3)
    );
    key(both.cx, "enter");
    both.go_on();
    assert!(both.see(|s| s.history.now.as_ref().unwrap().place.is_locked()));
    both.press("history-restart");
    both.agree();
    both.until(|s| {
        !s.history_is_busy()
            && s.history
                .now
                .as_ref()
                .is_some_and(|n| n.place == Place::Ready)
    });
    let originals = both.see(|s| s.history.now.as_ref().unwrap().originals.clone().unwrap());
    let names: Vec<_> = originals.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(
        names,
        ["history-000002", "history-000003", "history-000004"]
    );
    both.press("page-settings");
    both.press("history-originals-clear");
    both.agree();
    both.until(|s| !s.history_is_busy());
    assert_eq!(both.word(), *words::HISTORY_ORIGINALS_CLEARED.text());
}

/// One of the originals could not go before, and is no more than there may be only without the two oldest.
#[gpui::test]
fn each_original_that_goes_is_named(cx: &mut TestAppContext) {
    let stage = Stage::new();
    settings(&stage, &[(HISTORY, 1), (KEEP, 1)]);
    let folder = stage.folder();
    for n in 1..=4 {
        let kept = folder.path().join(KEPT).join(format!("history-{n:06}"));
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join(name(0)), [n; 9]).unwrap();
        if n == 2 {
            // Of somebody else, and so it stays with what it is in.
            std::fs::write(kept.join("notes.txt"), "x").unwrap();
        }
    }
    record(&folder, 60);
    std::fs::write(folder.path().join(FOLDER).join(name(0)), b"nothing").unwrap();
    let mut both = Both::new(stage, Page::History, cx);
    both.until(|s| s.history.now.as_ref().is_some_and(|n| n.place.is_locked()));
    both.press("history-restart");
    let words = both.asked().unwrap().words();
    assert!(
        words[1].contains("最旧的 2 份：history-000001，history-000002（共 "),
        "{words:?}"
    );
    assert_eq!(words[2], "删除最旧的 2 份并重新开始");
    both.agree();
    both.until(|s| !s.history_is_busy());
    let word = both.word();
    assert!(
        word.contains("history-000005") && word.contains("没有全部删除"),
        "{word}"
    );
    let kept = |n: u8| folder.path().join(KEPT).join(format!("history-{n:06}"));
    assert!(!kept(1).exists() && kept(2).exists() && kept(3).exists());
}

#[gpui::test]
fn a_locked_setting_leaves_both_choices_alone(cx: &mut TestAppContext) {
    let stage = Stage::new();
    settings(&stage, &[(HISTORY, 1), (KEEP, 0)]);
    record(&stage.folder(), 722 * 60);
    let file = stage.folder().path().join(crate::settings::store::FILE);
    std::fs::write(file, b"{").unwrap();
    let mut both = Both::new(stage, Page::History, cx);
    both.until(is_seen);
    for name in ["history-over", "history-widen"] {
        both.press(name);
        assert!(both.asked().is_none());
        assert!(!both.see(|s| s.history_is_busy()));
    }
    // All of it may be cleared nevertheless.
    both.press("history-clear");
    assert!(both.asked().is_some());
}

#[gpui::test]
fn it_is_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let mut empty = Both::new(Stage::new(), Page::History, cx);
        empty.until(|s| s.history.is_read);
        assert!(in_english(empty.cx).contains("What Just Slowed Down Your PC?"));
    });
}

#[gpui::test]
fn what_was_recorded_is_told_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let stage = Stage::new();
        settings(&stage, &[(HISTORY, 1), (KEEP, 1)]);
        record(&stage.folder(), 300);
        let mut both = Both::new(stage, Page::History, cx);
        both.until(is_seen);
        let shell = both.shell.clone();
        shell.update(both.cx, |s, cx| s.choose_spot(Spot::Minute(70), cx));
        both.until(|s| matches!(&s.history.busiest, Some((70, Ok(_)))));
        let all = in_english_but(both.cx, &["以太网", "程序"]);
        for says in [
            "average 27%, maximum 100%",
            "boot 1",
            "2 processes not counted",
            "5 hours recorded",
        ] {
            assert!(all.contains(says), "{says}: {all}");
        }
        both.press("history-clear");
        let all = in_english_but(both.cx, &["以太网", "程序"]);
        assert!(all.contains("Clear All (5 hours)"), "{all}");
    });
}
