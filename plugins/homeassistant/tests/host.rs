//! The release program run by FinalTools' own host (`ft-plugin-run`), with the Home Assistant of the tests. Nothing comes up on
//! the screen: only FinalTools shows the window that stands in its panel, and here nobody does.
#![cfg(windows)]

mod house;

use std::time::{Duration, Instant};

use ft_plugin_guest::core::settings::{Page, Value};
use ft_plugin_guest::core::ui::{Event, Kind};
use ft_plugin_run::host::{Action, Record};
use ft_plugin_run::{build, Run};
use homeassistant::kept::Folder;
use house::{furnished, House};
use serde_json::json;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, GetWindowThreadProcessId, IsWindow, IsWindowVisible, GWL_EXSTYLE,
    WS_EX_NOACTIVATE,
};

const LONG: Duration = Duration::from_secs(15);

/// The window that is the panel, once FinalTools is told of one.
fn window(run: &mut Run, actions: &[Action]) -> HWND {
    let of = |action: &Action| match action {
        Action::Ui(tree) => match tree.root.kind {
            Kind::Window { window, back, .. } => {
                assert!(!back, "Esc closes the panel");
                Some(HWND(window as usize as _))
            }
            _ => panic!("{tree:?}"),
        },
        _ => None,
    };
    let told = actions.iter().find_map(of);
    told.unwrap_or_else(|| {
        let action = run.wait(LONG, |action| of(action).is_some());
        of(&action).unwrap()
    })
}

/// It is one of this process that FinalTools can show, and has not been shown by anybody else.
fn is_ready(window: HWND, run: &Run) {
    let mut of = 0;
    // SAFETY: the number outlives the call that writes it.
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut of)) };
    assert_eq!(of, run.pid());
    // SAFETY: no pointers.
    let (seen, style) = unsafe {
        (
            IsWindowVisible(window).as_bool(),
            GetWindowLongPtrW(window, GWL_EXSTYLE),
        )
    };
    assert!(!seen, "only FinalTools shows it");
    assert_ne!(style & WS_EX_NOACTIVATE.0 as isize, 0);
}

fn calls(house: &House, many: usize) {
    let end = Instant::now() + LONG;
    while house.state().calls.len() < many {
        assert!(Instant::now() < end, "Home Assistant was not asked");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn it_turns_a_light_on_and_ends() {
    let exe = build("homeassistant");
    let house = furnished();
    let account = house.account();
    let began = Instant::now();
    let mut run = Run::start(&exe, |path| {
        assert!(Folder::new(path).keep_account(&account));
    });
    // As FinalTools does when somebody types `ha 客厅电视灯带` and presses Enter, once.
    let text = "客厅电视灯带";
    let mut actions = run.tell(|h| h.open(Some(Record::Empty)));
    actions.extend(run.tell(|h| h.input(text)));
    actions.extend(run.tell(|h| h.event(Event::Entered { text: text.into() })));
    let window = window(&mut run, &actions);
    println!("the window was there after {:?}", began.elapsed());
    is_ready(window, &run);
    calls(&house, 1);
    println!("the light was on after {:?}", began.elapsed());
    println!("{} MB", run.memory() >> 20);
    // What was pressed last is done all the same when the panel goes at once.
    let key = "enter".into();
    let (ctrl, alt, shift, win, held) = Default::default();
    run.tell(|h| {
        h.event(Event::Key {
            key,
            ctrl,
            alt,
            shift,
            win,
            held,
        })
    });
    run.tell(|h| h.close());
    calls(&house, 2);
    let call = house.state().calls[0].clone();
    assert_eq!(
        (&call["service"], &call["target"]["entity_id"]),
        (&json!("turn_on"), &json!("light.tv"))
    );
    assert_eq!(house.state().calls[1]["target"], call["target"]);
    run.quit_and(|folder| {
        let kept = std::fs::read_dir(folder).unwrap();
        let kept: Vec<_> = kept.map(|f| f.unwrap().file_name()).collect();
        assert_eq!(kept, ["account.bin"], "and nothing is left over");
    });
    // SAFETY: no pointers.
    assert!(!unsafe { IsWindow(Some(window)) }.as_bool());
}

#[test]
fn who_has_no_account_signs_in_there_and_it_opens_again() {
    let (mut run, actions) = Run::open(&build("homeassistant"), Record::Empty);
    let first = window(&mut run, &actions);
    is_ready(first, &run);
    run.tell(|h| h.close());
    let actions = run.tell(|h| h.open(Some(Record::Empty)));
    let second = window(&mut run, &actions);
    is_ready(second, &run);
    run.tell(|h| h.close());
    run.quit();
}

/// The last page of the settings that was sent.
fn page(seen: &[Action]) -> &Page {
    let page = seen.iter().rev().find_map(|a| match a {
        Action::Settings { page, .. } => Some(&**page),
        _ => None,
    });
    page.expect("a page")
}

#[test]
fn who_signs_out_in_the_settings_is_out_everywhere() {
    let house = furnished();
    let account = house.account();
    let mut run = Run::start(&build("homeassistant"), |path| {
        assert!(Folder::new(path).keep_account(&account));
    });
    let seen = run.tell(|h| h.open_settings(1, Some(Record::Empty)));
    assert!(page(&seen).row("sign-out").is_some());
    let seen = run.tell(|h| assert_eq!(h.set("sign-out", Value::Pressed), None));
    assert!(page(&seen).trouble.is_none() && page(&seen).row("sign-in").is_some());
    // The person leaves at once, and it is told all the same.
    run.tell(|h| h.close_settings());
    run.quit_and(|folder| assert!(!folder.join("account.bin").exists()));
    assert!(house.state().signed_out);
}

#[test]
fn it_ends_at_once_when_nobody_waits_for_the_window() {
    let mut run = Run::start(&build("homeassistant"), |_| ());
    run.tell(|h| h.open(Some(Record::Empty)));
    run.quit();
}
