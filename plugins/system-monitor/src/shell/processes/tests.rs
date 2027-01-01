//! A person with a keyboard, and at times a pointer, at the page of processes. What it shows is made up, and the clipboard is
//! the test's own.

use std::sync::Mutex;

use gpui::{EntityInputHandler, Modifiers, TestAppContext, VisualTestContext};

use super::super::tests::{
    asks, at, goes_over, in_english, in_time, key, next_frame, press, tab_to, until, wait, Stage,
};
use super::super::{controls, Question};
use super::*;
use crate::frame::Frame;
use crate::metrics::outside::Outside;
use crate::processes::field::COLUMNS;
use crate::processes::tests::{details, entry, id, outside, snapshot};
use crate::settings::COLUMN;
use crate::source::Lack;
use crate::system::News;

pub type Taken = Arc<Mutex<Vec<(String, bool)>>>;

/// The page with these processes, and what was copied from it.
pub fn open<'a>(
    stage: &Stage,
    cx: &'a mut TestAppContext,
    all: Vec<Entry>,
) -> (Entity<Shell>, &'a mut VisualTestContext, Taken) {
    let (shell, cx) = stage.start(cx);
    let taken = Taken::default();
    let to = taken.clone();
    shell.update(cx, |s, _| {
        s.reader.is_given = true;
        s.processes.ends.given = Some(Vec::new());
        s.processes.clipboard = Arc::new(move |text, is_private| {
            let text = String::from_utf16_lossy(text);
            to.lock().unwrap().push((text, is_private));
            true
        });
    });
    press(&shell, cx, "page-processes");
    give(&shell, cx, all);
    (shell, cx, taken)
}

pub fn give(shell: &Entity<Shell>, cx: &mut VisualTestContext, all: Vec<Entry>) {
    shell.update(cx, |s, cx| {
        s.show_processes(Shown::Value(snapshot(all)), cx);
    });
    cx.run_until_parked();
    // From now on a key is for what is there now.
    std::thread::sleep(Duration::from_millis(55));
}

pub fn few() -> Vec<Entry> {
    vec![
        entry(1, "top.exe", 0),
        entry(2, "a.exe", 1),
        entry(3, "a.exe", 2),
        entry(4, "b.exe", 0),
    ]
}

/// As a list, by their numbers.
pub fn in_order(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |s, cx| {
        s.show_by([(VIEW, 1)], cx);
        s.sort_by(Field::Pid, cx);
        s.sort_by(Field::Pid, cx);
    });
    std::thread::sleep(Duration::from_millis(55));
    cx.run_until_parked();
}

