//! The same person with FinalTools' panel, where the keyboard is FinalTools' and comes by way of messages.

use ft_plugin_guest::core::protocol::FromPlugin;
use ft_plugin_guest::core::ui::{Event, Kind};
use ft_plugin_guest::{sent, Host};
use gpui::{ClipboardItem, Keystroke};

use super::*;
use crate::window::board::panel::Place;

const PANEL: (f32, f32) = own_window::hosted::LARGE;

fn hosted(
    board: Board,
    picks: Vec<Pick>,
    cx: &mut TestAppContext,
) -> (Entity<BoardView>, Heard, &mut VisualTestContext) {
    let (heard, say) = hear();
    let remote = Host::default().remote();
    let (view, cx) = cx.add_window_view(|window, cx| {
        let closed = Rc::new(Cell::new(u64::MAX));
        let place = Place {
            remote,
            window: Some(7),
            stand: None,
        };
        let picks = Arc::new(picks);
        let mut view = BoardView::new(board, picks, say, closed, Some(place), window, cx);
        view.begin(window, cx);
        view
    });
    cx.simulate_resize(size(px(PANEL.0), px(PANEL.1)));
    cx.run_until_parked();
    (view, heard, cx)
}

/// These keys, as FinalTools tells of them.
fn press(keys: &'static str, view: &Entity<BoardView>, cx: &mut VisualTestContext) {
    for key in keys.split(' ') {
        let k = Keystroke::parse(key).unwrap();
        let event = Event::Key {
            key: k.key,
            ctrl: k.modifiers.control,
            alt: k.modifiers.alt,
            shift: k.modifiers.shift,
            win: k.modifiers.platform,
            held: false,
        };
        view.update_in(cx, |v, window, cx| v.pressed(&event, window, cx));
        cx.run_until_parked();
    }
}

fn typed(text: &str, view: &Entity<BoardView>, cx: &mut VisualTestContext) {
    view.update(cx, |v, cx| v.typed(text, cx));
    cx.run_until_parked();
}

fn click_on(id: &'static str, cx: &mut VisualTestContext) {
    let at = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("no {id}"))
        .center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

/// What FinalTools was told of the window since: whether Esc is for it.
fn stood() -> Vec<bool> {
    let tree = |(message, _): (FromPlugin, Vec<u8>)| match message {
        FromPlugin::Ui { tree } => match tree.root.kind {
            Kind::Window {
                window: 7,
                height: 592,
                back,
                keys: false,
                action: None,
            } => Some(back),
            other => panic!("{other:?}"),
        },
        // It was pressed, maybe behind another program.
        FromPlugin::Front => None,
        other => panic!("{other:?}"),
    };
    sent().into_iter().filter_map(tree).collect()
}

fn page(view: &Entity<BoardView>, cx: &mut VisualTestContext) -> Page {
    view.update(cx, |v, _| v.page)
}

fn note(view: &Entity<BoardView>, cx: &mut VisualTestContext) -> Option<&'static str> {
    view.update(cx, |v, _| v.own_note.map(lang::Text::s))
}

fn words(words: &str) -> Act {
    Act::Words(words.into())
}

#[gpui::test]
fn what_is_typed_in_finaltools_is_sent_with_enter(cx: &mut TestAppContext) {
    let (view, heard, cx) = hosted(board(vec![peer(7, PeerState::Idle)]), vec![], cx);
    assert_eq!(stood(), [false]);
    press("enter", &view, cx);
    assert_eq!(said(&heard), []);
    typed("晚上", &view, cx);
    typed("晚上七点", &view, cx);
    press("enter", &view, cx);
    click_on("go", cx);
    assert_eq!(
        said(&heard),
        [words("晚上"), words("晚上七点"), Act::Send(7), Act::Send(7)]
    );
    // To cancel takes a press on the button.
    tell(&view, board(vec![peer(7, PeerState::Waiting(8))]), cx);
    press("enter ctrl-enter", &view, cx);
    assert_eq!(said(&heard), []);
    click_on("go", cx);
    assert_eq!(said(&heard), [Act::Cancel(8)]);
    // It is gone with a button, whatever is in the box, and what comes then is another one.
    tell(&view, board(vec![peer(7, PeerState::Idle)]), cx);
    click_on("empty", cx);
    typed("晚上七点见", &view, cx);
    assert_eq!(said(&heard), [words(""), words("见")]);
    assert!(stood().is_empty(), "nothing is told twice");
}

