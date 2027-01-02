//! What is there only with YouTube as the source, and the way to it and back.

use ft_plugin_guest::Host;
use own_window::hosted::LARGE;

use super::panel::{place, press};
use super::*;
use crate::core::library::CLAUDES;
use crate::finder::Kind;
use crate::link::Target;
use crate::stage::Nest;
use crate::tube::tv::Unlinked;
use crate::tube::{
    shelf::LIBRARY, Ad, Linking, Lists, Own, Picks, Plan, Saving, Standing, Unpicked, Went, Who,
    Why, OUTPUT,
};
use crate::window::panel::Tab;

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
    assert!(!there("tab-lists", cx) && !there("sign-in", cx) && !there("films", cx));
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
                && at("sign-in", cx).left() >= at("tab-lists", cx).right()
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
fn who_pays_for_it_sees_that_in_its_name(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    let mut title = None;
    for (plan, name) in [
        (None, "YouTube"),
        (Some(Plan::Premium), "YouTube Premium"),
        (Some(Plan::Lite), "YouTube Premium Lite"),
        (Some(Plan::Music), "YouTube Music Premium"),
    ] {
        let who = Who {
            name: "林夜".into(),
            image: None,
            plan,
        };
        let standing = Standing {
            who: Some(who),
            ..signed()
        };
        stands(standing, &t, &board, cx);
        board.update(cx, |b, _| {
            assert_eq!(b.called(Source::YouTube), name);
            assert_eq!(b.called(Source::Roon), "Roon");
        });
        let row = ["source-roon", "source-youtube", "films"].map(|id| at(id, cx));
        for (one, next) in row.iter().zip(&row[1..]) {
            assert!(one.right() <= next.left(), "{name}: {one:?} {next:?}");
        }
        let cover = at("cover", cx);
        assert!(row[2].right() <= cover.right() + px(1.), "{name}");
        // What is paid for is a line of its own, which moves nothing.
        assert_eq!(there("plan", cx), plan.is_some(), "{name}");
        assert_eq!(*title.get_or_insert(at("title", cx)), at("title", cx));
        if plan.is_some() {
            let (line, title) = (at("plan", cx), at("title", cx));
            assert!(
                line.top() > cover.bottom() && line.bottom() <= title.top(),
                "{line:?} {title:?}"
            );
        }
    }
    stands(Standing::default(), &t, &board, cx);
    board.update(cx, |b, _| assert_eq!(b.called(Source::YouTube), "YouTube"));
}

