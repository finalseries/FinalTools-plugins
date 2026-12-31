//! With processes that these tests start themselves, and no others.

use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::act::{act, End, NotDone};
use super::plan::{plan, NoPlan, Why};
use super::*;
use crate::metrics::details::{program, Letters};
use crate::metrics::identity::Sequence;
use crate::metrics::sys::process::{Process, Rights};
use crate::stop::guard::Kept;

/// Ended with the test, however that goes.
struct Own(Child);

impl Drop for Own {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn waits() -> Own {
    does("pause")
}

fn does(what: &str) -> Own {
    let child = Command::new("cmd")
        .args(["/c", what])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn();
    Own(child.unwrap())
}

fn id(pid: u32) -> Identity {
    let list = plan::Listing::read().unwrap();
    list.all.iter().find(|p| p.id.pid == pid).unwrap().id
}

fn runs(of: &mut Own) -> bool {
    of.0.try_wait().unwrap().is_none()
}

fn ours() -> Arc<Ours> {
    Arc::new(Ours::new(
        crate::system::host_process().map(|p| p.id),
        None,
        None,
    ))
}

fn planned(op: Op) -> Result<Plan, NoPlan> {
    plan(&op, &HashSet::new(), &ours())
}

#[test]
fn only_the_one_that_was_chosen_is_ended() {
    let (mut one, mut other) = (waits(), waits());
    let plan = planned(Op::One(id(one.0.id()))).unwrap();
    assert_eq!(plan.targets.len(), 1);
    assert!(plan.targets[0].path.as_ref().value().is_some());
    let (ends, still) = act(&plan, &ours(), || true);
    assert_eq!(ends, [End::Ended]);
    assert!(still.is_empty() && !runs(&mut one) && runs(&mut other));
    // The same plan once more does nothing to anybody.
    assert_eq!(act(&plan, &ours(), || true).0, [End::Before]);
    let again = planned(Op::One(plan.targets[0].id));
    assert!(matches!(again, Err(NoPlan::Gone)));
}

#[test]
fn one_with_another_beginning_or_number_is_left_alone() {
    let mut one = waits();
    let real = id(one.0.id());
    let mut plan = planned(Op::One(real)).unwrap();
    let others = [
        Identity {
            created: real.created.map(|c| c - 1),
            ..real
        },
        match real.sequence {
            Sequence::Known(n) => Identity {
                sequence: Sequence::Known(n - 1),
                ..real
            },
            _ => return,
        },
    ];
    for other in others {
        assert!(matches!(planned(Op::One(other)), Err(NoPlan::Gone)));
        plan.targets[0].id = other;
        assert_eq!(act(&plan, &ours(), || true).0, [End::Before]);
        assert!(runs(&mut one));
    }
}

#[test]
fn if_one_of_them_cannot_be_told_none_is_ended() {
    let mut all = [waits(), waits(), waits()];
    let mut plan = planned(Op::One(id(all[0].0.id()))).unwrap();
    for other in &all[1..] {
        let mut target = plan.targets[0].clone();
        target.id = id(other.0.id());
        plan.targets.push(target);
    }
    plan.targets[1].id.created = None;
    let (ends, _) = act(&plan, &ours(), || true);
    let others = End::NotDone(NotDone::Others);
    assert_eq!([ends[0], ends[2]], [others; 2]);
    assert!(matches!(ends[1], End::NotDone(NotDone::Unknown(_))));
    assert!(all.iter_mut().all(runs));
    // And one that has ended holds up none of the others.
    plan.targets[1].id = id(all[1].0.id());
    all[1].0.kill().unwrap();
    all[1].0.wait().unwrap();
    let (ends, _) = act(&plan, &ours(), || true);
    assert_eq!(ends, [End::Ended, End::Before, End::Ended]);
}

#[test]
fn this_program_and_its_host_are_refused_and_with_them_all_above_them() {
    let own = std::process::id();
    let refused = |op| match planned(op) {
        Err(NoPlan::Refused(all)) => all,
        other => panic!("{other:?}"),
    };
    let why = refused(Op::One(id(own)));
    assert!(matches!(why[..], [ref r] if r.why == Why::Kept(Kept::Own)));
    let host = crate::system::host_process().unwrap().id;
    let why = refused(Op::One(id(host)));
    assert!(matches!(why[..], [ref r] if r.why == Why::Kept(Kept::Host)));
    if !id(host).may_decide() {
        return;
    }
    let _below = waits();
    let why = refused(Op::Tree(id(host)));
    assert!(why.iter().any(|r| r.id.pid == own));
    assert!(why.iter().any(|r| r.id.pid == host));
    // The same by the path of the program.
    let process = Process::open(own, Rights::Look).unwrap_or_else(|_| panic!());
    let path = Letters::default().path(&process.path().unwrap());
    let why = refused(Op::Group(program(&path)));
    assert!(why.iter().any(|r| r.id.pid == own));
}

#[test]
fn whoever_was_asked_to_end_before_is_waited_for() {
    let one = waits();
    let of = id(one.0.id());
    let again = plan(&Op::One(of), &HashSet::from([of]), &ours());
    assert!(matches!(again, Err(NoPlan::Still)));
}

#[test]
fn nothing_is_begun_with_once_the_brake_is_pulled() {
    let mut one = waits();
    let plan = planned(Op::One(id(one.0.id()))).unwrap();
    let brake = Arc::new(Brake::default());
    let go = brake.go();
    assert!(go());
    brake.pull();
    assert!(!go() && brake.go()());
    assert_eq!(act(&plan, &ours(), go).0, [End::NotDone(NotDone::Closing)]);
    brake.hold();
    assert!(!brake.go()());
    brake.let_go();
    assert!(brake.go()());
    assert!(runs(&mut one));
}

#[test]
fn what_comes_later_is_counted_and_what_ends_is_seen() {
    let mut one = waits();
    let of = id(one.0.id());
    // `cmd` starts another with what it is told.
    let plan = Arc::new(planned(Op::One(of)).unwrap());
    let (tell, told) = channel();
    let watch = Watch::new(plan, move |seen| drop(tell.send(seen)));
    let first = told.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(first.ended, [false]);
    one.0.kill().unwrap();
    one.0.wait().unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if told.recv_timeout(left).unwrap().ended == [true] {
            break;
        }
    }
    assert_eq!(watch.finish(), 0);
}

/// What could be read of it before may be unreadable for a moment, or the other way round.
#[test]
fn one_that_was_there_is_not_new_when_less_was_read_of_it() {
    // The second is started when the first is told to go on.
    let mut one = does("cmd /c pause & cmd /c pause");
    let of = id(one.0.id());
    let below = || {
        let list = plan::Listing::read().unwrap();
        let at = list.all.iter().position(|p| p.id == of).unwrap();
        (0..list.all.len()).any(|n| list.is_started_by(n, &of) && n != at)
    };
    let until = Instant::now() + Duration::from_secs(5);
    while !below() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut plan = planned(Op::One(of)).unwrap();
    for known in plan.known.values_mut() {
        known.sequence = Sequence::Unread;
    }
    let plan = Arc::new(plan);
    assert_eq!(Watch::new(plan.clone(), |_| ()).finish(), 0);

    let (tell, told) = channel();
    let _watch = Watch::new(plan, move |seen| drop(tell.send(seen)));
    one.0.stdin.as_mut().unwrap().write_all(b"x").unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while told
        .recv_timeout(until.saturating_duration_since(Instant::now()))
        .unwrap()
        .new
        != 1
    {}
}
