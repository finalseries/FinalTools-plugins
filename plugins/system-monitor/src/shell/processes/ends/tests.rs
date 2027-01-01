//! A person at the question whether to end something. Nothing is ended here: what would have been is only noted.

use gpui::{Entity, KeyDownEvent, Keystroke, Modifiers, TestAppContext, VisualTestContext};

use super::super::super::tests::{
    asks, at, goes_over, in_english, key, press, tab_to, until, wait, Stage,
};
use super::super::super::{controls, Duration, Letter, READY};
use super::super::tests::{few, give, in_order, open, word};
use super::super::{LIST, SEARCH, VIEW};
use super::*;
use crate::processes::tests::{entry, id, outside};

type Cx = VisualTestContext;

fn target(pid: u32, name: &str, level: usize) -> Target {
    Target {
        id: id(pid),
        name: outside(name),
        path: Shown::Value(outside(&format!(r"C:\Apps\{name}"))),
        level,
        whose: Whose::Own,
        is_beyond: false,
    }
}

fn news(shell: &Entity<Shell>, cx: &mut Cx, news: News) {
    shell.update_in(cx, |s, window, cx| {
        let number = s.processes.ends.number;
        s.take(Letter::Ends(number, news), window, cx);
    });
    cx.run_until_parked();
}

/// What was asked for last, which has been looked at now.
fn planned(shell: &Entity<Shell>, cx: &mut Cx, plan: Result<Plan, NoPlan>) -> Op {
    let op = shell.update(cx, |s, _| {
        s.processes.ends.given.as_mut().unwrap().pop().unwrap()
    });
    news(shell, cx, News::Planned(plan));
    op
}

fn one(pid: u32, name: &str) -> Plan {
    Plan::given(Op::One(id(pid)), vec![target(pid, name, 0)], 0, 0)
}

/// Chooses the first row, and that it is to be ended.
fn ask(shell: &Entity<Shell>, cx: &mut Cx, plan: Plan) -> Op {
    press(shell, cx, "processes-end");
    planned(shell, cx, Ok(plan))
}

fn confirmed(shell: &Entity<Shell>, cx: &mut Cx) -> usize {
    shell.update(cx, |s, _| s.processes.ends.confirmed)
}

fn told(shell: &Entity<Shell>, cx: &mut Cx) -> Vec<String> {
    let all = shell.update(cx, |s, _| s.processes.ends.notices());
    all.into_iter()
        .map(|(_, text, _)| text.to_string())
        .collect()
}

fn lines(shell: &Entity<Shell>, cx: &mut Cx) -> Vec<String> {
    shell.update(cx, |s, _| match &s.processes.ends.now {
        Now::Asking(asked) => asked.lines.all.iter().map(|l| spoken(&l.cell)).collect(),
        _ => panic!("nothing is asked"),
    })
}

fn start<'a>(stage: &Stage, cx: &'a mut TestAppContext) -> (Entity<Shell>, &'a mut Cx) {
    let (shell, cx, _) = open(stage, cx, few());
    in_order(&shell, cx);
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    (shell, cx)
}

#[gpui::test]
fn nothing_is_done_until_the_button_is_pressed_that_says_so(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx);
    for with in ["enter", "space", "escape"] {
        let op = ask(&shell, cx, one(1, "top.exe"));
        assert_eq!(op, Op::One(id(1)));
        assert_eq!(asks(&shell, cx), Some(Question::End));
        assert_eq!(at(&shell, cx), controls::CANCEL);
        wait(&shell, cx);
        key(cx, with);
        assert_eq!(asks(&shell, cx), None, "{with}");
        assert_eq!(at(&shell, cx), "processes-end", "{with}");
        assert_eq!(confirmed(&shell, cx), 0, "{with}");
    }

    ask(&shell, cx, one(1, "top.exe"));
    // Beside it, and in the list, nothing answers.
    cx.simulate_click(gpui::point(px(3.), px(3.)), Modifiers::default());
    tab_to(&shell, cx, TARGETS);
    wait(&shell, cx);
    for with in ["enter", "space", "down", "end", "pageup", "delete"] {
        key(cx, with);
        assert_eq!(asks(&shell, cx), Some(Question::End), "{with}");
    }
    tab_to(&shell, cx, controls::CONFIRM);
    key(cx, "enter");
    assert_eq!(asks(&shell, cx), None);
    assert_eq!(confirmed(&shell, cx), 1);

    // As long as that is under way nothing else can be.
    press(&shell, cx, "processes-end");
    assert!(word(&shell, cx).contains(words::END_BUSY.text().as_str()));
    let given = shell.update(cx, |s, _| s.processes.ends.given.clone());
    assert_eq!(given, Some(Vec::new()));
}