#[gpui::test]
fn what_is_paid_for_comes_each_time_the_panel_opens(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("paused", true, &mut t, &board, cx);
    let frames = |cx: &mut VisualTestContext| cx.update(|w, cx| w.simulate_next_frame(cx));
    while frames(cx) > 0 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
    let who = Who {
        name: "林夜".into(),
        image: None,
        plan: Some(Plan::Lite),
    };
    let standing = Standing {
        who: Some(who),
        ..signed()
    };
    stands(standing, &t, &board, cx);
    let moves = |cx: &mut VisualTestContext| {
        let now = cx.executor().now();
        board.update(cx, |b, _| b.shine.moves(now))
    };
    // Nothing else moves, and it goes on by itself.
    assert!(moves(cx) && frames(cx) > 0);
    cx.executor().advance_clock(Duration::from_secs(3));
    changed(&board, cx);
    assert!(!moves(cx));
    // Under the pointer it bursts. Closed, nothing of it goes on, and nothing waits.
    let names = at("source-youtube", cx).center();
    cx.simulate_mouse_move(names, None, gpui::Modifiers::default());
    assert!(moves(cx));
    board.update(cx, |b, cx| b.closed(cx));
    cx.run_until_parked();
    assert!(!moves(cx) && board.update(cx, |b, _| b.shine.waits.is_none()));
    board.update(cx, |b, cx| b.again_open(Host::default().remote(), cx));
    cx.run_until_parked();
    assert!(moves(cx) && board.update(cx, |b, _| b.shine.waits.is_some()));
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

fn signed() -> Standing {
    Standing {
        signed: true,
        ..Standing::default()
    }
}

/// The page to sign in with was asked for, and where it is to be.
fn signs(t: &Test) -> Nest {
    let mut asked = t.ordered();
    let Some(Order::SignIn(Some(nest))) = asked.pop() else {
        panic!()
    };
    assert!(asked.is_empty());
    nest
}

#[gpui::test]
fn the_own_lists_are_there_for_who_signed_in(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    lock(&t.library).own = vec![("夜里听", "2 首", "1"), ("海边", "2 首", "2")];
    zoned("playing", true, &mut t, &board, cx);
    click("tab-lists", cx);
    assert!(there("lists-sign", cx) && !there("lists", cx));
    stands(signed(), &t, &board, cx);
    let own = |b: &mut Board| b.lists.opened().is_some_and(|o| o.own && !o.busy);
    until(&board, cx, own);
    assert_eq!(lock(&t.library).searched, [LIBRARY]);
    // Beside each other, with all of the others under them, and what plays stays.
    let (one, two) = (at("list-0", cx), at("list-1", cx));
    assert!(one.right() < two.left() && one.top() == two.top());
    assert!(at("lists", cx).bottom() <= at("next-bar", cx).top() && there("main", cx));
    click("list-0", cx);
    let songs = |b: &mut Board| b.lists.opened().is_some_and(|o| !o.own && !o.busy);
    until(&board, cx, songs);
    assert!(there("row-0", cx) && !there("lists", cx));
    // One thing back, and there the lists are again.
    press("escape", &board, cx);
    assert!(there("list-1", cx));
    // Searched for, something else is there, and then they are again.
    board.update(cx, |b, cx| b.typed("周杰伦", cx));
    cx.run_until_parked();
    assert!(!there("lists", cx));
    board.update(cx, |b, cx| b.typed("", cx));
    cx.run_until_parked();
    assert!(there("lists", cx));
    // They go with whoever has them.
    click("who", cx);
    click("sign-out", cx);
    assert_eq!(t.ordered(), [Order::SignOut]);
    stands(Standing::default(), &t, &board, cx);
    assert!(there("lists-sign", cx) && board.update(cx, |b, _| b.lists.depth() == 0));
    from(Source::Roon, &t, &board, cx);
    assert!(!there("next-bar", cx));
}

#[gpui::test]
fn in_another_language_the_site_is_asked_anew(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    lock(&t.library).own = vec![("夜里听", "2 首", "1")];
    zoned("playing", true, &mut t, &board, cx);
    stands(signed(), &t, &board, cx);
    click("tab-lists", cx);
    let own = |b: &mut Board| b.lists.opened().is_some_and(|o| o.own && !o.busy);
    until(&board, cx, own);
    board.update(cx, |b, cx| b.search_for("周杰伦".into(), cx));
    let found = |b: &mut Board| b.finder.found().is_some_and(|f| !f.busy);
    until(&board, cx, found);
    // One of the lists is open, and so is something that was found.
    board.update(cx, |b, cx| {
        let sections = b.finder.found().unwrap().sections;
        let albums = sections.iter().find(|s| s.kind == Some(Kind::Album));
        let list = b.lists.opened().unwrap().entries[0].clone();
        let output = b.player().output().unwrap().to_string();
        b.finder.open(&albums.unwrap().entries[0], &output);
        b.lists.open(&list, &output);
        b.chosen = Some(1);
        cx.notify();
    });
    let open = |b: &mut Board| {
        let read = |f: &Finder| f.opened().is_some_and(|o| !o.busy && !o.entries.is_empty());
        read(&b.finder) && read(&b.lists)
    };
    until(&board, cx, open);
    lock(&t.library).searched.clear();
    board.update(cx, Board::relabel);
    until(&board, cx, |b| found(b) && open(b));
    board.update(cx, |b, _| {
        assert_eq!((b.finder.depth(), b.lists.depth()), (1, 2));
    });
    let mut searched = lock(&t.library).searched.clone();
    searched.sort();
    searched.dedup();
    assert_eq!(searched, [LIBRARY, "周杰伦"]);
}

#[gpui::test]
fn what_is_typed_and_selected_stays_in_another_language(cx: &mut TestAppContext) {
    let (_t, board, cx) = tube(cx);
    let fields = |b: &Board| [b.search.clone(), b.address.clone()];
    let before = board.update(cx, |b, _| fields(b));
    board.update(cx, |b, cx| {
        b.wrong = over::combo(&gpui::Modifiers::default(), "p").err();
        b.search.update(cx, |f, cx| f.set("周杰伦", cx));
    });
    lang::with(lang::Lang::En, || {
        board.update(cx, Board::relabel);
        board.update(cx, |b, cx| {
            assert!(fields(b) == before, "the fields are the same ones");
            assert_eq!(b.search.read(cx).text(), "周杰伦");
            let why = b.wrong.expect("why a key cannot be used is still said");
            assert!(!lang::has_chinese(&why));
        });
    });
}

#[gpui::test]
fn a_list_that_was_made_since_is_there_once_the_tab_is_pressed(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    lock(&t.library).own = vec![("夜里听", "2 首", "1")];
    zoned("playing", true, &mut t, &board, cx);
    stands(signed(), &t, &board, cx);
    click("tab-lists", cx);
    until(&board, cx, |b| b.lists.opened().is_some_and(|o| !o.busy));
    assert!(there("list-0", cx) && !there("list-1", cx));
    lock(&t.library).own.push(("海边", "2 首", "2"));
    click("tab-lists", cx);
    until(&board, cx, |b| b.lists.opened().is_some_and(|o| !o.busy));
    assert!(there("list-1", cx));
}

#[gpui::test]
fn the_song_is_copied_by_its_name_or_who_sings_it(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    let copied = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
    };
    zoned("playing", false, &mut t, &board, cx);
    click("title", cx);
    assert_eq!(copied(cx), None, "nothing plays");
    let mut one = zone(1, "playing", "歌", 30);
    one["zone_id"] = json!(OUTPUT);
    one["outputs"][0]["output_id"] = json!(OUTPUT);
    one["now_playing"]["three_line"] =
        json!({"line1": "江南", "line2": "林俊杰", "line3": "第二天堂"});
    t.zones(json!([one]), &board, cx);
    for id in ["title", "by"] {
        cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("x".into())));
        click(id, cx);
        assert_eq!(copied(cx).as_deref(), Some("林俊杰 - 江南"));
    }
    assert!(there("toast", cx));
    // Beside a short name there is nothing to press, and a long one ends where the cover does.
    let cover = at("cover", cx);
    assert!(at("title", cx).right() < cover.center().x);
    one["now_playing"]["three_line"]["line1"] = json!("江南".repeat(60));
    t.zones(json!([one]), &board, cx);
    assert!(at("title", cx).right() <= cover.right());
    assert!(at("title", cx).right() > cover.center().x);
}

#[gpui::test]
fn what_plays_next_is_folded_under_the_lists(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    lock(&t.library).own = vec![("夜里听", "2 首", "1")];
    zoned("playing", true, &mut t, &board, cx);
    stands(signed(), &t, &board, cx);
    click("tab-lists", cx);
    until(&board, cx, |b| b.lists.opened().is_some_and(|o| !o.busy));
    let settles = |cx: &mut VisualTestContext| {
        // An animation begins when it is first drawn.
        changed(&board, cx);
        cx.executor().advance_clock(Duration::from_secs(1));
        changed(&board, cx);
        at("next-bar", cx)
    };
    let folded = settles(cx);
    assert!(folded.bottom() <= px(LARGE.1), "{folded:?}");
    click("next-bar", cx);
    let open = settles(cx);
    assert!(open.top() < folded.top() - px(100.), "{open:?} {folded:?}");
    click("next-bar", cx);
    assert_eq!(settles(cx), folded);
}

#[gpui::test]
fn the_page_to_sign_in_with_is_in_the_panel(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    click("sign-in", cx);
    let nest = signs(&t);
    assert_eq!(nest.window, 7);
    let scale = cx.update(|window, _| window.scale_factor());
    let (wide, high) = (
        nest.frame.wide as f32 / scale,
        nest.frame.high as f32 / scale,
    );
    assert!(wide > 900. && high > 480., "{nest:?}");
    let asks = Standing {
        signing: true,
        asks: "accounts.google.com".into(),
        ..Standing::default()
    };
    stands(asks, &t, &board, cx);
    assert!(there("page-host", cx) && there("page-back", cx) && !there("main", cx));
    // Esc is for it.
    press("escape", &board, cx);
    stands(Standing::default(), &t, &board, cx);
    assert!(!there("page-back", cx) && there("main", cx));
    // Only YouTube has a page.
    click("more", cx);
    click("sign", cx);
    signs(&t);
    from(Source::Roon, &t, &board, cx);
    assert!(!there("page-back", cx));
}

