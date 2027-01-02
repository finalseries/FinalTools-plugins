//! The same person with FinalTools' panel, where the keyboard is FinalTools' and comes by way of messages.

use ft_plugin_guest::core::protocol::FromPlugin;
use ft_plugin_guest::core::ui::{Event, Kind as Component};
use ft_plugin_guest::{sent, Host};
use gpui::Keystroke;
use own_window::hosted::LARGE;

use super::*;
use crate::finder::Kind;
use crate::kept::Look;
use crate::lyrics::sheet::{Behind, By, Sheet, Site, Verse};
use crate::lyrics::translate::Asked;
use crate::lyrics::Words;

pub fn place(remote: ft_plugin_guest::Remote, window: Option<u64>) -> Place {
    Place {
        remote,
        window,
        stand: None,
    }
}

/// The panel, with what [`super::plays`] has.
fn hosted(cx: &mut TestAppContext) -> (Test, Entity<Board>, &mut VisualTestContext) {
    let remote = Host::default().remote();
    let window = Some(7);
    let (mut t, board, cx) = open_as(Some(place(remote, window)), LARGE, cx);
    plays(&mut t, &board, cx);
    (t, board, cx)
}

/// These keys, as FinalTools tells of them.
pub fn press(keys: &'static str, board: &Entity<Board>, cx: &mut VisualTestContext) {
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
        board.update_in(cx, |b, window, cx| b.pressed(&event, window, cx));
        cx.run_until_parked();
    }
}

fn typed(text: &str, board: &Entity<Board>, cx: &mut VisualTestContext) {
    board.update(cx, |b, cx| b.typed(text, cx));
    cx.executor().advance_clock(PAUSE);
    cx.run_until_parked();
}

fn finds(text: &str, board: &Entity<Board>, cx: &mut VisualTestContext) {
    typed(text, board, cx);
    until(board, cx, |b| b.finder.found().is_some_and(|f| !f.busy));
}

/// What FinalTools was told of the window since: whether Esc is for it, and whether all keys are.
fn stood() -> Vec<(bool, bool)> {
    let tree = |(message, _): (FromPlugin, Vec<u8>)| match message {
        FromPlugin::Ui { tree } => match tree.root.kind {
            Component::Window {
                window: 7,
                height: 592,
                back,
                keys,
                action: None,
            } => Some((back, keys)),
            other => panic!("{other:?}"),
        },
        // It was pressed, maybe behind another program.
        FromPlugin::Front => None,
        other => panic!("{other:?}"),
    };
    sent().into_iter().filter_map(tree).collect()
}

fn sings(t: &Test, words: Words, board: &Entity<Board>, cx: &mut VisualTestContext) {
    let song = lock(&t.player).sung().unwrap();
    lock(&t.player).learn(song, words);
    changed(board, cx);
}

#[gpui::test]
fn finaltools_is_told_which_keys_are_for_the_window(cx: &mut TestAppContext) {
    let (t, board, cx) = hosted(cx);
    assert_eq!(stood(), [(false, false)]);
    let keys = |keys: Keys| News::Keys {
        keys,
        taken: vec![],
        kept: None,
    };
    t.news(keys(Keys::default()), &board, cx);
    assert_eq!(stood(), [], "nothing is told twice");
    click("more", cx);
    assert_eq!(stood(), [(true, false)]);
    click("keys", cx);
    assert_eq!(stood(), [], "it is still something to go back from");
    click("key-play", cx);
    assert_eq!(stood(), [(true, true)]);
    press("p", &board, cx);
    assert!(board.update(cx, |b, _| b.wrong.is_some()));
    press("ctrl-alt-p", &board, cx);
    let set = Keys {
        play: "Ctrl+Alt+P".into(),
        ..Keys::default()
    };
    assert_eq!(t.ordered(), [Order::Keys(set)]);
    assert_eq!(stood(), [(true, false)]);
    press("escape", &board, cx);
    assert_eq!(stood(), [(false, false)]);
    // Closed, it says nothing, and begins anew when it is opened again.
    click("more", cx);
    stood();
    board.update(cx, |b, cx| b.closed(cx));
    cx.run_until_parked();
    assert_eq!(stood(), []);
    board.update(cx, |b, cx| b.again_open(Host::default().remote(), cx));
    cx.run_until_parked();
    assert_eq!(stood(), [(false, false)]);
    assert!(cx.debug_bounds("small").is_none(), "the menu is closed");
}