fn chosen(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<u32> {
    shell.update(cx, |s, _| match s.processes.table.chosen()? {
        Key::Process(id) => Some(id.pid),
        Key::Group(_) => Some(0),
    })
}

fn shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<u32> {
    shell.update(cx, |s, _| {
        let rows = s.processes.table.rows().iter();
        rows.map(|r| match &r.key {
            Key::Process(id) => id.pid,
            Key::Group(_) => 0,
        })
        .collect()
    })
}

pub fn word(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.update(cx, |s, _| s.processes.word.to_string())
}

fn closer(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<(u32, Fate)> {
    shell.update(cx, |s, _| {
        let closer = s.processes.closer.as_ref()?;
        Some((closer.of.id().pid, closer.fate))
    })
}

fn names(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    let names = shell.update(cx, |s, _| s.controls.borrow().names());
    names.iter().map(|n| n.to_string()).collect()
}

/// The next that is copied, and the word on it.
fn next_taken(shell: &Entity<Shell>, cx: &mut VisualTestContext, taken: &Taken) -> (String, bool) {
    let has_one = |_: &Shell| !taken.lock().unwrap().is_empty();
    until(shell, cx, has_one);
    until(shell, cx, |s| {
        let copied = [words::COPIED.text(), words::COMMAND_COPIED.text()];
        copied
            .iter()
            .any(|w| s.processes.word.starts_with(w.as_str()))
    });
    taken.lock().unwrap().remove(0)
}

/// Another process with the same number, name and path.
fn again(pid: u32, name: &str, parent: u32) -> Entry {
    let mut of = entry(pid, name, parent);
    of.of.id.created = Some(90_000);
    of.of.id.sequence = crate::metrics::identity::Sequence::Known(90_000);
    of
}

fn type_in(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    cx.run_until_parked();
}

#[gpui::test]
fn all_can_be_done_with_the_keyboard(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, taken) = open(&stage, cx, few());
    press(&shell, cx, "processes-view-1");
    press(&shell, cx, "title-pid");
    assert_eq!(shown(&shell, cx), [4, 3, 2, 1]);
    press(&shell, cx, "title-pid");
    assert_eq!(shown(&shell, cx), [1, 2, 3, 4]);

    key(cx, "ctrl-f");
    assert_eq!(at(&shell, cx), SEARCH);
    type_in(cx, "a.e");
    assert_eq!(shown(&shell, cx), [2, 3]);
    key(cx, "down");
    assert_eq!(at(&shell, cx), LIST);
    key(cx, "end");
    assert_eq!(chosen(&shell, cx), Some(3));
    std::thread::sleep(Duration::from_millis(55));
    key(cx, "up");
    assert_eq!(chosen(&shell, cx), Some(2));

    key(cx, "enter");
    assert_eq!(closer(&shell, cx), Some((2, Fate::Here)));
    assert_eq!(at(&shell, cx), closer::FIELDS);
    key(cx, "down");
    key(cx, "ctrl-c");
    assert_eq!(next_taken(&shell, cx, &taken), ("2".into(), false));

    press(&shell, cx, "closer-parent");
    assert_eq!(chosen(&shell, cx), Some(1));
    assert_eq!(closer(&shell, cx), Some((1, Fate::Here)));
    assert_eq!(shown(&shell, cx), [1, 2, 3, 4], "nothing is looked for");
    tab_to(&shell, cx, closer::FIELDS);
    key(cx, "escape");
    assert_eq!(closer(&shell, cx), None);
    assert_eq!(at(&shell, cx), LIST);

    // The menu, and back from it.
    key(cx, "shift-f10");
    assert_eq!(at(&shell, cx), "menu-0");
    key(cx, "up");
    assert!(at(&shell, cx).starts_with("menu-"), "it stays in there");
    key(cx, "escape");
    assert_eq!(at(&shell, cx), LIST);

    let seen = |s: &mut Shell, window: &mut gpui::Window| s.name_width(window);
    let was = shell.update_in(cx, |s, window, _| seen(s, window));
    press(&shell, cx, "processes-columns");
    assert_eq!(at(&shell, cx), "column-name");
    key(cx, "right");
    key(cx, "down");
    key(cx, "enter");
    key(cx, "escape");
    assert_eq!(at(&shell, cx), "processes-columns");
    let columns = shell.update(cx, |s, _| s.settings.columns());
    assert!(!columns.contains(&Field::Pid) && columns.contains(&Field::Name));
    // By one from what it was, which is more than the least when there is room.
    let width = shell.update(cx, |s, _| s.processes.width(Field::Name));
    assert!(
        was > 14. && (width - (was + 1.).min(60.)).abs() < 0.01,
        "{was} {width}"
    );

    press(&shell, cx, "processes-pause");
    assert!(shell.update(cx, |s, _| s.paused().is_some()));
}

/// Nothing on the page, in its menu or beside a process ends one: that is for 05 (SM-REQ-106).
#[gpui::test]
fn no_key_and_no_control_is_for_ending_anything(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    in_order(&shell, cx);
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    let keys = ('a'..='z').chain('0'..='9').map(|c| c.to_string());
    let others = ["delete", "backspace", "insert", "space"].map(String::from);
    let f = (1..=12).map(|n| format!("f{n}"));
    for name in keys.chain(others).chain(f) {
        cx.simulate_keystrokes(&name);
        cx.run_until_parked();
        assert_eq!(chosen(&shell, cx), Some(1), "{name}");
        assert_eq!(asks(&shell, cx), None, "{name}");
        assert!(shell.update(cx, |s, _| !s.has_popup()), "{name}");
    }
    key(cx, "menu");
    let acts = shell.update(cx, |s, _| match &s.processes.popup.as_ref().unwrap().what {
        popup::What::Menu { acts, .. } => acts.clone(),
        _ => panic!(),
    });
    use popup::Act::*;
    assert_eq!(acts[..3], [Look, Place, CopyRow]);
    // Below all that changes nothing, and they ask first.
    let (copies, ends) = acts[3..].split_at(acts.len() - 5);
    assert!(copies.iter().all(|a| matches!(a, CopyCell(_))));
    use ends::Kind::{One, Tree};
    assert_eq!(ends, [End(One), End(Tree)]);
    let given = shell.update(cx, |s, _| s.processes.ends.given.clone());
    assert_eq!(given, Some(Vec::new()));
}

#[gpui::test]
fn a_press_is_for_what_was_drawn_there(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    in_order(&shell, cx);
    let place = |cx: &mut VisualTestContext, n: usize| {
        let at = cx.update(|window, cx| shell.read(cx).row_place(n, window));
        at.origin + gpui::point(px(90.), at.size.height / 2.)
    };
    let second = place(cx, 1);
    cx.simulate_click(second, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(chosen(&shell, cx), Some(2));

    // Rows do not move under the pointer: 1 is gone, and 2 is where it was.
    give(&shell, cx, few().split_off(1));
    assert_eq!(shown(&shell, cx), [1, 2, 3, 4]);
    let has_ended = shell.update(cx, |s, _| s.processes.table.rows()[0].has_ended);
    assert!(has_ended);
    // What the person does moves them at once.
    shell.update(cx, |s, cx| s.sort_by(Field::Pid, cx));
    assert_eq!(shown(&shell, cx), [4, 3, 2]);

    let twice = gpui::MouseDownEvent {
        position: place(cx, 0),
        click_count: 2,
        ..Default::default()
    };
    cx.simulate_event(twice);
    cx.run_until_parked();
    assert_eq!(closer(&shell, cx), Some((4, Fate::Here)));
}

/// SM-REQ-414: a hundred times the ranks change in the very moment of the press, before they are drawn.
#[gpui::test]
fn a_press_as_the_rows_move_is_for_what_was_seen(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    in_order(&shell, cx);
    shell.update(cx, |s, cx| s.sort_by(Field::Private, cx));
    let mut moved = 0;
    for round in 0..100 {
        let drawn = shown(&shell, cx);
        let row = round % drawn.len();
        let position = cx.update(|window, cx| {
            let at = shell.read(cx).row_place(row, window);
            at.origin + gpui::point(px(90.), at.size.height / 2.)
        });
        let mut ranks = few();
        for (n, of) in ranks.iter_mut().enumerate() {
            of.private = Shown::Value((n as u64 + round as u64) % 4);
        }
        cx.update(|window, cx| {
            shell.update(cx, |s, cx| {
                // Longer ago than rows are kept where they are.
                s.processes.still = None;
                s.show_processes(Shown::Value(snapshot(ranks)), cx);
                let now = s.processes.table.rows()[row].key.clone();
                moved += usize::from(now != Key::Process(id(drawn[row])));
            });
            let down = gpui::MouseDownEvent {
                position,
                click_count: 1,
                ..Default::default()
            };
            let up = gpui::MouseUpEvent {
                position,
                click_count: 1,
                ..Default::default()
            };
            window.dispatch_event(gpui::PlatformInput::MouseDown(down), cx);
            window.dispatch_event(gpui::PlatformInput::MouseUp(up), cx);
        });
        cx.run_until_parked();
        assert_eq!(chosen(&shell, cx), Some(drawn[row]), "round {round}");
    }
    assert!(moved > 90, "another was there by then: {moved}");
}

/// SM-REQ-440: not read out again as it moves, and said as it is now when the keyboard comes back, however soon.
#[gpui::test]
fn which_row_it_is_stays_as_long_as_the_keyboard_does(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    in_order(&shell, cx);
    let goes_to = |cx: &mut VisualTestContext, name| {
        // It is drawn with that, once. What comes from elsewhere may have it drawn again, and then it has left.
        shell.update_in(cx, |s, window, cx| s.focus_on(name, window, cx));
        let seat = shell.update(cx, |s, _| s.processes.said.last_seat());
        cx.run_until_parked();
        seat
    };
    shell.update(cx, |s, cx| s.press_row(&Key::Process(id(2)), cx));
    assert_eq!(goes_to(cx, LIST), (1, 4));
    shell.update(cx, |s, _| s.processes.still = None);
    give(&shell, cx, few().split_off(1));
    assert_eq!(shown(&shell, cx), [2, 3, 4]);
    assert_eq!(goes_to(cx, LIST), (1, 4), "it stayed there");
    assert_eq!(goes_to(cx, SEARCH), (1, 4), "just as it leaves");
    assert_eq!(goes_to(cx, LIST), (0, 3), "back again");
}

#[gpui::test]
fn whoever_gets_the_number_next_gets_nothing_else(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    press(&shell, cx, "processes-view-2");
    shell.update(cx, |s, cx| s.sort_by(Field::Name, cx));
    for round in 0..10 {
        give(&shell, cx, few());
        shell.update_in(cx, |s, window, cx| {
            let two = Key::Process(id(2));
            s.open_row(&two, true, window, cx);
            s.open_or_close(&two, false, cx);
        });
        assert_eq!(chosen(&shell, cx), Some(2));
        assert_eq!(shown(&shell, cx), [4, 1, 2], "{round}");

        let next = vec![
            entry(1, "top.exe", 0),
            again(2, "a.exe", 1),
            {
                let mut child = again(3, "a.exe", 2);
                child.of.id.created = Some(95_000);
                child.of.id.sequence = crate::metrics::identity::Sequence::Known(95_000);
                child
            },
            entry(4, "b.exe", 0),
        ];
        give(&shell, cx, next.clone());
        assert_eq!(chosen(&shell, cx), None);
        assert_eq!(shown(&shell, cx), [4, 1, 2, 3], "open, as a new one is");
        assert!(matches!(closer(&shell, cx), Some((2, Fate::Ended(_)))));
        let of = shell.update(cx, |s, _| *s.processes.closer.as_ref().unwrap().of.id());
        assert_eq!(of, id(2), "the one it was");
        assert!(word(&shell, cx).starts_with("选取的进程已结束"));
        // Nor does it get it later.
        give(&shell, cx, next);
        assert!(matches!(closer(&shell, cx), Some((2, Fate::Ended(_)))));
        // What it was is still there, and nothing of what it had now.
        let cells = shell.update(cx, |s, _| {
            let closer = s.processes.closer.as_ref().unwrap();
            [Field::Path, Field::Private].map(|f| crate::shell::values::spoken(&closer.cell(f, 1)))
        });
        assert_eq!(cells, [r"C:\Apps\a.exe".to_owned(), "已结束".to_owned()]);
        shell.update(cx, |s, _| s.processes.closer = None);
    }
}

#[gpui::test]
fn one_that_cannot_be_told_from_another_is_not_chosen_and_nothing_is_done_to_the_one_before(
    cx: &mut TestAppContext,
) {
    let stage = Stage::new();
    let mut all = few();
    all[3].of.id.created = None;
    let (shell, cx, taken) = open(&stage, cx, all);
    in_order(&shell, cx);
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    assert_eq!(chosen(&shell, cx), Some(1));
    key(cx, "end");
    assert_eq!(chosen(&shell, cx), None);
    key(cx, "enter");
    assert_eq!(closer(&shell, cx), None);
    assert_eq!(word(&shell, cx), words::NOT_CHOSEN_UNSURE.text());
    key(cx, "home");
    key(cx, "end");
    key(cx, "menu");
    let acts = shell.update(cx, |s, _| match &s.processes.popup.as_ref().unwrap().what {
        popup::What::Menu { acts, .. } => acts.len(),
        _ => panic!(),
    });
    assert_eq!(acts, 0);
    key(cx, "enter");
    key(cx, "ctrl-c");
    assert_eq!(word(&shell, cx), words::NOTHING_CHOSEN.text());
    assert!(taken.lock().unwrap().is_empty());
}

fn secret() -> Vec<Entry> {
    let mut of = entry(7, "tool\u{202e}.exe", 0);
    details(&mut of, |d| {
        d.command = Shown::Value(outside("tool --password hunter2"));
        d.account = Shown::Value(outside(r"SOMEWHERE\someone"));
        d.path = Shown::Value(outside(r"C:\Users\someone else\tool.exe"));
    });
    of.of.title = Shown::Value(outside("my diary"));
    of.private = Shown::Unavailable(Lack::Administrator);
    vec![of]
}

#[gpui::test]
fn a_row_is_copied_without_what_is_the_persons_own(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, taken) = open(&stage, cx, secret());
    shell.update(cx, |s, cx| {
        for n in 0..COLUMNS.len() - 1 {
            s.show_by([(COLUMN + n, 0)], cx);
        }
        // What is said beside the name is not copied (it was found by its command line).
        s.search_commands(cx);
        s.processes.search.update(cx, |f, cx| f.set("hunter2", cx));
        s.search(cx);
    });
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    key(cx, "ctrl-c");
    let (text, is_private) = next_taken(&shell, cx, &taken);
    assert!(!is_private);
    for never in [
        "hunter2",
        "diary",
        "someone",
        "SOMEWHERE",
        "\u{202e}",
        "符合",
    ] {
        assert!(!text.contains(never), "{never} in {text}");
    }
    let lines: Vec<Vec<&str>> = text
        .split("\r\n")
        .map(|l| l.split('\t').collect())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!((lines[0].len(), lines[1].len()), (17, 17));
    assert_eq!(lines[1][0], "tool[U+202E].exe");
    assert_eq!(lines[1][3], "无法取得");
    assert_eq!(lines[1][10], r"<用户文件夹>\tool.exe");
    let word = word(&shell, cx);
    assert!(
        word.contains("1 处换成了代称") && word.contains("窗口标题、账号"),
        "{word}"
    );
}

#[gpui::test]
fn each_field_is_copied_or_it_is_said_why_not(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, taken) = open(&stage, cx, secret());
    tab_to(&shell, cx, LIST);
    key(cx, "home");
    key(cx, "enter");
    for field in super::closer::Closer::fields(1) {
        let now = shell.update(cx, |s, _| s.processes.closer.as_ref().unwrap().field(1));
        assert_eq!(now, field);
        key(cx, "ctrl-c");
        if field.is_private() {
            let word = word(&shell, cx);
            assert!(word.starts_with("没有复制"), "{word}");
            let is_told = word.contains("使用详细资料里的“复制命令行”");
            assert_eq!(is_told, field == Field::Command);
        } else {
            let (text, _) = next_taken(&shell, cx, &taken);
            for never in ["hunter2", "diary", "someone", "\t", "\n"] {
                assert!(!text.contains(never), "{never} in {text}");
            }
        }
        shell.update(cx, |s, _| s.processes.word = Default::default());
        key(cx, "down");
    }
    assert!(taken.lock().unwrap().is_empty());
}

