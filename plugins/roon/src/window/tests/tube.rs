//! What is there only with YouTube as the source, and the way to it and back.

use ft_plugin_guest::Host;
use own_window::hosted::LARGE;

use super::panel::{place, press};
use super::*;
use crate::tube::{shelf::LIBRARY, Standing, Why, OUTPUT};

/// The panel with YouTube as the source, and nothing to play yet.
fn tube(cx: &mut TestAppContext) -> (Test, Entity<Board>, &mut VisualTestContext) {
    let remote = Host::default().remote();
    let window = Some(7);
    let (t, board, cx) = open_as(Some(place(remote, window)), LARGE, cx);
    from(Source::YouTube, &t, &board, cx);
    (t, board, cx)
}

fn from(source: Source, t: &Test, board: &Entity<Board>, cx: &mut VisualTestContext) {
    let output = (source == Source::YouTube).then(|| OUTPUT.to_string());
    t.news(News::Source { source, output }, board, cx);
    // All of it has gone to its place.
    cx.executor().advance_clock(Duration::from_secs(1));
    changed(board, cx);
}

/// The one zone it has, with a song or without.
fn zoned(state: &str, song: bool, t: &mut Test, board: &Entity<Board>, cx: &mut VisualTestContext) {
    let mut one = zone(1, state, "歌", 30);
    one["zone_id"] = json!(OUTPUT);
    one["outputs"][0]["output_id"] = json!(OUTPUT);
    if !song {
        one["now_playing"] = Value::Null;
    }
    t.zones(json!([one]), board, cx);
}

fn stands(standing: Standing, t: &Test, board: &Entity<Board>, cx: &mut VisualTestContext) {
    t.news(News::Tube(standing), board, cx);
}

fn there(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(id).is_some()
}

#[gpui::test]
fn the_source_is_chosen_by_its_name_or_instead_of_a_server(cx: &mut TestAppContext) {
    let remote = Host::default().remote();
    let window = Some(7);
    let (mut t, board, cx) = open_as(Some(place(remote, window)), LARGE, cx);
    let found = News::Found {
        servers: vec![],
        failed: None,
    };
    t.news(found, &board, cx);
    click("to-youtube", cx);
    assert_eq!(t.ordered(), [Order::Source(Source::YouTube)]);
    from(Source::YouTube, &t, &board, cx);
    assert!(!there("to-youtube", cx));
    zoned("stopped", false, &mut t, &board, cx);
    click("more", cx);
    assert!(there("compat", cx) && !there("leave", cx));
    press("escape", &board, cx);
    click("source-youtube", cx);
    assert_eq!(t.ordered(), [], "it is that already");
    click("source-roon", cx);
    assert_eq!(t.ordered(), [Order::Source(Source::Roon)]);
    from(Source::Roon, &t, &board, cx);
    plays(&mut t, &board, cx);
    assert!(!there("library", cx));
    click("more", cx);
    assert!(there("leave", cx) && !there("compat", cx) && !there("sign", cx));
}

#[gpui::test]
fn the_arrows_go_from_one_source_to_the_other(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    press("right ctrl-left alt-left", &board, cx);
    assert_eq!(
        t.ordered(),
        [],
        "it is that already, and these are not for it"
    );
    // They are for what is on top, and for what is typed.
    click("more", cx);
    press("left", &board, cx);
    press("escape", &board, cx);
    board.update(cx, |b, cx| b.typed("歌", cx));
    press("left", &board, cx);
    assert_eq!(t.ordered(), []);
    board.update(cx, |b, cx| b.typed("", cx));
    press("left", &board, cx);
    assert_eq!(t.ordered(), [Order::Source(Source::Roon)]);
    // The address of a server is typed too.
    from(Source::Roon, &t, &board, cx);
    let found = News::Found {
        servers: vec![],
        failed: None,
    };
    t.news(found, &board, cx);
    board.update(cx, |b, cx| b.typed("192.168.1.5", cx));
    press("right", &board, cx);
    assert_eq!(t.ordered(), []);
    board.update(cx, |b, cx| b.typed("", cx));
    press("right", &board, cx);
    assert_eq!(t.ordered(), [Order::Source(Source::YouTube)]);
}

#[gpui::test]
fn what_youtube_plays_is_wide_with_all_of_it_in_one_row(cx: &mut TestAppContext) {
    let remote = Host::default().remote();
    let (mut t, board, cx) = open_as(Some(place(remote, Some(7))), LARGE, cx);
    plays(&mut t, &board, cx);
    let square = at("cover", cx).size;
    assert_eq!(square.width, square.height);
    from(Source::YouTube, &t, &board, cx);
    // The names stay while there is nothing else yet.
    assert!(there("source-roon", cx) && there("title", cx));
    zoned("playing", true, &mut t, &board, cx);
    for high in [LARGE.1, LARGE.1 - 40., LARGE.1 - 64.] {
        cx.simulate_resize(size(px(LARGE.0), px(high)));
        cx.run_until_parked();
        let cover = at("cover", cx);
        let shape = cover.size.width / cover.size.height;
        assert!((shape - 16. / 9.).abs() < 0.01, "{high}: {cover:?}");
        assert!(cover.size.width > square.width);
        let column = ["source-youtube", "title", "by", "main"].map(|id| at(id, cx));
        for (over, under) in std::iter::once(&cover).chain(&column).zip(&column) {
            assert!(over.bottom() <= under.top(), "{high}: {over:?} {under:?}");
        }
        let row = ["next", "volume", "devices", "tab-words"].map(|id| at(id, cx));
        for (one, next) in row.iter().zip(&row[1..]) {
            assert!(one.right() <= next.left(), "{high}: {one:?} {next:?}");
        }
        assert!(row[1].size.width >= px(60.), "{high}: {:?}", row[1]);
        assert!(row[2].right() <= cover.right() + px(1.), "{high}");
        assert!(at("main", cx).bottom() <= px(high - 16.), "{high}");
        assert!(
            at("more", cx).right() <= px(LARGE.0)
                && at("library", cx).left() > at("tab-next", cx).right()
        );
    }
    // Where it plays is chosen over the button for it.
    let button = at("devices", cx);
    click("devices", cx);
    let sheet = at("sheet", cx);
    assert!(sheet.bottom() <= button.top() && sheet.right() <= button.right() + px(1.));
    assert!(sheet.left() > px(0.) && sheet.top() > px(0.));
}

