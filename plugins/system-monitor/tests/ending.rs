//! The acceptance of 05 that needs processes that really end, and somebody who has them ended:
//!
//!   cargo test -p system-monitor --features trial --test ending
//!   cargo test -p system-monitor --features trial --test ending -- --ignored   what is much to do
//!
//! Only processes these tests made themselves are ever ended: [`Ends`] looks at that before anything is done. What is about
//! processes that Windows needs is not tried here, since that can take the whole computer with it: docs/system-monitor-m4.md
//! has where it is.
//!
//! Each test has a program of its own for its groups, so that those that run beside it are of others.
#![cfg(windows)]

mod alone;
mod person;
mod sample;

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use alone::{alone, Wishes};
use person::{pause, until, Person, Place, LONG};
use sample::{again, again_of, of_windows, Made, Sample};
use serde_json::json;
use system_monitor::metrics::details::program;
use system_monitor::metrics::identity::Identity;
use system_monitor::metrics::outside;
use system_monitor::source::Lack;
use system_monitor::stop::act::{act, wait, End, NotDone, Still};
use system_monitor::stop::guard::{Kept, Ours};
use system_monitor::stop::plan::{plan, Listing, NoPlan, Plan, Why};
use system_monitor::stop::watch::Watch;
use system_monitor::stop::Op;
use system_monitor::words::{self, Word};
use windows::Win32::UI::WindowsAndMessaging::*;

const ENTER: u16 = 0x0d;
const ESCAPE: u16 = 0x1b;
const SPACE: u16 = 0x20;
const END: u16 = 0x23;

/// The right to end a process, and all that this program ever asks for.
const TO_END: u32 = 1;
const ALLOWED: u32 = 0x1000 | 0x400 | 0x10 | 0x10_0000 | TO_END;

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// The sample processes, which are this program too.
#[test]
#[ignore = "only for the tests to start"]
fn sample() {
    sample::does();
}

// --- what is ended, and what is not ---

/// Somebody who has processes ended, without a window.
struct Ends<'a> {
    ours: Arc<Ours>,
    wishes: &'a Wishes,
}

/// Each right that was asked for, and the process.
fn rights(lines: Vec<String>) -> Vec<(u32, u32)> {
    let read = |line: &String| {
        let mut all = line.split(' ').skip(1);
        let pid = all.next()?.parse().ok()?;
        Some((pid, u32::from_str_radix(all.next()?, 16).ok()?))
    };
    lines.iter().map(|line| read(line).expect(line)).collect()
}

/// Those that the right to end was asked for.
fn to_end(lines: Vec<String>) -> Vec<u32> {
    let all = rights(lines);
    assert!(all.iter().all(|(_, mask)| mask & !ALLOWED == 0));
    let all = all.iter().filter(|(_, mask)| mask & TO_END != 0);
    all.map(|(pid, _)| *pid).collect()
}

fn pids(plan: &Plan) -> BTreeSet<u32> {
    plan.targets.iter().map(|t| t.id.pid).collect()
}

fn numbers<'a>(of: impl IntoIterator<Item = &'a Made>) -> BTreeSet<u32> {
    of.into_iter().map(Made::id).collect()
}

/// Whether Windows has the numbers that say for certain who started whom. `SM_NO_NUMBERS` has all of these tests take it
/// for one that has none.
fn has_numbers() -> bool {
    let own = |p: &&system_monitor::stop::plan::Listed| p.id.pid == std::process::id();
    let list = Listing::read().unwrap();
    std::env::var_os("SM_NO_NUMBERS").is_none()
        && list.all.iter().find(own).unwrap().id.may_decide()
}

/// Does it when it goes, however the test ends: whoever waits for it is waited for as well.
struct AtLast<F: Fn()>(F);

impl<F: Fn()> Drop for AtLast<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl<'a> Ends<'a> {
    fn new(wishes: &'a Wishes) -> Ends<'a> {
        wishes.wish("rights");
        if std::env::var_os("SM_NO_NUMBERS").is_some() {
            wishes.wish("sequences-unsupported");
        }
        let host = system_monitor::system::host_process().unwrap().id;
        let ours = Arc::new(Ours::new(Some(host)));
        Ends { ours, wishes }
    }

    fn ids(&self, of: &[Made]) -> Vec<Identity> {
        let list = Listing::read().unwrap();
        let find = |made: &Made| {
            let mut all = list.all.iter();
            all.find(|p| p.id.pid == made.id()).unwrap().id
        };
        of.iter().map(find).collect()
    }

    /// The right to end anything is not asked for as long as nobody has said yes.
    fn plan(&self, op: &Op) -> Result<Plan, NoPlan> {
        let before = to_end(self.wishes.said("rights.txt"));
        let plan = plan(op, &HashSet::new(), &self.ours);
        assert_eq!(to_end(self.wishes.said("rights.txt")), before);
        plan
    }

    /// None where Windows cannot say for certain who started whom, and then it is refused for that.
    fn tree(&self, top: Identity) -> Option<Plan> {
        let plan = self.plan(&Op::Tree(top));
        if !has_numbers() {
            assert!(matches!(plan, Err(NoPlan::NoSequence)), "{plan:?}");
            return None;
        }
        Some(plan.unwrap())
    }

    /// Nothing but what `own` has. The right to end is asked for those alone, and once.
    fn act(&self, plan: &Plan, own: &[&[Made]]) -> (Vec<End>, Still) {
        self.act_on(plan, &numbers(own.iter().copied().flatten()))
    }

    fn act_on(&self, plan: &Plan, own: &BTreeSet<u32>) -> (Vec<End>, Still) {
        assert!(pids(plan).is_subset(own), "not the test's own");
        let before = to_end(self.wishes.said("rights.txt")).len();
        let ends = act(plan, &self.ours, || true);
        let asked = to_end(self.wishes.said("rights.txt")).split_off(before);
        let once: BTreeSet<_> = asked.iter().copied().collect();
        // Others of this test may be under way beside it.
        if !self.wishes.0.join("beside").exists() {
            assert!(once.is_subset(&pids(plan)) && once.len() == asked.len());
        }
        ends
    }
}

fn group(line: &str) -> Op {
    let path: Vec<u16> = line.encode_utf16().collect();
    Op::Group(program(&outside::Outside::new(&path, outside::LONG)))
}

/// So many handles there are to each that runs: Windows has some itself.
fn held(of: &[Made]) -> u32 {
    of.iter().map(Made::holders).max().unwrap()
}

/// This program has let go of them within five seconds. Of one that has ended nobody but this test has any left.
fn are_let_go<'a>(of: impl IntoIterator<Item = &'a Made>, running: u32) {
    for made in of {
        until("end of all handles", seconds(5), || {
            let most = if made.runs() { running } else { 1 };
            (made.holders() <= most).then_some(())
        });
    }
}