#[gpui::test]
fn replacing_the_text_after_clear_still_checks_its_length(cx: &mut TestAppContext) {
    let (view, heard, cx) = hosted(board(vec![]), vec![], cx);
    let old = "字".repeat(16_000);
    let new = "x".repeat(16_000);
    typed(&old, &view, cx);
    click_on("empty", cx);
    assert_eq!(said(&heard), [words(&old), words("")]);
    typed(&"x".repeat(50_001), &view, cx);
    assert_eq!(said(&heard), []);
    assert_eq!(note(&view, cx), Some("这段文字太长了，请存成文件再发。"));
    typed(&new, &view, cx);
    assert_eq!(said(&heard), [words(&new)]);
    assert_eq!(note(&view, cx), None);
}

#[gpui::test]
fn a_text_with_lines_is_pasted_with_a_button(cx: &mut TestAppContext) {
    let (view, heard, cx) = hosted(board(vec![]), vec![], cx);
    click_on("paste", cx);
    assert_eq!(said(&heard), [], "there is nothing");
    cx.write_to_clipboard(ClipboardItem::new_string("一\r\n二".into()));
    click_on("paste", cx);
    typed("三", &view, cx);
    typed("", &view, cx);
    assert_eq!(
        said(&heard),
        [words("一\n二"), words("一\n二三"), words("一\n二")]
    );
    let paths = vec![std::path::PathBuf::from("C:\\a.jpg")];
    let held = ExternalPaths(paths.clone().into());
    cx.write_to_clipboard(ClipboardItem {
        entries: vec![gpui::ClipboardEntry::ExternalPaths(held)],
    });
    press("alt-v", &view, cx);
    assert_eq!(said(&heard), [Act::Take(paths)]);
    cx.write_to_clipboard(ClipboardItem::new_string("长".repeat(50_001)));
    press("alt-v", &view, cx);
    assert_eq!(said(&heard), []);
    // Nor can more be typed behind it, and what was there stays.
    cx.write_to_clipboard(ClipboardItem::new_string("长".repeat(49_996)));
    press("alt-v", &view, cx);
    assert_eq!(said(&heard).len(), 1);
    typed("a", &view, cx);
    assert_eq!(said(&heard).len(), 1, "50000 in all");
    typed("ab", &view, cx);
    assert_eq!(said(&heard), []);
    assert_eq!(note(&view, cx), Some("这段文字太长了，请存成文件再发。"));
    typed("b", &view, cx);
    assert_eq!((said(&heard).len(), note(&view, cx)), (1, None));
}

#[gpui::test]
fn a_rejected_paste_leaves_the_text_and_the_box_alone(cx: &mut TestAppContext) {
    let (view, heard, cx) = hosted(board(vec![]), vec![], cx);
    cx.write_to_clipboard(ClipboardItem::new_string("一\r\n".into()));
    press("alt-v", &view, cx);
    typed("二", &view, cx);
    assert_eq!(said(&heard), [words("一\n"), words("一\n二")]);

    let full = "🦀".repeat(50_000);
    cx.write_to_clipboard(ClipboardItem::new_string(format!("{full}x")));
    press("alt-v", &view, cx);
    assert_eq!(note(&view, cx), Some("这段文字太长了，请存成文件再发。"));
    cx.write_to_clipboard(ClipboardItem::new_string("　\r\n".repeat(50_000)));
    press("alt-v", &view, cx);
    assert_eq!(note(&view, cx), Some("剪贴板里没有文件或文字。"));
    assert_eq!(said(&heard), []);
    typed("二三", &view, cx);
    assert_eq!(said(&heard), [words("一\n二三")]);

    click_on("empty", cx);
    cx.write_to_clipboard(ClipboardItem::new_string(full.clone()));
    press("alt-v", &view, cx);
    assert_eq!(said(&heard), [words(""), words(&full)]);
    assert_eq!(note(&view, cx), None);
}