#[gpui::test]
fn it_goes_from_one_width_to_the_other_bit_by_bit(cx: &mut TestAppContext) {
    let remote = Host::default().remote();
    let (mut t, board, cx) = open_as(Some(place(remote, Some(7))), LARGE, cx);
    plays(&mut t, &board, cx);
    let square = at("cover", cx).size.width;
    let output = Some(OUTPUT.to_string());
    let source = Source::YouTube;
    t.news(News::Source { source, output }, &board, cx);
    let wide = |after: u64, cx: &mut VisualTestContext| {
        cx.executor().advance_clock(Duration::from_millis(after));
        changed(&board, cx);
        at("cover", cx).size.width
    };
    let begun = wide(0, cx);
    let (some, all) = (wide(100, cx), wide(1000, cx));
    assert!(begun < some && some < all, "{begun:?} {some:?} {all:?}");
    assert!((begun - square).abs() < px(1.), "{begun:?} {square:?}");
}

#[gpui::test]
fn the_own_lists_are_there_for_who_signed_in(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("stopped", false, &mut t, &board, cx);
    click("library", cx);
    assert_eq!(t.ordered(), [Order::SignIn]);
    // The window for it is on its way.
    click("library", cx);
    assert_eq!(t.ordered(), []);
    let signed = Standing {
        signed: true,
        ..Standing::default()
    };
    stands(signed, &t, &board, cx);
    click("library", cx);
    until(&board, cx, |b| b.finder.opened().is_some_and(|o| !o.busy));
    assert!(board.update(cx, |b, _| b.finder.opened().unwrap().own));
    assert_eq!(lock(&t.library).searched, [LIBRARY]);
    board.update(cx, |b, cx| b.finder.back().then(|| cx.notify()));
    cx.run_until_parked();
    click("more", cx);
    click("sign", cx);
    assert_eq!(t.ordered(), [Order::SignOut]);
}

#[gpui::test]
fn there_is_a_way_out_when_nothing_is_to_be_heard(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("stopped", true, &mut t, &board, cx);
    let trouble = |why, compat| Standing {
        trouble: Some(why),
        compat,
        ..Standing::default()
    };
    stands(trouble(Why::NoProgram, false), &t, &board, cx);
    click("copy-command", cx);
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some("winget install yt-dlp.yt-dlp"));
    click("other-way", cx);
    click("retry", cx);
    assert_eq!(t.ordered(), [Order::Compat(true), Order::Retry]);
    stands(trouble(Why::Silent, true), &t, &board, cx);
    assert!(!there("copy-command", cx));
    click("other-way", cx);
    assert_eq!(t.ordered(), [Order::Compat(false)]);
    stands(Standing::default(), &t, &board, cx);
    assert!(!there("retry", cx));
}

#[gpui::test]
fn an_ad_can_be_skipped_once_the_site_lets_it_be(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("loading", true, &mut t, &board, cx);
    let ad = |skips| Standing {
        compat: true,
        ad: true,
        skips,
        ..Standing::default()
    };
    stands(ad(false), &t, &board, cx);
    assert!(!there("skip-ad", cx));
    stands(ad(true), &t, &board, cx);
    click("skip-ad", cx);
    assert_eq!(t.ordered(), [Order::Skip]);
}

#[gpui::test]
fn what_was_searched_for_elsewhere_is_searched_for_anew(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("stopped", false, &mut t, &board, cx);
    board.update(cx, |b, cx| b.typed("周杰伦", cx));
    cx.executor().advance_clock(PAUSE);
    cx.run_until_parked();
    assert!(
        lock(&t.library).searched.is_empty(),
        "it waits longer than a server needs"
    );
    cx.executor().advance_clock(LONGER - PAUSE);
    cx.run_until_parked();
    let done = |b: &mut Board| b.finder.found().is_some_and(|f| !f.busy);
    until(&board, cx, done);
    assert_eq!(
        lock(&t.library).searched,
        ["周杰伦"],
        "in one way to write it"
    );
    from(Source::Roon, &t, &board, cx);
    assert!(board.update(cx, |b, _| b.finder.found().is_none()));
    plays(&mut t, &board, cx);
    until(&board, cx, done);
    // The server is asked in every way.
    let ways = crate::chinese::ways("周杰伦").len();
    assert!(ways > 1);
    assert_eq!(lock(&t.library).searched.len(), 1 + ways);
}
