//! A person at windows that are not on the screen, and what is said of what they do.

use std::cell::RefCell;

use gpui::{
    point, Entity, EntityInputHandler, ExternalPaths, Focusable, Modifiers, TestAppContext,
    VisualTestContext,
};

use super::board::Page;
use super::field::Field;
use super::*;
use crate::scene::{Board, Card, Look, Meeting, Peer, PeerState};

type Heard = Rc<RefCell<Vec<Act>>>;

fn hear() -> (Heard, Say) {
    let heard = Heard::default();
    let to = heard.clone();
    (heard, Rc::new(move |act| to.borrow_mut().push(act)))
}

fn said(heard: &Heard) -> Vec<Act> {
    std::mem::take(&mut *heard.borrow_mut())
}

fn peer(id: u64, state: PeerState) -> Peer {
    Peer {
        id,
        name: format!("设备 {id}"),
        model: "iPhone".into(),
        look: Look::Phone,
        secure: id != 4,
        state,
    }
}

fn board(peers: Vec<Peer>) -> Board {
    Board {
        raised: 1,
        alias: "书房".into(),
        receive: true,
        peers,
        ..Board::default()
    }
}

fn pick(id: u64) -> Pick {
    Pick {
        id,
        path: "Z:\\nowhere\\a.jpg".into(),
        name: "a.jpg".into(),
        size: 1,
        files: None,
    }
}

fn open(
    board: Board,
    picks: Vec<Pick>,
    cx: &mut TestAppContext,
) -> (Entity<BoardView>, Heard, &mut VisualTestContext) {
    let (heard, say) = hear();
    let (view, cx) = cx.add_window_view(|window, cx| {
        let closed = Rc::new(Cell::new(u64::MAX));
        let mut view = BoardView::new(board, Arc::new(picks), say, closed, None, window, cx);
        view.begin(window, cx);
        view
    });
    cx.simulate_resize(size(px(board::WIDE), px(board::HIGH)));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (view, heard, cx)
}

fn tell(view: &Entity<BoardView>, board: Board, cx: &mut VisualTestContext) {
    view.update_in(cx, |view, window, cx| view.told(board, window, cx));
    cx.run_until_parked();
}

fn click(x: f32, y: f32, cx: &mut VisualTestContext) {
    cx.simulate_click(point(px(x), px(y)), Modifiers::none());
    cx.run_until_parked();
}

/// The button of a device that is there alone.
fn press(cx: &mut VisualTestContext) {
    click(board::WIDE - 55., 82., cx);
}

fn text(field: &Entity<Field>, cx: &mut VisualTestContext) -> String {
    field.update(cx, |f, _| f.text().to_owned())
}

#[gpui::test]
fn a_text_is_typed_and_sent(cx: &mut TestAppContext) {
    let (view, heard, cx) = open(board(vec![peer(7, PeerState::Idle)]), vec![], cx);
    // Nothing is there to be sent: the button is for choosing it then, and the keys do nothing.
    cx.simulate_keystrokes("ctrl-enter");
    assert!(!cx.did_prompt_for_paths());
    press(cx);
    assert!(cx.did_prompt_for_paths());
    assert_eq!(said(&heard), []);
    cx.simulate_input("你好");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("x");
    assert_eq!(said(&heard).last(), Some(&Act::Words("你好\nx".into())));
    cx.simulate_keystrokes("ctrl-enter");
    press(cx);
    assert_eq!(said(&heard), [Act::Send(7), Act::Send(7)]);
    // It stays, and can be taken back.
    let words = view.update(cx, |v, _| v.words.clone());
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&words, cx), "你好\n");
    // The button does what the state needs.
    let at = PeerState::Moving {
        id: 9,
        at: (1, 2),
        part: 0.5,
    };
    let failed = PeerState::Failed {
        id: 10,
        some: false,
        short: "没有发送 · 重试".into(),
        why: "连接断了".into(),
    };
    said(&heard);
    for (state, act) in [
        (PeerState::Waiting(8), Act::Cancel(8)),
        (at, Act::Cancel(9)),
        (failed, Act::Again(10)),
        (PeerState::Done, Act::Send(7)),
    ] {
        tell(&view, board(vec![peer(7, state)]), cx);
        press(cx);
        assert_eq!(said(&heard), [act]);
    }
}