#[gpui::test]
fn nothing_of_a_pin_is_ever_sent_as_a_text(cx: &mut TestAppContext) {
    let wants = |id| PeerState::Pin { id, wrong: false };
    let idle = || board(vec![peer(1, PeerState::Idle)]);
    let (view, heard, cx) = hosted(board(vec![peer(1, wants(5))]), vec![], cx);
    typed("1234", &view, cx);
    press("enter", &view, cx);
    tell(&view, idle(), cx);
    assert_eq!(said(&heard), [Act::Pin(5, "1234".into())]);
    // Changed in the middle, it is still no text.
    for text in ["134", "1x34", "1x345"] {
        typed(text, &view, cx);
        press("enter", &view, cx);
        assert_eq!(said(&heard), [], "{text}");
        assert!(note(&view, cx).unwrap().contains("请先清空"));
    }
    // Another text in the place of all is one.
    typed("你好", &view, cx);
    assert_eq!((said(&heard), note(&view, cx)), (vec![words("你好")], None));

    // Behind a text, which is then taken away before it.
    tell(&view, board(vec![peer(1, wants(6))]), cx);
    typed("你好1234", &view, cx);
    press("enter", &view, cx);
    tell(&view, idle(), cx);
    assert_eq!(said(&heard), [Act::Pin(6, "1234".into())]);
    for text in ["好1234", "1234", "12345", "234"] {
        typed(text, &view, cx);
        assert_eq!(said(&heard), [], "{text}");
        assert!(note(&view, cx).unwrap().contains("请先清空"));
    }
    // The text that was to be sent still is, until there is another one.
    typed("", &view, cx);
    typed("5", &view, cx);
    assert_eq!(said(&heard), [words(""), words("5")]);

    // Clearing the message does not clear the PIN still in FinalTools' box.
    tell(&view, board(vec![peer(1, wants(7))]), cx);
    typed("51234", &view, cx);
    press("enter", &view, cx);
    tell(&view, idle(), cx);
    click_on("empty", cx);
    assert_eq!(said(&heard), [Act::Pin(7, "1234".into()), words("")]);
    typed("5234", &view, cx);
    assert_eq!(said(&heard), []);
    assert!(note(&view, cx).unwrap().contains("请先清空"));
}

#[gpui::test]
fn the_search_arrow_only_asks_the_board_for_one_more_frame(cx: &mut TestAppContext) {
    let searching = |peers| Board {
        looking: true,
        ..board(peers)
    };
    let (view, heard, cx) = hosted(board(vec![]), vec![], cx);
    let frame = |cx: &mut VisualTestContext| cx.update(|window, cx| window.simulate_next_frame(cx));
    click_on("look", cx);
    assert_eq!(said(&heard), [Act::Look]);
    tell(&view, searching(vec![]), cx);
    assert!(cx.debug_bounds("look").is_none());
    assert_eq!(frame(cx), 1);
    assert_eq!(frame(cx), 0);

    // A device arriving during the search does not start the turn over.
    tell(&view, searching(vec![peer(1, PeerState::Idle)]), cx);
    assert!(cx.debug_bounds("go").is_some());
    assert_eq!(frame(cx), 0);
    tell(&view, board(vec![]), cx);
    assert!(cx.debug_bounds("look").is_some());
    assert_eq!(frame(cx), 0);
    tell(&view, searching(vec![]), cx);
    assert_eq!(frame(cx), 1);
    assert_eq!(frame(cx), 0);

    cx.update(|_, cx| cx.set_reduce_motion(true));
    tell(&view, board(vec![]), cx);
    tell(&view, searching(vec![]), cx);
    assert_eq!(frame(cx), 0);
}

#[gpui::test]
fn a_chosen_device_that_is_away_is_not_another_one(cx: &mut TestAppContext) {
    let peers = |all: &[u64]| all.iter().map(|id| peer(*id, PeerState::Idle)).collect();
    let (view, heard, cx) = hosted(board(peers(&[1, 2])), vec![pick(1)], cx);
    press("down", &view, cx);
    tell(&view, board(peers(&[2])), cx);
    press("enter", &view, cx);
    assert_eq!(said(&heard), []);
    tell(&view, board(peers(&[1, 2])), cx);
    press("enter", &view, cx);
    assert_eq!(said(&heard), [Act::Send(1)]);
}