/// The question that comes, or that there is none.
fn copy_command(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    command: Shown<Outside>,
) -> Option<Question> {
    let mut of = entry(7, "tool.exe", 0);
    details(&mut of, |d| d.command = command);
    give(shell, cx, vec![of]);
    shell.update(cx, |s, _| s.processes.closer = None);
    tab_to(shell, cx, LIST);
    key(cx, "home");
    key(cx, "enter");
    press(shell, cx, "closer-command");
    asks(shell, cx)
}

#[gpui::test]
fn a_command_line_is_copied_as_it_is_or_after_a_question(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, taken) = open(&stage, cx, few());
    let plain = r#""C:\a b\tool.exe" --x "1 2" 你好"#;
    let asked = copy_command(&shell, cx, Shown::Value(outside(plain)));
    assert_eq!(asked, None);
    assert_eq!(next_taken(&shell, cx, &taken), (plain.into(), true));
    let said = word(&shell, cx);
    assert!(said.contains("密码") && !said.contains("tool"), "{said}");

    let odd = "tool\n\u{202e}x";
    for (answer, expected) in [
        (controls::CANCEL, None),
        (controls::OTHER, Some("tool[U+000A][U+202E]x")),
        (controls::CONFIRM, Some(odd)),
    ] {
        let asked = copy_command(&shell, cx, Shown::Value(outside(odd)));
        assert!(matches!(asked, Some(Question::CopyCommand(_))));
        assert_eq!(at(&shell, cx), controls::CANCEL);
        // It is gone while the person thinks, and what is copied is what was asked about.
        give(&shell, cx, vec![again(7, "tool.exe", 0)]);
        wait(&shell, cx);
        press(&shell, cx, answer);
        assert_eq!(asks(&shell, cx), None);
        match expected {
            Some(text) => assert_eq!(next_taken(&shell, cx, &taken), (text.into(), true)),
            None => {
                std::thread::sleep(Duration::from_millis(50));
                assert!(taken.lock().unwrap().is_empty());
            }
        }
    }

    copy_command(&shell, cx, Shown::Value(outside("a\0b")));
    let all = names(&shell, cx);
    assert!(!all.contains(&controls::CONFIRM.to_owned()), "{all:?}");
    assert!(all.contains(&controls::OTHER.to_owned()));
    key(cx, "escape");

    let cut = Outside::new(&"tool\n1234".encode_utf16().collect::<Vec<_>>(), 6);
    let Some(Question::CopyCommand(of)) = copy_command(&shell, cx, Shown::Value(cut)) else {
        panic!()
    };
    let (what, _, _) = of.words();
    assert!(
        what.contains("已截短") && what.contains("1 个换行"),
        "{what}"
    );
    key(cx, "escape");
    assert!(taken.lock().unwrap().is_empty());

    for none in [
        Shown::Reading,
        Shown::Unavailable(Lack::Administrator),
        Shown::Value(Outside::default()),
    ] {
        let mut of = entry(7, "tool.exe", 0);
        details(&mut of, |d| d.command = none);
        give(&shell, cx, vec![of]);
        assert!(!names(&shell, cx).contains(&"closer-command".to_owned()));
    }
}