#[gpui::test]
fn the_page_stays_when_what_was_told_before_comes_after_it(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    click("sign-in", cx);
    let nest = signs(&t);
    // As when the person signed out just before, which takes a while.
    stands(Standing::default(), &t, &board, cx);
    assert!(there("page-back", cx) && !there("main", cx));
    let page = nest.ask;
    let asks = Standing {
        signing: true,
        page,
        ..Standing::default()
    };
    stands(asks, &t, &board, cx);
    assert!(there("page-back", cx));
    let done = Standing { page, ..signed() };
    stands(done, &t, &board, cx);
    assert!(!there("page-back", cx) && there("main", cx));
}

#[gpui::test]
fn the_page_goes_at_once_and_comes_again(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    click("sign-in", cx);
    let first = signs(&t);
    // The browser has not said yet that it ended, nor that it began.
    click("page-back", cx);
    assert!(!there("page-back", cx) && there("main", cx));
    click("sign-in", cx);
    let second = signs(&t);
    assert!(second.ask > first.ask && there("page-back", cx));
    press("escape", &board, cx);
    assert!(!there("page-back", cx) && there("main", cx));
}

#[gpui::test]
fn what_is_typed_beside_the_page_is_not_searched_for(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    click("sign-in", cx);
    signs(&t);
    assert!(!there("page-strays", cx));
    board.update(cx, |b, cx| b.typed("a password", cx));
    press("enter space left tab", &board, cx);
    cx.executor().advance_clock(LONGER);
    cx.run_until_parked();
    assert!(there("page-strays", cx) && there("page-back", cx));
    press("escape", &board, cx);
    cx.executor().advance_clock(LONGER);
    changed(&board, cx);
    assert!(there("main", cx) && t.ordered().is_empty());
    assert!(lock(&t.library).searched.is_empty());
}

#[gpui::test]
fn a_song_is_put_into_the_queue_by_the_button_at_its_end(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    board.update(cx, |b, cx| b.typed("月光", cx));
    cx.executor().advance_clock(LONGER);
    cx.run_until_parked();
    until(&board, cx, |b| b.finder.found().is_some_and(|f| !f.busy));
    // It is there without the pointer.
    let row = board.update(cx, |b, _| {
        let Rows::Entries(entries) = &b.rows else {
            panic!()
        };
        entries.iter().position(|e| !e.opens).unwrap()
    });
    assert_eq!(row, 0);
    let (button, row) = (at("add-0", cx), at("row-0", cx));
    assert!(button.right() <= row.right() && button.right() > row.right() - px(20.));
    click("add-0", cx);
    // Pressed twice it is there once.
    click("add-0", cx);
    click("add-1", cx);
    until(&board, cx, |b| !b.finder.acting());
    let done = t.done();
    assert_eq!(done.len(), 2, "{done:?}");
    assert!(done.iter().all(|d| d.starts_with("Queue: ")), "{done:?}");
    cx.executor().advance_clock(ADDED);
    cx.run_until_parked();
    assert!(board.update(cx, |b, _| b.added.is_empty()));
}

#[gpui::test]
fn a_song_is_made_ready_where_the_pointer_or_the_keys_stay(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    board.update(cx, |b, cx| b.typed("月光", cx));
    cx.executor().advance_clock(LONGER);
    cx.run_until_parked();
    until(&board, cx, |b| b.finder.found().is_some_and(|f| !f.busy));
    let looked = |cx: &mut VisualTestContext| {
        board.update(cx, |b, _| {
            let Rows::Entries(entries) = &b.rows else {
                panic!()
            };
            entries.iter().position(|e| b.looked.as_ref() == Some(e))
        })
    };
    let over = |id: &'static str, cx: &mut VisualTestContext| {
        let to = at(id, cx).center();
        cx.simulate_mouse_move(to, None, Modifiers::default());
        cx.run_until_parked();
    };
    // Whoever only passes over it does not want it.
    over("row-0", cx);
    over("row-1", cx);
    assert_eq!(looked(cx), None);
    cx.executor().advance_clock(LOOKS);
    cx.run_until_parked();
    assert_eq!(looked(cx), Some(1));
    press("down", &board, cx);
    cx.executor().advance_clock(LOOKS);
    cx.run_until_parked();
    assert_eq!(looked(cx), Some(0));
    assert_eq!(t.done(), [] as [String; 0]);
}

#[gpui::test]
fn a_song_is_played_as_in_its_film_when_the_person_wants_it(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("stopped", false, &mut t, &board, cx);
    assert!(!there("films", cx), "there is no song");
    zoned("playing", true, &mut t, &board, cx);
    click("films", cx);
    assert_eq!(t.ordered(), [Order::Film(true)]);
    let films = Standing {
        films: true,
        film: true,
        ..Standing::default()
    };
    stands(films, &t, &board, cx);
    click("films", cx);
    assert_eq!(t.ordered(), [Order::Film(false)]);
    let is_film = Standing {
        is_film: true,
        ..Standing::default()
    };
    stands(is_film, &t, &board, cx);
    assert!(!there("films", cx), "it is one already");
}

#[gpui::test]
fn a_film_is_for_who_has_the_panel_open(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    let watched = |cx: &mut VisualTestContext| board.update(cx, |b, _| b.watched);
    assert!(watched(cx), "one may come at any time");
    // What was searched for is in its place for a moment only.
    board.update(cx, |b, cx| b.typed("月光", cx));
    cx.run_until_parked();
    assert!(watched(cx));
    board.update(cx, |b, cx| b.closed(cx));
    cx.run_until_parked();
    assert!(!watched(cx));
}