/// So many of each of these get their numbers again.
fn all_again(line: &str, kinds: &[&BTreeSet<u32>], enough: usize) -> Vec<Made> {
    let end = Instant::now() + seconds(150);
    let mut made = Vec::new();
    for kind in kinds {
        let of: Vec<_> = kind.iter().copied().collect();
        made.extend(again_of(line, &of, enough, end - Instant::now()));
        let count = made.iter().filter(|m| kind.contains(&m.id())).count();
        assert!(count >= enough, "{count} given again");
    }
    made
}

/// More than are needed: some other program gets a number first.
const FIRST: usize = 60;
const TIMES: usize = 20;

/// SM-REQ-505, 520 to 522: the numbers went to others before the person was asked. Twenty times each of one, of a group and
/// of trees.
#[test]
fn numbers_given_again_before_the_question_are_of_others() {
    let name = "numbers_given_again_before_the_question_are_of_others";
    alone(name, "", |wishes| {
        let ends = Ends::new(wishes);
        let many = |line: &str| -> Vec<Made> { (0..FIRST).map(|_| Made::of(line)).collect() };
        let (of_group, of_tree) = (of_windows("waitfor.exe"), of_windows("where.exe"));
        let ones = many(&of_tree);
        let (members, stay) = (many(&of_group), [(); 3].map(|_| Made::of(&of_group)));
        let top = [Made::new()];
        let below = |parent| Made::below(&of_tree, Some(parent)).unwrap();
        let middles: Vec<_> = (0..FIRST).map(|_| below(&top[0])).collect();
        let lowest: Vec<_> = middles.iter().map(below).collect();
        let certain = [below(&top[0]), below(&top[0])];
        let old = ends.ids(&ones);
        let old_middles = ends.ids(&middles);
        let kinds = [&ones, &members, &middles].map(numbers);
        drop((ones, members, middles));
        // Another path than that of the group.
        let second = all_again(&of_tree, &kinds.each_ref(), TIMES);

        for id in old {
            assert!(matches!(ends.plan(&Op::One(id)), Err(NoPlan::Gone)));
        }
        for id in old_middles {
            assert!(matches!(ends.plan(&Op::Tree(id)), Err(NoPlan::Gone)));
        }
        // What the first of that number had started is not the second's.
        let now = ends.ids(&second);
        for id in now.iter().filter(|id| kinds[2].contains(&id.pid)) {
            let plan = ends.plan(&Op::Tree(*id));
            match has_numbers() {
                true => assert!(matches!(plan, Err(NoPlan::Alone))),
                false => assert!(matches!(plan, Err(NoPlan::NoSequence))),
            }
        }
        let of = ends.plan(&group(&of_group)).unwrap();
        assert_eq!(pids(&of), numbers(&stay));
        let done = ends.act(&of, &[&stay]).0;
        assert!(done.iter().all(|e| *e == End::Ended));
        if let Some(of) = ends.tree(ends.ids(&top)[0]) {
            assert_eq!(pids(&of), numbers(top.iter().chain(&certain)));
            let done = ends.act(&of, &[&top, &certain]).0;
            assert!(done.iter().all(|e| *e == End::Ended));
        }
        assert!(second.iter().chain(&lowest).all(Made::runs));
        println!("{} given again", second.len());
    });
}