/// A screen reader can put the keyboard anywhere.
#[gpui::test]
fn the_keyboard_stays_in_the_question(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    copy_command(&shell, cx, Shown::Value(outside("a\nb")));
    for behind in [SEARCH, LIST, closer::FIELDS] {
        shell.update_in(cx, |s, window, cx| s.focus_on(behind, window, cx));
        next_frame(&shell, cx);
        assert_eq!(at(&shell, cx), controls::CANCEL, "{behind}");
    }
    assert!(matches!(asks(&shell, cx), Some(Question::CopyCommand(_))));
    key(cx, "escape");
    // The same goes for what is over the page.
    press(&shell, cx, "processes-columns");
    let was = at(&shell, cx);
    shell.update_in(cx, |s, window, cx| s.focus_on(SEARCH, window, cx));
    next_frame(&shell, cx);
    assert_eq!(at(&shell, cx), was);
}

#[gpui::test]
fn what_is_paused_stays_and_says_so(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    in_order(&shell, cx);
    press(&shell, cx, "processes-pause");
    press(&shell, cx, "page-settings");
    press(&shell, cx, "page-processes");
    assert_eq!(shown(&shell, cx), [1, 2, 3, 4]);
    assert!(shell.update(cx, |s, _| s.paused().is_some()));
    press(&shell, cx, "processes-pause");
    // Until something new has come it is still of the past.
    assert!(shell.update(cx, |s, _| s.paused().is_some()));
    give(&shell, cx, few().split_off(1));
    assert!(shell.update(cx, |s, _| s.paused().is_none()));
    assert_eq!(shown(&shell, cx), [2, 3, 4]);
}