#[gpui::test]
fn the_keys_of_the_input_box_play_and_choose(cx: &mut TestAppContext) {
    let (t, board, cx) = hosted(cx);
    press("space enter ctrl-p ctrl-b ctrl-n", &board, cx);
    let all = ["pause", "pause", "pause", "previous", "next"].map(control);
    assert_eq!(t.ordered(), all);
    press("alt-p ctrl-alt-n win-p x ctrl-x", &board, cx);
    assert_eq!(t.ordered(), [], "these are not its own");
    // From the words to what plays next.
    press("tab", &board, cx);
    press("down down enter up up enter", &board, cx);
    // Its words are there then, and have no rows.
    assert_eq!(t.ordered(), [play_from(9), control("pause")]);
    press("tab pagedown enter", &board, cx);
    assert_eq!(t.ordered(), [play_from(8)]);
    stood();
    press("ctrl-w", &board, cx);
    let last = sent().pop().map(|m| m.0);
    assert!(matches!(last, Some(FromPlugin::Close)), "{last:?}");
}

#[gpui::test]
fn what_is_typed_is_searched_for_and_can_be_only_of_one_kind(cx: &mut TestAppContext) {
    let (t, board, cx) = hosted(cx);
    finds("周杰伦", &board, cx);
    assert!(cx.debug_bounds("main").is_none(), "it has the whole panel");
    let kinds = |board: &Entity<Board>, cx: &mut VisualTestContext| {
        board.update(cx, |b, _| {
            let Rows::Entries(entries) = &b.rows else {
                panic!()
            };
            entries.iter().map(|e| e.kind).collect::<Vec<_>>()
        })
    };
    let all = kinds(&board, cx);
    let song = crate::finder::Kind::Track;
    assert!(all.contains(&song) && all.iter().any(|k| *k != song));
    click("kind-1", cx);
    let songs = kinds(&board, cx);
    assert!(!songs.is_empty() && songs.iter().all(|k| *k == song));
    press("down enter", &board, cx);
    until(&board, cx, |b| !b.finder.acting());
    assert_eq!(t.done().len(), 1);
    // Esc is for the way back, from what was found and from an album that opens.
    assert_eq!(stood(), [(false, false), (true, false)]);
    finds("叶惠美", &board, cx);
    click("kind-0", cx);
    press("down enter", &board, cx);
    let opened = |b: &mut Board| b.finder.opened().is_some_and(|o| !o.busy);
    until(&board, cx, opened);
    assert_eq!(stood(), []);
    press("escape", &board, cx);
    assert_eq!(
        stood(),
        [],
        "what was found is something to go back from too"
    );
    typed("", &board, cx);
    assert_eq!(stood(), [(false, false)]);
    assert!(cx.debug_bounds("main").is_some() && cx.debug_bounds("kind-0").is_none());
    assert_eq!(t.ordered(), []);
}

/// Nobody has to take the words out of the box to see what plays, and they lead back.
#[gpui::test]
fn what_plays_is_gone_back_to_with_the_words_still_there(cx: &mut TestAppContext) {
    let (_t, board, cx) = hosted(cx);
    let plays = |cx: &mut VisualTestContext| {
        let mut at = |id| cx.debug_bounds(id).is_some();
        (at("main"), at("kind-0"))
    };
    finds("周杰伦", &board, cx);
    assert_eq!(plays(cx), (false, true));
    stood();
    click("to-playing", cx);
    assert_eq!((plays(cx), stood()), ((true, false), vec![(false, false)]));
    click("to-found", cx);
    assert_eq!((plays(cx), stood()), ((false, true), vec![(true, false)]));
    press("escape", &board, cx);
    assert_eq!((plays(cx), stood()), ((true, false), vec![(false, false)]));
    press("tab enter", &board, cx);
    assert_eq!(plays(cx), (false, true));
    click("foot-song", cx);
    assert_eq!(plays(cx), (true, false));
    // Other words are looked for at once.
    finds("叶惠美", &board, cx);
    assert_eq!(plays(cx), (false, true));
    // From a list that was opened, and back into it.
    press("down enter", &board, cx);
    until(&board, cx, |b| b.finder.opened().is_some_and(|o| !o.busy));
    click("foot-song", cx);
    assert_eq!(plays(cx), (true, false));
    click("to-found", cx);
    assert!(cx.debug_bounds("back").is_some());
}