/// SM-REQ-517, 520 to 522, SM-EDGE-501: the same while the person is asked, with the same path and command line.
#[test]
fn numbers_given_again_during_the_question_are_of_others() {
    let name = "numbers_given_again_during_the_question_are_of_others";
    alone(name, "", |wishes| {
        let ends = Ends::new(wishes);
        let line = of_windows("comp.exe");
        let many = |line: &str| -> Vec<Made> { (0..FIRST).map(|_| Made::of(line)).collect() };
        let ones = many(&of_windows("where.exe"));
        let (members, stay) = (many(&line), [(); 3].map(|_| Made::of(&line)));
        let top = [Made::new()];
        let below = |_| Made::below(&of_windows("where.exe"), Some(&top[0])).unwrap();
        let (children, certain): (Vec<_>, _) = ((0..FIRST).map(below).collect(), [0, 1].map(below));

        let of_ones: Vec<_> = ends.ids(&ones).into_iter().map(Op::One).collect();
        let of_ones: Vec<_> = of_ones.iter().map(|op| ends.plan(op).unwrap()).collect();
        let of_group = ends.plan(&group(&line)).unwrap();
        assert_eq!(pids(&of_group), numbers(members.iter().chain(&stay)));
        let of_tree = ends.tree(ends.ids(&top)[0]);
        assert!(of_tree.iter().all(|of| of.targets.len() == 1 + FIRST + 2));

        let kinds = [&ones, &members, &children].map(numbers);
        let gone = kinds.iter().flatten().copied().collect::<BTreeSet<_>>();
        let seen = Watch::new(Arc::new(of_group.clone()), |_| ());
        drop((ones, members, children));
        let mut second = all_again(&of_windows("where.exe"), &[&kinds[0], &kinds[2]], TIMES);
        second.extend(all_again(&line, &[&kinds[1]], TIMES));

        // Whoever has a number of the test's own by now is the test's own, or is left alone all the same.
        let own: Vec<&Made> = match of_tree {
            Some(_) => stay.iter().chain(&top).chain(&certain).collect(),
            None => stay.iter().collect(),
        };
        for of in &of_ones {
            assert_eq!(act(of, &ends.ours, || true).0, [End::Before]);
        }
        for of in std::iter::once(&of_group).chain(&of_tree) {
            let (done, still) = act(of, &ends.ours, || true);
            assert!(still.is_empty());
            for (target, end) in of.targets.iter().zip(done) {
                let is_gone = gone.contains(&target.id.pid);
                assert_eq!(end, if is_gone { End::Before } else { End::Ended });
            }
        }
        assert!(second.iter().all(Made::runs));
        assert!(!own.iter().any(|made| made.runs()));
        // The right was asked for those alone that were still the same.
        let asked = to_end(wishes.said("rights.txt"));
        let asked: BTreeSet<_> = asked.into_iter().collect();
        assert_eq!(asked, numbers(own));
        // New ones of the group are counted, and no more than that.
        let new = second.iter().filter(|m| kinds[1].contains(&m.id())).count();
        assert!(seen.finish() >= new);
        println!("{} given again", second.len());
    });
}

/// SM-REQ-522, SM-EDGE-502: between the last look and the end they end by themselves, and nobody gets their numbers.
#[test]
fn numbers_are_not_given_again_once_they_are_looked_at() {
    let name = "numbers_are_not_given_again_once_they_are_looked_at";
    alone(name, "", |wishes| {
        let ends = Ends::new(wishes);
        let line = of_windows("fc.exe");
        let mut ones: Vec<_> = (0..TIMES).map(|_| Made::new()).collect();
        let mut members: Vec<_> = (0..TIMES + 3).map(|_| Made::of(&line)).collect();
        let mut tree = vec![Made::new()];
        for _ in 0..TIMES + 2 {
            let made = Made::below(&of_windows("where.exe"), Some(&tree[0]));
            tree.push(made.unwrap());
        }
        let mut plans: Vec<_> = ends.ids(&ones).into_iter().map(Op::One).collect();
        plans.push(group(&line));
        let mut plans: Vec<_> = plans.iter().map(|op| ends.plan(op).unwrap()).collect();
        let of_tree = ends.tree(ends.ids(&tree[..1])[0]);
        let kinds = if of_tree.is_some() { 3 } else { 2 };
        plans.extend(of_tree);
        let count: usize = plans.iter().map(|p| p.targets.len()).sum();
        assert_eq!(count, TIMES * kinds + (kinds - 1) * 3);

        wishes.wish("end-waits");
        wishes.wish("beside");
        let own = numbers(ones.iter().chain(&members).chain(&tree));
        let act = |of: &Plan| ends.act_on(of, &own).0;
        let mut gone = Vec::new();
        std::thread::scope(|scope| {
            let goes_on = AtLast(|| wishes.unwish("end-waits"));
            let act = &act;
            let done: Vec<_> = plans
                .iter()
                .map(|of| scope.spawn(move || act(of)))
                .collect();
            until("the right to end all of them", seconds(10), || {
                (to_end(wishes.said("rights.txt")).len() == count).then_some(())
            });
            // They end, and this test lets go of them: what is to be ended alone keeps their numbers from others.
            let mut ended: Vec<_> = ones.drain(..).chain(members.drain(3..)).collect();
            if kinds == 3 {
                ended.extend(tree.drain(3..));
            }
            gone.extend(ended.iter().map(Made::id));
            assert_eq!(gone.len(), TIMES * kinds);
            ended.into_iter().for_each(Made::end);
            assert!(again(&gone, 1, seconds(10)).is_empty());
            drop(goes_on);
            for (of, done) in plans.iter().zip(done) {
                for (target, end) in of.targets.iter().zip(done.join().unwrap()) {
                    let is_gone = gone.contains(&target.id.pid);
                    assert_eq!(end, if is_gone { End::Before } else { End::Ended });
                }
            }
        });
        // Once it has let go of them, the same finds them soon.
        assert!(!again(&gone, 1, seconds(60)).is_empty());
        if kinds == 3 {
            are_let_go(&tree, 1);
        }
        are_let_go(&members, 1);
    });
}

/// Numbers that are the same each time, and look as if they were not.
struct Dice(u64);

impl Dice {
    fn below(&mut self, most: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % most
    }
}