#[gpui::test]
fn with_several_devices_one_is_pressed(cx: &mut TestAppContext) {
    let two = || vec![peer(1, PeerState::Idle), peer(4, PeerState::Idle)];
    let (view, heard, cx) = open(board(two()), vec![pick(1)], cx);
    // Which one is not guessed.
    cx.simulate_keystrokes("ctrl-enter");
    assert_eq!(said(&heard), []);
    click(board::WIDE / 2. + 63., 90., cx);
    assert_eq!(said(&heard), [Act::Send(4)]);
    // Any number is drawn, and of files as well.
    let states = [
        PeerState::Waiting(1),
        PeerState::Done,
        PeerState::Pin { id: 3, wrong: true },
    ];
    let many = (1..9).map(|id| peer(id, states[id as usize % 3].clone()));
    tell(&view, board(many.collect()), cx);
    for count in [2, 3, 4, 5, 7, 500, 0] {
        let picks = Arc::new((0..count).map(pick).collect());
        view.update_in(cx, |v, window, cx| v.chosen(picks, window, cx));
        cx.run_until_parked();
    }
    tell(&view, board(vec![]), cx);
}

fn wheel(x: f32, y: f32, by: f32, cx: &mut VisualTestContext) {
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(x), px(y)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(by))),
        ..Default::default()
    });
    cx.run_until_parked();
}