#[gpui::test]
fn what_is_old_is_not_shown_again(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    in_order(&shell, cx);
    tab_to(&shell, cx, LIST);
    key(cx, "end");
    key(cx, "enter");
    let old = |shell: &Entity<Shell>, cx: &mut VisualTestContext, ago: u64| {
        shell.update(cx, |s, cx| {
            let at = Instant::now() - Duration::from_secs(ago);
            let all = few();
            let of = Snapshot::new(all, vec![], 0, at, 0);
            s.show_processes(Shown::Value(Arc::new(of)), cx);
        });
    };
    let turn = |cx: &mut VisualTestContext, is_away: bool| {
        shell.update_in(cx, |s, window, cx| {
            s.take(Letter::News(News::Minimized(is_away)), window, cx);
        });
        cx.run_until_parked();
    };
    old(&shell, cx, 3);
    turn(cx, true);
    turn(cx, false);
    assert_eq!(shown(&shell, cx), [1, 2, 3, 4], "it is not old yet");
    old(&shell, cx, 7);
    turn(cx, true);
    turn(cx, false);
    assert!(shown(&shell, cx).is_empty());
    let cell = shell.update(cx, |s, _| {
        let closer = s.processes.closer.as_ref().unwrap();
        crate::shell::values::spoken(&closer.cell(Field::Private, 1))
    });
    assert_eq!(cell, words::READING_WHY.text());
    give(&shell, cx, few());
    assert_eq!(chosen(&shell, cx), Some(4), "it is still that one");
}