/// SM-REQ-502, 503, 528: twenty trees and twenty groups of fifty, among others that look the same, with some of those in the
/// middle gone, and with new ones coming all the time.
#[test]
fn those_in_the_list_are_ended_and_no_others() {
    alone("those_in_the_list_are_ended_and_no_others", "", |wishes| {
        let ends = Ends::new(wishes);
        let elsewhere = wishes.0.join("choice.exe");
        std::fs::copy(of_windows("choice.exe"), &elsewhere).unwrap();
        let elsewhere = elsewhere.to_str().unwrap();
        let line = of_windows("choice.exe");
        for round in 0..TIMES as u64 * 2 {
            let mut dice = Dice(round);
            let mut all = vec![Made::of(&line)];
            let mut parents = vec![0];
            for n in 1..50 {
                let parent = dice.below(n);
                all.push(Made::below(&line, Some(&all[parent])).unwrap());
                parents.push(parent);
            }
            let middles: BTreeSet<_> = (0..3).map(|_| 1 + dice.below(49)).collect();
            middles.iter().for_each(|n| all[*n].stops());
            // Below the first with nobody between who has ended.
            let mut is_below = [true; 50];
            for n in 1..50 {
                is_below[n] = is_below[parents[n]] && !middles.contains(&n);
            }
            // The same name in another place; the same place, started by nobody of the tree.
            let mut others: Vec<_> = (0..5).map(|_| Made::of(elsewhere)).collect();
            let op = match round % 2 {
                0 => {
                    let top = ends.ids(&all[..1])[0];
                    if !has_numbers() {
                        assert!(ends.tree(top).is_none());
                        all.into_iter().chain(others).for_each(Made::end);
                        continue;
                    }
                    Op::Tree(top)
                }
                _ => group(&line),
            };
            let expected: BTreeSet<_> = match op {
                Op::Tree(_) => {
                    others.push(Made::of(&line));
                    (0..50).filter(|n| is_below[*n]).collect()
                }
                _ => (0..50).filter(|n| !middles.contains(n)).collect(),
            };
            let of = ends.plan(&op).unwrap();
            assert_eq!(pids(&of), numbers(expected.iter().map(|n| &all[*n])));
            let apart = (0..50).filter(|n| !expected.contains(n) && !middles.contains(n));
            let apart: Vec<_> = apart.collect();

            let watch = Watch::new(Arc::new(of.clone()), |_| ());
            let is_done = AtomicBool::new(false);
            let new = std::thread::scope(|scope| {
                let (all, is_done, first) = (&all, &is_done, all[0].id());
                let stops = AtLast(|| is_done.store(true, Ordering::SeqCst));
                let new = scope.spawn(move || {
                    let mut new = Vec::new();
                    while !is_done.load(Ordering::SeqCst) && new.len() < 2000 {
                        let parent = dice.below(50);
                        let made = Made::below(&of_windows("choice.exe"), Some(&all[parent]));
                        new.extend(made.map(|made| (parent, made)));
                        pause(2);
                    }
                    new
                });
                pause(30);
                let (done, still) = ends.act(&of, &[all]);
                drop(stops);
                assert!(still.is_empty() && pids(&of).contains(&first));
                assert!(done.iter().all(|e| *e == End::Ended), "{done:?}");
                new.join().unwrap()
            });
            let ended = (0..50).filter(|n| !all[*n].runs() && !middles.contains(n));
            assert_eq!(ended.collect::<BTreeSet<_>>(), expected);
            assert!(apart.iter().all(|n| all[*n].runs()));
            assert!(others
                .iter()
                .chain(new.iter().map(|(_, m)| m))
                .all(Made::runs));
            // They are counted, whether the one that started them is there still or not.
            let is_tree = matches!(op, Op::Tree(_));
            let related = new.iter().filter(|(n, _)| !is_tree || expected.contains(n));
            assert_eq!(watch.finish(), related.count());
            assert!(!new.is_empty());
            let new = new.into_iter().map(|(_, made)| made);
            are_let_go(expected.iter().map(|n| &all[*n]), 1);
            all.into_iter().chain(others).chain(new).for_each(Made::end);
        }
    });
}

/// SM-REQ-508: one of ten that is protected, or of which that is not known, and nobody is asked.
#[test]
fn one_that_is_protected_protects_the_group_and_the_tree() {
    let name = "one_that_is_protected_protects_the_group_and_the_tree";
    alone(name, "", |wishes| {
        let ends = Ends::new(wishes);
        let line = of_windows("subst.exe");
        let mut all = vec![Made::of(&line)];
        for _ in 0..9 {
            all.push(Made::below(&line, all.last()).unwrap());
        }
        let top = ends.ids(&all[..1])[0];
        for wish in ["guard-critical", "guard-unknown"] {
            wishes.wish_with(wish, &all[6].id().to_string());
            for op in [group(&line), Op::Tree(top), Op::One(ends.ids(&all)[6])] {
                let why = match ends.plan(&op) {
                    Err(NoPlan::Refused(why)) => why,
                    Err(NoPlan::NoSequence) if matches!(op, Op::Tree(_)) && !has_numbers() => {
                        continue
                    }
                    other => panic!("{op:?}: {other:?}"),
                };
                assert_eq!(why.len(), 1);
                assert_eq!(why[0].id.pid, all[6].id());
                match wish {
                    "guard-critical" => assert_eq!(why[0].why, Why::Kept(Kept::Critical)),
                    _ => assert!(matches!(why[0].why, Why::Unsure(_))),
                }
            }
            // What is above it and not below may be ended without it.
            assert_eq!(ends.plan(&Op::One(top)).unwrap().below, 9);
            wishes.unwish(wish);
        }
        assert!(all.iter().all(Made::runs));
    });
}

