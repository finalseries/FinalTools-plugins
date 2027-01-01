//! The library: all the pictures the plug-in made that are still in the Downloads folder. They are laid from there onto the
//! canvas, marked, and thrown away.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use gpui::{
    div, linear_color_stop, linear_gradient, px, AnyElement, CursorStyle, FontWeight, MouseButton,
    MouseDownEvent, ScrollHandle,
};

use lang::{tr, trf, Text};

use super::parts::{colored, filled, icon, panel, round, tip};
use super::shown::Look;
use super::*;
use crate::canvas::icons;
use crate::canvas::library::{day, offset, Item, Library};
use lang::Spoken;

const WIDE: f32 = 284.;
pub(super) const FIND: Text = Text::new("搜索提示词", "Search prompts");
/// How far it is from the window's edges.
const OFF: f32 = 10.;
const HEAD: f32 = 50.;
const FOOT: f32 = 70.;
const DAY: f32 = 36.;
const GAP: f32 = 2.;
const IN_ROW: usize = 3;
const CELL: f32 = (WIDE - 2. - GAP * (IN_ROW as f32 - 1.)) / IN_ROW as f32;

pub(super) struct Shelf {
    pub open: bool,
    /// The newest first.
    pub all: Vec<Item>,
    library: Arc<Mutex<Library>>,
    reading: bool,
    /// Something may have changed since the reading began.
    again: bool,
    /// Only what is liked.
    liked: bool,
    pub find: Entity<Field>,
    pub picking: bool,
    pub picks: BTreeSet<PathBuf>,
    scroll: ScrollHandle,
    /// A press on a picture adds it to what is picked on the canvas.
    pub adds: bool,
    /// The mouse is on the pictures of the empty canvas.
    pub fan: bool,
}

/// A part of the list, with its place.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Day(String),
    Pictures(Range<usize>),
}

/// The list by days, each part with how far down it is, and how long all of it is.
fn rows(times: &[u64], now: u64, offset: i64) -> (Vec<(f32, Row)>, f32) {
    let own = |t: u64| t.saturating_add_signed(offset);
    let mut rows = Vec::new();
    let (mut y, mut at) = (HEAD, 0);
    while at < times.len() {
        let name = day(own(times[at]), own(now));
        let same = |t: &&u64| day(own(**t), own(now)) == name;
        let end = at + times[at..].iter().take_while(same).count();
        rows.push((y, Row::Day(name)));
        y += DAY;
        while at < end {
            let to = (at + IN_ROW).min(end);
            rows.push((y, Row::Pictures(at..to)));
            y += CELL + GAP;
            at = to;
        }
    }
    (rows, y + FOOT)
}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

impl Shelf {
    pub fn new(window: &mut Window, cx: &mut Context<Desk>) -> Shelf {
        let find = cx.new(|cx| Field::new(FIND.s(), 13., None, cx));
        cx.subscribe_in(&find, window, |desk, _, said, window, cx| {
            if *said == Said::Enter {
                window.focus(&desk.field.focus_handle(cx), cx);
            }
            desk.shelf.scroll.set_offset(Point::default());
            cx.notify();
        })
        .detach();
        Shelf {
            open: false,
            all: Vec::new(),
            library: Arc::default(),
            reading: false,
            again: false,
            liked: false,
            find,
            picking: false,
            picks: BTreeSet::new(),
            scroll: ScrollHandle::new(),
            adds: false,
            fan: false,
        }
    }

    /// How much of the window it takes.
    pub fn wide(&self) -> f32 {
        if self.open {
            WIDE + OFF
        } else {
            0.
        }
    }
}