/// With nothing that plays there is nothing found to be seen, and Esc closes the panel at once.
#[gpui::test]
fn there_is_no_way_back_from_what_is_not_there(cx: &mut TestAppContext) {
    let window = Some(place(Host::default().remote(), Some(7)));
    let (mut t, board, cx) = open_as(window, LARGE, cx);
    typed("周杰伦", &board, cx);
    assert!(stood().iter().all(|s| *s == (false, false)));
    assert!(!board.update(cx, |b, _| b.is_searching()));
    press("escape", &board, cx);
    assert!(cx.debug_bounds("to-found").is_none());
    // Once it plays, what was typed is searched for.
    plays(&mut t, &board, cx);
    finds("周杰伦", &board, cx);
    assert!(cx.debug_bounds("kind-0").is_some());
    click("to-playing", cx);
    assert!(cx.debug_bounds("to-found").is_some());
}

/// What plays is under what was found, and does as it does by itself.
#[gpui::test]
fn it_is_paused_and_skipped_from_what_was_found(cx: &mut TestAppContext) {
    let (t, board, cx) = hosted(cx);
    assert!(cx.debug_bounds("foot").is_none());
    finds("周杰伦", &board, cx);
    for high in [LARGE.1, LARGE.1 - 40., LARGE.1 - 64.] {
        cx.simulate_resize(size(px(LARGE.0), px(high)));
        cx.run_until_parked();
        assert_eq!(at("foot", cx).bottom(), px(high - 10.));
    }
    let middle = at("foot", cx).center().x;
    assert_eq!(at("foot-main", cx).center().x, middle);
    assert_eq!(at("song", cx).center().x, middle);
    let row = ["foot-song", "foot-main", "foot-next", "volume", "foot-open"].map(|id| at(id, cx));
    for (one, other) in row.iter().zip(&row[1..]) {
        assert!(one.right() <= other.left(), "{one:?} {other:?}");
    }
    click("foot-main", cx);
    click("foot-previous", cx);
    click("foot-next", cx);
    let three = [control("pause"), control("previous"), control("next")];
    assert_eq!(t.ordered(), three);
    let middle = along("song", 0.5, cx);
    cx.simulate_click(middle, Modifiers::none());
    assert!(matches!(&t.ordered()[..], [Order::Seek { .. }]));
}

/// From the bar it is one press to all of what plays: on its song, and on the sign at its other end.
#[gpui::test]
fn both_ends_of_the_bar_lead_back_to_what_plays(cx: &mut TestAppContext) {
    let (_t, board, cx) = hosted(cx);
    finds("周杰伦", &board, cx);
    for id in ["foot-song", "foot-open"] {
        assert!(cx.debug_bounds("foot").is_some());
        click(id, cx);
        assert!(cx.debug_bounds("foot").is_none(), "{id}");
        click("to-found", cx);
    }
}

/// The bar floats over the list, and yet no row that the keys lead to is under it, down to the last one.
#[gpui::test]
fn no_row_that_is_chosen_is_under_the_bar(cx: &mut TestAppContext) {
    let (_t, board, cx) = hosted(cx);
    finds("周杰伦", &board, cx);
    let walk = |board: &Entity<Board>, cx: &mut VisualTestContext| {
        let count = board.update(cx, |b, _| match &b.rows {
            Rows::Entries(entries) => entries.len(),
            _ => panic!(),
        });
        for _ in 0..count {
            press("down", board, cx);
            let n = board.update(cx, |b, _| b.chosen).unwrap();
            let id: &'static str = format!("row-{n}").leak();
            let (row, foot) = (at(id, cx), at("foot", cx));
            assert!(row.bottom() <= foot.top(), "{id} {row:?} {foot:?}");
        }
        count
    };
    assert!(walk(&board, cx) > 4);
    click("kind-1", cx);
    walk(&board, cx);
}