/// SM-REQ-520, 521: whatever speaks against one of five, none of them is ended.
#[test]
fn one_that_cannot_be_ended_leaves_all_of_them() {
    let name = "one_that_cannot_be_ended_leaves_all_of_them";
    alone(name, "", |wishes| {
        let ends = Ends::new(wishes);
        let line = of_windows("replace.exe");
        let all: Vec<_> = (0..5).map(|_| Made::of(&line)).collect();
        let running = held(&all);
        let of = ends.plan(&group(&line)).unwrap();
        let bad = of.targets[2].id.pid;
        let kept = |why| End::NotDone(NotDone::Kept(why));
        let fails = |wish: &str, is: &dyn Fn(End) -> bool| {
            if !wish.is_empty() {
                wishes.wish_with(wish, &bad.to_string());
            }
            let began = Instant::now();
            let (done, still) = ends.act(&of, &[&all]);
            assert!(began.elapsed() < seconds(10), "{:?}", began.elapsed());
            println!("{wish}: {:?} in {:?}", done[2], began.elapsed());
            assert!(is(done[2]) && still.is_empty(), "{wish}: {done:?}");
            for n in [0, 1, 3, 4] {
                assert_eq!(done[n], End::NotDone(NotDone::Others), "{wish}");
            }
            if !wish.is_empty() {
                wishes.unwish(wish);
                // Before it is known of all of them, no right to end is asked for.
                assert!(to_end(wishes.said("rights.txt")).is_empty());
            }
            assert!(all.iter().all(Made::runs));
            are_let_go(&all, running);
        };
        let unknown = |end| matches!(end, End::NotDone(NotDone::Unknown(_)));
        fails("checks-hang", &unknown);
        fails("checks-undated", &unknown);
        fails("guard-critical", &|end| end == kept(Kept::Critical));
        fails("guard-unknown", &|end| {
            matches!(end, End::NotDone(NotDone::Unsure(_)))
        });
        let locked = all.iter().find(|made| made.id() == bad).unwrap();
        locked.may_only_be_seen();
        fails("", &|end| matches!(end, End::Refused(Lack::Administrator)));
        // The same plan as nothing speaks against it any more, but for that one.
        let rest: Vec<_> = all.iter().filter(|m| m.id() != bad).collect();
        assert!(rest.iter().all(|m| m.runs()));
    });
}

/// SM-REQ-523 to 526: what is said of each is what became of it.
#[test]
fn what_is_said_of_each_is_what_became_of_it() {
    let name = "what_is_said_of_each_is_what_became_of_it";
    alone(name, "", |wishes| {
        let ends = Ends::new(wishes);
        let line = of_windows("doskey.exe");
        let five = || -> Vec<_> { (0..5).map(|_| Made::of(&line)).collect() };
        let run = |wish: &str, all: &[Made]| {
            let running = held(all);
            let of = ends.plan(&group(&line)).unwrap();
            assert_eq!(of.targets.len(), all.len());
            wishes.wish_with(wish, &of.targets[2].id.pid.to_string());
            let began = Instant::now();
            let done = ends.act(&of, &[all]);
            wishes.unwish(wish);
            let made = |n: usize| {
                let mut all = all.iter();
                all.find(|m| m.id() == of.targets[n].id.pid).unwrap()
            };
            let runs: Vec<_> = (0..5).map(|n| made(n).runs()).collect();
            let took = began.elapsed();
            println!("{wish}: {:?} in {took:?}", done.0);
            if done.1.is_empty() {
                are_let_go(all, running);
            }
            (of.targets[2].id, done, runs, took)
        };

        // Windows would stop with the third as it is come to: the first two have ended by then.
        let all = five();
        let (_, (done, _), runs, _) = run("last-critical", &all);
        let others = End::NotDone(NotDone::Others);
        let kept = End::NotDone(NotDone::Kept(Kept::Critical));
        assert_eq!(done, [End::Ended, End::Ended, kept, others, others]);
        assert_eq!(runs, [false, false, true, true, true]);
        all.into_iter().for_each(Made::end);

        // Windows refuses it: once is all it is asked.
        let all = five();
        let (id, (done, _), runs, _) = run("end-fails", &all);
        assert!(matches!(done[2], End::Refused(_)), "{done:?}");
        assert_eq!(done.iter().filter(|e| **e == End::Ended).count(), 4);
        assert_eq!(runs, [false, false, true, false, false]);
        let asked = to_end(wishes.said("rights.txt"));
        assert_eq!(asked.iter().filter(|pid| **pid == id.pid).count(), 1);
        all.into_iter().for_each(Made::end);

        // It says that it refuses, and the process ends.
        let all = five();
        let (_, (done, _), runs, _) = run("end-late", &all);
        assert!(done.iter().all(|e| e.has_ended()), "{done:?}");
        assert!(!runs.iter().any(|r| *r));
        all.into_iter().for_each(Made::end);

        // It takes its time.
        let all = five();
        let (id, (done, still), runs, took) = run("end-ignored", &all);
        assert_eq!(done[2], End::NotYet);
        assert_eq!(runs, [false, false, true, false, false]);
        assert!(took >= seconds(5) && took < seconds(6), "{took:?}");
        let last = all.iter().find(|m| m.id() == id.pid).unwrap();
        assert_eq!(still.len(), 1);
        std::thread::scope(|scope| {
            let stopped = scope.spawn(move || {
                let of = std::sync::Mutex::new(Vec::new());
                wait(still, |id| of.lock().unwrap().push(id));
                of.into_inner().unwrap()
            });
            pause(1000);
            assert!(!stopped.is_finished());
            last.stops();
            assert_eq!(stopped.join().unwrap(), [id]);
        });
        are_let_go(&all, 1);
    });
}

/// SM-REQ-529: ended all of them, and the question comes up in time.
#[test]
#[ignore = "makes 2,000 processes"]
fn two_thousand_are_ended_in_one_go() {
    alone("two_thousand_are_ended_in_one_go", "", |wishes| {
        let ends = Ends::new(wishes);
        let line = of_windows("print.exe");
        let all: Vec<_> = (0..2000).map(|_| Made::of(&line)).collect();
        let began = Instant::now();
        let of = ends.plan(&group(&line)).unwrap();
        println!("known in {:?}", began.elapsed());
        assert!(began.elapsed() < seconds(2));
        assert_eq!(of.targets.len(), 2000);
        let began = Instant::now();
        let (done, _) = ends.act(&of, &[&all]);
        println!("ended in {:?}", began.elapsed());
        assert!(done.iter().all(|e| *e == End::Ended));
        are_let_go(&all, 1);
    });
}

// --- the person at the window ---

fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_system-monitor-plugin"))
}

fn t(word: Word) -> String {
    word.text().to_string()
}

/// How a row says its number.
fn number(pid: u32) -> String {
    format!("{} {pid}", t(words::OF_PID))
}

