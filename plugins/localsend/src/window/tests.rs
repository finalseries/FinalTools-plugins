//! A person at windows that are not on the screen, and what is said of what they do.

use std::cell::RefCell;

use gpui::{
    point, Entity, EntityInputHandler, ExternalPaths, Modifiers, TestAppContext, VisualTestContext,
};

use super::board::Page;
use super::field::Field;
use super::*;
use crate::scene::{Answer, Board, Card, Face, Look, Meeting, Peer, PeerState};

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
        let mut view = BoardView::new(board, Arc::new(picks), say, closed, window, cx);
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
    click(board::WIDE - 55., board::HIGH - 53., cx);
}

fn text(field: &Entity<Field>, cx: &mut VisualTestContext) -> String {
    field.update(cx, |f, _| f.text().to_owned())
}

#[gpui::test]
fn a_text_is_typed_and_sent(cx: &mut TestAppContext) {
    let (view, heard, cx) = open(board(vec![peer(7, PeerState::Idle)]), vec![], cx);
    // Nothing is there to be sent.
    press(cx);
    cx.simulate_keystrokes("ctrl-enter");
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
    click(board::WIDE / 2. + 67., board::HIGH - 80., cx);
    assert_eq!(said(&heard), [Act::Send(4)]);
    // Any number is drawn, and of files as well.
    let states = [
        PeerState::Waiting(1),
        PeerState::Done,
        PeerState::Pin { id: 3, wrong: true },
    ];
    let many = (1..9).map(|id| peer(id, states[id as usize % 3].clone()));
    tell(&view, board(many.collect()), cx);
    for count in [2, 3, 5, 7, 500, 0] {
        let picks = Arc::new((0..count).map(pick).collect());
        view.update_in(cx, |v, window, cx| v.chosen(picks, window, cx));
        cx.run_until_parked();
    }
    tell(&view, board(vec![]), cx);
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
    // The way by an address, from the lower edge.
    click(board::WIDE - 50., board::HIGH - 35., cx);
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
        window.focus(&f.focus(), cx);
    });
    cx.simulate_input("客厅");
    cx.simulate_keystrokes("escape");
    assert_eq!(said(&heard), [Act::Name("客厅".into())]);
    assert_eq!(page(cx), Page::Main);
    met.alias = "客厅".into();
    tell(&view, met, cx);
    cx.simulate_keystrokes("escape");
    assert_eq!(said(&heard), [Act::Closed]);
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
    let (_, cx) = cx.add_window_view(|_, _| Cards::new(cards, say));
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