/// What is beside the bar is hardly seen, and is not pressed by mistake.
#[gpui::test]
fn nothing_beside_the_bar_is_pressed(cx: &mut TestAppContext) {
    let (t, board, cx) = hosted(cx);
    finds("周杰伦", &board, cx);
    let foot = at("foot", cx);
    let rows = ["row-5", "row-6", "row-7"].map(|id| at(id, cx));
    for y in [foot.top() + px(4.), foot.center().y, foot.bottom() + px(5.)] {
        let on = point(px(46.), y);
        assert!(on.x < foot.left());
        assert!(rows.iter().any(|r| r.contains(&on)), "no row at {on:?}");
        cx.simulate_mouse_move(on, None, Modifiers::none());
        cx.simulate_click(on, Modifiers::none());
        cx.run_until_parked();
        assert!(!board.update(cx, |b, _| b.finder.acting()));
    }
    assert_eq!((t.done().len(), t.ordered().len()), (0, 0));
    assert!(cx.debug_bounds("back").is_none());
}

/// The first press on a cover plays, and it is seen there that it does; the next one pauses, and the one after goes on.
#[gpui::test]
fn a_cover_plays_and_then_pauses(cx: &mut TestAppContext) {
    let (mut t, board, cx) = hosted(cx);
    finds("周杰伦", &board, cx);
    click("kind-1", cx);
    let first = board.update(cx, |b, _| match &b.rows {
        Rows::Entries(entries) => entries[0].clone(),
        _ => panic!(),
    });
    click_in("row-0", "play-0", cx);
    until(&board, cx, |b| !b.finder.acting());
    assert_eq!(t.done().len(), 1);
    let mut now = |state: &str, cx: &mut VisualTestContext| {
        let mut zone = zone(1, state, &first.title, 30);
        zone["now_playing"]["three_line"] = json!({"line1": first.title, "line2": first.subtitle});
        t.zones(json!([zone]), &board, cx);
    };
    now("playing", cx);
    click("pause-0", cx);
    now("paused", cx);
    assert!(cx.debug_bounds("pause-0").is_none());
    click("play-0", cx);
    assert_eq!(t.ordered(), [control("pause"), control("play")]);
    // With the keys too, and nothing is begun anew.
    press("down enter", &board, cx);
    assert_eq!(t.ordered(), [control("play")]);
    assert_eq!(t.done().len(), 0);
}

/// The tip that is up says what a press does now, not what it did when it came up.
#[gpui::test]
fn a_tip_that_is_up_goes_with_what_it_is_of(cx: &mut TestAppContext) {
    let (mut t, board, cx) = hosted(cx);
    let mut now = |state: &str, cx: &mut VisualTestContext| {
        t.zones(json!([zone(1, state, "Song", 30)]), &board, cx);
    };
    now("playing", cx);
    let on = at("main", cx).center();
    cx.simulate_mouse_move(on, None, Modifiers::default());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("tip-暂停").is_some());
    now("paused", cx);
    assert!(cx.debug_bounds("tip-暂停").is_none());
    assert!(cx.debug_bounds("tip-播放").is_some());
}

#[gpui::test]
fn all_of_it_has_its_place_over_finaltools_own_bar(cx: &mut TestAppContext) {
    let (_t, _board, cx) = hosted(cx);
    // Without that bar, with it, and with a line that FinalTools says something in.
    for high in [LARGE.1, LARGE.1 - 40., LARGE.1 - 64.] {
        cx.simulate_resize(size(px(LARGE.0), px(high)));
        cx.run_until_parked();
        let column = [
            "cover",
            "source-roon",
            "title",
            "by",
            "main",
            "volume",
            "devices",
        ]
        .map(|id| at(id, cx));
        assert_eq!(column[2].size.height, px(26.), "{high}");
        for (over, under) in column.iter().zip(&column[1..]) {
            assert!(over.bottom() <= under.top(), "{high}: {over:?} {under:?}");
        }
        assert!(column[6].bottom() <= px(high - 16.), "{high}");
    }
}