/// The page of processes, the newest first.
fn open(place: &Place, view: &str) -> Person {
    let items =
        json!({"processes_view": view, "processes_sort": "created", "processes_order": "falling"});
    let all = json!({"format": 1, "saved": 1, "items": items});
    place.put("settings.json", all.to_string().as_bytes());
    place.wish("rights");
    if std::env::var_os("SM_NO_NUMBERS").is_some() {
        place.wish("sequences-unsupported");
    }
    let person = place.open(exe());
    person.stays_back();
    person.presses(&t(words::PROCESSES));
    until("the list", LONG, || {
        (!person.rows().is_empty()).then_some(())
    });
    person
}

fn confirm(count: usize) -> String {
    words::END_CONFIRM.with(&[&count.to_string()]).to_string()
}

/// What is said of a program of that name that has ended.
fn ended(name: &str, pid: u32) -> String {
    let of = format!("\u{2068}{name}\u{2069}（{pid}）");
    words::END_IS.with(&[&of, &t(words::END_ENDED)]).to_string()
}

fn is_asked(person: &Person) -> bool {
    person.finds(&words::END_WHAT.text())
}

/// Looks for its number, so that it is on the page whatever else there is, and chooses it.
fn chooses(person: &Person, pid: u32) {
    person.goes_to(&t(words::SEARCH));
    // What was there goes.
    person.key(ESCAPE);
    person.types(&pid.to_string());
    chooses_row(person, &number(pid));
}

/// Until it is drawn as chosen, the buttons are still those for the one before.
fn chooses_row(person: &Person, words: &str) {
    until("its row", LONG, || person.row(words));
    person.presses_row(words);
    until("its row chosen", LONG, || {
        (person.row(words)?.chosen == Some(true)).then_some(())
    });
}

/// Chooses it and what is to be done, and waits for the question.
fn asks(person: &Person, pid: u32, what: Word) {
    chooses(person, pid);
    person.presses(&t(what));
    person.waits_for(&words::END_WHAT.text(), LONG);
}

/// Whether that can be done to a tree here. If not, the window says why and its button does nothing.
fn can_end_trees(person: &Person, pid: u32) -> bool {
    if has_numbers() {
        return true;
    }
    chooses(person, pid);
    person.waits_for(&words::END_NO_NUMBERS.text(), LONG);
    person.tries_to_press(&t(words::END_TREE));
    pause(500);
    assert!(!is_asked(person));
    false
}

/// Yes, as soon as that counts: whenever another window comes before this one, the wait begins anew.
fn says_yes(person: &Person, count: usize) {
    until("answer that counts", LONG, || {
        person.tries_to_press(&confirm(count));
        pause(150);
        (!is_asked(person)).then_some(())
    });
}

/// SM-REQ-501, 504, 505, 512, 514 to 516, 519, 525.
#[test]
fn a_person_ends_one_and_each_time_is_asked() {
    let place = Place::new("ends-one");
    let line = of_windows("where.exe");
    let top = Made::of(&line);
    let below = [0, 1].map(|_| Made::below(&line, Some(&top)).unwrap());
    let other = Made::of(&line);
    let person = open(&place, "list");
    let asked = || to_end(place.said("rights.txt"));

    asks(&person, top.id(), words::END_PROCESS);
    for part in [
        "where.exe",
        &top.id().to_string(),
        &t(words::END_CREATED),
        &t(words::END_PATH),
        &line,
        &words::END_BELOW_ONE.with(&["2"]),
        &confirm(1),
    ] {
        assert!(person.finds(part), "{part}: {:#?}", person.things());
    }
    // The first the keyboard is at is the one that does nothing.
    for key in [ENTER, SPACE, ESCAPE] {
        if !is_asked(&person) {
            asks(&person, top.id(), words::END_PROCESS);
        }
        // As long as the wait is, so that it would count if it was a yes.
        pause(600);
        person.key(key);
        until("the question to go", LONG, || {
            (!is_asked(&person)).then_some(())
        });
    }
    // Down since before the question, and for five seconds more.
    chooses(&person, top.id());
    let held = |first: bool| {
        let was = if first { 1 } else { 1 | 1 << 30 };
        person.post(WM_KEYDOWN, ENTER.into(), was);
    };
    person.presses(&t(words::END_PROCESS));
    held(true);
    let end = Instant::now() + seconds(5);
    while Instant::now() < end {
        held(false);
        pause(33);
    }
    assert!(is_asked(&person));
    person.post(WM_KEYUP, ENTER.into(), 0xc000_0001_u32 as i32 as isize);
    pause(200);
    assert!(is_asked(&person));
    // In the list, and beside it.
    person.goes_to(&t(words::END_LIST));
    person.key(ENTER);
    person.key(SPACE);
    person.post(WM_LBUTTONDOWN, 1, 0x0003_0003);
    person.post(WM_LBUTTONUP, 0, 0x0003_0003);
    pause(300);
    assert!(is_asked(&person) && top.runs());
    // Not one of these was a yes.
    assert!(asked().is_empty());

    pause(1000);
    person.goes_to(&confirm(1));
    person.key(ENTER);
    person.waits_to_hear(&ended("where.exe", top.id()), LONG);
    assert!(!top.runs() && below.iter().chain([&other]).all(Made::runs));
    assert_eq!(asked(), [top.id()]);
    are_let_go([&top], 1);

    let second = Made::of(&line);
    asks(&person, second.id(), words::END_PROCESS);
    pause(1000);
    person.goes_to(&confirm(1));
    person.key(SPACE);
    person.waits_for(&ended("where.exe", second.id()), LONG);
    assert!(!second.runs() && below.iter().chain([&other]).all(Made::runs));

    // What is shown is old: it has ended, and there is nothing to ask.
    chooses(&person, other.id());
    person.presses(&t(words::PAUSE));
    other.end();
    person.presses(&t(words::END_PROCESS));
    person.waits_for(&words::NOT_ENDED_GONE.text(), LONG);
    assert!(!is_asked(&person));
    person.quits();
}