#[gpui::test]
fn many_devices_are_a_row_that_is_moved(cx: &mut TestAppContext) {
    let idle = |id| peer(id, PeerState::Idle);
    let (view, heard, cx) = open(board((1..=8).map(idle).collect()), vec![pick(1)], cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let sent = |x, cx: &mut VisualTestContext| {
        click(x, 90., cx);
        said(&heard)
    };
    assert_eq!(sent(61., cx), [Act::Send(1)]);
    // The round button at the end, which does not send to the one under it.
    assert_eq!(sent(board::WIDE - 22., cx), []);
    assert_eq!(sent(61., cx), [Act::Send(4)]);
    assert_eq!(sent(board::WIDE - 22., cx), []);
    // It is at its end, where there is no button any more.
    assert_eq!(sent(board::WIDE - 22., cx), [Act::Send(8)]);
    // The usual wheel moves it as well.
    wheel(200., 90., 5000., cx);
    assert_eq!(sent(61., cx), [Act::Send(1)]);
    // Who wants a PIN is brought into sight, and the box is under it.
    let mut peers: Vec<_> = (1..=8).map(idle).collect();
    peers[6].state = PeerState::Pin {
        id: 5,
        wrong: false,
    };
    tell(&view, board(peers), cx);
    cx.simulate_input("12");
    click(board::WIDE - 60., 256., cx);
    assert_eq!(said(&heard), [Act::Pin(5, "12".into())]);
}

#[gpui::test]
fn a_long_list_has_a_bar(cx: &mut TestAppContext) {
    let picks = (0..100).map(pick).collect();
    let (view, heard, cx) = open(board(vec![peer(7, PeerState::Idle)]), picks, cx);
    // Its height is known once it was drawn.
    tell(&view, board(vec![peer(7, PeerState::Idle)]), cx);
    let at = |cx: &mut VisualTestContext| view.update(cx, |v, _| v.list_at(100));
    let (first, most, see) = at(cx);
    assert_eq!(first, 0.);
    assert_eq!(most, 4400. - see);
    wheel(200., 300., -440., cx);
    assert_eq!(at(cx).0, 440.);
    // It is taken in its middle, and goes with the pointer wherever that is.
    let top = board::HIGH - 12. - 1. - 54. - see;
    let (left, none) = (gpui::MouseButton::Left, Modifiers::none());
    let x = px(board::WIDE - 12. - 1. - 6.);
    cx.simulate_mouse_down(point(x, px(top + see / 2.)), left, none);
    assert!((at(cx).0 - most / 2.).abs() < 1., "{:?}", at(cx));
    cx.simulate_mouse_move(point(px(100.), px(board::HIGH + 50.)), left, none);
    assert_eq!(at(cx).0, most);
    cx.simulate_mouse_move(point(px(100.), px(0.)), left, none);
    assert_eq!(at(cx).0, 0.);
    cx.simulate_mouse_up(point(px(100.), px(82.)), left, none);
    cx.simulate_mouse_move(point(px(100.), px(400.)), None, none);
    assert_eq!(at(cx).0, 0.);
    // A press that is over before the next frame does not hold it.
    let on_it = point(x, px(top + see / 2.));
    cx.update(|window, cx| {
        let down = gpui::MouseDownEvent {
            button: left,
            position: on_it,
            click_count: 1,
            ..Default::default()
        };
        window.dispatch_event(gpui::PlatformInput::MouseDown(down), cx);
        let up = gpui::MouseUpEvent {
            button: left,
            position: on_it,
            click_count: 1,
            ..Default::default()
        };
        window.dispatch_event(gpui::PlatformInput::MouseUp(up), cx);
    });
    assert_eq!(view.update(cx, |v, _| v.grip), None);
    assert!((at(cx).0 - most / 2.).abs() < 1., "{:?}", at(cx));
    // Nor do files that went while it was held.
    cx.simulate_mouse_down(on_it, left, none);
    assert!(view.update(cx, |v, _| v.grip).is_some());
    view.update_in(cx, |v, window, cx| {
        v.chosen(Arc::new(vec![pick(1)]), window, cx)
    });
    assert_eq!(view.update(cx, |v, _| v.grip), None);
    let many = Arc::new((0..100).map(pick).collect());
    view.update_in(cx, |v, window, cx| v.chosen(many, window, cx));
    cx.simulate_mouse_up(on_it, left, none);
    // Nothing was carried to the device meanwhile.
    assert_eq!(said(&heard), []);
    // Fewer files than were scrolled past.
    wheel(200., 300., -9000., cx);
    let few = Arc::new((0..9).map(pick).collect());
    view.update_in(cx, |v, window, cx| v.chosen(few, window, cx));
    cx.run_until_parked();
    let (last, most, _) = view.update(cx, |v, _| v.list_at(9));
    assert_eq!(last, most);
}

#[gpui::test]
fn a_pin_is_for_the_device_that_wants_it(cx: &mut TestAppContext) {
    let wants = |id| PeerState::Pin { id, wrong: false };
    let (view, heard, cx) = open(board(vec![peer(1, PeerState::Idle)]), vec![pick(1)], cx);
    tell(&view, board(vec![peer(1, wants(5))]), cx);
    let pin = view.update(cx, |v, _| v.pin.clone());
    // The keyboard is in the box.
    cx.simulate_keystrokes("enter");
    assert_eq!(said(&heard), []);
    cx.simulate_input("12");
    cx.simulate_keystrokes("enter");
    assert_eq!(said(&heard), [Act::Pin(5, "12".into())]);
    let wrong = PeerState::Pin { id: 5, wrong: true };
    tell(&view, board(vec![peer(1, wrong)]), cx);
    assert_eq!(text(&pin, cx), "");
    cx.simulate_input("34");
    // Of another transfer nothing is typed yet.
    tell(&view, board(vec![peer(1, wants(6))]), cx);
    assert_eq!(text(&pin, cx), "");
    cx.simulate_keystrokes("escape");
    assert_eq!(said(&heard), [Act::Cancel(6)]);
}

#[gpui::test]
fn the_pages_lead_back_and_the_window_closes(cx: &mut TestAppContext) {
    let (view, heard, cx) = open(board(vec![]), vec![], cx);
    let page = |cx: &mut VisualTestContext| view.update(cx, |v, _| v.page);
    // The way by an address, beside the words that nobody was found.
    click(board::WIDE - 40., 82., cx);
    assert_eq!(page(cx), Page::Address);
    cx.simulate_input("192.168.1.20");
    cx.simulate_keystrokes("enter");
    assert_eq!(said(&heard), [Act::Meet("192.168.1.20".into())]);
    let mut met = board(vec![peer(1, PeerState::Idle)]);
    met.meeting = Meeting::Met(1);
    tell(&view, met.clone(), cx);
    assert_eq!(page(cx), Page::Main);
    // The settings, where a name is kept when one leaves.
    click(board::WIDE - 60., 24., cx);
    assert_eq!(page(cx), Page::Settings);
    let name = view.update(cx, |v, _| v.name.clone());
    name.update_in(cx, |f, window, cx| {
        f.select_all(cx);
        window.focus(&f.focus_handle(cx), cx);
    });
    cx.simulate_input("客厅");
    cx.simulate_keystrokes("escape");
    assert_eq!(said(&heard), [Act::Name("客厅".into())]);
    assert_eq!(page(cx), Page::Main);
    met.alias = "客厅".into();
    tell(&view, met, cx);
    cx.simulate_keystrokes("escape");
    assert_eq!(said(&heard), [Act::Closed(1)]);
}

#[gpui::test]
fn a_large_paste_is_accepted_or_refused_whole(cx: &mut TestAppContext) {
    let (view, heard, cx) = open(board(vec![]), vec![], cx);
    let words = view.update(cx, |v, _| v.words.clone());
    cx.simulate_input("原文");
    cx.simulate_keystrokes("ctrl-a");
    said(&heard);

    cx.write_to_clipboard(gpui::ClipboardItem::new_string("😀".repeat(50_002)));
    cx.simulate_keystrokes("ctrl-v");
    assert!(view.update(cx, |v, _| v.own_note).is_some());
    assert_eq!(said(&heard), []);
    assert_eq!(text(&words, cx), "原文");

    // The selection survived. Only the characters that will be inserted count.
    let held = format!("{}新\r\n文\t😀", "\u{7f}".repeat(210_000));
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(held));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(view.update(cx, |v, _| v.own_note), None);
    assert_eq!(said(&heard), [Act::Words("新\n文\t😀".into())]);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&words, cx), "原文");
    // Refusing the first paste left no undo step between the paste and typing 文.
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&words, cx), "原");
}