/// Every key there is, alone and with the others, with the first row of that view chosen and the keyboard at `name`.
fn presses_every_key(cx: &mut TestAppContext, view: usize, name: &str) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx);
    let letters = ('a'..='z').chain('0'..='9').map(String::from);
    let marks = "`-=[]\\;',./".chars().map(String::from);
    let numbers = (1..=24).map(|n| format!("f{n}"));
    let others = "enter space escape tab backspace delete insert home end pageup pagedown up down left right menu";
    let others = others.split(' ').map(String::from);
    let all: Vec<_> = letters.chain(marks).chain(numbers).chain(others).collect();
    let with = ["", "ctrl-", "shift-", "alt-", "ctrl-shift-", "ctrl-alt-"];
    for key in with
        .iter()
        .flat_map(|w| all.iter().map(move |k| format!("{w}{k}")))
    {
        while shell.update(cx, |s, _| s.has_popup()) {
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
        }
        if at(&shell, cx) != name {
            press(&shell, cx, "page-processes");
        }
        shell.update_in(cx, |s, window, cx| {
            s.show_by([(VIEW, view)], cx);
            let row = s.processes.table.rows()[0].key.clone();
            s.press_row(&row, cx);
            if name != LIST {
                s.open_row(&row, false, window, cx);
            }
        });
        if at(&shell, cx) != name {
            tab_to(&shell, cx, name);
        }
        cx.simulate_keystrokes(&key);
        cx.run_until_parked();
        let given = shell.update(cx, |s, _| s.processes.ends.given.clone());
        assert_eq!(given, Some(Vec::new()), "{key}");
        assert_eq!(asks(&shell, cx), None, "{key}");
        assert_eq!(confirmed(&shell, cx), 0, "{key}");
    }
}

/// SM-REQ-504.
#[gpui::test]
fn no_key_with_any_others_ends_a_process(cx: &mut TestAppContext) {
    presses_every_key(cx, 1, LIST);
}

#[gpui::test]
fn no_key_with_any_others_ends_a_group(cx: &mut TestAppContext) {
    presses_every_key(cx, 0, LIST);
}

#[gpui::test]
fn no_key_with_any_others_ends_what_is_looked_at(cx: &mut TestAppContext) {
    presses_every_key(cx, 1, super::super::closer::FIELDS);
}

#[gpui::test]
fn a_yes_that_is_too_early_or_was_held_down_is_none(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx);
    let held = |cx: &mut Cx, name: &'static str| {
        cx.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse(name).unwrap(),
            is_held: true,
            prefer_character_input: false,
        });
        cx.run_until_parked();
    };
    let up = |cx: &mut Cx, name: &'static str| {
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: Keystroke::parse(name).unwrap(),
        });
        cx.run_until_parked();
    };
    ask(&shell, cx, one(1, "top.exe"));
    // Down since before it came up: neither a yes nor a no.
    for name in ["enter", "space"] {
        held(cx, name);
        wait(&shell, cx);
        held(cx, name);
        up(cx, name);
        assert_eq!(asks(&shell, cx), Some(Question::End), "{name}");
    }
    shell.update_in(cx, |s, window, _| s.comes_forward(window));
    // Chosen again in FinalTools, it is as if it had just come up (C8).
    tab_to(&shell, cx, controls::CONFIRM);
    key(cx, "enter");
    let place = shell.update(cx, |s, _| s.controls.borrow().place_of(controls::CONFIRM));
    cx.simulate_click(place.center(), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(confirmed(&shell, cx), 0);
    assert_eq!(asks(&shell, cx), Some(Question::End));
    // Held there from before: none however long.
    held(cx, "space");
    wait(&shell, cx);
    held(cx, "space");
    up(cx, "space");
    assert_eq!(confirmed(&shell, cx), 0);
    key(cx, "space");
    assert_eq!(confirmed(&shell, cx), 1);
}