#[gpui::test]
fn with_several_devices_the_arrows_choose(cx: &mut TestAppContext) {
    let peers = |count| (1..=count).map(|id| peer(id, PeerState::Idle)).collect();
    let (view, heard, cx) = hosted(board(peers(3)), vec![pick(1)], cx);
    // Which one is not guessed.
    press("enter", &view, cx);
    assert_eq!(said(&heard), []);
    press("down enter tab enter shift-tab up enter", &view, cx);
    let sends = |ids: &[u64]| ids.iter().map(|id| Act::Send(*id)).collect::<Vec<_>>();
    assert_eq!(said(&heard), sends(&[1, 2, 3]));
    click_on("peer-2", cx);
    assert_eq!(said(&heard), sends(&[2]));
    // Of more than find room the chosen one is brought into sight.
    tell(&view, board(peers(20)), cx);
    press("up up up", &view, cx);
    let at = cx.debug_bounds("peer-20").unwrap();
    assert!(at.left() > px(0.) && at.right() < px(PANEL.0), "{at:?}");
    press("up up", &view, cx);
    cx.run_until_parked();
    let at = cx.debug_bounds("peer-18").unwrap();
    assert!(at.left() > px(0.) && at.right() < px(PANEL.0), "{at:?}");
    press("enter", &view, cx);
    assert_eq!(said(&heard), sends(&[18]));
}

#[gpui::test]
fn a_pin_is_typed_in_finaltools_box(cx: &mut TestAppContext) {
    let wants = |id| PeerState::Pin { id, wrong: false };
    let (view, heard, cx) = hosted(board(vec![peer(1, PeerState::Idle)]), vec![], cx);
    typed("你好", &view, cx);
    assert_eq!((said(&heard), stood()), (vec![words("你好")], vec![false]));
    tell(&view, board(vec![peer(1, wants(5))]), cx);
    assert_eq!(stood(), [true]);
    // The text that is in the box is not it.
    press("enter backspace down", &view, cx);
    assert_eq!(said(&heard), []);
    typed("你好12", &view, cx);
    press("enter", &view, cx);
    assert_eq!(said(&heard), [Act::Pin(5, "12".into())]);
    // Of another transfer nothing is typed yet.
    tell(&view, board(vec![peer(1, wants(6))]), cx);
    press("enter", &view, cx);
    assert_eq!(said(&heard), []);
    press("escape", &view, cx);
    assert_eq!(said(&heard), [Act::Cancel(6)]);
    // After it the text is the one it was.
    tell(&view, board(vec![peer(1, PeerState::Idle)]), cx);
    assert_eq!(stood(), [false]);
    typed("你好1", &view, cx);
    assert_eq!(said(&heard), []);
    typed("", &view, cx);
    typed("a", &view, cx);
    assert_eq!(said(&heard), [words(""), words("a")]);
}

#[gpui::test]
fn the_name_and_an_address_are_typed_there_too(cx: &mut TestAppContext) {
    let (view, heard, cx) = hosted(board(vec![peer(1, PeerState::Idle)]), vec![], cx);
    typed("你好", &view, cx);
    click_on("settings", cx);
    assert_eq!(page(&view, cx), Page::Settings);
    assert_eq!(stood(), [false, true]);
    said(&heard);
    // Without a new name it stays.
    press("enter", &view, cx);
    typed("你好客厅", &view, cx);
    press("enter enter", &view, cx);
    assert_eq!(said(&heard), [Act::Name("客厅".into())]);
    // Nothing of a name that was not kept is kept, nor sent.
    typed("你好客厅x", &view, cx);
    press("escape", &view, cx);
    assert_eq!(page(&view, cx), Page::Main);
    assert_eq!((said(&heard), stood()), (vec![], vec![false]));
    let text = view.update(cx, |v, _| v.words.clone());
    assert_eq!(super::text(&text, cx), "你好");

    click_on("settings", cx);
    click_on("address", cx);
    assert_eq!(page(&view, cx), Page::Address);
    typed("192.168.1.20", &view, cx);
    press("enter", &view, cx);
    assert_eq!(said(&heard), [Act::Meet("192.168.1.20".into())]);
    // Backspace on the empty box goes back, as Esc does.
    press("backspace", &view, cx);
    assert_eq!(page(&view, cx), Page::Settings);
    click_on("back", cx);
    assert_eq!((page(&view, cx), stood()), (Page::Main, vec![true, false]));
}

#[gpui::test]
fn the_text_goes_on_after_a_look_at_the_settings(cx: &mut TestAppContext) {
    let (view, heard, cx) = hosted(board(vec![]), vec![], cx);
    typed("你好", &view, cx);
    click_on("settings", cx);
    press("escape", &view, cx);
    typed("你", &view, cx);
    typed("你们", &view, cx);
    assert_eq!(said(&heard), [words("你好"), words("你"), words("你们")]);
}