#[gpui::test]
fn the_small_window_has_the_lists_in_place_of_the_queue(cx: &mut TestAppContext) {
    let (mut t, board, cx) = open(cx);
    from(Source::YouTube, &t, &board, cx);
    zoned("paused", true, &mut t, &board, cx);
    click("library", cx);
    assert_eq!(t.ordered(), [Order::SignIn(None)]);
    // The window for it is on its way.
    click("library", cx);
    assert_eq!(t.ordered(), []);
    stands(signed(), &t, &board, cx);
    click("library", cx);
    until(&board, cx, |b| b.finder.opened().is_some_and(|o| !o.busy));
    assert!(board.update(cx, |b, _| b.finder.opened().unwrap().own));
    assert_eq!(lock(&t.library).searched, [LIBRARY]);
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
    click("other-way", cx);
    click("retry", cx);
    assert_eq!(t.ordered(), [Order::CompatOnce, Order::Retry]);
    stands(trouble(Why::Silent, true), &t, &board, cx);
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
        ad: Some(Ad {
            skips,
            ..Ad::default()
        }),
        ..Standing::default()
    };
    // One that cannot be skipped, or of which that is not known.
    stands(ad(false), &t, &board, cx);
    assert!(!there("skip-ad", cx) && !there("skip-soon", cx) && there("no-ads", cx));
    let soon = Standing {
        ad: Some(Ad {
            waits: Some(5),
            left: Some(20),
            nth: Some((1, 2)),
            skips: false,
        }),
        ..ad(false)
    };
    stands(soon, &t, &board, cx);
    let said = |short| {
        board.read_with(cx, |b, _| {
            let zone = b.player().shown().cloned();
            b.no_bar(zone.as_ref(), short)
        })
    };
    assert_eq!(said(false).unwrap(), "兼容模式的广告 1/2，还有 20 秒");
    assert_eq!(said(true).unwrap(), "广告 20 秒");
    // It is too early for that.
    assert!(!there("skip-ad", cx));
    click("skip-soon", cx);
    assert_eq!(t.ordered(), []);
    stands(ad(true), &t, &board, cx);
    click("skip-ad", cx);
    assert_eq!(t.ordered(), [Order::Skip]);
    // The other way to play has none.
    click("no-ads", cx);
    assert_eq!(t.ordered(), [Order::Compat(false)]);
    // On a TV they are that one's, whichever way it is played here.
    let away = Standing {
        tv: Some(1),
        ..ad(true)
    };
    stands(away, &t, &board, cx);
    assert!(there("skip-ad", cx) && !there("skip-soon", cx) && !there("no-ads", cx));
    stands(Standing::default(), &t, &board, cx);
    assert!(!there("skip-ad", cx) && !there("no-ads", cx));
}