#[gpui::test]
fn what_the_question_says(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx);
    let mut plan = one(1, "top.exe");
    plan.below = 2;
    ask(&shell, cx, plan);
    let said = lines(&shell, cx);
    assert_eq!(said[0], words::END_BELOW_ONE.with(&["2"]).as_str());
    assert!(
        said[1].starts_with("top.exe（1），建立于 1601-"),
        "{said:?}"
    );
    assert_eq!(said[2], r"路径：C:\Apps\top.exe");
    let asked = shell.update(cx, |s, _| s.asked_to_end().unwrap());
    assert_eq!(
        (&*asked.title, &*asked.confirm),
        ("结束进程？", "结束 1 个进程")
    );
    assert!(asked.spoken.contains("top.exe") && asked.spoken.contains("2 个下层进程"));
    key(cx, "escape");

    // The page shows 1 to 4, and none of the others.
    let mut targets = vec![target(1, "取消", 0), target(8, "a\u{202e}b", 1)];
    targets[1].whose = Whose::Other;
    targets.push(target(9, "c.exe", 2));
    targets[2].whose = Whose::System;
    targets[2].is_beyond = true;
    let tree = Plan::given(Op::Tree(id(1)), targets, 3, 4);
    press_tree(&shell, cx);
    assert_eq!(planned(&shell, cx, Ok(tree)), Op::Tree(id(1)));
    let asked = shell.update(cx, |s, _| s.asked_to_end().unwrap());
    assert_eq!(&*asked.title, "结束进程树？共 3 个进程");
    let said = lines(&shell, cx);
    let notes = [
        words::END_OTHER.with(&["1"]),
        words::END_SYSTEM.with(&["1"]),
        words::END_BEYOND.with(&["1"]),
        words::END_BELOW.with(&["3"]),
        words::END_HIDDEN.with(&["2"]),
        words::END_STILL.with(&["4"]),
        words::END_CERTAIN.text(),
    ];
    assert_eq!(said[..7], notes.map(|n| n.to_string()));
    // A name is never taken for a word of this program's own.
    assert!(said[7].starts_with("取消（1），建立于"), "{said:?}");
    assert!(said[7].ends_with("第 1 层"), "{said:?}");
    assert!(said[8].contains("[U+202E]"), "{said:?}");
    assert!(said[8].ends_with("第 2 层，其他用户的进程"), "{said:?}");
    assert!(
        said[9].ends_with("第 3 层，Windows 服务账号的进程，要管理员身份"),
        "{said:?}"
    );
    assert!(said.iter().all(|line| !line.contains("--run")));
}

#[gpui::test]
fn those_that_end_meanwhile_are_marked_and_none_takes_their_place(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx);
    let targets = vec![target(2, "a.exe", 0), target(3, "a.exe", 0)];
    ask(
        &shell,
        cx,
        Plan::given(Op::Group([1][..].into()), targets, 0, 0),
    );
    let seen = |ended: [bool; 2]| {
        News::Seen(Seen {
            ended: ended.into(),
            new: 5,
        })
    };
    news(&shell, cx, seen([true, false]));
    let said = lines(&shell, cx);
    assert_eq!(said.len(), 2);
    assert!(said[0].ends_with("已结束") && !said[1].ends_with("已结束"));
    let why = |cx: &mut Cx| shell.update(cx, |s, _| s.asked_to_end().unwrap().why_not);
    assert_eq!(why(cx), None);
    news(&shell, cx, seen([true, true]));
    assert_eq!(why(cx), Some(words::END_ALL_ENDED.text()));
    wait(&shell, cx);
    press(&shell, cx, controls::CONFIRM);
    assert_eq!(asks(&shell, cx), Some(Question::End));
    assert_eq!(confirmed(&shell, cx), 0);
}

