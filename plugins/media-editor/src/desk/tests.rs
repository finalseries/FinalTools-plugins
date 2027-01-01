//! A person at a window that is not on the screen.

use std::fs;

use gpui::{
    point, size, ClipboardItem, Image, ImageFormat, Modifiers, MouseButton, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext,
};

use super::*;

type Cx<'a> = &'a mut VisualTestContext;

/// A folder that is gone with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("ft-media-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    /// 400 by 300, white, and grey in the right half.
    fn picture(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, white((400, 300))).unwrap();
        path
    }

    fn names(&self) -> Vec<String> {
        let all = fs::read_dir(&self.0).unwrap();
        let name = |f: std::io::Result<fs::DirEntry>| f.unwrap().file_name();
        let mut all: Vec<_> = all.map(|f| name(f).into_string().unwrap()).collect();
        all.sort();
        all
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn white(size: (u32, u32)) -> Vec<u8> {
    let dot = |n: u32| match n % size.0 < size.0 / 2 {
        true => [255; 4],
        false => [200, 200, 200, 255],
    };
    let dots: Vec<u8> = (0..size.0 * size.1).flat_map(dot).collect();
    photo::coded(&dots, size, false, false).unwrap()
}

fn open<'a>(folder: &Folder, cx: &'a mut TestAppContext) -> (Entity<Desk>, Cx<'a>) {
    cx.executor().allow_parking();
    let pictures = Some(folder.0.clone());
    let (desk, cx) = cx.add_window_view(|window, cx| Desk::new(pictures, window, cx));
    cx.simulate_resize(size(px(1000.), px(700.)));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (desk, cx)
}

/// With a picture in it, of 400 by 300.
fn with<'a>(folder: &Folder, cx: &'a mut TestAppContext) -> (Entity<Desk>, Cx<'a>) {
    let file = folder.picture("a.png");
    let (desk, cx) = open(folder, cx);
    take(&desk, What::File(file), cx);
    (desk, cx)
}

fn take(desk: &Entity<Desk>, what: What, cx: Cx) {
    cx.update(|window, cx| desk.update(cx, |d, cx| d.open(what, window, cx)));
    until(desk, cx, |d| d.opening.is_none());
}