#[gpui::test]
fn it_is_said_when_the_chosen_one_ended_while_nothing_was_known(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    in_order(&shell, cx);
    shell.update(cx, |s, cx| s.press_row(&Key::Process(id(2)), cx));
    for _ in 0..2 {
        shell.update(cx, |s, cx| {
            s.show_processes(Shown::Unavailable(Lack::NoAnswer), cx);
        });
    }
    give(&shell, cx, vec![entry(1, "top.exe", 0)]);
    let start = words::LOST_ENDED.text();
    let start = start.split('{').next().unwrap();
    let said = word(&shell, cx);
    assert!(said.starts_with(start) && said.contains("a.exe"), "{said}");
}

/// The last that was asked for is what is in the clipboard in the end.
#[gpui::test]
fn what_is_copied_last_stays(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, taken) = open(&stage, cx, few());
    in_order(&shell, cx);
    let to = taken.clone();
    shell.update(cx, |s, cx| {
        s.processes.clipboard = Arc::new(move |text, is_private| {
            // The one that is asked for first takes longer.
            if !is_private {
                std::thread::sleep(Duration::from_millis(100));
            }
            let text = String::from_utf16_lossy(text);
            to.lock().unwrap().push((text, is_private));
            true
        });
        s.press_row(&Key::Process(id(2)), cx);
        s.copy_row(cx);
        s.copy_command_line("a.exe --run".encode_utf16().collect());
    });
    let end = Instant::now() + Duration::from_secs(20);
    while taken.lock().unwrap().len() < 2 {
        assert!(Instant::now() < end, "not both");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(taken.lock().unwrap()[1].1);
}