#[gpui::test]
fn why_it_is_refused_is_told_and_nothing_is_asked(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx);
    let refusal = |pid, why| Refusal {
        id: id(pid),
        name: outside("x.exe"),
        why,
    };
    let can_act = std::cell::Cell::new(false);
    let mut refused = |all: Vec<Refusal>| {
        shell.update(cx, |s, _| s.has_acts = can_act.get());
        press(&shell, cx, "processes-end");
        planned(&shell, cx, Err(NoPlan::Refused(all)));
        assert_eq!(asks(&shell, cx), None);
        let does = shell.update(cx, |s, _| s.processes.ends.notices()[0].2.clone());
        (told(&shell, cx).remove(0), does)
    };
    for (why, word) in [
        (Kept::Critical, words::KEPT_CRITICAL),
        (Kept::Kernel, words::KEPT_KERNEL),
        (Kept::Session, words::KEPT_SESSION),
        (Kept::Own, words::KEPT_OWN),
        (Kept::Host, words::KEPT_HOST),
    ] {
        let (text, does) = refused(vec![refusal(7, Why::Kept(why))]);
        assert!(text.contains(word.text().as_str()) && text.contains("（7）"));
        assert_eq!(does, [Does::Dismiss]);
    }
    // One that is not known is not called critical, and nobody promises that it could be done otherwise.
    let (text, does) = refused(vec![refusal(7, Why::Unsure(Lack::Administrator))]);
    assert!(text.contains("无法确认它是否受保护") && !text.contains("关键"));
    assert!(text.contains(words::MAY_BE_REFUSED.text().as_str()));
    assert_eq!(does, [Does::About, Does::Dismiss]);
    // Nobody is told to turn on what is on.
    can_act.set(true);
    let (text, _) = refused(vec![refusal(7, Why::Unsure(Lack::Administrator))]);
    assert!(text.contains(words::MAY_BE_LATE.text().as_str()));
    assert!(!text.contains(words::MAY_BE_REFUSED.text().as_str()));
    can_act.set(false);
    let many = vec![
        refusal(7, Why::Kept(Kept::Critical)),
        refusal(8, Why::Unknown),
    ];
    let (text, does) = refused(many);
    assert!(text.contains("2 个") && text.contains("逐一"));
    assert_eq!(does, [Does::Each, Does::Dismiss]);
    press(&shell, cx, "ends-each");
    assert_eq!(at(&shell, cx), EACH);
    key(cx, "enter");
    key(cx, "end");
    let shown = shell.update(cx, |s, _| {
        s.processes.ends.told.as_ref().unwrap().each.clone()
    });
    let shown = shown.unwrap();
    assert_eq!(shown.at.get(), 1);
    let line = spoken(&shown.all[1].cell);
    assert!(line.contains("（8）") && line.ends_with(words::KEPT_UNKNOWN.text().as_str()));
    key(cx, "escape");
    assert_eq!(at(&shell, cx), "ends-each");
    press(&shell, cx, "ends-dismiss");
    assert_eq!(told(&shell, cx), Vec::<String>::new());
}

#[gpui::test]
fn what_came_of_each_is_told_and_goes_on_being_right(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx);
    let mut done = |plan: Plan, ends: Vec<End>, new| {
        ask(&shell, cx, plan.clone());
        wait(&shell, cx);
        press(&shell, cx, controls::CONFIRM);
        let plan = Arc::new(plan);
        news(&shell, cx, News::Done(Report { plan, ends, new }));
        told(&shell, cx).remove(0)
    };
    let plan = || one(1, "top.exe");
    assert!(done(plan(), vec![End::Ended], 0).ends_with("（1）：已结束。"));
    assert!(done(plan(), vec![End::Before], 0).contains("原本就已结束"));
    let refused = done(plan(), vec![End::Refused(Lack::Administrator)], 0);
    assert!(refused.contains("被 Windows 拒绝，需要管理员身份"));
    let always = done(plan(), vec![End::Refused(Lack::Denied)], 0);
    assert!(always.contains("已经是管理员身份，但 Windows 仍然拒绝。"));
    assert!(!always.contains("。。"), "{always}");

    let five = |ends: Vec<End>, new| {
        let targets = (1..=ends.len() as u32).map(|n| target(n, "a.exe", 0));
        let op = Op::Group([1][..].into());
        (Plan::given(op, targets.collect(), 0, 0), ends, new)
    };
    let others = End::NotDone(NotDone::Others);
    let critical = End::NotDone(NotDone::Kept(Kept::Critical));
    let (plan, ends, new) = five(vec![End::Ended, End::Ended, critical, others, others], 2);
    let text = done(plan, ends, new);
    assert!(text.contains("已结束 2 个、没有执行 3 个"), "{text}");
    assert!(text.contains("（3）") && !text.contains("（4）"), "{text}");
    assert!(text.contains(words::END_LASTS.text().as_str()));
    assert!(text.contains("又看到 2 个"));
    let (plan, ends, _) = five(vec![End::Before; 3], 0);
    let text = done(plan, ends, 0);
    assert!(text.contains(words::END_NOTHING.text().as_str()), "{text}");

    // Those that take long are told of until they have stopped.
    let (plan, ends, _) = five(vec![End::NotYet, End::Ended, End::NotYet], 0);
    let text = done(plan, ends, 0);
    assert!(text.contains("已结束 1 个、尚未完成 2 个"), "{text}");
    news(&shell, cx, News::Stopped(id(1)));
    assert!(told(&shell, cx)[0].contains("已结束 2 个、尚未完成 1 个"));
    press(&shell, cx, "ends-dismiss");
    let left = told(&shell, cx);
    assert!(left.len() == 1 && left[0].contains("（3）"), "{left:?}");
    news(&shell, cx, News::Stopped(id(3)));
    assert_eq!(told(&shell, cx), [words::EARLIER_DONE.text().to_string()]);
    press(&shell, cx, "ends-earlier-dismiss");
    assert!(told(&shell, cx).is_empty());
    assert!(shell.update(cx, |s, _| s.processes.ends.still.is_empty()));
}