#[gpui::test]
fn a_paste_may_replace_an_already_overlong_name(cx: &mut TestAppContext) {
    let (view, _, cx) = open(board(vec![]), vec![], cx);
    let name = view.update(cx, |v, _| v.name.clone());
    view.update(cx, |v, _| v.page = Page::Settings);
    name.update_in(cx, |f, window, cx| {
        f.set(&"字".repeat(201), cx);
        f.select_all(cx);
        window.focus(&f.focus_handle(cx), cx);
    });
    cx.run_until_parked();
    for n in [202, 201] {
        let held = format!("  {}\r\n\t😀  ", "😀".repeat(n - 1));
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(held));
        cx.simulate_keystrokes("ctrl-v");
    }
    assert_eq!(text(&name, cx), "😀".repeat(201));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&name, cx), "字".repeat(201));
}

#[gpui::test]
fn files_are_pasted_and_dropped(cx: &mut TestAppContext) {
    let (_, heard, cx) = open(board(vec![]), vec![], cx);
    let paths = vec![std::path::PathBuf::from("C:\\a.jpg")];
    let held = ExternalPaths(paths.clone().into());
    let entry = gpui::ClipboardEntry::ExternalPaths(held.clone());
    cx.write_to_clipboard(gpui::ClipboardItem {
        entries: vec![entry],
    });
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(said(&heard), [Act::Take(paths.clone())]);
    // Something was typed last, and the pointer comes with the files.
    let position = point(px(200.), px(200.));
    for event in [
        gpui::FileDropEvent::Entered {
            position,
            paths: held,
        },
        gpui::FileDropEvent::Pending { position },
        gpui::FileDropEvent::Submit { position },
    ] {
        cx.simulate_event(event);
    }
    assert_eq!(said(&heard), [Act::Take(paths)]);
}