/// SM-REQ-504: twenty times the same program, and each time there is the question.
#[test]
fn a_person_is_asked_each_of_twenty_times() {
    let place = Place::new("ends-twenty");
    let folder = format!("smtwenty{}", std::process::id());
    let of = std::env::temp_dir().join(&folder);
    std::fs::create_dir_all(&of).unwrap();
    let line = of.join("where.exe");
    std::fs::copy(of_windows("where.exe"), &line).unwrap();
    let line = line.to_str().unwrap();
    let person = open(&place, "list");
    person.goes_to(&t(words::SEARCH));
    person.types(&folder);
    let mut all: Vec<_> = (0..20).map(|_| Made::of(line)).collect();
    // The newest are on top.
    while let Some(made) = all.pop() {
        let own = number(made.id());
        chooses_row(&person, &own);
        person.presses(&t(words::END_PROCESS));
        person.waits_for(&words::END_WHAT.text(), LONG);
        assert!(made.runs());
        says_yes(&person, 1);
        person.waits_for(&ended("where.exe", made.id()), LONG);
        assert!(!made.runs() && all.iter().all(Made::runs));
    }
    person.quits();
    until("end of the folder", LONG, || {
        std::fs::remove_dir_all(&of).ok()
    });
}

/// SM-REQ-507 to 509, C7: this test is the FinalTools of that window.
#[test]
fn the_window_and_its_host_are_not_ended() {
    let place = Place::new("ends-none");
    let person = open(&place, "list");
    let host = std::process::id();
    for (pid, why) in [(host, words::KEPT_HOST), (person.pid, words::KEPT_OWN)] {
        for what in [words::END_PROCESS, words::END_TREE] {
            // There is nothing below the window.
            let is_tree = what.text() == words::END_TREE.text();
            if is_tree && (pid != host || !can_end_trees(&person, pid)) {
                continue;
            }
            chooses(&person, pid);
            person.presses(&t(what));
            if what.text() == words::END_TREE.text() {
                // Both of them are in it, and each has its reason.
                person.waits_for(&words::NOT_ENDED_MANY.with(&["2"]), LONG);
                person.presses(&t(words::END_EACH));
                person.waits_for(&words::KEPT_OWN.text(), LONG);
            }
            person.waits_for(&why.text(), LONG);
            assert!(!is_asked(&person));
            person.key(ESCAPE);
            person.presses(&t(words::DISMISS));
            // What was read out last stays where screen readers find it; the notice does not.
            person.waits_without(&t(words::DISMISS), LONG);
        }
    }
    let all = rights(place.said("rights.txt"));
    assert!(!all.is_empty() && all.iter().all(|(_, mask)| mask & TO_END == 0));
    assert!(person.is_there());
    person.quits();
}

/// SM-REQ-524 to 528: Windows refuses one, another takes its time, and new ones come while the person is asked.
#[test]
fn what_did_not_end_is_told_and_nobody_else_is_asked() {
    let place = Place::new("ends-late");
    let line = of_windows("where.exe");
    let locked = Made::of(&line);
    locked.may_only_be_seen();
    let slow = Made::of(&line);
    let below = Made::below(&line, Some(&slow)).unwrap();
    let person = open(&place, "list");

    asks(&person, locked.id(), words::END_PROCESS);
    says_yes(&person, 1);
    person.waits_for(&words::END_REFUSED.text(), LONG);
    person.waits_for(&words::MAY_BE_REFUSED.text(), LONG);
    pause(1500);
    assert!(locked.runs());
    // Once, and nobody else was started for it.
    assert_eq!(to_end(place.said("rights.txt")), [locked.id()]);
    let mine = |p: &(u32, u32)| p.1 == person.pid;
    let started: Vec<_> = parents().into_iter().filter(mine).collect();
    assert!(started.is_empty(), "{started:?}");
    person.presses(&t(words::TO_ABOUT));
    person.waits_for(&words::INFO_COPY.text(), LONG);
    person.presses(&t(words::PROCESSES));

    if !can_end_trees(&person, slow.id()) {
        return person.quits();
    }
    place.wish_with("end-ignored", &slow.id().to_string());
    asks(&person, slow.id(), words::END_TREE);
    let new = [0, 1].map(|_| Made::below(&line, Some(&slow)).unwrap());
    says_yes(&person, 2);
    person.waits_for(&words::END_NOT_YET.text(), LONG);
    assert!(person.finds(&words::END_NEW.with(&["2"])));
    let counted = words::END_COUNT.with(&[&t(words::END_ENDED), "1"]);
    assert!(person.finds(&counted) && !below.runs());
    // It is told to have ended when it has.
    slow.stops();
    person.waits_for(&words::END_COUNT.with(&[&t(words::END_ENDED), "2"]), LONG);
    person.waits_without(&words::END_NOT_YET.text(), LONG);
    assert!(new.iter().all(Made::runs));
    are_let_go([&slow, &below], 1);
    person.quits();
}

/// Each process and the one that started it.
fn parents() -> Vec<(u32, u32)> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut one = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut all = Vec::new();
    // SAFETY: the structure is of the length said; the handle is closed by `Owned`.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let list = windows::core::Owned::new(list);
        let mut next = Process32FirstW(*list, &mut one);
        while next.is_ok() {
            all.push((one.th32ProcessID, one.th32ParentProcessID));
            next = Process32NextW(*list, &mut one);
        }
    }
    all
}