impl Desk {
    /// Looks into the folder again.
    pub(super) fn read_shelf(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.ways.downloads.clone() else {
            return;
        };
        if self.shelf.reading {
            self.shelf.again = true;
            return;
        }
        self.shelf.reading = true;
        let library = self.shelf.library.clone();
        let read = cx.background_executor().spawn(async move {
            let mut library = library.lock().unwrap_or_else(PoisonError::into_inner);
            library.read(&folder).ok()
        });
        cx.spawn(async move |desk, cx| {
            let all = read.await;
            let _ = desk.update(cx, |d, cx| {
                d.shelf.reading = false;
                if let Some(all) = all.filter(|all| *all != d.shelf.all) {
                    let there: HashSet<&Path> = all.iter().map(|i| i.path.as_path()).collect();
                    d.shelf.picks.retain(|p| there.contains(p.as_path()));
                    d.shelf.all = all;
                }
                // What it says when it is empty depends on whether it is still read.
                cx.notify();
                if std::mem::take(&mut d.shelf.again) {
                    d.read_shelf(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn open_shelf(&mut self, open: bool, adds: bool, cx: &mut Context<Self>) {
        self.menu = None;
        self.shelf.adds = open && adds;
        if self.shelf.open != open {
            self.shelf.open = open;
            (self.shelf.picking, self.shelf.fan) = (false, false);
            self.shelf.picks.clear();
            self.new |= self.fit;
            if let Some(id) = self.one().filter(|_| !self.fit) {
                self.reveal(id);
            }
        }
        if open {
            self.read_shelf(cx);
        }
        cx.notify();
    }

    pub(super) fn likes(&self, path: &Path) -> bool {
        self.kept.liked.contains(&name(path))
    }

    /// Marks all of them, or takes the marks off when all have one.
    pub(super) fn like(&mut self, files: &[PathBuf], cx: &mut Context<Self>) {
        let all = files.iter().all(|f| self.likes(f));
        for file in files {
            if all {
                self.kept.liked.remove(&name(file));
            } else {
                self.kept.liked.insert(name(file));
            }
        }
        if self.book().keep(&self.kept).is_err() {
            self.say(
                Text::new(
                    "收藏没存下来：看看磁盘是不是满了",
                    "Couldn’t save your favorites. Check whether your disk is full.",
                ),
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn throw_away(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        if files.is_empty() {
            return;
        }
        (self.shelf.picking, self.menu) = (false, None);
        self.shelf.picks.clear();
        let work = cx
            .background_executor()
            .spawn(async move { library::delete(files) });
        cx.spawn(async move |desk, cx| {
            let (gone, left) = work.await;
            let _ = desk.update(cx, |d, cx| {
                d.read_shelf(cx);
                let said = match (gone.len(), left) {
                    (0, _) => return d.say(Text::new(
                        "没删掉：文件可能正在被别的程序使用",
                        "Couldn’t delete. Another app may be using the files."
                    ), cx),
                    (n, 0) => Spoken::of(|| trf!(
                        zh: ("{n} 张已移到回收站"),
                        en: ("{} moved to the Recycle Bin", lang::count(n, "image", "images"))
                    )),
                    (n, left) => Spoken::of(|| trf!(
                        zh: ("{n} 张已移到回收站，{left} 张没删掉"),
                        en: ("{} moved to the Recycle Bin. {left} couldn’t be deleted.", lang::count(n, "image", "images"))
                    )),
                };
                d.say_with(said, Some(After::PutBack(gone)), cx);
            });
        })
        .detach();
    }

    pub(super) fn put_back(&mut self, gone: Vec<Gone>, cx: &mut Context<Self>) {
        let files: Vec<PathBuf> = gone.iter().map(|g| g.0.clone()).collect();
        let work = cx
            .background_executor()
            .spawn(async move { library::put_back(gone) });
        cx.spawn(async move |desk, cx| {
            let left = work.await;
            let _ = desk.update(cx, |d, cx| {
                for file in &files {
                    d.read_again(file);
                }
                d.read_shelf(cx);
                if left > 0 {
                    d.say(Spoken::of(|| trf!(
                            zh: ("{left} 张没放回来，在回收站里可以自己还原"),
                            en: ("Couldn’t put back {}. Open the Recycle Bin to restore what’s left.", lang::count(left, "image", "images"))
                        )), cx);
                }
            });
        })
        .detach();
    }

    /// The mouse took hold of a picture there. With several picked, of all of those.
    pub(super) fn take_from_shelf(
        &mut self,
        path: PathBuf,
        e: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        self.menu = None;
        let files = if self.shelf.picks.contains(&path) {
            let rest = self.shelf.picks.iter().filter(|p| **p != path).cloned();
            [path.clone()].into_iter().chain(rest).collect()
        } else {
            vec![path]
        };
        self.hold = Some(Hold::Shelf {
            files,
            from: e.position,
            at: e.position,
            moved: false,
            more: e.modifiers.control || e.modifiers.shift,
        });
        cx.notify();
    }

    /// It was let go where it was pressed.
    pub(super) fn press_on_shelf(&mut self, path: PathBuf, more: bool, cx: &mut Context<Self>) {
        let shelf = &mut self.shelf;
        // Those on an empty canvas are pressed while it is closed, where nobody would see what is picked.
        if shelf.open && (shelf.picking || more) {
            shelf.picking = true;
            if !shelf.picks.remove(&path) {
                shelf.picks.insert(path);
            }
        } else if shelf.adds {
            let to = self.takes_pictures();
            self.add_files(vec![path], to, None, cx);
        } else {
            self.look_at_file(path, cx);
        }
        cx.notify();
    }

    fn listed(&self, cx: &gpui::App) -> Vec<Item> {
        let find = self.shelf.find.read(cx).text().trim().to_lowercase();
        let fits = |i: &&Item| {
            (!self.shelf.liked || self.likes(&i.path))
                && (find.is_empty() || i.origin.prompt.to_lowercase().contains(&find))
        };
        self.shelf.all.iter().filter(fits).cloned().collect()
    }

    pub(super) fn show_shelf(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let away = -(WIDE + 40.);
        let left = self
            .moves
            .to(Key::Shelf, if self.shelf.open { OFF } else { away });
        if !self.shelf.open && left <= away + 1. {
            return None;
        }
        let listed = self.listed(cx);
        let times: Vec<u64> = listed.iter().map(|i| i.time).collect();
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let (rows, long) = rows(&times, now.map_or(0, |n| n.as_secs()), offset());
        let high = self.room.1 - 2. * OFF;
        let top = -f32::from(self.shelf.scroll.offset().y);
        let mut parts = Vec::new();
        for (y, row) in rows {
            if y + CELL < top - 200. || y > top + high + 200. {
                continue;
            }
            match row {
                Row::Day(name) => parts.push(
                    div()
                        .absolute()
                        .left(px(13.))
                        .top(px(y + 8.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name)
                        .into_any_element(),
                ),
                Row::Pictures(range) => {
                    for (n, item) in range.clone().zip(&listed[range.clone()]) {
                        let x = (n - range.start) as f32 * (CELL + GAP);
                        parts.push(self.thumb(n, item, (x, y), cx));
                    }
                }
            }
        }
        let shelf = &self.shelf;
        let none = listed.is_empty().then(|| {
            let why = match (shelf.all.is_empty(), shelf.liked) {
                (true, _) if shelf.reading => "",
                (true, _) => tr!("画好的图都会在这里", "Images you create appear here"),
                (_, true) => tr!("还没有收藏", "No favorites yet"),
                _ => tr!("没有找到", "No results"),
            };
            div()
                .absolute()
                .w_full()
                .top(px(HEAD + 90.))
                .text_center()
                .text_color(theme::faint())
                .child(why)
        });
        let list = div()
            .id("shelf_list")
            .size_full()
            .rounded(px(19.))
            .overflow_y_scroll()
            .track_scroll(&shelf.scroll)
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(long.max(high - 2.)))
                    .children(parts)
                    .children(none),
            );
        let color = theme::panel();
        let (picking, adds) = (shelf.picking, shelf.adds);
        let title = match (adds, shelf.liked) {
            (true, _) if self.takes_pictures().is_some() => {
                tr!("点一张，给这张图参考", "Choose a Reference")
            }
            (true, _) => tr!("点一张，放到画布上", "Choose an Image"),
            (_, true) => tr!("收藏", "Favorites"),
            _ => tr!("图库", "Library"),
        };
        let head = div()
            .absolute()
            .left_0()
            .right_0()
            .top_0()
            .h(px(HEAD))
            .pl(px(52.))
            .pr(px(10.))
            .rounded_t(px(19.))
            .flex()
            .items_center()
            .bg(linear_gradient(
                180.,
                linear_color_stop(color, 0.75),
                linear_color_stop(color.opacity(0.), 1.),
            ))
            .child(
                div()
                    .flex_1()
                    .text_size(px(if adds { 14. } else { 17. }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children((!self.shelf.all.is_empty()).then(|| {
                div()
                    .id("shelf_pick")
                    .px(px(9.))
                    .py(px(5.))
                    .rounded(px(9.))
                    .text_color(theme::faint())
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(theme::fill()))
                    .on_click(cx.listener(|d, _, _, cx| {
                        d.shelf.picking = !d.shelf.picking;
                        d.shelf.picks.clear();
                        d.shelf.adds = false;
                        cx.notify();
                    }))
                    .child(if picking {
                        tr!("完成", "Done")
                    } else {
                        tr!("选择", "Select")
                    })
            }));
        let all = panel(20.)
            .absolute()
            .left(px(left))
            .top(px(OFF))
            .w(px(WIDE))
            .h(px(high))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(list)
            .child(head)
            .child(self.shelf_foot(cx));
        Some(all.into_any_element())
    }

    fn thumb(
        &mut self,
        n: usize,
        item: &Item,
        (x, y): (f32, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = item.path.clone();
        let shown = self.picture(&path, Look::Tiny, cx);
        let picked = self.shelf.picks.contains(&path);
        let white = gpui::white();
        let mark = self.likes(&path).then(|| {
            div()
                .absolute()
                .left(px(6.))
                .bottom(px(6.))
                .child(icon(icons::LIKED, 14., white))
        });
        let check = picked.then(|| {
            div()
                .absolute()
                .right(px(6.))
                .bottom(px(6.))
                .size(px(21.))
                .rounded(px(11.))
                .border(px(1.5))
                .border_color(white)
                .bg(theme::accent())
                .flex()
                .items_center()
                .justify_center()
                .child(icon(icons::CHECK, 12., white))
        });
        let (inset, corner) = if picked { (CELL * 0.08, 9.) } else { (0., 0.) };
        let picture = div()
            .absolute()
            .inset(px(inset))
            .children(filled(&shown, corner))
            .children((!picked).then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .border_1()
                    .border_color(gpui::black().opacity(0.06))
            }));
        div()
            .id(("thumb", n))
            .absolute()
            .left(px(x))
            .top(px(y))
            .size(px(CELL))
            .bg(theme::fill().opacity(0.06))
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.opacity(0.88))
            .tooltip(tip(item
                .origin
                .prompt
                .chars()
                .take(120)
                .collect::<String>()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |d, e, _, cx| d.take_from_shelf(path.clone(), e, cx)),
            )
            .child(picture)
            .children(mark)
            .children(check)
            .into_any_element()
    }

    /// The search, or what is done with those that are picked.
    fn shelf_foot(&self, cx: &mut Context<Self>) -> AnyElement {
        let bar = panel(22.)
            .absolute()
            .left(px(10.))
            .right(px(10.))
            .bottom(px(10.))
            .h(px(44.))
            .px(px(4.))
            .flex()
            .items_center()
            .gap(px(2.));
        let shelf = &self.shelf;
        if shelf.picking {
            let count = shelf.picks.len();
            let said = match count {
                0 => tr!("点选要整理的图", "Select images").to_string(),
                n => trf!("已选 {n} 张", "{n} selected"),
            };
            let files = || -> Vec<PathBuf> { shelf.picks.iter().cloned().collect() };
            let (likes, goes) = (files(), files());
            // As `like` does.
            let like = if likes.iter().all(|f| self.likes(f)) {
                tr!("取消收藏", "Remove from favorites")
            } else {
                tr!("收藏", "Add to favorites")
            };
            let buttons = (count > 0).then(|| {
                div()
                    .flex()
                    .child(
                        round("shelf_like", icons::HEART, 36., like).on_click(cx.listener(
                            move |d, _, _, cx| {
                                d.like(&likes, cx);
                                d.shelf.picks.clear();
                                d.shelf.picking = false;
                            },
                        )),
                    )
                    .child(
                        round(
                            "shelf_away",
                            icons::TRASH,
                            36.,
                            tr!("移到回收站", "Move to Recycle Bin"),
                        )
                        .on_click(cx.listener(move |d, _, _, cx| d.throw_away(goes.clone(), cx))),
                    )
            });
            return bar
                .child(
                    div()
                        .flex_1()
                        .pl(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(said),
                )
                .children(buttons)
                .into_any_element();
        }
        let (data, color) = if shelf.liked {
            (icons::LIKED, theme::accent())
        } else {
            (icons::HEART, theme::text())
        };
        bar.child(
            div()
                .pl(px(10.))
                .child(icon(icons::FIND, 17., theme::faint())),
        )
        .child(div().flex_1().h_full().px(px(6.)).child(shelf.find.clone()))
        .child(
            colored(
                "shelf_liked",
                data,
                36.,
                tr!("只看收藏", "Show favorites only"),
                color,
            )
            .on_click(cx.listener(|d, _, _, cx| {
                d.shelf.liked = !d.shelf.liked;
                d.shelf.scroll.set_offset(Point::default());
                cx.notify();
            })),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_stand_three_in_a_row_under_their_days() {
        let now = 1_798_592_400;
        let times = [now, now - 5, now - 9, now - 12, now - 90_000];
        let (rows, long) = rows(&times, now, 0);
        let kinds: Vec<Row> = rows.iter().map(|r| r.1.clone()).collect();
        assert_eq!(
            kinds,
            [
                Row::Day("今天".into()),
                Row::Pictures(0..3),
                Row::Pictures(3..4),
                Row::Day("昨天".into()),
                Row::Pictures(4..5),
            ]
        );
        assert!(rows.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(long, rows[4].0 + CELL + GAP + FOOT);
        assert_eq!(super::rows(&[], now, 0).1, HEAD + FOOT);
    }
}