#[gpui::test]
fn a_name_is_told_as_it_is(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx);
    let name = "甲。。乙.exe";
    for end in [End::Ended, End::Refused(Lack::Denied)] {
        ask(&shell, cx, one(1, name));
        let plan = Arc::new(one(1, name));
        let ends = vec![end];
        news(&shell, cx, News::Done(Report { plan, ends, new: 0 }));
        let told = told(&shell, cx).pop().unwrap();
        assert!(told.contains(name), "{told}");
        assert!(!told.replace(name, "").contains("。。"), "{told}");
        key(cx, "escape");
    }
}

/// However long the first of it takes to be drawn, nothing counts before it is there.
#[gpui::test]
fn a_question_nobody_has_seen_yet_has_no_answer(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx);
    ask(&shell, cx, one(1, "top.exe"));
    let before = shell.update(cx, |s, _| s.asked - 1);
    std::thread::sleep(READY + Duration::from_millis(20));
    // Chosen again meanwhile, which only ever makes it later, as does one before it that is drawn only now.
    shell.update_in(cx, |s, window, _| {
        s.comes_forward(window);
        s.is_drawn(before);
    });
    std::thread::sleep(READY + Duration::from_millis(20));
    tab_to(&shell, cx, controls::CONFIRM);
    key(cx, "enter");
    assert_eq!(asks(&shell, cx), Some(Question::End));
    assert_eq!(confirmed(&shell, cx), 0);

    wait(&shell, cx);
    key(cx, "enter");
    assert_eq!(confirmed(&shell, cx), 1);
}

/// It is beside what is known of the process.
fn press_tree(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    if shell.update(cx, |s, _| s.processes.closer.is_none()) {
        press(shell, cx, "processes-look");
    }
    press(shell, cx, "closer-end-tree");
}

#[gpui::test]
fn what_cannot_be_chosen_says_why(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    in_order(&shell, cx);
    press(&shell, cx, "processes-end");
    assert_eq!(word(&shell, cx), words::NOTHING_CHOSEN.text().as_str());
    tab_to(&shell, cx, LIST);
    // 4 has none below it.
    key(cx, "end");
    press_tree(&shell, cx);
    let not = |why: Word| words::END_NOT.with(&["结束进程树", &why.text()]);
    assert_eq!(word(&shell, cx), not(words::END_ALONE).as_str());
    // By the menu it is the same.
    tab_to(&shell, cx, LIST);
    key(cx, "menu");
    let last = shell.update(cx, |s, _| s.controls.borrow().names().last().cloned());
    press(&shell, cx, &last.unwrap());
    assert_eq!(word(&shell, cx), not(words::END_ALONE).as_str());

    let old = |sequence| {
        let mut all = vec![entry(1, "top.exe", 0), entry(2, "a.exe", 1)];
        all.iter_mut().for_each(|e| e.of.id.sequence = sequence);
        all
    };
    for (sequence, why) in [
        (Sequence::Unsupported, words::END_NO_NUMBERS),
        (Sequence::Unread, words::END_NO_NUMBER),
    ] {
        give(&shell, cx, old(sequence));
        tab_to(&shell, cx, LIST);
        key(cx, "home");
        press_tree(&shell, cx);
        assert_eq!(word(&shell, cx), not(why).as_str());
    }
    // One alone can be ended all the same.
    press(&shell, cx, "processes-end");
    let given = shell.update(cx, |s, _| s.processes.ends.given.clone().unwrap());
    assert!(matches!(given[..], [Op::One(id)] if id.pid == 1));
}