#[gpui::test]
fn a_wide_column_is_shown_from_its_name_on(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    let path = COLUMNS.iter().position(|f| *f == Field::Path);
    shell.update_in(cx, |s, window, cx| {
        s.show_by([(COLUMN + path.unwrap() - 1, 0)], cx);
        s.widen(Field::Path, 60., window, cx);
    });
    cx.simulate_resize(gpui::size(px(640.), px(480.)));
    tab_to(&shell, cx, "title-path");
    next_frame(&shell, cx);
    // Behind five columns, which are all to the left of the window now.
    let (aside, before) = shell.update(cx, |s, _| {
        let others = s.settings.columns().into_iter().skip(1);
        let others = others.take_while(|f| *f != Field::Path);
        (
            s.processes.aside,
            others.map(|f| s.processes.width(f)).sum::<f32>(),
        )
    });
    let rem = cx.update(|window, _| window.rem_size());
    assert_eq!(aside, rem * before);
}

#[gpui::test]
fn a_search_that_finds_nothing_says_so_and_one_too_long_changes_nothing(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    key(cx, "ctrl-f");
    type_in(cx, "nothing like it");
    assert!(shown(&shell, cx).is_empty());
    assert!(names(&shell, cx).contains(&"processes-none-clear".to_owned()));
    cx.executor().advance_clock(TYPED);
    cx.run_until_parked();
    assert_eq!(
        shell.update(cx, |s, _| s.aloud.said().clone()),
        words::NONE_FOUND.text()
    );
    shell.update_in(cx, |s, window, cx| {
        s.processes.search.update(cx, |f, cx| {
            f.select_all(cx);
            f.replace_text_in_range(None, &"x".repeat(257), window, cx);
        });
    });
    cx.run_until_parked();
    let text = shell.update(cx, |s, cx| s.processes.search.read(cx).text().to_owned());
    assert_eq!(text, "nothing like it");
    assert!(word(&shell, cx).contains("257"));
    key(cx, "escape");
    assert!(!shown(&shell, cx).is_empty());
    assert_eq!(at(&shell, cx), SEARCH);
}

#[gpui::test]
fn how_many_were_found_is_not_said_of_another_page(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    key(cx, "ctrl-f");
    type_in(cx, "nothing like it");
    press(&shell, cx, "page-about");
    let before = shell.update(cx, |s, _| s.aloud.said().clone());
    cx.executor().advance_clock(TYPED * 2);
    cx.run_until_parked();
    assert_eq!(shell.update(cx, |s, _| s.aloud.said().clone()), before);
}