#[gpui::test]
fn lyrics_are_beside_what_plays(cx: &mut TestAppContext) {
    let (t, board, cx) = hosted(cx);
    // It begins with them, and nobody has to press anything.
    assert!(cx.debug_bounds("row-0").is_none() && cx.debug_bounds("instead").is_none());
    assert!(lock(&t.player).sung().is_some());
    // Switched off it says what they send before they are on again.
    click("more", cx);
    click("lyrics", cx);
    assert!(!lock(&t.player).look().lyrics);
    click("instead", cx);
    assert!(lock(&t.player).look().lyrics);
    assert!(cx.debug_bounds("instead").is_none(), "they are looked for");
    let lines: Vec<_> = (0..40).map(|n| (n * 5000, format!("{n}"))).collect();
    sings(&t, Words::timed(lines.clone()), &board, cx);
    // Who wrote them down is said, and what they mean is asked of Claude only when that is pressed.
    let whose = |cx: &mut VisualTestContext| {
        let mut at = |id| cx.debug_bounds(id).is_some();
        (at("whose"), at("translate"))
    };
    assert_eq!(whose(cx), (true, false), "numbers mean nothing else");
    let verse = |at, under: &str| Verse {
        at,
        text: "the lights".into(),
        sung: vec![(0, 0), (400, 4), (2_000, 10)],
        under: under.into(),
        ..Verse::default()
    };
    let own = |under| Sheet::new(vec![verse(0, under), verse(29_000, under)], Site::Amll);
    sings(&t, Words::Timed(own("").into()), &board, cx);
    assert_eq!(whose(cx), (true, true));
    assert!(lock(&t.player).wish().is_none());
    click("translate", cx);
    assert_eq!(whose(cx), (true, false), "it waits");
    assert!(lock(&t.player).wish().is_some() && lock(&t.player).wish().is_none());
    let song = lock(&t.player).sung().unwrap();
    lock(&t.player).meant(&song, Some(Asked::Nobody));
    changed(&board, cx);
    // AMLL's came after it was pressed: then nobody is asked.
    click("translate", cx);
    sings(&t, Words::Timed(own("灯火").into()), &board, cx);
    assert!(lock(&t.player).wish().is_none() && lock(&t.player).meaning().is_none());
    sings(&t, Words::Timed(own("").into()), &board, cx);
    click("translate", cx);
    let look = lock(&t.player).look();
    let means = |meaning| lock(&t.player).set_look(Look { meaning, ..look });
    means(false);
    assert!(lock(&t.player).wish().is_none() && lock(&t.player).meaning().is_none());
    means(true);
    changed(&board, cx);
    assert_eq!(whose(cx), (true, true), "it may be tried again");
    sings(&t, Words::Timed(own("灯火").into()), &board, cx);
    assert!(cx.debug_bounds("under-1").is_some() && whose(cx) == (true, false));
    click("more", cx);
    click("sites", cx);
    click("meaning", cx);
    assert!(cx.debug_bounds("under-1").is_none());
    click("site-library", cx);
    click("site-amll", cx);
    click("site-lrclib", cx);
    assert_eq!(lock(&t.player).sung(), None, "nobody is asked");
    click("site-lrclib", cx);
    let look = lock(&t.player).look();
    assert!(look.lrclib && !look.library && !look.amll && !look.meaning);
    assert!(lock(&t.player).words().is_none(), "they were of the other");
    lock(&t.player).set_look(Look::default());
    board.update(cx, |b, cx| {
        b.over = None;
        cx.notify();
    });
    sings(&t, Words::timed(lines), &board, cx);
    let to = |t: &Test| match &t.ordered()[..] {
        [Order::Seek { to, .. }] => *to,
        other => panic!("{other:?}"),
    };
    // It goes to the line that is sung, and stands there then.
    std::thread::sleep(Duration::from_millis(500));
    changed(&board, cx);
    click("line-15", cx);
    assert_eq!(to(&t), 75);
    let words = at("timed-words", cx).center();
    let wheel = ScrollEvent {
        position: words,
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..Default::default()
    };
    assert!(cx.debug_bounds("to-line").is_none());
    cx.simulate_event(wheel);
    cx.run_until_parked();
    click("to-line", cx);
    assert!(cx.debug_bounds("to-line").is_none());
    sings(&t, Words::Plain(vec!["一".to_string()].into()), &board, cx);
    assert!(cx.debug_bounds("plain-words").is_some());
    sings(&t, Words::None, &board, cx);
    click("instead", cx);
    assert!(cx.debug_bounds("row-0").is_some(), "what plays next");
    assert_eq!(t.ordered(), []);
}