#[gpui::test]
fn a_group_is_all_of_it_and_the_details_are_of_who_they_show(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    let group = shell.update(cx, |s, _| {
        let rows = s.processes.table.rows().clone();
        let row = rows.iter().find(|r| matches!(r.key, Key::Group(_)));
        row.unwrap().key.clone()
    });
    shell.update(cx, |s, cx| s.press_row(&group, cx));
    let plan = vec![target(2, "a.exe", 0), target(3, "a.exe", 0)];
    let Key::Group(program) = &group else {
        panic!()
    };
    let op = Op::Group(program.clone());
    assert_eq!(ask(&shell, cx, Plan::given(op.clone(), plan, 0, 0)), op);
    // The group is closed: neither of them is on the page.
    assert_eq!(
        lines(&shell, cx)[0],
        words::END_HIDDEN.with(&["2"]).as_str()
    );
    key(cx, "escape");

    in_order(&shell, cx);
    shell.update_in(cx, |s, window, cx| {
        s.open_row(&Key::Process(id(4)), false, window, cx);
    });
    press(&shell, cx, "closer-end");
    assert_eq!(planned(&shell, cx, Ok(one(4, "b.exe"))), Op::One(id(4)));
    key(cx, "escape");
    give(&shell, cx, few()[..3].to_vec());
    press(&shell, cx, "closer-end");
    assert!(shell.update(cx, |s, _| s
        .processes
        .ends
        .given
        .as_ref()
        .unwrap()
        .is_empty()));
}

#[gpui::test]
fn another_question_or_an_old_answer_ends_nothing(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx);
    press(&shell, cx, "processes-end");
    shell.update_in(cx, |s, window, cx| s.ask(Question::Reset, window, cx));
    planned(&shell, cx, Ok(one(1, "top.exe")));
    assert_eq!(asks(&shell, cx), Some(Question::Reset));
    assert_eq!(
        told(&shell, cx),
        [words::END_ASKED_OTHER.text().to_string()]
    );
    key(cx, "escape");
    // What is said of an operation that is not the last one.
    press(&shell, cx, "processes-end");
    shell.update_in(cx, |s, window, cx| {
        let number = s.processes.ends.number - 1;
        let plan = News::Planned(Ok(one(1, "top.exe")));
        s.take(Letter::Ends(number, plan), window, cx);
    });
    assert_eq!(asks(&shell, cx), None);
    planned(&shell, cx, Ok(one(1, "top.exe")));
    // The window closes: as if it was cancelled. It would wait for the order of the list to be written down.
    until(&shell, cx, |s| !s.settings.has_changes());
    assert!(shell.update_in(cx, |s, window, cx| s.may_close(window, cx)));
    assert_eq!(confirmed(&shell, cx), 0);
}

#[gpui::test]
fn the_answers_are_in_sight_whatever_there_is_to_read(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx);
    let large = |cx: &mut Cx, text: f32| {
        shell.update_in(cx, |s, window, cx| {
            s.look.text = text;
            s.dress(window);
            cx.notify();
        });
    };
    let long = "\u{202e}W".repeat(3000);
    for (text, count) in [(1., 2000), (2., 50), (2.25, 50)] {
        large(cx, text);
        cx.simulate_resize(gpui::size(px(640.), px(480.)));
        let all = (1..=count).map(|n| target(n, "a.exe", n as usize));
        let mut all: Vec<_> = all.collect();
        all[1].name = outside(&long);
        let op = Op::Tree(id(1));
        let began = std::time::Instant::now();
        ask(&shell, cx, Plan::given(op, all, 1, 1));
        // Half a second where nothing else is done.
        let took = began.elapsed();
        assert!(took < std::time::Duration::from_secs(30), "{took:?}");
        let place = |cx: &mut Cx, name: &'static str| {
            shell.update(cx, |s, _| s.controls.borrow().place_of(name))
        };
        let before = shell.update(cx, |s, _| match &s.processes.ends.now {
            Now::Asking(asked) => asked.lines.clone(),
            _ => panic!(),
        });
        let view = before.state.viewport_bounds();
        assert!(view.size.height > px(16. * text), "{text}: {view:?}");
        for name in [controls::CANCEL, controls::CONFIRM] {
            let at = place(cx, name);
            assert!(at.top() >= view.bottom(), "{text} {name}");
            assert!(
                at.bottom() <= px(480.) && at.right() <= px(640.),
                "{text} {name}: {at:?}"
            );
            assert!(at.size.height > px(16. * text), "{text} {name}: {at:?}");
        }
        // To the last of them and back with the keyboard, however long one is.
        tab_to(&shell, cx, TARGETS);
        key(cx, "end");
        assert_eq!(before.at.get(), before.all.len() - 1);
        key(cx, "home");
        for _ in 0..2000 {
            if before.at.get() > 8 {
                break;
            }
            cx.simulate_keystrokes("down");
            cx.run_until_parked();
        }
        assert!(before.at.get() > 8, "{text}");
        key(cx, "escape");
    }
    // It is not for the list of what became of them to be any different.
    tab_to(&shell, cx, SEARCH);
}