#[gpui::test]
fn how_it_is_shown_is_kept_and_the_rest_is_not(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    in_order(&shell, cx);
    shell.update_in(cx, |s, window, cx| {
        let path = COLUMNS.iter().position(|c| *c == Field::Path);
        s.show_by([(COLUMN + path.unwrap() - 1, 0)], cx);
        s.widen(Field::Path, 33., window, cx);
        s.search_commands(cx);
        s.processes.search.update(cx, |f, cx| f.set("a", cx));
        s.search(cx);
    });
    until(&shell, cx, |s| !s.settings.has_changes());
    shell.update_in(cx, |s, window, cx| assert!(s.may_close(window, cx)));
    until_written(&stage);
    let folder = stage.folder();
    let kept = std::fs::read_to_string(folder.path().join("settings.json")).unwrap();
    for is in ["\"list\"", "\"pid\"", "\"rising\"", "processes_show_path"] {
        assert!(kept.contains(is), "{is} in {kept}");
    }
    let frame = Frame::read(&folder).unwrap();
    assert_eq!(frame.columns.get("path"), Some(&33.));
}

/// The frame is written as the window closes.
fn until_written(stage: &Stage) {
    let is_written = in_time(|| Frame::read(&stage.folder()).is_some());
    assert!(is_written, "it is not written");
}

#[gpui::test]
fn the_smallest_window_with_the_largest_text_has_room_for_all(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx, _) = open(&stage, cx, few());
    shell.update_in(cx, |s, window, cx| {
        s.look.text = 2.25;
        s.dress(window);
        cx.notify();
    });
    cx.simulate_resize(gpui::size(px(640.), px(480.)));
    shell.update_in(cx, |s, window, cx| {
        s.open_row(&Key::Process(id(4)), false, window, cx);
    });
    for name in [
        SEARCH,
        "title-cards",
        LIST,
        closer::FIELDS,
        "processes-columns",
    ] {
        tab_to(&shell, cx, name);
        next_frame(&shell, cx);
    }
    let (list, page) = shell.update(cx, |s, _| {
        let list = s.processes.list.0.borrow().base_handle.bounds();
        (list, s.page_scroll.clone())
    });
    assert!(
        page.max_offset().y > px(0.),
        "the page is longer than the window"
    );
    assert!(list.size.height > px(16. * 2.25 * 4.), "{list:?}");
    // The title the keyboard came to is in sight.
    tab_to(&shell, cx, "title-cards");
    next_frame(&shell, cx);
    assert!(shell.update(cx, |s, _| s.processes.aside) > px(0.));
}

#[test]
fn why_there_is_no_answer_is_said_as_a_sentence_after_it() {
    use crate::processes::field::{Part, State};
    let answer = vec![
        Part::Own(words::UNSURE.text()),
        Part::State(State::Unavailable(crate::source::Lack::Denied)),
    ];
    let said = crate::shell::values::spoken(&answer);
    assert_eq!(said, "无法确认，无法取得：Windows 拒绝");
}

#[gpui::test]
fn they_are_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let stage = Stage::new();
        let (shell, cx, _) = open(&stage, cx, few());
        let all = in_english(cx);
        assert!(all.contains("4 processes"), "{all}");
        in_order(&shell, cx);
        tab_to(&shell, cx, LIST);
        key(cx, "home");
        key(cx, "enter");
        let all = in_english(cx);
        assert!(all.contains("PID: 1"), "{all}");
        key(cx, "escape");
        for opens in ["processes-more", "processes-columns"] {
            press(&shell, cx, opens);
            in_english(cx);
            key(cx, "escape");
        }
        key(cx, "ctrl-f");
        cx.simulate_input("a.exe");
        cx.run_until_parked();
        assert!(in_english(cx).contains("2 of 4 processes"));
    });
}

/// What keeps its words is told of another language, and keeps what was typed.
#[gpui::test]
fn the_window_goes_over_to_another_language(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let (shell, cx) = stage.start(cx);
    press(&shell, cx, "page-processes");
    key(cx, "ctrl-f");
    cx.simulate_input("abc");
    key(cx, "shift-left");
    let before = at(&shell, cx);
    lang::with(lang::Lang::En, || {
        goes_over(&shell, cx);
        assert_eq!(at(&shell, cx), before);
        cx.simulate_input("d");
        let typed = shell.update(cx, |s, cx| s.processes.search.read(cx).text().to_owned());
        assert_eq!(typed, "abd", "what was selected still is");
        assert!(in_english(cx).contains("Search names, paths, window titles"));
    });
}