#[gpui::test]
fn words_are_composed(cx: &mut TestAppContext) {
    let (view, heard, cx) = open(board(vec![]), vec![], cx);
    let words = view.update(cx, |v, _| v.words.clone());
    cx.simulate_input("我");
    said(&heard);
    words.update_in(cx, |f, window, cx| {
        f.replace_and_mark_text_in_range(None, "ni", None, window, cx);
        f.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
    });
    cx.run_until_parked();
    // It is not the text yet.
    assert_eq!(text(&words, cx), "我");
    assert_eq!(said(&heard), []);
    words.update_in(cx, |f, window, cx| {
        f.replace_text_in_range(None, "你好", window, cx);
    });
    assert_eq!(said(&heard), [Act::Words("我你好".into())]);
}

fn cards(cards: Vec<Card>, cx: &mut TestAppContext) -> (Heard, &mut VisualTestContext) {
    let (heard, say) = hear();
    let (_, cx) = cx.add_window_view(|_, _| Cards::new(cards, say, false));
    cx.simulate_resize(size(px(card::WIDE), px(card::HIGH)));
    cx.run_until_parked();
    (heard, cx)
}

fn ask(secure: bool) -> Card {
    Card {
        id: 3,
        who: "丙".into(),
        look: Look::Phone,
        secure,
        face: Face::Ask {
            names: vec!["a.txt".into()],
            count: 1,
            size: 1,
        },
    }
}

/// Of the two buttons in a card's last row.
const RIGHT: f32 = card::WIDE - 100.;
const LEFT: f32 = card::WIDE - 280.;
const ROW: f32 = card::HIGH - 16. - 1. - 18. - 18.;

#[gpui::test]
fn a_question_is_answered_by_its_buttons_only(cx: &mut TestAppContext) {
    let (heard, cx) = cards(vec![ask(true)], cx);
    cx.simulate_keystrokes("enter space escape");
    assert_eq!(said(&heard), []);
    click(LEFT, ROW, cx);
    click(RIGHT, ROW, cx);
    // For always, once the person agrees.
    click(LEFT, ROW - 41., cx);
    click(RIGHT, ROW, cx);
    let answers = [Answer::No, Answer::Yes, Answer::Always];
    assert_eq!(said(&heard), answers.map(|a| Act::Answer(3, a)));
}

#[gpui::test]
fn one_that_is_not_encrypted_is_asked_each_time(cx: &mut TestAppContext) {
    let (heard, cx) = cards(vec![ask(false)], cx);
    click(LEFT, ROW - 41., cx);
    click(RIGHT, ROW, cx);
    assert_eq!(said(&heard), [Act::Answer(3, Answer::Yes)]);
}

#[gpui::test]
fn a_text_is_copied_and_goes(cx: &mut TestAppContext) {
    let card = Card {
        face: Face::Text("晚上七点".into()),
        ..ask(true)
    };
    let (heard, cx) = cards(vec![card], cx);
    click(RIGHT, ROW, cx);
    let held = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(held.as_deref(), Some("晚上七点"));
    assert_eq!(said(&heard), []);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(said(&heard), [Act::Dismiss(3)]);
}