#[gpui::test]
fn it_is_asked_and_told_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let stage = Stage::new();
        let (shell, cx) = start(&stage, cx);
        ask(&shell, cx, one(1, "top.exe"));
        let all = in_english(cx);
        assert!(all.contains("End Process?"), "{all}");
        assert!(all.contains("End 1 Process"), "{all}");
        let mut done = |plan: Plan, ends: Vec<End>, new| {
            if asks(&shell, cx).is_none() {
                ask(&shell, cx, plan.clone());
            }
            wait(&shell, cx);
            press(&shell, cx, controls::CONFIRM);
            let plan = Arc::new(plan);
            news(&shell, cx, News::Done(Report { plan, ends, new }));
            let told = told(&shell, cx).remove(0);
            in_english(cx);
            told.replace(['\u{2068}', '\u{2069}'], "")
        };
        let plan = || one(1, "top.exe");
        assert_eq!(done(plan(), vec![End::Ended], 0), "top.exe (1): Ended.");
        assert_eq!(
            done(plan(), vec![End::Refused(Lack::Administrator)], 1),
            "top.exe (1): Denied by Windows. Needs administrator rights. It may work once you turn on “Read as \
             Administrator” in Settings, but could still be denied. See About for details. 1 new related process appeared after the question opened and wasn’t \
             included. To end it, start again."
        );
        assert_eq!(
            done(plan(), vec![End::Refused(Lack::Denied)], 0),
            "top.exe (1): Denied by Windows. Windows denied it even to an administrator."
        );
        for (end, says) in [
            (End::Gone, "No longer there."),
            (End::Unsaid, "Result unknown. The helper "),
            (
                End::NotDone(NotDone::Declined),
                "Not carried out. It wasn’t allowed when Windows asked.",
            ),
            (
                End::NotDone(NotDone::NotRun),
                "Not carried out. The helper ",
            ),
        ] {
            let said = done(plan(), vec![end], 0);
            assert!(said.starts_with(&format!("top.exe (1): {says}")), "{said}");
        }
        let two = Plan::given(
            Op::Group([1][..].into()),
            vec![target(2, "a.exe", 0), target(3, "a.exe", 0)],
            0,
            0,
        );
        let ends = vec![End::Ended, End::NotDone(NotDone::Kept(Kept::Critical))];
        assert_eq!(
            done(two, ends, 0),
            "End Group: Ended (1), Not carried out (1). a.exe (3): Not carried out. It’s a critical system process, and \
             ending it could crash the whole PC right away. What has ended can’t be brought back."
        );
    });
}

#[gpui::test]
fn why_it_was_refused_goes_over_to_another_language(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = start(&stage, cx);
    let refusal = |pid| Refusal {
        id: id(pid),
        name: outside("x.exe"),
        why: Why::Unsure(Lack::Administrator),
    };
    let all = vec![
        NoPlan::Refused(vec![refusal(7)]),
        NoPlan::Refused(vec![refusal(7), refusal(8)]),
        NoPlan::Unread(Lack::Denied),
        NoPlan::Gone,
    ];
    for why in all {
        press(&shell, cx, "processes-end");
        planned(&shell, cx, Err(why));
        assert!(lang::has_chinese(&told(&shell, cx)[0]));
        lang::with(lang::Lang::En, || {
            goes_over(&shell, cx);
            assert!(!lang::has_chinese(&told(&shell, cx)[0]));
            shell.update(cx, |s, _| {
                let each = s.processes.ends.told.as_ref().unwrap().each.as_ref();
                let all = each.map_or(&[][..], |each| &each.all);
                let said = all.iter().map(|line| spoken(&line.cell));
                said.for_each(|line| assert!(!lang::has_chinese(&line), "{line}"));
            });
        });
        goes_over(&shell, cx);
    }
}