#[gpui::test]
fn how_lines_are_read_and_who_sings_them_can_be_switched_off(cx: &mut TestAppContext) {
    let (t, board, cx) = hosted(cx);
    let verse = |at, right| Verse {
        at,
        text: "灯りがともる".into(),
        sung: vec![(0, 0), (400, 1), (2_000, 6)],
        under: "灯亮了".into(),
        roman: "akari ga tomoru".into(),
        ruby: vec![(0, 1, "あか".into())],
        right,
        ..Verse::default()
    };
    let own = Sheet::new(vec![verse(0, false), verse(29_000, true)], Site::Lrclib);
    sings(&t, Words::Timed(own.into()), &board, cx);
    let is = |id, cx: &mut VisualTestContext| cx.debug_bounds(id).is_some();
    assert!(is("ruby-0", cx) && is("ruby-1", cx) && !is("roman-0", cx));
    let line = at("line-0", cx);
    click("more", cx);
    click("sites", cx);
    click("roman", cx);
    let (words, roman, under) = (at("ruby-0", cx), at("roman-0", cx), at("under-0", cx));
    assert!(words.bottom() <= roman.top() && roman.bottom() <= under.top());
    assert!(at("line-0", cx).size.height > line.size.height);
    click("ruby", cx);
    click("duet", cx);
    assert!(!is("ruby-0", cx) && !is("ruby-1", cx) && is("roman-1", cx));
    let look = lock(&t.player).look();
    assert!(look.roman && look.meaning && !look.ruby && !look.duet);
}

#[gpui::test]
fn who_sings_behind_and_who_sings_opposite_have_their_places(cx: &mut TestAppContext) {
    let (t, board, cx) = hosted(cx);
    let verse = |at, by| Verse {
        at,
        text: "Slower now (slower)".into(),
        sung: vec![(0, 0), (400, 6), (3_000, 10), (5_000, 19)],
        behind: Some(Behind {
            from: 11,
            sung: vec![(1_000, 11), (5_000, 19)],
        }),
        right: by == By::One(1),
        by,
        lasts: 5_000,
        chorus: true,
        ..Verse::default()
    };
    let rest = Verse {
        at: 40_000,
        ..Verse::default()
    };
    let all = [By::One(0), By::One(1), By::All];
    let mut own: Vec<_> = [0, 29_000, 32_000]
        .into_iter()
        .zip(all)
        .map(|(at, by)| verse(at, by))
        .collect();
    own.push(rest);
    let own = Sheet::new(own, Site::Amll);
    sings(&t, Words::Timed(own.into()), &board, cx);
    let is = |id, cx: &mut VisualTestContext| cx.debug_bounds(id).is_some();
    let line = at("line-1", cx);
    for n in ["behind-0", "behind-1", "behind-2"] {
        assert!(is(n, cx), "{n}");
    }
    assert!(at("behind-1", cx).bottom() <= line.bottom() && is("line-3", cx));
    click("more", cx);
    click("sites", cx);
    click("effects", cx);
    assert!(!lock(&t.player).look().effects && !is("behind-1", cx) && is("line-3", cx));
}