#[gpui::test]
fn it_closes_and_opens_again(cx: &mut TestAppContext) {
    let (view, heard, cx) = hosted(board(vec![peer(1, PeerState::Idle)]), vec![pick(1)], cx);
    click_on("settings", cx);
    typed("甲", &view, cx);
    stood();
    press("ctrl-w", &view, cx);
    assert_eq!(said(&heard), [Act::Closed(1)]);
    let closes = |m: &(FromPlugin, Vec<u8>)| matches!(m.0, FromPlugin::Close);
    assert!(sent().iter().any(closes));
    view.update_in(cx, |v, window, cx| v.closed(window, cx));
    // What comes meanwhile is not told to a panel that is not there.
    tell(&view, board(vec![]), cx);
    assert!(stood().is_empty());
    assert!(cx.debug_bounds("back").is_none());

    // It begins with its first page, what still goes on, and an empty box.
    let moving = PeerState::Moving {
        id: 9,
        at: (1, 1),
        part: 0.5,
    };
    let next = Board {
        raised: 2,
        ..board(vec![peer(1, moving)])
    };
    let remote = Host::default().remote();
    view.update_in(cx, |v, window, cx| {
        v.again_open(remote, next, Arc::default(), window, cx);
    });
    cx.run_until_parked();
    assert_eq!((page(&view, cx), stood()), (Page::Main, vec![false]));
    click_on("go", cx);
    typed("乙", &view, cx);
    assert_eq!(said(&heard), [Act::Cancel(9), words("乙")]);
}

#[gpui::test]
fn a_question_is_asked_in_the_panel(cx: &mut TestAppContext) {
    let asks = Board {
        cards: vec![ask(true)],
        ..board(vec![peer(7, PeerState::Idle)])
    };
    let (view, heard, cx) = hosted(board(vec![peer(7, PeerState::Idle)]), vec![pick(1)], cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    tell(&view, asks, cx);
    let card = cx.debug_bounds("card-3").unwrap();
    assert!(card.right() < px(PANEL.0), "{card:?}");
    assert!(card.bottom() < px(PANEL.1), "{card:?}");
    // Enter is for what is sent.
    press("enter", &view, cx);
    assert_eq!(said(&heard), [Act::Send(7)]);
    let at = card.bottom_right() - point(px(90.), px(36.));
    cx.simulate_click(at, Modifiers::none());
    assert_eq!(said(&heard), [Act::Answer(3, Answer::Yes)]);
    tell(&view, board(vec![]), cx);
    assert!(cx.debug_bounds("card-3").is_none());
}

#[gpui::test]
fn files_are_dropped_on_it_and_any_number_is_drawn(cx: &mut TestAppContext) {
    let (view, heard, cx) = hosted(board(vec![peer(7, PeerState::Idle)]), vec![], cx);
    let paths = vec![std::path::PathBuf::from("C:\\a.jpg")];
    let position = point(px(400.), px(300.));
    for event in [
        gpui::FileDropEvent::Entered {
            position,
            paths: ExternalPaths(paths.clone().into()),
        },
        gpui::FileDropEvent::Pending { position },
        gpui::FileDropEvent::Submit { position },
    ] {
        cx.simulate_event(event);
    }
    assert_eq!(said(&heard), [Act::Take(paths)]);
    for high in [PANEL.1, 420.] {
        cx.simulate_resize(size(px(PANEL.0), px(high)));
        for count in [1, 2, 3, 4, 6, 7, 12, 13, 500, 0] {
            let picks = Arc::new((0..count).map(pick).collect());
            view.update_in(cx, |v, window, cx| v.chosen(picks, window, cx));
            cx.run_until_parked();
            let files = cx.debug_bounds("files").unwrap();
            assert!(files.bottom() < px(high), "{count} at {high}: {files:?}");
        }
    }
    press("ctrl-o", &view, cx);
    assert!(cx.did_prompt_for_paths());
}

#[gpui::test]
fn a_long_list_goes_with_the_keys(cx: &mut TestAppContext) {
    let (view, _, cx) = hosted(board(vec![]), (0..100).map(pick).collect(), cx);
    press("pagedown pagedown pageup", &view, cx);
    assert_eq!(view.update(cx, |v, _| v.list_at(100)).0, 264.);
    press("pageup pageup", &view, cx);
    assert_eq!(view.update(cx, |v, _| v.list_at(100)).0, 0.);
}
