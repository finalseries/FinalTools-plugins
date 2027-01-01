//! A person with a keyboard or a pointer at the page of performance of a computer that is made up.

use std::sync::{Arc, Mutex};

use gpui::{px, size, Entity, Modifiers, TestAppContext, VisualTestContext};

use super::super::tests::{at, key, next_frame, press, tab_to, until, Stage};
use super::*;
use crate::performance::items::Key;
use crate::performance::series::tests::earliest;
use crate::performance::tests::{disk, Computer, Now};
use crate::source::Lack;

type Taken = Arc<Mutex<Vec<String>>>;

struct Desk<'a> {
    shell: Entity<Shell>,
    cx: &'a mut VisualTestContext,
    computer: Computer,
    taken: Taken,
}

impl<'a> Desk<'a> {
    fn new(stage: &Stage, cx: &'a mut TestAppContext) -> Desk<'a> {
        let (shell, cx) = stage.start(cx);
        cx.simulate_resize(size(px(1100.), px(720.)));
        let taken = Taken::default();
        let to = taken.clone();
        shell.update(cx, |s, _| {
            s.reader.is_given = true;
            s.processes.clipboard = Arc::new(move |text, _| {
                let mut taken = to.lock().unwrap();
                // Another program has it the second time.
                taken.push(String::from_utf16_lossy(text));
                taken.len() != 2
            });
        });
        press(&shell, cx, "page-performance");
        let mut desk = Desk {
            shell,
            cx,
            computer: Computer::usual(),
            taken,
        };
        desk.with(|c| (0..=3).for_each(|n| c.read(n, Now::Is(0.5))));
        desk
    }

    /// The computer goes on.
    fn with(&mut self, on: impl FnOnce(&mut Computer)) {
        let computer = &mut self.computer;
        self.shell.update(self.cx, |s, cx| {
            std::mem::swap(&mut s.performance.model, &mut computer.model);
            on(computer);
            std::mem::swap(&mut s.performance.model, &mut computer.model);
            s.show_computer(Instant::now(), cx);
        });
        self.cx.run_until_parked();
    }

    fn of<T>(&mut self, of: impl FnOnce(&Shell) -> T) -> T {
        self.shell.update(self.cx, |s, _| of(s))
    }

    fn at(&mut self) -> String {
        at(&self.shell, self.cx)
    }

    fn key(&mut self, name: &'static str) {
        key(self.cx, name);
        next_frame(&self.shell, self.cx);
    }

    fn tab_to(&mut self, name: &str) {
        tab_to(&self.shell, self.cx, name);
    }

    fn press(&mut self, name: &str) {
        press(&self.shell, self.cx, name);
    }

    fn chosen(&mut self) -> Key {
        self.of(|s| s.chosen_item().unwrap().key.clone())
    }

    fn said(&mut self) -> String {
        self.of(|s| s.aloud.said().to_string())
    }

    fn word(&mut self) -> String {
        self.of(|s| s.performance.word.to_string())
    }

    fn names(&mut self) -> Vec<String> {
        let names = self.of(|s| s.controls.borrow().names());
        names.iter().map(ToString::to_string).collect()
    }
}

#[gpui::test]
fn all_can_be_done_with_the_keyboard(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let mut desk = Desk::new(&stage, cx);
    assert_eq!(desk.chosen(), Key::Processors);
    desk.tab_to(list::ITEMS);
    desk.key("down");
    assert_eq!(desk.chosen(), Key::Memory);
    desk.key("down");
    assert!(matches!(desk.chosen(), Key::Disk(_)));
    desk.key("end");
    assert_eq!(desk.chosen(), Key::Battery);
    assert!(!desk.names().contains(&"curve-0".to_owned()), "it has none");
    desk.key("home");
    assert_eq!(desk.chosen(), Key::Processors);

    // The interfaces that are no hardware are there once they are asked for.
    let count =
        |desk: &mut Desk| desk.of(|s| s.performance.model.rows(s.performance.with_virtual).len());
    let before = count(&mut desk);
    desk.press("performance-virtual");
    assert_eq!(count(&mut desk), before + 1);

    desk.press("here-performance_range-1");
    assert_eq!(desk.of(Shell::range), Duration::from_secs(600));
    // From reading to reading, and each says what it is and when.
    desk.with(|c| {
        c.read(4, Now::None(Lack::Asleep));
        c.read(5, Now::Is(0.25));
    });
    desk.tab_to("curve-0");
    for (name, said) in [
        ("left", "现在：25%"),
        ("left", "2 秒前到1 秒前：没有数值（无法取得：设备休眠中）"),
        ("left", "2 秒前：50%"),
        ("right", "2 秒前到1 秒前：没有数值（无法取得：设备休眠中）"),
        ("right", "现在：25%"),
        ("right", "现在：25%"),
    ] {
        desk.key(name);
        assert_eq!(desk.said().trim_end(), said);
    }
    desk.key("escape");
    assert!(desk.of(|s| s.performance.probe.is_none()));
    assert_eq!(desk.at(), "curve-0");

    desk.press("here-performance_processors-1");
    desk.tab_to(curves::CURVES);
    desk.key("down");
    desk.key("left");
    assert_eq!(desk.of(|s| s.performance.seat), 1);
    assert_eq!(desk.said().trim_end(), "现在：25%");
    desk.key("up");
    assert!(desk.of(|s| s.performance.probe.is_none() && s.performance.seat == 0));

    // Both ways to copy it, and that another program has the clipboard is said.
    desk.press("performance-copy");
    until(&desk.shell, desk.cx, |s| !s.performance.word.is_empty());
    assert!(desk.word().starts_with("已复制"));
    desk.tab_to(list::ITEMS);
    desk.key("ctrl-c");
    until(&desk.shell, desk.cx, |s| {
        s.performance.word.starts_with("没有复制")
    });
    let taken = desk.taken.lock().unwrap().clone();
    assert_eq!(taken[0], taken[1]);
    let lines: Vec<&str> = taken[0].split("\r\n").collect();
    assert_eq!(
        lines[..3],
        ["处理器", "整机使用率：25%", "曲线范围：最近 10 分钟"]
    );
    assert!(
        lines[3].starts_with("处理器 0，25%：最低 25%，最高 50%，缺口共 1 秒"),
        "{lines:?}"
    );
}

#[gpui::test]
fn the_pointer_shows_what_was_read_and_never_what_is_beside_a_gap(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let mut desk = Desk::new(&stage, cx);
    desk.with(|c| {
        (4..=30).for_each(|n| c.read(n, Now::Is(0.5)));
        (31..=60).for_each(|n| c.read(n, Now::None(Lack::Unknown)));
    });
    let place = desk.of(|s| s.controls.borrow().place_of("curve-0"));
    let read = |desk: &mut Desk, share: f32| {
        let at = gpui::point(
            place.left() + place.size.width * share,
            place.top() + px(90.),
        );
        desk.cx.simulate_mouse_move(at, None, Modifiers::default());
        desk.cx.run_until_parked();
        desk.of(|s| {
            let item = s.chosen_item().unwrap();
            let curves = s.performance.model.charts(item, false);
            let curve = s.curve(item, 0, curves.into_iter().next().unwrap());
            curve.probe.map(|(_, read)| read.to_string())
        })
    };
    let left = read(&mut desk, 0.25).unwrap();
    assert!(left.ends_with(" 秒前：50%"), "{left}");
    let right = read(&mut desk, 0.75).unwrap();
    assert_eq!(right, "30 秒前到现在：没有数值（无法取得：原因不明）");
    assert_eq!(desk.said(), "", "nobody asked for it to be read out");
    let away = gpui::point(px(5.), px(5.));
    desk.cx
        .simulate_mouse_move(away, None, Modifiers::default());
    desk.cx.run_until_parked();
    assert!(desk.of(|s| s.performance.probe.is_none()));
}

/// It takes a moment, and the person may have left the page meanwhile.
#[gpui::test]
fn that_it_was_copied_is_said_where_it_was_asked_for(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let mut desk = Desk::new(&stage, cx);
    desk.shell.update(desk.cx, |s, _| {
        s.processes.clipboard = Arc::new(|_, _| {
            std::thread::sleep(Duration::from_millis(200));
            true
        });
        s.copy_item();
        s.page = Page::Processes;
    });
    until(&desk.shell, desk.cx, |s| !s.performance.word.is_empty());
    assert!(desk.word().starts_with("已复制"));
    assert_eq!(desk.of(|s| s.processes.word.to_string()), "");
    assert_eq!(desk.said(), "");
}

/// Windows' own count of time does not go back as far as the curve does.
#[gpui::test]
fn soon_after_the_start_of_the_computer_the_pointer_can_be_anywhere(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let mut desk = Desk::new(&stage, cx);
    desk.press("here-performance_range-1");
    desk.with(|c| {
        *c = Computer::usual();
        c.began = earliest();
        (0..=60).for_each(|n| c.read(n, Now::Is(0.5)));
    });
    let place = desk.of(|s| s.controls.borrow().place_of("curve-0"));
    for (share, said) in [
        (0.1, "还没有开始记录"),
        (0.5, "还没有开始记录"),
        (0.95, "50%"),
    ] {
        let x = place.left() + place.size.width * share;
        let at = gpui::point(x, place.top() + px(90.));
        desk.cx.simulate_mouse_move(at, None, Modifiers::default());
        desk.cx.run_until_parked();
        let read = desk.of(|s| {
            let item = s.chosen_item().unwrap();
            let curves = s.performance.model.charts(item, false);
            let curve = s.curve(item, 0, curves.into_iter().next().unwrap());
            curve.probe.map(|(_, read)| read.to_string())
        });
        assert!(read.as_ref().unwrap().contains(said), "{share} {read:?}");
    }
}

#[gpui::test]
fn what_is_chosen_stays_and_its_end_is_told_once(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let mut desk = Desk::new(&stage, cx);
    desk.tab_to(list::ITEMS);
    desk.key("down");
    desk.key("down");
    let disk_0 = desk.chosen();
    desk.with(|c| {
        c.disks.insert(0, disk(7));
        (4..20).for_each(|n| c.read(n, Now::Is(f64::from(n % 3) / 3.)));
    });
    assert_eq!(desk.chosen(), disk_0);
    assert_eq!(desk.said(), "", "values are not read out");
    desk.with(|c| {
        c.disks.retain(|d| Key::Disk(d.plugged.clone()) != disk_0);
        c.read(20, Now::Is(0.5));
    });
    assert_eq!(desk.chosen(), disk_0);
    assert!(desk.said().starts_with("已移除或已中断"));
    desk.shell.update(desk.cx, |s, _| s.aloud.is_drawn());
    let said = desk.said();
    desk.with(|c| c.read(21, Now::Is(0.5)));
    let is_more = desk.shell.update(desk.cx, |s, _| s.aloud.goes_on());
    assert!(!is_more, "it is told once");
    assert_eq!(desk.said(), said);
    // It goes with the next that is chosen.
    let rows = |desk: &mut Desk| desk.of(|s| s.performance.model.rows(false).len());
    let before = rows(&mut desk);
    desk.key("up");
    assert_eq!(rows(&mut desk), before - 1);
}

#[gpui::test]
fn in_a_small_window_and_in_a_wide_one_the_keyboard_is_where_it_can_be_seen(
    cx: &mut TestAppContext,
) {
    let stage = Stage::new();
    let mut desk = Desk::new(&stage, cx);
    desk.with(|c| {
        c.networks = (0..40).map(|n| (n, format!("Network {n}"), true)).collect();
        c.groups = vec![Some(40)];
        c.read(4, Now::Is(0.5));
    });
    for (wide, high) in [(1100., 720.), (640., 480.)] {
        desk.cx.simulate_resize(size(px(wide), px(high)));
        desk.cx.run_until_parked();
        desk.tab_to(list::ITEMS);
        desk.key("home");
        for name in ["end", "home"] {
            desk.key(name);
            next_frame(&desk.shell, desk.cx);
            let (row, list, page) = desk.of(|s| {
                let performance = &s.performance;
                (
                    performance.row.get(),
                    performance.list.bounds(),
                    s.page_scroll.bounds(),
                )
            });
            assert!(
                list.contains(&row.center()),
                "{wide} {name}: {row:?} {list:?}"
            );
            if wide < 1000. {
                assert!(
                    page.contains(&row.center()),
                    "{wide} {name}: {row:?} {page:?}"
                );
            }
        }
        desk.press("here-performance_processors-1");
        desk.tab_to(curves::CURVES);
        next_frame(&desk.shell, desk.cx);
        for name in ["end", "home"] {
            desk.key(name);
            next_frame(&desk.shell, desk.cx);
            let (curve, page) = desk.of(|s| (s.performance.curve.get(), s.page_scroll.bounds()));
            assert!(
                page.contains(&curve.center()),
                "{wide} {name}: {curve:?} {page:?}"
            );
        }
        // Somewhere else and back: the one it is at is there again, and not only the first.
        desk.key("end");
        let at = |desk: &mut Desk| desk.of(|s| (s.performance.curve.get(), s.page_scroll.bounds()));
        for (away, back) in [("shift-tab", "tab"), ("tab", "shift-tab")] {
            desk.key(away);
            assert_ne!(desk.at(), curves::CURVES);
            desk.shell.update(desk.cx, |s, cx| {
                s.page_scroll.set_offset(gpui::Point::default());
                cx.notify();
            });
            desk.cx.run_until_parked();
            let (curve, page) = at(&mut desk);
            assert!(!page.contains(&curve.center()), "{wide}: {curve:?}");
            desk.key(back);
            assert_eq!(desk.at(), curves::CURVES);
            next_frame(&desk.shell, desk.cx);
            let (curve, page) = at(&mut desk);
            assert!(
                page.contains(&curve.center()),
                "{wide} {back}: {curve:?} {page:?}"
            );
        }
    }
}

#[gpui::test]
fn how_it_is_shown_is_kept_and_what_is_chosen_is_not(cx: &mut TestAppContext) {
    let stage = Stage::new();
    {
        let mut desk = Desk::new(&stage, cx);
        desk.press("here-performance_range-1");
        desk.press("here-performance_processors-1");
        desk.tab_to(list::ITEMS);
        desk.key("down");
        until(&desk.shell, desk.cx, |s| !s.settings.has_changes());
    }
    let (shell, cx) = stage.start(cx);
    shell.update(cx, |s, _| {
        assert_eq!((s.range(), s.is_each()), (Duration::from_secs(600), true));
        assert!(!s.performance.with_virtual && s.performance.model.chosen().is_none());
    });
}

/// SM-EDGE-613: what the keyboard comes to is scrolled there as far as it is away, and no further.
#[gpui::test]
fn wherever_the_keyboard_goes_the_beginning_of_that_can_be_seen(cx: &mut TestAppContext) {
    let stage = Stage::new();
    let mut desk = Desk::new(&stage, cx);
    desk.cx.simulate_resize(size(px(640.), px(480.)));
    for text in [1., 2.] {
        desk.shell.update(desk.cx, |s, cx| {
            s.look.text = text;
            cx.notify();
        });
        desk.cx.run_until_parked();
        desk.tab_to(list::ITEMS);
        // A disk has two curves.
        for name in ["home", "down", "down"] {
            desk.key(name);
        }
        for way in ["tab", "shift-tab"] {
            let mut seen = 0;
            for _ in 0..30 {
                desk.key(way);
                next_frame(&desk.shell, desk.cx);
                let name = desk.at();
                let (at, page) =
                    desk.of(|s| (s.controls.borrow().place_of(&name), s.page_scroll.bounds()));
                if name.starts_with("page-") {
                    continue;
                }
                seen += 1;
                let start = at.origin + gpui::point(px(1.), px(1.));
                assert!(
                    page.contains(&start),
                    "{text} {way} {name}: {at:?} {page:?}"
                );
            }
            assert!(seen > 10, "{seen}");
        }
    }
}