#[gpui::test]
fn each_place_has_its_own_volume(cx: &mut TestAppContext) {
    let (t, _board, cx) = hosted(cx);
    click("devices", cx);
    let far = along("other-0", 0.95, cx);
    cx.simulate_click(far, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("zone-0").is_some(), "it was not chosen");
    let asked = t.ordered();
    assert!(
        matches!(&asked[..], [Order::Volume { output, to, .. }] if output == "o2" && *to == 95.),
        "{asked:?}"
    );
    // Nor when it is let go beside the bar, on the place itself.
    let from = along("other-0", 0.4, cx);
    let beside = at("zone-0", cx).origin + point(px(60.), px(4.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(beside, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(beside, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("zone-0").is_some(), "it was not chosen");
    let asked = t.ordered();
    let volume = |o: &Order| matches!(o, Order::Volume { output, .. } if output == "o2");
    assert!(asked.iter().all(volume), "{asked:?}");
    click("move-0", cx);
    let moved = t.ordered();
    assert!(matches!(&moved[..], [Order::Transfer { .. }]), "{moved:?}");
    assert!(cx.debug_bounds("zone-0").is_none());
}

/// Of two that play the same each has its own button.
#[gpui::test]
fn each_of_a_group_is_put_to_sleep_by_itself(cx: &mut TestAppContext) {
    let (mut t, board, cx) = hosted(cx);
    let mut group = zone(1, "playing", "歌", 30);
    let other = zone(2, "playing", "歌", 40)["outputs"][0].clone();
    group["outputs"].as_array_mut().unwrap().push(other);
    for output in group["outputs"].as_array_mut().unwrap() {
        output["source_controls"] = json!([{
            "control_key": "1", "display_name": "x", "status": "selected", "supports_standby": true,
        }]);
    }
    t.zones(json!([group]), &board, cx);
    click("devices", cx);
    for (part, id) in [("part-0", "o1"), ("part-1", "o2")] {
        // It is beside the other button.
        let part = at(part, cx);
        let power = point(part.left() - px(22.), part.center().y);
        cx.simulate_mouse_move(power, None, Modifiers::none());
        cx.simulate_click(power, Modifiers::none());
        cx.run_until_parked();
        let asked = format!("{:?}", t.ordered());
        assert!(asked.contains(id) && asked.contains("Sleep"), "{asked}");
    }
}

/// Of two of which one sleeps, each button says what it does itself.
#[gpui::test]
fn each_of_a_group_says_what_its_own_button_does(cx: &mut TestAppContext) {
    let (mut t, board, cx) = hosted(cx);
    let mut group = zone(1, "playing", "歌", 30);
    let other = zone(2, "playing", "歌", 40)["outputs"][0].clone();
    group["outputs"].as_array_mut().unwrap().push(other);
    for (n, status) in ["standby", "selected"].into_iter().enumerate() {
        group["outputs"][n]["source_controls"] = json!([{
            "control_key": "1", "display_name": "x", "status": status, "supports_standby": true,
        }]);
    }
    t.zones(json!([group]), &board, cx);
    click("devices", cx);
    for (part, says) in [("part-0", "tip-唤醒"), ("part-1", "tip-待机")] {
        let part = at(part, cx);
        let power = point(part.left() - px(22.), part.center().y);
        cx.simulate_mouse_move(power, None, Modifiers::none());
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert!(cx.debug_bounds(says).is_some(), "{says}");
    }
}

#[gpui::test]
fn roon_radio_is_in_the_row_and_after_the_last_song(cx: &mut TestAppContext) {
    let (mut t, board, cx) = hosted(cx);
    let mut with = zone(1, "playing", "歌", 30);
    with["settings"] = json!({"shuffle": false, "loop": "disabled", "auto_radio": true});
    t.zones(json!([with]), &board, cx);
    click("tab-next", cx);
    let set = |t: &Test| match &t.ordered()[..] {
        [Order::Setting { name, .. }] => *name,
        other => panic!("{other:?}"),
    };
    for id in ["radio", "after-all"] {
        click(id, cx);
        assert_eq!(set(&t), "auto_radio", "{id}");
    }
    click("shuffle", cx);
    assert_eq!(set(&t), "shuffle");
    click("loop", cx);
    assert_eq!(set(&t), "loop");
}

#[gpui::test]
fn an_address_is_typed_in_the_input_box(cx: &mut TestAppContext) {
    let remote = Host::default().remote();
    let window = Some(7);
    let (mut t, board, cx) = open_as(Some(place(remote, window)), LARGE, cx);
    let found = News::Found {
        servers: vec![],
        failed: None,
    };
    t.news(found, &board, cx);
    typed("192.168.1.9", &board, cx);
    // Again, when it was not reached.
    press("enter enter", &board, cx);
    let address = || Order::Address("192.168.1.9".into());
    assert_eq!(t.ordered(), [address(), address()]);
    // Once it is there the address is nothing to search for.
    let one = json!([zone(1, "playing", "歌", 30)]);
    t.zones(one, &board, cx);
    assert!(cx.debug_bounds("main").is_some() && cx.debug_bounds("kind-0").is_none());
    assert!(lock(&t.library).searched.is_empty());
}

#[gpui::test]
fn an_address_may_be_typed_before_it_is_asked_for(cx: &mut TestAppContext) {
    let remote = Host::default().remote();
    let window = Some(7);
    let (mut t, board, cx) = open_as(Some(place(remote, window)), LARGE, cx);
    typed("192.168.1.9", &board, cx);
    let found = News::Found {
        servers: vec![],
        failed: None,
    };
    t.news(found, &board, cx);
    press("enter", &board, cx);
    assert_eq!(t.ordered(), [Order::Address("192.168.1.9".into())]);
    let one = json!([zone(1, "playing", "歌", 30)]);
    t.zones(one, &board, cx);
    assert!(cx.debug_bounds("main").is_some());
    assert!(lock(&t.library).searched.is_empty());
}

#[gpui::test]
fn with_a_page_for_the_settings_the_menu_has_none(cx: &mut TestAppContext) {
    let (t, board, cx) = hosted(cx);
    lock(&t.player).apart = true;
    changed(&board, cx);
    click("more", cx);
    assert!(cx.debug_bounds("apart").is_some());
    for stays in ["small", "front", "screens", "leave"] {
        assert!(cx.debug_bounds(stays).is_some(), "{stays}");
    }
    for gone in ["keys", "lyrics", "sites", "strip-words", "afar", "compat"] {
        assert!(cx.debug_bounds(gone).is_none(), "{gone} is on the page");
    }
    click("screens", cx);
    assert!(cx.debug_bounds("told-screens").is_some());
    assert!(cx.debug_bounds("under-first").is_none());
}

#[gpui::test]
fn what_is_open_follows_the_language(cx: &mut TestAppContext) {
    let (_t, board, cx) = hosted(cx);
    lang::with(lang::Lang::En, || {
        // The menus are wider then, and are still in the window.
        click("more", cx);
        let menu = at("menu", cx);
        assert!(menu.size.width > px(200.) && menu.right() <= px(LARGE.0));
        press("escape", &board, cx);
        click("devices", cx);
        assert!(at("sheet", cx).right() <= px(LARGE.0));
        press("escape", &board, cx);
    });
    finds("周杰伦", &board, cx);
    let subtitle = |cx: &mut VisualTestContext| {
        board.update(cx, |b, _| {
            let found = b.finder.found().unwrap();
            let artists = found.sections.iter().find(|s| s.kind == Some(Kind::Artist));
            artists.unwrap().entries[0].subtitle.clone()
        })
    };
    assert_eq!(subtitle(cx), "1 张专辑");
    lang::with(lang::Lang::En, || {
        board.update(cx, Board::relabel);
        cx.run_until_parked();
        assert_eq!(subtitle(cx), "1 album");
    });
    board.update(cx, Board::relabel);
    assert_eq!(subtitle(cx), "1 张专辑");
}

#[gpui::test]
fn what_is_there_in_place_of_a_song_is_in_english_too(cx: &mut TestAppContext) {
    let (_t, board, cx) = hosted(cx);
    lang::with(lang::Lang::En, || {
        let (title, _) = board.update(cx, |b, _| b.instead(None));
        assert_eq!(title, "Where do you want to play?");
        for own in [None, Some(Kind::Track), Some(Kind::Work), Some(Kind::Other)] {
            assert!(!lang::has_chinese(list::kind(own)));
        }
        let others = ["translation", "romanization"];
        assert_eq!(
            words::credits(Site::Lrclib, &others, true),
            "Lyrics from lrclib.net; translation and romanization from AMLL; translation by your Claude"
        );
        assert_eq!(super::super::panel::speakers(1), "1 speaker");
    });
}