#[gpui::test]
fn a_long_word_leaves_all_as_it_is(cx: &mut TestAppContext) {
    let (view, heard, cx) = open(board(vec![]), vec![], cx);
    let name = view.update(cx, |v, _| v.name.clone());
    let long = "长".repeat(200);
    name.update_in(cx, |f, window, cx| {
        f.set(&long, cx);
        // In place of one there is no room for two, whichever way they come.
        f.replace_text_in_range(Some(0..1), "二三", window, cx);
        assert_eq!(f.text(), long);
        f.replace_and_mark_text_in_range(Some(0..1), "ab", None, window, cx);
        f.replace_text_in_range(Some(1..2), "二三", window, cx);
        assert_eq!(f.text(), long);
        f.replace_text_in_range(Some(0..1), "二", window, cx);
        assert_eq!(f.text(), format!("二{}", "长".repeat(199)));
    });
    // What was there is there again with one step.
    name.update_in(cx, |f, window, cx| window.focus(&f.focus_handle(cx), cx));
    view.update(cx, |v, _| v.page = Page::Settings);
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&name, cx), long);
    assert_eq!(said(&heard), []);
}

#[gpui::test]
fn the_caret_is_where_the_input_method_has_it(cx: &mut TestAppContext) {
    let (view, _, cx) = open(board(vec![]), vec![], cx);
    let words = view.update(cx, |v, _| v.words.clone());
    cx.simulate_input("我😀");
    words.update_in(cx, |f, window, cx| {
        let mut caret = |f: &mut Field, cx: &mut Context<Field>| {
            f.selected_text_range(false, window, cx).unwrap().range
        };
        assert_eq!(caret(f, cx), 3..3);
        f.compose(None, "ni😀hao", Some(4..4));
        assert_eq!(caret(f, cx), 7..7);
        // Within the word, and what is around it counts.
        f.compose(Some(5..7), "x", Some(0..1));
        assert_eq!(caret(f, cx), 5..6);
        f.compose(None, "nihao", None);
        assert_eq!(caret(f, cx), 8..8);
        f.compose(None, "😀ab", None);
        f.compose(Some(5..6), "中", Some(0..1));
        assert_eq!(caret(f, cx), 5..6);
        assert_eq!(f.marked_text_range(window, cx), Some(3..7));
        let shown = f.text_for_range(0..7, &mut None, window, cx).unwrap();
        assert_eq!(shown, "我😀😀中b");
        assert_eq!(f.text(), "我😀");
    });
}

#[gpui::test]
fn the_keyboard_stays_with_the_pin(cx: &mut TestAppContext) {
    let wants = PeerState::Pin {
        id: 5,
        wrong: false,
    };
    let (view, heard, cx) = open(board(vec![peer(1, wants)]), vec![], cx);
    // Files come, and the settings were looked at.
    let picks = Arc::new(vec![pick(1)]);
    view.update_in(cx, |v, window, cx| v.chosen(picks, window, cx));
    cx.run_until_parked();
    click(board::WIDE - 60., 24., cx);
    cx.simulate_keystrokes("escape");
    cx.simulate_input("12");
    cx.simulate_keystrokes("enter");
    assert_eq!(said(&heard), [Act::Pin(5, "12".into())]);
}