/// SM-EDGE-506: with the question up nothing is done, and halfway through a hundred no other is begun with, then or later.
#[test]
fn a_window_that_closes_ends_no_more() {
    let place = Place::new("ends-closing");
    let line = of_windows("waitfor.exe");
    let top = Made::of(&line);
    let mut all: Vec<_> = (0..99)
        .map(|_| Made::below(&line, Some(&top)).unwrap())
        .collect();
    all.insert(0, top);
    let top = all[0].id();
    let person = open(&place, "tree");
    if !can_end_trees(&person, top) {
        return person.quits();
    }
    asks(&person, top, words::END_TREE);
    person.closes();
    assert!(all.iter().all(Made::runs));
    assert!(to_end(place.said("rights.txt")).is_empty());

    place.wish("end-slow");
    let person = open(&place, "tree");
    asks(&person, top, words::END_TREE);
    says_yes(&person, 100);
    until("some of them", LONG, || {
        (all.iter().filter(|m| !m.runs()).count() > 10).then_some(())
    });
    person.closes();
    let left = || all.iter().filter(|m| m.runs()).count();
    let count = left();
    println!("{count} left");
    assert!(count > 20 && count < 95, "{count}");
    let person = open(&place, "list");
    pause(2000);
    assert_eq!(left(), count);
    assert!(!is_asked(&person) && !person.finds(&words::END_NOT_DONE.text()));
    person.quits();
}

/// SM-REQ-530, SM-EDGE-508: nothing of what it was doing is shown, and not that it was ended is kept.
#[test]
fn nothing_of_what_was_ended_is_shown_or_kept() {
    const COMMAND: &str = "7f3a9c51commandline";
    const TITLE: &str = "7f3a9c51windowtitle";
    let place = Place::new("ends-quietly");
    let folder = std::env::temp_dir().join(format!("sm-cancel-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    // As the button is called that does nothing.
    let of = folder.join("取消");
    std::fs::copy(std::env::current_exe().unwrap(), &of).unwrap();
    let windows = format!("windows={TITLE}");
    let mut sample = Sample::with(&of, &windows, &[COMMAND]);
    let person = open(&place, "list");
    let is_quiet = |person: &Person| {
        for thing in person.things() {
            for text in [&thing.name, &thing.about, &thing.value] {
                assert!(!text.contains(COMMAND) && !text.contains(TITLE), "{text}");
            }
        }
    };
    asks(&person, sample.id(), words::END_PROCESS);
    is_quiet(&person);
    assert!(person.finds(&format!("取消（{}）", sample.id())));
    says_yes(&person, 1);
    person.waits_for(&words::END_ENDED.text(), LONG);
    is_quiet(&person);
    assert!(sample.child.try_wait().unwrap().is_some());
    let id = sample.id().to_string();
    person.closes();

    let mut left = vec![place.data("")];
    let mut count = 0;
    while let Some(at) = left.pop() {
        for file in std::fs::read_dir(at).unwrap() {
            let file: PathBuf = file.unwrap().path();
            if file.is_dir() {
                left.push(file);
                continue;
            }
            count += 1;
            let kept = std::fs::read(&file).unwrap();
            for word in [COMMAND, TITLE, "取消", &id] {
                let wide: Vec<u8> = word.encode_utf16().flat_map(u16::to_le_bytes).collect();
                for bytes in [word.as_bytes(), &wide] {
                    let is_in = kept.windows(bytes.len()).any(|w| w == bytes);
                    // The number may be a part of any other, as of a time.
                    assert!(!is_in || word == id, "{word}: {file:?}");
                }
            }
        }
    }
    assert!(count > 0);
    until("end of the folder", LONG, || {
        std::fs::remove_dir_all(&folder).ok()
    });
}

/// SM-REQ-529, SM-EDGE-505.
#[test]
#[ignore = "makes 2,000 processes"]
fn a_person_ends_two_thousand_and_goes_on() {
    let place = Place::new("ends-many");
    let line = of_windows("expand.exe");
    let all: Vec<_> = (0..2000).map(|_| Made::of(&line)).collect();
    let person = open(&place, "groups");
    let members = words::BESIDE.with(&[&words::MEMBERS.with(&["2000"])]);
    person.goes_to(&t(words::SEARCH));
    person.types("expand");
    chooses_row(&person, &members);
    let began = Instant::now();
    person.presses(&t(words::END_GROUP));
    person.waits_for(&words::END_WHAT.text(), LONG);
    println!("asked in {:?}", began.elapsed());
    assert!(began.elapsed() < seconds(2), "{:?}", began.elapsed());
    person.goes_to(&t(words::END_LIST));
    person.key(END);
    until("the last of them", seconds(2), || {
        let last = person.things().into_iter();
        let mut last = last.filter(|x| x.place.0 == x.place.1 && x.place.1 >= 2000);
        last.next()
    });
    says_yes(&person, 2000);
    let began = Instant::now();
    let mut worst = Duration::ZERO;
    let mut n = 0;
    let done = words::END_COUNT.with(&[&t(words::END_ENDED), "2000"]);
    while all.iter().any(Made::runs) || n < 6 {
        let at = Instant::now();
        let page = [words::ABOUT, words::PROCESSES][n % 2];
        person.tries_to_press(&t(page));
        // SAFETY: a call by value, which waits for nobody.
        unsafe {
            let how = SWP_ASYNCWINDOWPOS | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            let to = 100 + (n as i32 % 5) * 20;
            SetWindowPos(person.window, None, to, to, 0, 0, how).unwrap();
        }
        assert!(person.reacts_within(500));
        worst = worst.max(at.elapsed());
        n += 1;
        assert!(began.elapsed() < seconds(60));
    }
    person.waits_to_hear(&done, LONG);
    println!(
        "done in {:?}, {n} times something else, the longest {worst:?}",
        began.elapsed()
    );
    are_let_go(&all, 1);
    person.quits();
}
