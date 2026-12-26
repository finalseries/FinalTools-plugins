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
fn the_source_is_chosen_at_its_button_or_instead_of_a_server(cx: &mut TestAppContext) {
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
    assert!(!there("source-roon", cx), "it has a button of its own");
    press("escape", &board, cx);
    click("source", cx);
    let (button, first) = (at("source", cx), at("source-roon", cx));
    assert!(first.top() >= button.bottom() && first.right() <= button.right());
    click("source-youtube", cx);
    assert_eq!(t.ordered(), [], "it is that already");
    assert!(!there("source-roon", cx));
    click("source", cx);
    click("source-roon", cx);
    assert_eq!(t.ordered(), [Order::Source(Source::Roon)]);
    from(Source::Roon, &t, &board, cx);
    plays(&mut t, &board, cx);
    assert!(!there("library", cx));
    click("more", cx);
    assert!(there("leave", cx) && !there("compat", cx) && !there("sign", cx));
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
