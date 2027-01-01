//! The release program run by FinalTools' own host (`ft-plugin-run`): a line is put down with one Enter, what is due comes up in a
//! process of its own without a panel, and while nothing is due it is small.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::process::AskFrom;
use ft_plugin_guest::core::settings::Value;
use ft_plugin_guest::core::ui::{Event, Kind, Tree};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use todo::day::{Day, Moment};
use todo::tasks::{Book, Draft, Due, Now, Store};
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible,
};

/// The program, built once per test run.
fn program() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| build("todo"))
}

/// One after the other: what is counted and measured is their own.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What it may have for itself while nothing goes on.
const IDLE: u64 = 10 << 20;

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < Duration::from_secs(40), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The processes that this one started.
fn children(of: u32) -> Vec<u32> {
    let mut all = vec![];
    // SAFETY: `entry` says how long it is and outlives the calls, and the handle is closed once.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(list, &mut entry).is_ok();
        while more {
            if entry.th32ParentProcessID == of {
                all.push(entry.th32ProcessID);
            }
            more = Process32NextW(list, &mut entry).is_ok();
        }
        let _ = CloseHandle(list);
    }
    all
}

/// The window of a process that is to be seen, if it has one.
fn window(of: u32) -> Option<isize> {
    struct Wanted(u32, Option<isize>);
    unsafe extern "system" fn look(window: HWND, to: LPARAM) -> BOOL {
        // SAFETY: `to` is the `Wanted` of the caller, who waits.
        unsafe {
            let wanted = &mut *(to.0 as *mut Wanted);
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            if process == wanted.0 && IsWindowVisible(window).as_bool() {
                wanted.1 = Some(window.0 as isize);
            }
        }
        true.into()
    }
    let mut wanted = Wanted(of, None);
    // SAFETY: `wanted` outlives the call.
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut wanted as isize)) };
    wanted.1
}

/// One thing to be done at that moment, and no sound.
fn book(due: Due) -> Book {
    let mut book = Book::default();
    book.settings.sound = false;
    let now = Now {
        wall: Moment {
            day: Day(0),
            minute: 0,
        },
        unix: 1,
    };
    let draft = Draft {
        title: "测试用的待办，马上消失".into(),
        due,
        repeats: false,
    };
    book.add("one".into(), &draft, now);
    book
}

fn at(year: i32) -> Due {
    Due {
        minute: Some(9 * 60),
        ..Due::on(Day::new(year, 1, 5).unwrap())
    }
}

fn tree(actions: &[Action]) -> &Tree {
    let tree = actions.iter().rev().find_map(|a| match a {
        Action::Ui(tree) => Some(tree),
        _ => None,
    });
    tree.expect("a panel")
}

#[test]
fn a_line_is_put_down_with_one_enter_and_is_there_the_next_time() {
    let _alone = alone();
    let mut run = Run::start(program(), |_| ());
    let text = "明天下午3点 给小王回电话";
    let mut number = None;
    let actions = run.tell(|h| number = h.ask(text, AskFrom::Keyword));
    let answer = actions.iter().find_map(|a| match a {
        Action::Answer { ask, answer } if Some(*ask) == number => answer.clone(),
        _ => None,
    });
    let answer = answer.expect("an answer");
    assert_eq!(
        (&*answer.title, &*answer.text),
        ("给小王回电话", "明天 15:00 提醒")
    );
    run.tell(|h| h.open_from(number, Some(Record::Empty)));
    let actions = run.tell(|h| h.input(text));
    let Some(Kind::List { rows }) = tree(&actions).find("later").map(|n| &n.kind) else {
        panic!("{actions:?}");
    };
    assert_eq!(
        (&*rows[0].title, &*rows[0].subtitle),
        ("给小王回电话", "明天 15:00")
    );
    println!("at work: {} KiB", run.memory() >> 10);
    run.tell(|h| h.close());
    // All that reads a line is there by now, and the clock waits for tomorrow.
    std::thread::sleep(Duration::from_secs(1));
    println!("after a line: {} KiB", run.memory() >> 10);
    assert!(run.memory() < IDLE);
    run.quit_and(|own| {
        let (book, _) = Store::new(own).load().unwrap();
        assert_eq!(book.tasks.len(), 1);
    });
}

#[test]
fn what_was_missed_comes_up_by_itself_and_goes_when_it_is_done() {
    let _alone = alone();
    // SAFETY: takes nothing and has no conditions.
    let before = unsafe { GetForegroundWindow() };
    let mut run = Run::start(program(), |own| {
        Store::new(own).save(&book(at(2020))).unwrap();
    });
    let pid = run.pid();
    until("the card", || {
        children(pid).iter().any(|c| window(*c).is_some())
    });
    let card = children(pid)[0];
    // It has found its place once it is no longer as it was opened, at the right edge and with the keyboard left where it was.
    until("its place", || {
        let mut at = RECT::default();
        let found = window(card).map(|w| HWND(w as _));
        // SAFETY: `at` outlives the call.
        found.is_some_and(|w| unsafe { GetWindowRect(w, &mut at) }.is_ok()) && at.left > 0
    });
    // SAFETY: as above.
    let now = unsafe { GetForegroundWindow() };
    assert_ne!(window(card), Some(now.0 as isize), "before: {before:?}");
    run.tell(|h| h.open(Some(Record::Empty)));
    let (list, row) = ("late".into(), "one".into());
    run.tell(|h| h.event(Event::RowClicked { list, row }));
    until("the card is gone", || children(pid).is_empty());
    run.quit_and(|own| {
        let (book, _) = Store::new(own).load().unwrap();
        assert!(book.tasks[0].done.is_some());
    });
}

#[test]
fn it_ends_with_a_card_up_and_leaves_no_process() {
    let _alone = alone();
    let run = Run::start(program(), |own| {
        Store::new(own).save(&book(at(2020))).unwrap();
    });
    let pid = run.pid();
    until("the card", || !children(pid).is_empty());
    run.quit();
    until("no process", || children(pid).is_empty());
}

#[test]
fn it_is_small_while_it_waits() {
    let _alone = alone();
    let mut run = Run::start(program(), |own| {
        Store::new(own).save(&book(at(2999))).unwrap();
    });
    std::thread::sleep(Duration::from_secs(1));
    println!("waiting: {} KiB", run.memory() >> 10);
    assert!(run.memory() < IDLE);
    let actions = run.tell(|h| h.open_settings(1, Some(Record::Empty)));
    assert!(actions.iter().any(|a| matches!(a, Action::Settings { .. })));
    run.tell(|h| assert_eq!(h.set("remind", Value::On(false)), None));
    run.quit_and(|own| {
        let (book, _) = Store::new(own).load().unwrap();
        assert!(!book.settings.remind);
    });
}