#[gpui::test]
fn what_was_searched_for_elsewhere_is_searched_for_anew(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("paused", true, &mut t, &board, cx);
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

/// Heard on the first of two TVs, or here.
fn with_tvs(tv: Option<u64>) -> Standing {
    Standing {
        tvs: vec![(4, "小米 电视".into()), (5, "卧室".into())],
        tv,
        ..Standing::default()
    }
}

#[gpui::test]
fn where_youtube_is_heard_is_chosen_from_this_computer_and_the_tvs(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    stands(Standing::default(), &t, &board, cx);
    click("devices", cx);
    assert!(there("place-0", cx) && there("link", cx) && !there("place-1", cx));
    click("place-0", cx);
    assert_eq!(t.ordered(), [], "it is heard there already");
    stands(with_tvs(None), &t, &board, cx);
    click("place-2", cx);
    assert_eq!(t.ordered(), [Order::Place(Some(5))]);
    assert!(!there("place-0", cx), "it is done");
    stands(with_tvs(Some(5)), &t, &board, cx);
    click("devices", cx);
    assert!(at("place-2", cx).size.height > at("place-1", cx).size.height);
    let place = at("place-1", cx);
    cx.simulate_mouse_move(place.center(), None, Modifiers::none());
    click("unlink", cx);
    assert_eq!(
        t.ordered(),
        [Order::Unlink(4)],
        "and it is not chosen by that"
    );
    click("place-0", cx);
    assert_eq!(t.ordered(), [Order::Place(None)]);
    // What to do when it does not answer.
    let off = Standing {
        trouble: Some(Why::NoScreen),
        ..with_tvs(Some(5))
    };
    stands(off, &t, &board, cx);
    assert!(!there("other-way", cx));
    click("play-here", cx);
    assert_eq!(t.ordered(), [Order::Place(None)]);
}

#[gpui::test]
fn the_code_of_a_tv_is_typed_or_pasted(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    stands(Standing::default(), &t, &board, cx);
    click("devices", cx);
    click("link", cx);
    assert_eq!(t.ordered(), [Order::Link(None)]);
    assert!(there("code", cx) && !there("place-0", cx));
    let whole = |code: &str| Order::Link(Some(code.into()));
    // Space plays and rests otherwise, and the arrows change the source.
    press("1 2 space x left 3 4 backspace", &board, cx);
    assert_eq!(t.ordered(), []);
    press("4 5 6 7 8 9 0 1 2", &board, cx);
    assert_eq!(t.ordered(), [whole("123456789012")]);
    press("3 backspace enter", &board, cx);
    assert_eq!(t.ordered(), [], "it is asked for");
    let turn = |linking| Standing {
        linking,
        ..Standing::default()
    };
    let wrong = Linking::Wrong(Unlinked::Silent);
    stands(turn(wrong), &t, &board, cx);
    press("enter", &board, cx);
    assert_eq!(t.ordered(), [whole("123456789012")]);
    stands(turn(Linking::Wrong(Unlinked::Code)), &t, &board, cx);
    // Another code from the start, as the TV writes it.
    let text = gpui::ClipboardItem::new_string(" 987 654 321 098\n".into());
    cx.update(|_, cx| cx.write_to_clipboard(text));
    press("ctrl-v", &board, cx);
    assert_eq!(t.ordered(), [whole("987654321098")]);
    press("escape", &board, cx);
    assert_eq!(t.ordered(), [Order::Link(None)], "not any more");
    assert!(there("place-0", cx));
    click("link", cx);
    press("1", &board, cx);
    stands(turn(Linking::Linked), &t, &board, cx);
    assert!(!there("code", cx) && !there("place-0", cx));
}

fn guessed(b: &mut Board) -> bool {
    b.guess.opened().is_some_and(|o| !o.busy)
}

#[gpui::test]
fn while_nothing_plays_there_are_songs_that_may_be_liked(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    // The words are first otherwise.
    zoned("stopped", false, &mut t, &board, cx);
    until(&board, cx, guessed);
    assert_eq!(lock(&t.library).searched, ["\u{0}guess 0"]);
    assert!(there("guessed", cx) && there("row-0", cx));
    let title = |n: usize, cx: &mut VisualTestContext| {
        board.update(cx, |b, _| match &b.rows {
            Rows::Entries(entries) => entries[n].title.clone(),
            _ => panic!(),
        })
    };
    // By two presses, by the keys, and all of them.
    click_twice("row-1", cx);
    let acts = |b: &mut Board| b.guess.acting();
    until(&board, cx, |b| !acts(b));
    let second = title(1, cx);
    assert_eq!(t.done(), [format!("Play Now: {second}")]);
    press("down enter", &board, cx);
    until(&board, cx, |b| !acts(b));
    assert_eq!(t.done(), [format!("Play Now: {}", title(0, cx))]);
    click("guess-play", cx);
    until(&board, cx, |b| !acts(b));
    assert_eq!(t.done(), ["Play Now: guess"]);
    // Others have a number of their own, which is asked for again when the panel is opened once more.
    click("guess-others", cx);
    until(&board, cx, guessed);
    let number = board.update(cx, |b, _| b.guess_at);
    assert!(number != 0);
    let last = lock(&t.library).searched.last().cloned();
    assert_eq!(last, Some(format!("\u{0}guess {number}")));
    // Something plays, and what comes next is there again.
    zoned("playing", true, &mut t, &board, cx);
    assert!(!there("guessed", cx));
}

#[gpui::test]
fn a_song_that_is_not_wanted_is_gone_at_once(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("stopped", false, &mut t, &board, cx);
    until(&board, cx, guessed);
    let before = titles(&board, cx);
    click_in("row-0", "entry-more", cx);
    assert!(!there("after", cx) && !there("last", cx));
    click("never", cx);
    until(&board, cx, |b| !b.guess.acting());
    assert_eq!(t.done(), [format!("Never Offer: {}", before[0])]);
    assert_eq!(titles(&board, cx), before[1..]);
    click("more", cx);
    click("forget", cx);
    assert_eq!(t.ordered(), [Order::Forget]);
    // Wherever it was forgotten, the list is another once it is so.
    let forgot = Standing {
        forgot: 1,
        ..Standing::default()
    };
    stands(forgot, &t, &board, cx);
    until(&board, cx, guessed);
    assert_eq!(titles(&board, cx), before);
}

/// The titles that are in the list on the right.
fn titles(board: &Entity<Board>, cx: &mut VisualTestContext) -> Vec<String> {
    board.update(cx, |b, _| match &b.rows {
        Rows::Entries(entries) => entries.iter().map(|e| e.title.clone()).collect(),
        _ => panic!(),
    })
}

#[gpui::test]
fn what_plays_is_liked_by_the_heart_beside_its_name(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("stopped", false, &mut t, &board, cx);
    assert!(!there("heart", cx));
    zoned("playing", true, &mut t, &board, cx);
    let (heart, title) = (at("heart", cx), at("title", cx));
    assert!(heart.left() >= title.right(), "{heart:?} {title:?}");
    assert!(heart.right() <= at("cover", cx).right() + px(1.));
    click("heart", cx);
    assert_eq!(t.ordered(), [Order::Love(true)]);
    let loved = Standing {
        loved: true,
        ..Standing::default()
    };
    stands(loved, &t, &board, cx);
    click("heart", cx);
    assert_eq!(t.ordered(), [Order::Love(false)]);
    // A server has nowhere to keep it.
    from(Source::Roon, &t, &board, cx);
    zoned("playing", true, &mut t, &board, cx);
    assert!(!there("heart", cx));
}

#[gpui::test]
fn songs_that_may_be_liked_are_under_the_headings_of_their_sorts(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("stopped", false, &mut t, &board, cx);
    until(&board, cx, guessed);
    let heads = ["head-合口味", "head-跨出一步", "head-开新坑"];
    let tops: Vec<_> = heads.map(|id| at(id, cx).top()).into();
    assert!(tops.is_sorted() && at("row-0", cx).top() >= at(heads[0], cx).bottom());
    // The keys go over them, and the first one is seen again with the first song.
    let count = titles(&board, cx).len();
    for _ in 0..count {
        press("down", &board, cx);
    }
    assert_eq!(board.update(cx, |b, _| b.chosen), Some(count - 1));
    for _ in 1..count {
        press("up", &board, cx);
    }
    assert!(there(heads[0], cx) && there("row-0", cx));
    // Liked, it stays where it is.
    click_in("row-0", "entry-more", cx);
    click("love", cx);
    until(&board, cx, |b| !b.guess.acting());
    let first = titles(&board, cx)[0].clone();
    assert_eq!(t.done(), [format!("Love: {first}")]);
    assert_eq!(titles(&board, cx).len(), count);
}

#[gpui::test]
fn after_the_last_song_one_that_may_be_liked_can_come(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("stopped", false, &mut t, &board, cx);
    until(&board, cx, guessed);
    assert!(there("row-0", cx) && !there("add-0", cx));
    // The last one plays, and nothing like it is to follow.
    let mut one = zone(1, "playing", "歌", 30);
    one["zone_id"] = json!(OUTPUT);
    one["outputs"][0]["output_id"] = json!(OUTPUT);
    one["queue_items_remaining"] = json!(1);
    one["settings"] = json!({"shuffle": false, "loop": "disabled", "auto_radio": false});
    t.zones(json!([one]), &board, cx);
    until(&board, cx, guessed);
    assert!(there("guessed", cx));
    let first = titles(&board, cx)[0].clone();
    click("add-0", cx);
    until(&board, cx, |b| !b.guess.acting());
    assert_eq!(t.done(), [format!("Queue: {first}")]);
    click_in("row-0", "entry-more", cx);
    assert!(there("last", cx));
    click("after", cx);
    until(&board, cx, |b| !b.guess.acting());
    assert_eq!(t.done(), [format!("Add Next: {first}")]);
}

#[gpui::test]
fn what_is_known_of_the_person_is_seen_and_put_right(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("stopped", false, &mut t, &board, cx);
    until(&board, cx, guessed);
    click("to-taste", cx);
    until(&board, cx, guessed);
    assert_eq!(lock(&t.library).searched.last().unwrap(), "\u{0}taste");
    assert!(there("tastes", cx) && !there("guessed", cx));
    assert!(there("head-喜欢的歌", cx));
    let all = titles(&board, cx);
    // Not liked any more, it is gone from there.
    click_in("row-0", "entry-more", cx);
    assert!(there("unlove", cx) && !there("love", cx));
    click("unlove", cx);
    until(&board, cx, |b| !b.guess.acting());
    assert_eq!(t.done(), [format!("Unlove: {}", all[0])]);
    assert_eq!(titles(&board, cx), all[1..]);
    // And one that was not to be offered may be again.
    for _ in 1..all.len() {
        press("down", &board, cx);
    }
    assert!(there("head-不再推荐的歌", cx));
    let last = format!("row-{}", all.len() - 2).leak();
    click_in(last, "entry-more", cx);
    assert!(there("allow", cx) && !there("never", cx));
    click("allow", cx);
    until(&board, cx, |b| !b.guess.acting());
    assert_eq!(t.done(), [format!("Offer Again: {}", all.last().unwrap())]);
    assert_eq!(titles(&board, cx), all[1..all.len() - 1]);
    // A musician opens, and it goes back one step at a time.
    let musician = format!("row-{}", all.len() - 3).leak();
    click(musician, cx);
    until(&board, cx, |b| {
        b.guess.depth() == 2 && b.guess.opened().is_some_and(|o| !o.busy)
    });
    press("escape", &board, cx);
    assert!(there("tastes", cx));
    press("escape", &board, cx);
    until(&board, cx, guessed);
    assert!(there("guessed", cx) && !there("tastes", cx));
    // It is there for the asking while something plays too.
    zoned("playing", true, &mut t, &board, cx);
    click("more", cx);
    click("taste", cx);
    until(&board, cx, guessed);
    assert!(there("tastes", cx));
    click("back", cx);
    assert!(!there("tastes", cx) && !there("guessed", cx));
}

#[gpui::test]
fn only_an_empty_youtube_begins_with_what_comes_next(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    let tab = |cx: &mut VisualTestContext| board.update(cx, |b, _| b.panel.as_ref().unwrap().tab);
    let words = crate::window::panel::Tab::Words;
    assert_eq!(tab(cx), words);
    zoned("playing", true, &mut t, &board, cx);
    assert_eq!(tab(cx), words);
    // What the person was at when it ended stays, until they come again.
    zoned("stopped", false, &mut t, &board, cx);
    assert_eq!(tab(cx), words);
    board.update(cx, |b, cx| b.closed(cx));
    board.update(cx, |b, cx| b.again_open(Host::default().remote(), cx));
    cx.run_until_parked();
    assert!(tab(cx) != words);
    until(&board, cx, guessed);
    // For another person it is another.
    let asked = lock(&t.library).searched.len();
    stands(signed(), &t, &board, cx);
    until(&board, cx, guessed);
    assert_eq!(lock(&t.library).searched.len(), asked + 1);
    // A server has none.
    from(Source::Roon, &t, &board, cx);
    zoned("stopped", false, &mut t, &board, cx);
    assert!(!there("guessed", cx));
}

#[gpui::test]
fn a_song_that_was_found_is_played_by_two_presses(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    board.update(cx, |b, cx| b.typed("月光", cx));
    cx.executor().advance_clock(LONGER);
    cx.run_until_parked();
    until(&board, cx, |b| b.finder.found().is_some_and(|f| !f.busy));
    let one = at("row-0", cx).origin + point(px(120.), px(20.));
    cx.simulate_click(one, Modifiers::none());
    cx.run_until_parked();
    assert!(!board.update(cx, |b, _| b.finder.acting()) && t.done().is_empty());
    click_twice("row-0", cx);
    until(&board, cx, |b| !b.finder.acting());
    let done = t.done();
    assert!(
        done.len() == 1 && done[0].starts_with("Play Now: "),
        "{done:?}"
    );
}

fn saves(ask: u64, lists: Lists) -> Standing {
    let title = String::from("晴天").into();
    Standing {
        saving: Some(Box::new(Saving {
            ask,
            title,
            lists,
            went: Went::No,
        })),
        ..signed()
    }
}

fn own(id: &str, title: &str, has: bool) -> Own {
    let (id, title) = (id.into(), title.into());
    let image = None;
    Own {
        id,
        title,
        image,
        has,
    }
}

#[gpui::test]
fn a_song_is_put_into_a_list_that_is_chosen(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    // Another window asked.
    stands(saves(1, Lists::Asked), &t, &board, cx);
    assert!(!there("save-sheet", cx));
    let (heart, save, title) = (at("heart", cx), at("save", cx), at("title", cx));
    assert!(title.right() <= heart.left() && heart.right() <= save.left() + px(1.));
    click("save", cx);
    assert_eq!(t.ordered(), [Order::Save]);
    stands(saves(2, Lists::Asked), &t, &board, cx);
    assert!(there("save-sheet", cx) && there("save-says", cx));
    let lists = vec![own("PL1", "夜里听", true), own("PL2", "海边", false)];
    let lists = Lists::There(Arc::new(lists));
    stands(saves(2, lists.clone()), &t, &board, cx);
    assert!(!there("save-says", cx) && there("save-in-1", cx));
    // It is in the first one already.
    click("save-in-0", cx);
    assert_eq!(t.ordered(), []);
    click("save-in-1", cx);
    let list = Target::List("PL2".into(), "海边".into());
    assert_eq!(t.ordered(), [Order::SaveIn { ask: 2, list }]);
    assert!(!there("save-sheet", cx));
    // It does not come back by itself, and Esc leaves it.
    stands(saves(2, lists.clone()), &t, &board, cx);
    assert!(!there("save-sheet", cx));
    click("save", cx);
    stands(saves(3, lists), &t, &board, cx);
    press("escape", &board, cx);
    assert!(!there("save-sheet", cx));
    click("save", cx);
    stands(saves(4, Lists::Failed), &t, &board, cx);
    assert!(there("save-says", cx));
    stands(Standing::default(), &t, &board, cx);
    assert!(!there("save-sheet", cx));
}

#[gpui::test]
fn the_lists_come_again_after_a_while_with_roon_and_in_the_small_window(cx: &mut TestAppContext) {
    let (mut t, board, cx) = open(cx);
    let there_is = || Lists::There(Arc::new(vec![own("PL1", "夜里听", false)]));
    for _ in 0..2 {
        from(Source::YouTube, &t, &board, cx);
        zoned("playing", true, &mut t, &board, cx);
        board.update(cx, |b, _| b.saves = true);
        // Each time YouTube is come to it counts from the start.
        stands(saves(1, there_is()), &t, &board, cx);
        let sheet = at("save-sheet", cx);
        assert!(sheet.left() >= px(0.) && sheet.right() <= px(WIDE) && sheet.bottom() <= px(HIGH));
        // There is nothing to type a name in.
        assert!(!there("save-new", cx));
        click("save-in-0", cx);
        assert!(t
            .ordered()
            .iter()
            .any(|o| matches!(o, Order::SaveIn { ask: 1, .. })));
        t.news(News::Tube(Standing::default()), &board, cx);
        from(Source::Roon, &t, &board, cx);
    }
}

#[gpui::test]
fn a_new_list_is_named_in_the_box(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("playing", true, &mut t, &board, cx);
    stands(signed(), &t, &board, cx);
    let typed = |text: &str, cx: &mut VisualTestContext| {
        board.update(cx, |b, cx| b.typed(text, cx));
        cx.run_until_parked();
    };
    let none = || Lists::There(Arc::default());
    click("save", cx);
    stands(saves(1, none()), &t, &board, cx);
    click("save-new", cx);
    t.ordered();
    // Nothing is no name.
    press("enter", &board, cx);
    click("save-make", cx);
    assert_eq!(t.ordered(), []);
    typed("夜里 听", cx);
    assert!(there("save-name", cx) && !there("kind-0", cx));
    // Nothing else is for the keys meanwhile.
    press("space left tab", &board, cx);
    assert_eq!(t.ordered(), []);
    press("enter", &board, cx);
    let list = Target::New("夜里 听".into());
    assert_eq!(t.ordered(), [Order::SaveIn { ask: 1, list }]);
    assert!(!there("save-sheet", cx));
    cx.executor().advance_clock(LONGER);
    cx.run_until_parked();
    assert!(lock(&t.library)
        .searched
        .iter()
        .all(|s| !s.contains("夜里")));
    // One step back at a time.
    typed("", cx);
    click("save", cx);
    stands(saves(2, none()), &t, &board, cx);
    click("save-new", cx);
    press("escape", &board, cx);
    assert!(!there("save-name", cx) && there("save-new", cx));
    click("save-new", cx);
    press("backspace", &board, cx);
    assert!(!there("save-name", cx) && there("save-sheet", cx));
    // What is in the box is the name, whatever was searched for before it.
    let naming = |cx: &mut VisualTestContext| board.update(cx, |b, _| b.naming.clone());
    click("save-new", cx);
    typed("海边", cx);
    press("escape", &board, cx);
    click("save-new", cx);
    assert_eq!(naming(cx), Some("海边".into()));
    press("escape escape", &board, cx);
    assert!(!there("save-sheet", cx));
    typed("周杰伦", cx);
    typed("", cx);
    click("save", cx);
    stands(saves(3, none()), &t, &board, cx);
    click("save-new", cx);
    assert_eq!(naming(cx), Some(String::new()));
    // Nor is it what was typed for the page to sign in with.
    typed("雨天", cx);
    press("escape escape", &board, cx);
    board.update(cx, |b, cx| {
        b.signs = true;
        b.typed("a password", cx);
        b.signs = false;
    });
    board.update(cx, |b, _| assert_eq!(b.panel.as_ref().unwrap().boxed, ""));
}

#[gpui::test]
fn a_song_in_a_list_is_saved_from_its_menu(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    stands(signed(), &t, &board, cx);
    zoned("stopped", false, &mut t, &board, cx);
    until(&board, cx, guessed);
    let first = titles(&board, cx)[0].clone();
    click_in("row-0", "entry-more", cx);
    click("save-to", cx);
    until(&board, cx, |b| !b.guess.acting());
    assert_eq!(t.done(), [format!("Save To: {first}")]);
    stands(saves(1, Lists::Asked), &t, &board, cx);
    assert!(there("save-sheet", cx) && !there("toast", cx));
    // The lists are others by then, and are asked for again.
    press("escape", &board, cx);
    lock(&t.library).own = vec![("夜里听", "2 首", "1")];
    click("tab-lists", cx);
    until(&board, cx, |b| b.lists.opened().is_some_and(|o| !o.busy));
    lock(&t.library).searched.clear();
    let saved = Standing {
        saved: 1,
        ..signed()
    };
    stands(saved, &t, &board, cx);
    until(&board, cx, |b| b.lists.opened().is_some_and(|o| !o.busy));
    assert_eq!(lock(&t.library).searched, [LIBRARY]);
}

#[gpui::test]
fn claude_chooses_once_the_person_wants_it(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("stopped", false, &mut t, &board, cx);
    until(&board, cx, guessed);
    // Not on this computer.
    assert!(!there("claude", cx));
    let picks = |picks| Standing {
        picks,
        ..Standing::default()
    };
    stands(picks(Picks::Ready), &t, &board, cx);
    let (block, first) = (at("claude", cx), at("row-0", cx));
    assert!(block.bottom() <= first.top());
    let low = first.size.height;
    click("claude-pick", cx);
    assert_eq!(t.ordered(), [Order::Pick]);
    stands(picks(Picks::Waits), &t, &board, cx);
    assert!(there("claude", cx) && !there("claude-pick", cx) && there("row-0", cx));
    for why in [Unpicked::TooFew, Unpicked::Failed] {
        stands(picks(Picks::Not(why)), &t, &board, cx);
        assert!(there("claude-pick", cx));
    }
    stands(picks(Picks::There(CLAUDES)), &t, &board, cx);
    until(&board, cx, guessed);
    let asked = lock(&t.library).searched.last().cloned();
    assert_eq!(asked, Some(format!("\u{0}guess {CLAUDES}")));
    // The reasons have two lines, and all of them is in the row.
    let (row, why) = (at("row-0", cx), at("why", cx));
    assert!(there("head-Claude 为你挑的", cx) && row.size.height > low);
    assert!(why.size.height > px(30.), "{why:?}");
    // The keys come to the last of them.
    press("down pagedown pagedown pagedown", &board, cx);
    let last = titles(&board, cx).len() - 1;
    board.update(cx, |b, _| assert_eq!(b.chosen, Some(last)));
    // Others are as before.
    click("guess-others", cx);
    until(&board, cx, guessed);
    assert_eq!(at("row-0", cx).size.height, low);
    // Who opens the player later is not taken to them once more.
    stands(picks(Picks::There(CLAUDES)), &t, &board, cx);
    assert!(board.update(cx, |b, _| b.guess_at != CLAUDES));
}

fn tab(board: &Entity<Board>, cx: &mut VisualTestContext) -> Tab {
    board.update(cx, |b, _| b.panel.as_ref().unwrap().tab)
}

#[gpui::test]
fn a_song_of_those_that_play_next_brings_its_words(cx: &mut TestAppContext) {
    for source in [Source::Roon, Source::YouTube] {
        let (mut t, board, cx) = tube(cx);
        if source == Source::Roon {
            from(source, &t, &board, cx);
            t.zones(json!([zone(1, "playing", "歌", 30)]), &board, cx);
        } else {
            zoned("playing", true, &mut t, &board, cx);
        }
        let ask = board.update(cx, |b, _| b.player().queue().unwrap().ask);
        let items: Vec<Value> = (7..10).map(|n| json!({"queue_item_id": n})).collect();
        let items = Some(crate::queue::items(&json!({"items": items})));
        t.news(News::Queue { ask, items }, &board, cx);
        t.ordered();
        click("tab-next", cx);
        let one = at("row-0", cx).origin + point(px(120.), px(20.));
        cx.simulate_click(one, Modifiers::none());
        cx.run_until_parked();
        assert_eq!((tab(&board, cx), t.ordered().len()), (Tab::Next, 0));
        click_twice("row-0", cx);
        assert_eq!((tab(&board, cx), t.ordered().len()), (Tab::Words, 1));
        click("tab-next", cx);
        click_in("row-1", "play-from-1", cx);
        assert_eq!((tab(&board, cx), t.ordered().len()), (Tab::Words, 1));
        // Who does not want them stays where they are.
        click("tab-next", cx);
        board.update(cx, |b, cx| b.lyrics(cx));
        press("down enter", &board, cx);
        assert_eq!((tab(&board, cx), t.ordered().len()), (Tab::Next, 1));
    }
}

#[gpui::test]
fn a_song_that_may_be_liked_brings_its_words_once_it_plays(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    let acted = |t: &Test, cx: &mut VisualTestContext| {
        until(&board, cx, |b| !b.guess.acting());
        t.done().len()
    };
    let chooses: [fn(&Entity<Board>, &mut VisualTestContext); 4] = [
        |_, cx| click_twice("row-1", cx),
        |board, cx| press("down enter", board, cx),
        |_, cx| click("guess-play", cx),
        |_, cx| {
            click_in("row-0", "entry-more", cx);
            click("similar", cx);
        },
    ];
    for choose in chooses {
        zoned("stopped", false, &mut t, &board, cx);
        click("tab-next", cx);
        until(&board, cx, guessed);
        choose(&board, cx);
        assert_eq!(acted(&t, cx), 1);
        // There is nothing to sing yet.
        assert_eq!(tab(&board, cx), Tab::Next);
        zoned("playing", true, &mut t, &board, cx);
        assert_eq!(tab(&board, cx), Tab::Words);
        // Only that once.
        click("tab-next", cx);
        zoned("paused", true, &mut t, &board, cx);
        assert_eq!(tab(&board, cx), Tab::Next);
    }
}

#[gpui::test]
fn what_goes_into_a_list_or_does_not_play_brings_no_words(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    stands(signed(), &t, &board, cx);
    let again = |t: &mut Test, cx: &mut VisualTestContext| {
        zoned("stopped", false, t, &board, cx);
        click("tab-next", cx);
        until(&board, cx, guessed);
    };
    again(&mut t, cx);
    for one in ["save-to", "love"] {
        click_in("row-0", "entry-more", cx);
        click(one, cx);
        until(&board, cx, |b| !b.guess.acting());
    }
    zoned("playing", true, &mut t, &board, cx);
    assert_eq!(tab(&board, cx), Tab::Next);
    // What was chosen did not come, and something else plays later.
    again(&mut t, cx);
    click_twice("row-1", cx);
    let (text, wrong) = (String::from("放不了").into(), true);
    board.update(cx, |b, cx| b.say(Told { text, wrong }, cx));
    zoned("playing", true, &mut t, &board, cx);
    assert_eq!(tab(&board, cx), Tab::Next);
    // The words were switched off meanwhile, and on again later.
    again(&mut t, cx);
    click_twice("row-1", cx);
    board.update(cx, |b, cx| b.lyrics(cx));
    zoned("playing", true, &mut t, &board, cx);
    assert_eq!(tab(&board, cx), Tab::Next);
    board.update(cx, |b, cx| b.lyrics(cx));
    zoned("paused", true, &mut t, &board, cx);
    assert_eq!(tab(&board, cx), Tab::Next);
    // The person went elsewhere meanwhile.
    again(&mut t, cx);
    click_twice("row-1", cx);
    click("tab-lists", cx);
    zoned("playing", true, &mut t, &board, cx);
    assert_eq!(tab(&board, cx), Tab::Lists);
}

#[gpui::test]
fn what_comes_after_the_song_leaves_the_list_there(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    let mut one = zone(1, "playing", "歌", 30);
    one["zone_id"] = json!(OUTPUT);
    one["outputs"][0]["output_id"] = json!(OUTPUT);
    one["queue_items_remaining"] = json!(1);
    one["settings"] = json!({"shuffle": false, "loop": "disabled", "auto_radio": false});
    t.zones(json!([one]), &board, cx);
    click("tab-next", cx);
    until(&board, cx, guessed);
    click("add-0", cx);
    until(&board, cx, |b| !b.guess.acting());
    click_in("row-0", "entry-more", cx);
    click("after", cx);
    until(&board, cx, |b| !b.guess.acting());
    assert_eq!(tab(&board, cx), Tab::Next);
    click_twice("row-0", cx);
    assert_eq!(tab(&board, cx), Tab::Words);
}

#[gpui::test]
fn external_sources_appear_only_when_installed_and_can_be_switched_to(cx: &mut TestAppContext) {
    let (mut t, board, cx) = tube(cx);
    zoned("stopped", false, &mut t, &board, cx);
    assert!(!there("source-ext-local", cx));

    t.news(
        News::External {
            all: vec![crate::ext::SourceSummary {
                id: "local".into(),
                name: "本地曲库".into(),
                en: Some("Local Library".into()),
                detail: None,
                detail_en: None,
                python: false,
                actions: vec![],
            }],
            active: Some("local".into()),
        },
        &board,
        cx,
    );
    assert!(there("source-ext-local", cx));

    press("right", &board, cx);
    assert_eq!(t.ordered(), [Order::ExtSource("local".into())]);
    t.news(
        News::Source {
            source: Source::External,
            output: Some(crate::ext::OUTPUT.into()),
        },
        &board,
        cx,
    );
    cx.executor().advance_clock(Duration::from_secs(1));
    changed(&board, cx);

    click("more", cx);
    assert!(there("reload-ext", cx) && !there("leave", cx) && !there("compat", cx));
    press("escape", &board, cx);
    press("left", &board, cx);
    assert_eq!(t.ordered(), [Order::Source(Source::YouTube)]);
}