/// From the files to the device that is there alone.
fn carry(cx: &mut VisualTestContext) {
    let from = point(px(200.), px(300.));
    let to = point(px(board::WIDE / 2.), px(82.));
    let (left, none) = (gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_down(from, left, none);
    cx.simulate_mouse_move(from + point(px(0.), px(20.)), left, none);
    cx.simulate_mouse_move(to, left, none);
    cx.simulate_mouse_up(to, left, none);
    cx.run_until_parked();
}

#[gpui::test]
fn files_are_carried_to_a_device(cx: &mut TestAppContext) {
    let failed = PeerState::Failed {
        id: 10,
        some: true,
        short: "1 个失败 · 重试".into(),
        why: "连接断了".into(),
    };
    // A few, and a list of them.
    let (view, heard, cx) = open(board(vec![]), vec![pick(1)], cx);
    for count in [1, 9] {
        let picks = Arc::new((0..count).map(pick).collect());
        view.update_in(cx, |v, window, cx| v.chosen(picks, window, cx));
        for (state, acts) in [
            (PeerState::Idle, vec![Act::Send(7)]),
            (PeerState::Done, vec![Act::Send(7)]),
            // What is there already is not sent again.
            (failed.clone(), vec![Act::Again(10)]),
            (PeerState::Waiting(8), vec![]),
        ] {
            tell(&view, board(vec![peer(7, state.clone())]), cx);
            carry(cx);
            assert_eq!(said(&heard), acts, "{count} {state:?}");
        }
    }
    // By the keyboard once more as well, but nothing is cancelled so.
    for (state, acts) in [
        (PeerState::Done, vec![Act::Send(7)]),
        (PeerState::Waiting(8), vec![]),
    ] {
        tell(&view, board(vec![peer(7, state)]), cx);
        cx.simulate_keystrokes("ctrl-enter");
        assert_eq!(said(&heard), acts);
    }
}

#[gpui::test]
fn cards_that_find_no_room_are_scrolled_to(cx: &mut TestAppContext) {
    let numbered = |id| Card { id, ..ask(false) };
    let (heard, cx) = cards((1..=5).map(numbered).collect(), cx);
    // The newest is in sight, and the first one can be.
    click(RIGHT, ROW, cx);
    assert_eq!(said(&heard), [Act::Answer(5, Answer::Yes)]);
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(RIGHT), px(100.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(5000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let mut hit = Vec::new();
    for y in (40..card::HIGH as i32).step_by(8) {
        click(RIGHT, y as f32, cx);
        hit.extend(said(&heard));
    }
    assert!(hit.contains(&Act::Answer(1, Answer::Yes)), "{hit:?}");
}

#[gpui::test]
fn cards_and_devices_are_said_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let with = |face| Card {
            who: "Anna’s iPhone".into(),
            face,
            ..ask(true)
        };
        let over = |out| Face::Over {
            what: "a.txt".into(),
            out,
            at: None,
        };
        let broken = |out| Face::Broken {
            why: "The connection was lost".into(),
            out,
            at: None,
        };
        let coming = Face::Coming {
            transfer: 1,
            what: "3 files".into(),
            part: 0.456,
        };
        for (face, title, about) in [
            (
                ask(true).face,
                "Anna’s iPhone",
                "Wants to send 1 file (1 B)",
            ),
            (coming, "Anna’s iPhone", "Receiving 3 files · 45%"),
            (over(true), "Sent a.txt", "To Anna’s iPhone"),
            (over(false), "Received a.txt", "From Anna’s iPhone"),
            (
                broken(true),
                "Couldn’t send to Anna’s iPhone",
                "The connection was lost",
            ),
            (
                broken(false),
                "Couldn’t receive all files from Anna’s iPhone",
                "The connection was lost",
            ),
            (
                Face::Text("7 pm".into()),
                "Anna’s iPhone",
                "Sent you some text",
            ),
        ] {
            assert_eq!(card::says(&with(face)), (title.into(), about.into()));
        }
        // Every page is drawn in it.
        let (view, _, cx) = open(board(vec![]), vec![], cx);
        for page in [Page::Settings, Page::Address, Page::Main] {
            view.update(cx, |v, cx| {
                v.page = page;
                cx.notify();
            });
            cx.run_until_parked();
        }
        let moving = PeerState::Moving {
            id: 1,
            at: (2, 3),
            part: 0.5,
        };
        let peer = peer(1, moving);
        let said = view.update(cx, |v, _| (v.state(&peer, true).0, v.state(&peer, false).0));
        assert_eq!(said, ("Sending 2/3 · 50%".into(), "2/3 · 50%".into()));
    });
}

mod look;
mod panel;