#[track_caller]
fn until(desk: &Entity<Desk>, cx: Cx, what: impl Fn(&Desk) -> bool) {
    for _ in 0..500 {
        cx.run_until_parked();
        if desk.update(cx, |d, _| what(d)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("it never came to that");
}

/// Where a dot of what is seen is in the window.
fn on(desk: &Entity<Desk>, (x, y): Dot, cx: Cx) -> Point<Pixels> {
    desk.update(cx, |d, _| {
        let (x, y) = (d.view.left + x * d.view.k, d.view.top + y * d.view.k);
        d.stage.origin + point(px(x), px(y))
    })
}

fn drag(desk: &Entity<Desk>, from: Dot, to: Dot, cx: Cx) {
    let none = Modifiers::default();
    let (from, to) = (on(desk, from, cx), on(desk, to, cx));
    let half = point((from.x + to.x) / 2., (from.y + to.y) / 2.);
    cx.simulate_mouse_move(from, None, none);
    cx.simulate_mouse_down(from, MouseButton::Left, none);
    cx.simulate_mouse_move(half, MouseButton::Left, none);
    cx.simulate_mouse_move(to, MouseButton::Left, none);
    cx.run_until_parked();
    cx.simulate_mouse_up(to, MouseButton::Left, none);
    cx.run_until_parked();
}

fn click(desk: &Entity<Desk>, at: Dot, cx: Cx) {
    let at = on(desk, at, cx);
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn pick(desk: &Entity<Desk>, tool: Tool, cx: Cx) {
    cx.update(|window, cx| desk.update(cx, |d, cx| d.pick(Some(tool), window, cx)));
    cx.run_until_parked();
}

fn look(desk: &Entity<Desk>, cx: Cx) -> Look {
    desk.update(cx, |d, _| d.look().unwrap().clone())
}

/// What is on the screen is what would be in the file.
fn assert_shown(desk: &Entity<Desk>, cx: Cx) {
    desk.update(cx, |d, _| {
        let work = d.work.as_ref().unwrap();
        let shown = d.shown.dots();
        let whole = paint::whole_picture(&work.source, &work.steps.now);
        assert_eq!(d.view.k, 0.5, "each dot is one of the screen");
        assert!(shown == whole);
    });
}

#[gpui::test]
fn what_is_drawn_is_seen_and_kept(cx: &mut TestAppContext) {
    let folder = Folder::new("drawn");
    let (desk, cx) = with(&folder, cx);
    for (tool, from, to) in [
        (Tool::Pen, (20., 20.), (120., 60.)),
        (Tool::Arrow, (200., 200.), (300., 120.)),
        (Tool::Frame, (30., 100.), (130., 200.)),
        (Tool::Cover, (250., 20.), (350., 50.)),
    ] {
        pick(&desk, tool, cx);
        drag(&desk, from, to, cx);
    }
    let marks = look(&desk, cx).marks;
    assert_eq!(marks.len(), 4);
    assert!(matches!(&marks[0].shape, Shape::Pen(dots) if dots.len() == 3));
    assert!(matches!(marks[1].shape, Shape::Arrow(_, to) if (to.0 - 300.).abs() < 1.));
    assert_shown(&desk, cx);
    // A press that goes nowhere draws nothing.
    drag(&desk, (60., 60.), (61., 61.), cx);
    assert_eq!(look(&desk, cx).marks.len(), 4);

    cx.simulate_keystrokes("ctrl-s enter");
    until(&desk, cx, |d| d.saving.is_none() && d.note.is_some());
    assert_eq!(folder.names(), ["a-编辑.png", "a.png"]);
    let (made, was) = (folder.0.join("a-编辑.png"), folder.0.join("a.png"));
    assert!(fs::read(was).unwrap() == white((400, 300)));
    let made = photo::read(&made).unwrap();
    assert_eq!((made.width, made.height), (400, 300));
    let dot = |x: usize, y: usize| &made.rgba[(y * 400 + x) * 4..][..4];
    assert_eq!(dot(300, 30), [17, 17, 17, 255]);
    assert_eq!(dot(30, 150), [232, 54, 45, 255]);
    assert_eq!(dot(5, 5), [255; 4]);
    // It is kept, so nobody asks.
    assert!(!desk.update(cx, |d, _| d.is_new()));
}

#[gpui::test]
fn all_of_it_is_in_english_too(cx: &mut TestAppContext) {
    lang::with(lang::Lang::En, || {
        let folder = Folder::new("english");
        let note = |desk: &Entity<Desk>, cx: Cx| {
            let note = desk.update(cx, |d, _| (d.note.as_ref().unwrap().says)().to_string());
            assert!(!lang::has_chinese(&note), "{note}");
            note
        };
        let (desk, cx) = with(&folder, cx);
        let about = desk.update(cx, |d, _| d.work.as_ref().unwrap().about());
        let says = "Saves as “a-edited.png” next to the original, which doesn’t change. \
            It doesn’t include the location or camera information.";
        assert_eq!(about, says);
        for tool in [
            Tool::Cut,
            Tool::Pen,
            Tool::Arrow,
            Tool::Frame,
            Tool::Words,
            Tool::Cover,
            Tool::Size,
        ] {
            pick(&desk, tool, cx);
        }
        cx.simulate_input("x");
        cx.simulate_keystrokes("enter");
        let says = "Enter the width as a number, such as 1280";
        assert_eq!(note(&desk, cx), says);
        cx.update(|window, cx| desk.update(cx, |d, cx| d.widen_to(200, window, cx)));
        assert_eq!(note(&desk, cx), "The image is now 200 × 150");
        let asks = desk.update(cx, |d, _| d.work.as_ref().unwrap().lost_by(&Next::Close));
        let says = "If you close it, your changes will be lost.\n\
            The exported image goes next to the original.";
        assert_eq!(asks, says);
        cx.update(|window, cx| desk.update(cx, |d, cx| d.pick(None, window, cx)));
        assert!(!cx.simulate_close());
        cx.run_until_parked();
        cx.simulate_keystrokes("escape ctrl-s enter");
        until(&desk, cx, |d| d.saving.is_none());
        assert_eq!(note(&desk, cx), "Saved as “a-edited.png”");
        assert_eq!(folder.names(), ["a-edited.png", "a.png"]);
        for name in ["film.mp4", "text.txt", "half.png", "gone.heic"] {
            let file = folder.0.join(name);
            fs::write(&file, b"?").unwrap();
            take(&desk, What::File(file), cx);
            note(&desk, cx);
        }
    });
}

/// What is typed next takes the place of what is selected in the field for the width, as before.
#[gpui::test]
fn another_language_takes_nothing_away(cx: &mut TestAppContext) {
    let folder = Folder::new("tongue");
    let (desk, cx) = with(&folder, cx);
    pick(&desk, Tool::Size, cx);
    cx.simulate_input("290");
    cx.simulate_keystrokes("left shift-left");
    desk.update(cx, |d, cx| d.language(cx));
    cx.run_until_parked();
    cx.simulate_input("0");
    cx.simulate_keystrokes("enter");
    assert_eq!(look(&desk, cx).size(), (200, 150));
}

/// And what is said for a moment, good or bad, is in the language in use, as the button beside it is.
#[gpui::test]
fn what_was_said_is_said_in_the_language_in_use(cx: &mut TestAppContext) {
    let folder = Folder::new("said");
    let (desk, cx) = with(&folder, cx);
    let note = |desk: &Entity<Desk>, cx: Cx, says: [&str; 2]| {
        desk.update(cx, |d, _| {
            let now = &d.note.as_ref().unwrap().says;
            assert_eq!(now(), says[0]);
            assert_eq!(lang::with(lang::Lang::En, now), says[1]);
        });
    };
    cx.update(|window, cx| desk.update(cx, |d, cx| d.widen_to(200, window, cx)));
    note(
        &desk,
        cx,
        ["现在是 200 × 150", "The image is now 200 × 150"],
    );
    cx.update(|window, cx| desk.update(cx, |d, cx| d.save(window, cx)));
    until(&desk, cx, |d| d.saving.is_none());
    note(&desk, cx, ["已存成「a-编辑.png」", "Saved as “a-编辑.png”"]);
    let file = folder.0.join("half.png");
    fs::write(&file, b"?").unwrap();
    take(&desk, What::File(file), cx);
    let says = [
        "Windows 打不开这种图片，可能要先在微软商店安装对应的扩展",
        "Windows can’t open this kind of image. You might need an extension from Microsoft Store",
    ];
    note(&desk, cx, says);
    let taken = cannot_copy(Some(0x8007_0005));
    assert_eq!(taken, "剪贴板用不了：正被别的程序占用");
    let other = cannot_copy(Some(0x8007_0006));
    assert_eq!(other, "剪贴板用不了：Windows 错误 0x80070006");
}

#[gpui::test]
fn what_was_done_is_undone_and_done_again(cx: &mut TestAppContext) {
    let folder = Folder::new("undone");
    let (desk, cx) = with(&folder, cx);
    pick(&desk, Tool::Pen, cx);
    drag(&desk, (20., 20.), (120., 60.), cx);
    pick(&desk, Tool::Cut, cx);
    drag(&desk, (0., 0.), (100., 50.), cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(look(&desk, cx).size(), (300, 250));
    assert!(desk.update(cx, |d, _| d.tool.is_none() && d.cut.is_none()));
    assert_shown(&desk, cx);

    pick(&desk, Tool::Cut, cx);
    cx.update(|window, cx| desk.update(cx, |d, cx| d.turn(window, cx)));
    cx.run_until_parked();
    assert_eq!(look(&desk, cx).size(), (250, 300));
    assert_shown(&desk, cx);
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(look(&desk, cx).size(), (400, 300));
    assert_eq!(look(&desk, cx).marks.len(), 1);
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(look(&desk, cx), Look::new((400, 300)));
    cx.simulate_keystrokes("ctrl-y ctrl-shift-z ctrl-y ctrl-y");
    assert_eq!(look(&desk, cx).size(), (250, 300));
}

#[gpui::test]
fn a_frame_keeps_its_shape(cx: &mut TestAppContext) {
    let folder = Folder::new("shape");
    let (desk, cx) = with(&folder, cx);
    pick(&desk, Tool::Cut, cx);
    cx.update(|window, cx| {
        desk.update(cx, |d, cx| {
            d.ratio = 1;
            d.renew(window, cx);
        })
    });
    cx.run_until_parked();
    drag(&desk, (350., 300.), (250., 210.), cx);
    cx.simulate_keystrokes("enter");
    let (w, h) = look(&desk, cx).size();
    assert!(w == h && (205..=215).contains(&w), "{w} by {h}");
}

#[gpui::test]
fn words_are_typed_moved_and_changed(cx: &mut TestAppContext) {
    let folder = Folder::new("words");
    let (desk, cx) = with(&folder, cx);
    pick(&desk, Tool::Words, cx);
    click(&desk, (60., 100.), cx);
    cx.simulate_input("价格 12");
    cx.run_until_parked();
    // Nothing of what is typed is taken for something else.
    cx.simulate_keystrokes("backspace");
    assert!(desk.update(cx, |d, _| d.typing.is_some()));
    cx.simulate_keystrokes("enter");
    let text = |desk: &Entity<Desk>, cx: Cx| match &look(desk, cx).marks[0].shape {
        Shape::Words { text, at, .. } => (text.clone(), *at),
        other => panic!("{other:?}"),
    };
    let (is, at) = text(&desk, cx);
    assert_eq!(is, "价格 1");
    assert_shown(&desk, cx);

    // Without a tool it is moved, and typed on after two presses.
    cx.simulate_keystrokes("escape");
    drag(&desk, (80., 100.), (120., 160.), cx);
    let (_, moved) = text(&desk, cx);
    assert!((moved.0 - at.0 - 40.).abs() < 1. && (moved.1 - at.1 - 60.).abs() < 1.);
    let blue = |d: &mut Desk, _: &mut Context<Desk>| d.change(false, |m| m.color = COLORS[3]);
    desk.update(cx, blue);
    assert_eq!(look(&desk, cx).marks[0].color, COLORS[3]);
    let at = on(&desk, (120., 160.), cx);
    cx.simulate_event(gpui::MouseDownEvent {
        position: at,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_input("9");
    cx.simulate_keystrokes("enter");
    assert_eq!(text(&desk, cx).0, "价格 19");
    assert_eq!(look(&desk, cx).marks.len(), 1);

    // Nothing is left of words without any.
    click(&desk, (120., 160.), cx);
    cx.simulate_keystrokes("delete");
    assert!(look(&desk, cx).marks.is_empty());
    pick(&desk, Tool::Words, cx);
    click(&desk, (60., 100.), cx);
    cx.simulate_keystrokes("enter");
    assert!(look(&desk, cx).marks.is_empty());
}

#[gpui::test]
fn the_size_is_typed(cx: &mut TestAppContext) {
    let folder = Folder::new("size");
    let (desk, cx) = with(&folder, cx);
    pick(&desk, Tool::Size, cx);
    cx.simulate_input("200");
    assert_eq!(desk.update(cx, |d, cx| d.typed_size(cx)), Some((200, 150)));
    cx.simulate_keystrokes("enter");
    assert_eq!(look(&desk, cx).size(), (200, 150));
    for wrong in ["0", "宽", "-5"] {
        cx.simulate_input(wrong);
        cx.simulate_keystrokes("enter");
        assert!(desk.update(cx, |d, _| d.note.as_ref().is_some_and(|n| n.bad)));
        assert_eq!(look(&desk, cx).size(), (200, 150));
        desk.update(cx, |d, cx| d.wide.update(cx, |f, cx| f.select_all(cx)));
    }
}

#[gpui::test]
fn another_size_is_seen_at_once_from_near_too(cx: &mut TestAppContext) {
    let folder = Folder::new("sizes");
    let (desk, cx) = with(&folder, cx);
    cx.update(|window, cx| desk.update(cx, |d, cx| d.widen_to(800, window, cx)));
    desk.update(cx, |d, cx| {
        // So near that the window is full of it in both sizes.
        (d.view.k, d.view.left, d.view.top, d.view.fits) = (3., 20., 12., false);
        cx.notify();
    });
    cx.run_until_parked();
    let shown = |desk: &Entity<Desk>, cx: Cx| desk.update(cx, |d, _| d.shown.dots().to_vec());
    let before = shown(&desk, cx);
    desk.update(cx, |d, cx| {
        d.step(|look| look.widen(400));
        cx.notify();
    });
    cx.run_until_parked();
    assert!(shown(&desk, cx) != before);
}

#[gpui::test]
fn what_is_pasted_goes_to_the_folder_for_pictures(cx: &mut TestAppContext) {
    let folder = Folder::new("pasted");
    let (desk, cx) = open(&folder, cx);
    cx.simulate_keystrokes("ctrl-v");
    assert!(desk.update(cx, |d, _| d.note.is_some() && d.work.is_none()));
    let image = Image::from_bytes(ImageFormat::Png, white((80, 60)));
    cx.write_to_clipboard(ClipboardItem::new_image(&image));
    cx.simulate_keystrokes("ctrl-v");
    until(&desk, cx, |d| d.work.is_some());
    pick(&desk, Tool::Cover, cx);
    drag(&desk, (0., 0.), (40., 30.), cx);

    cx.simulate_keystrokes("ctrl-c");
    until(&desk, cx, |d| d.saving.is_none());
    let copied = cx.read_from_clipboard().unwrap().into_entries().next();
    let Some(ClipboardEntry::Image(image)) = copied else {
        panic!("{copied:?}");
    };
    let copied = photo::of_bytes(image.bytes().to_vec()).unwrap();
    assert_eq!(copied.rgba[..4], [17, 17, 17, 255]);

    // Its name is in the language there is then.
    let about = |d: &mut Desk| d.work.as_ref().unwrap().about();
    let english = || desk.update(cx, |d, _| about(d));
    let english = lang::with(lang::Lang::En, english);
    assert!(english.starts_with("Saves as “Screenshot 20"), "{english}");
    cx.simulate_keystrokes("ctrl-s enter");
    until(&desk, cx, |d| d.saving.is_none());
    let names = folder.names();
    assert!(
        names.len() == 1 && names[0].starts_with("截图 20"),
        "{names:?}"
    );
}

#[gpui::test]
fn nobody_loses_what_they_did_without_a_word(cx: &mut TestAppContext) {
    let folder = Folder::new("lost");
    let (desk, cx) = with(&folder, cx);
    let other = folder.picture("b.png");
    take(&desk, What::File(other.clone()), cx);
    let name = |d: &mut Desk| d.work.as_ref().unwrap().path();
    assert_eq!(desk.update(cx, |d, _| name(d)), other);

    pick(&desk, Tool::Pen, cx);
    drag(&desk, (20., 20.), (120., 60.), cx);
    assert!(!cx.simulate_close());
    cx.simulate_keystrokes("escape");
    assert!(desk.update(cx, |d, _| d.card.is_none()));
    take(&desk, What::File(folder.0.join("a.png")), cx);
    assert_eq!(desk.update(cx, |d, _| name(d)), other);
    assert_eq!(look(&desk, cx).marks.len(), 1);
    cx.update(|window, cx| desk.update(cx, |d, cx| d.lose(window, cx)));
    until(&desk, cx, |d| d.opening.is_none());
    assert!(desk.update(cx, |d, _| name(d)).ends_with("a.png"));
    assert!(look(&desk, cx).marks.is_empty());
    assert!(cx.simulate_close());
}

#[gpui::test]
fn words_that_are_being_changed_are_not_lost(cx: &mut TestAppContext) {
    let folder = Folder::new("half");
    let (desk, cx) = with(&folder, cx);
    pick(&desk, Tool::Words, cx);
    click(&desk, (60., 100.), cx);
    cx.simulate_input("一");
    cx.simulate_keystrokes("enter ctrl-s enter");
    until(&desk, cx, |d| d.saving.is_none());
    assert!(!desk.update(cx, |d, _| d.is_new()));
    click(&desk, (70., 100.), cx);
    cx.simulate_input("二");
    take(&desk, What::File(folder.0.join("a.png")), cx);
    let asks = desk.update(cx, |d, _| matches!(d.card, Some(Card::Lose(_))));
    let marks = look(&desk, cx).marks;
    assert!(asks && matches!(&marks[0].shape, Shape::Words { text, .. } if text == "一二"));

    // Words without any are nothing to ask about.
    cx.update(|window, cx| desk.update(cx, |d, cx| d.lose(window, cx)));
    until(&desk, cx, |d| d.opening.is_none());
    pick(&desk, Tool::Words, cx);
    click(&desk, (60., 100.), cx);
    assert!(cx.simulate_close());
}

#[gpui::test]
fn words_that_are_typed_stay_when_something_is_to_be_done_again(cx: &mut TestAppContext) {
    let folder = Folder::new("again");
    let (desk, cx) = with(&folder, cx);
    pick(&desk, Tool::Words, cx);
    for keys in ["ctrl-y", "ctrl-shift-z"] {
        click(&desk, (60., 100.), cx);
        cx.simulate_input("字");
        cx.simulate_keystrokes(keys);
        assert!(desk.update(cx, |d, _| d.typing.is_none()));
        assert_eq!(look(&desk, cx).marks.len(), 1);
        // The next keys are for the picture.
        cx.simulate_keystrokes("ctrl-z");
        assert!(look(&desk, cx).marks.is_empty());
    }
}

#[gpui::test]
fn the_keys_work_after_a_question_in_the_middle_of_words(cx: &mut TestAppContext) {
    let folder = Folder::new("keys");
    let (desk, cx) = with(&folder, cx);
    pick(&desk, Tool::Words, cx);
    click(&desk, (60., 100.), cx);
    cx.simulate_input("字");
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    assert!(desk.update(cx, |d, _| d.card.is_none()));
    cx.simulate_keystrokes("ctrl-z");
    assert!(look(&desk, cx).marks.is_empty());
}

#[gpui::test]
fn a_frame_that_is_not_done_counts_for_what_is_kept(cx: &mut TestAppContext) {
    let folder = Folder::new("frame");
    let (desk, cx) = with(&folder, cx);
    pick(&desk, Tool::Cut, cx);
    drag(&desk, (0., 0.), (100., 50.), cx);
    cx.simulate_keystrokes("ctrl-s enter");
    until(&desk, cx, |d| d.saving.is_none() && d.note.is_some());
    let made = photo::read(&folder.0.join("a-编辑.png")).unwrap();
    assert_eq!((made.width, made.height), (300, 250));
    assert_eq!(look(&desk, cx).size(), (300, 250));
}

#[gpui::test]
fn a_frame_is_around_whole_dots_and_says_what_is_left(cx: &mut TestAppContext) {
    let folder = Folder::new("dots");
    let (desk, cx) = with(&folder, cx);
    cx.update(|window, cx| desk.update(cx, |d, cx| d.widen_to(1600, window, cx)));
    cx.run_until_parked();
    pick(&desk, Tool::Cut, cx);
    drag(&desk, (41., 101.), (983., 703.), cx);
    let (cut, says) = desk.update(cx, |d, _| {
        let cut = d.cut.unwrap();
        (cut, d.look().unwrap().size_of(cut))
    });
    for side in [cut.left, cut.top, cut.right, cut.bottom] {
        assert!((side / 4. - (side / 4.).round()).abs() < 0.01, "{cut:?}");
    }
    assert_eq!(says, (cut.wide().round() as u32, cut.tall().round() as u32));
    cx.simulate_keystrokes("enter");
    assert_eq!(look(&desk, cx).size(), says);
}

#[gpui::test]
fn nothing_is_done_to_a_picture_that_is_about_to_go(cx: &mut TestAppContext) {
    let folder = Folder::new("goes");
    let (desk, cx) = with(&folder, cx);
    let other = folder.picture("b.png");
    cx.update(|window, cx| {
        desk.update(cx, |d, cx| {
            d.open(What::File(other), window, cx);
            d.turn(window, cx);
            d.widen_to(100, window, cx);
            assert_eq!(*d.look().unwrap(), Look::new((400, 300)));
            // A copy now would be one without what is cut off by the frame.
            d.pick(Some(Tool::Cut), window, cx);
            d.cut = Some(Rect::of((0., 0.), (50., 50.)));
            d.copy(window, cx);
            assert!(d.saving.is_none() && d.cut.is_some());
        })
    });
    until(&desk, cx, |d| d.opening.is_none());
    cx.update(|window, cx| desk.update(cx, |d, cx| d.turn(window, cx)));
    assert_eq!(look(&desk, cx).size(), (300, 400));
}

#[gpui::test]
fn what_was_only_copied_can_be_had_again(cx: &mut TestAppContext) {
    let folder = Folder::new("copied");
    let (desk, cx) = with(&folder, cx);
    let other = folder.picture("b.png");
    pick(&desk, Tool::Pen, cx);
    drag(&desk, (20., 20.), (120., 60.), cx);
    let copy = |desk: &Entity<Desk>, cx: Cx| {
        cx.simulate_keystrokes("ctrl-c");
        until(desk, cx, |d| d.saving.is_none());
    };
    copy(&desk, cx);
    let was = look(&desk, cx);
    // Nobody is asked, and it is not lost.
    take(&desk, What::File(other.clone()), cx);
    assert!(look(&desk, cx).marks.is_empty());
    assert!(desk.update(cx, |d, _| (d.note.as_ref().unwrap().says)()
        .contains("Ctrl+Z")));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(look(&desk, cx), was);

    // Once something else is on the clipboard it is nowhere but here.
    cx.write_to_clipboard(ClipboardItem::new_string("words".into()));
    assert!(!cx.simulate_close());
    cx.simulate_keystrokes("escape");
    copy(&desk, cx);
    assert!(cx.simulate_close());

    // What was done to the next one is undone first.
    take(&desk, What::File(other), cx);
    pick(&desk, Tool::Pen, cx);
    drag(&desk, (20., 20.), (120., 60.), cx);
    cx.simulate_keystrokes("ctrl-z");
    assert!(look(&desk, cx).marks.is_empty());
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(look(&desk, cx), was);
    // And the other way, with what was done to the next one.
    cx.simulate_keystrokes("ctrl-z ctrl-y ctrl-y");
    assert!(look(&desk, cx).marks.is_empty());
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(look(&desk, cx).marks.len(), 1);
    assert!(desk.update(cx, |d, _| d.is_new()));
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(look(&desk, cx), was);
    // What was done to the first one meanwhile is not lost by it.
    pick(&desk, Tool::Pen, cx);
    drag(&desk, (30., 200.), (120., 260.), cx);
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(look(&desk, cx).marks.len(), 2);
}

#[gpui::test]
fn what_would_be_lost_is_exported_from_the_question(cx: &mut TestAppContext) {
    let folder = Folder::new("first");
    let (desk, cx) = with(&folder, cx);
    let other = folder.picture("b.png");
    pick(&desk, Tool::Pen, cx);
    drag(&desk, (20., 20.), (120., 60.), cx);
    // Before another one is opened.
    take(&desk, What::File(other.clone()), cx);
    assert!(desk.update(cx, |d, _| d.card.is_some()));
    cx.simulate_keystrokes("enter");
    until(&desk, cx, |d| {
        d.saving.is_none() && d.opening.is_none() && d.work.as_ref().unwrap().path() == other
    });
    assert_eq!(folder.names(), ["a-编辑.png", "a.png", "b.png"]);

    // And before the window is closed: this one, and the one before, which was only copied.
    pick(&desk, Tool::Pen, cx);
    drag(&desk, (20., 20.), (120., 60.), cx);
    cx.simulate_keystrokes("ctrl-c");
    until(&desk, cx, |d| d.saving.is_none());
    take(&desk, What::File(folder.0.join("a.png")), cx);
    assert!(cx.simulate_close());
    cx.write_to_clipboard(ClipboardItem::new_string("words".into()));
    pick(&desk, Tool::Pen, cx);
    drag(&desk, (20., 20.), (120., 60.), cx);
    assert!(!cx.simulate_close());
    cx.simulate_keystrokes("enter");
    until(&desk, cx, |d| d.saving.is_none() && d.card.is_some());
    assert!(desk.update(cx, |d, _| d.work.as_ref().unwrap().path() == other));
    assert_eq!(look(&desk, cx).marks.len(), 1);
    cx.simulate_keystrokes("enter");
    for _ in 0..500 {
        cx.run_until_parked();
        if cx.windows().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(cx.windows().is_empty());
    let made = [
        "a-编辑 (1).png",
        "a-编辑.png",
        "a.png",
        "b-编辑.png",
        "b.png",
    ];
    assert_eq!(folder.names(), made);
}

#[gpui::test]
fn no_other_picture_comes_while_there_is_a_question(cx: &mut TestAppContext) {
    let folder = Folder::new("question");
    let (desk, cx) = with(&folder, cx);
    let (b, c) = (folder.picture("b.png"), folder.picture("c.png"));
    pick(&desk, Tool::Pen, cx);
    drag(&desk, (20., 20.), (120., 60.), cx);
    cx.simulate_keystrokes("ctrl-c");
    until(&desk, cx, |d| d.saving.is_none());
    take(&desk, What::File(b), cx);
    cx.write_to_clipboard(ClipboardItem::new_string("words".into()));
    let closes = cx.update(|window, cx| {
        desk.update(cx, |d, cx| {
            d.open(What::File(c), window, cx);
            d.may_close(window, cx)
        })
    });
    assert!(!closes);
    // Long enough for it to have come.
    for _ in 0..30 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(look(&desk, cx).marks.len(), 1);
    assert!(desk.update(cx, |d, _| d.card.is_some() && d.opening.is_none()));
}

/// The folder it is to lie in says nothing of what it is.
#[gpui::test]
fn what_was_pasted_and_cannot_be_read_is_a_picture_all_the_same(cx: &mut TestAppContext) {
    let folder = Folder::new("unread");
    let (desk, cx) = open(&folder, cx);
    take(&desk, What::Bytes(b"no picture".to_vec()), cx);
    let note = desk.update(cx, |d, _| (d.note.as_ref().unwrap().says)());
    assert!(!note.contains("这不是图片"), "{note}");
}

#[gpui::test]
fn without_a_folder_for_pictures_nothing_is_written(cx: &mut TestAppContext) {
    let folder = Folder::new("nowhere");
    let (desk, cx) = open(&folder, cx);
    desk.update(cx, |d, _| d.pictures = None);
    take(&desk, What::Bytes(white((40, 30))), cx);
    cx.simulate_keystrokes("ctrl-s enter");
    let note = desk.update(cx, |d, _| (d.note.as_ref().unwrap().says)());
    assert!(note.contains("图片"), "{note}");
    assert!(folder.names().is_empty() && desk.update(cx, |d, _| d.saving.is_none()));
}

#[gpui::test]
fn the_window_stays_until_the_file_is_whole(cx: &mut TestAppContext) {
    let folder = Folder::new("whole");
    let (desk, cx) = with(&folder, cx);
    pick(&desk, Tool::Pen, cx);
    drag(&desk, (20., 20.), (120., 60.), cx);
    cx.update(|window, cx| desk.update(cx, |d, cx| d.save(window, cx)));
    assert!(!cx.simulate_close());
    for _ in 0..500 {
        cx.run_until_parked();
        if cx.windows().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(cx.windows().is_empty());
    assert_eq!(folder.names(), ["a-编辑.png", "a.png"]);
}

#[gpui::test]
fn what_cannot_be_opened_says_why(cx: &mut TestAppContext) {
    let folder = Folder::new("why");
    let (desk, cx) = with(&folder, cx);
    for (name, bytes, says) in [
        ("film.mp4", &b"?"[..], "只能改图片"),
        ("text.txt", b"words", "不是图片"),
        ("half.png", &white((40, 30))[..60], "坏了"),
        ("gone.heic", b"????ftypwhat", "扩展"),
    ] {
        let file = folder.0.join(name);
        fs::write(&file, bytes).unwrap();
        take(&desk, What::File(file), cx);
        let note = desk.update(cx, |d, _| (d.note.as_ref().unwrap().says)());
        assert!(note.contains(says), "{name}: {note}");
        // What was there still is.
        assert_eq!(look(&desk, cx).size(), (400, 300));
    }
}

#[gpui::test]
fn it_is_seen_from_near(cx: &mut TestAppContext) {
    let folder = Folder::new("near");
    let (desk, cx) = with(&folder, cx);
    let at = on(&desk, (200., 150.), cx);
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., 20.)),
        ..Default::default()
    });
    cx.run_until_parked();
    let k = desk.update(cx, |d, _| d.view.k);
    assert!(k > 2., "{k}");
    let after = on(&desk, (200., 150.), cx);
    assert!((after.x - at.x).abs() < px(1.) && (after.y - at.y).abs() < px(1.));
    // What is drawn lies where the mouse was.
    pick(&desk, Tool::Cover, cx);
    drag(&desk, (190., 145.), (210., 155.), cx);
    let marks = look(&desk, cx).marks;
    let Shape::Cover(a, b) = marks[0].shape else {
        panic!();
    };
    assert!((a.0 - 190.).abs() < 0.5 && (b.1 - 155.).abs() < 0.5);
    cx.simulate_keystrokes("ctrl-0");
    cx.run_until_parked();
    assert_eq!(desk.update(cx, |d, _| d.view.k), 0.5);
}

#[test]
fn what_windows_says_of_a_file_is_not_shown() {
    for number in [2, 5, 32, 112, 1117] {
        let why = Failed::File(std::io::Error::from_raw_os_error(number));
        let (zh, en) = (
            lang::with(lang::Lang::Zh, || cannot_save(&why)),
            lang::with(lang::Lang::En, || cannot_open(&why, Path::new("a.png"))),
        );
        assert!(
            zh.starts_with("没有存成：") && !lang::has_chinese(&en),
            "{zh} {en}"
        );
    }
}
