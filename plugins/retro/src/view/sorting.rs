//! Games of other consoles that the person gave: which console they are for, and that they are moved to its folder. Whoever knows
//! nothing of folders does not have to.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{div, px, relative, BoxShadow, Context, Div, FontWeight, SharedString, Task};
use lang::{tr, trf};

use super::pages::title;
use super::parts::{self, icon, main, other, On};
use super::stage::{layer, round};
use super::{theme, Board, Page};
use crate::carry::{carry, why, Trouble, Way};
use crate::esde;
use crate::find;
use crate::kept::CANNOT;
use crate::settings;
use crate::sort::{sort, Batch, Sorted};

/// How many consoles stand side by side.
const ACROSS: usize = 5;
/// How often it is shown how far it is.
const TICK: Duration = Duration::from_millis(100);
/// How long the end waits until what is not whole is gone, and what went is back. It is longer than that is tried.
const LAST: Duration = Duration::from_millis(1500);
/// How long it is said that something could not be moved.
const LONG: Duration = Duration::from_secs(7);
/// The same when the person has to do something about it.
const LONGER: Duration = Duration::from_secs(60);

struct Moving {
    way: Arc<Way>,
    over: Arc<AtomicBool>,
    all: u64,
}

#[derive(Default)]
pub struct Sorting {
    /// The first is the one that is asked about.
    left: VecDeque<Batch>,
    /// The console that is picked among all.
    pub picked: usize,
    /// The person said which it is, and may want to say another.
    chosen: bool,
    /// Whether there is an emulator for it, once that is known.
    ready: Option<bool>,
    moving: Option<Moving>,
    moved: Vec<PathBuf>,
    /// What could not be moved, of all of them, each with why.
    troubles: Vec<(String, Trouble)>,
    task: Option<Task<()>>,
    asks: Option<Task<()>>,
}

fn large(size: u64) -> String {
    let mega = size as f64 / f64::from(1 << 20);
    match mega {
        m if m >= 1000. => format!("{:.1} GB", m / 1024.),
        m if m >= 1. => format!("{m:.0} MB"),
        _ => format!("{} KB", size.div_ceil(1024)),
    }
}

impl Board {
    /// Takes what the person gave: what is played here stays where it is, and the rest is asked about.
    /// `placed`: the settings have them among the folders already, and the person may take them out again there.
    pub(super) fn take_in(&mut self, given: Vec<PathBuf>, placed: bool, cx: &mut Context<Self>) {
        self.look_around();
        let setup = self.setup.clone();
        let sorted = cx.background_executor().spawn(async move {
            let sorted = sort(&setup, &given);
            (sorted, given)
        });
        cx.spawn(async move |board, cx| {
            let (sorted, given) = sorted.await;
            let _ = board.update(cx, |board, cx| {
                let places = board.folder.places();
                if !placed {
                    board.sorted(sorted, true, cx);
                } else if given.iter().all(|g| places.contains(g)) {
                    board.sorted(sorted, false, cx);
                } else {
                    // They were taken out meanwhile, and what is left is read.
                    board.look_for_games();
                }
            });
        })
        .detach();
    }

    fn sorted(&mut self, sorted: Sorted, new: bool, cx: &mut Context<Self>) {
        let Sorted {
            own,
            batches,
            there,
        } = sorted;
        let nothing = own.is_empty() && there.is_empty();
        if !own.is_empty() {
            if new {
                if self.folder.add_places(&own).is_err() {
                    return self.say(|| CANNOT.s(), cx);
                }
                // The settings may be open beside it.
                crate::tell(&self.folder, &self.remote, None);
            }
            if self.session.is_some() {
                self.say(
                    || {
                        tr!(
                            "正在读取。回到游戏库就能看到",
                            "Loading. You’ll see the new games when you go back to the library"
                        )
                    },
                    cx,
                );
            }
        }
        self.fresh.extend(own.into_iter().chain(there));
        self.look_for_games();
        // What the person picks for the first of them just now stays.
        let asks = !self.sorting.left.is_empty() && self.page == Page::Sort;
        self.sorting.left.extend(batches);
        if !self.sorting.left.is_empty() {
            if !asks {
                self.ask_console(cx);
            }
        } else if nothing {
            self.say(
                || tr!("里面没有认得出来的游戏", "No games were recognized"),
                cx,
            );
        }
        self.changed(cx);
    }

    /// Asks about the next of them, unless a game is played: then it waits for the end of that.
    pub(super) fn ask_console(&mut self, cx: &mut Context<Self>) {
        if self.session.is_some() || self.sorting.left.is_empty() || self.sorting.moving.is_some() {
            return;
        }
        // Somebody may be on the way here. It is asked after that.
        if self.linking.is_some() {
            return;
        }
        (self.page, self.menu) = (Page::Sort, false);
        (self.sorting.picked, self.sorting.chosen) = (0, false);
        self.look_for_emulator(cx);
        self.changed(cx);
    }

    fn look_for_emulator(&mut self, cx: &mut Context<Self>) {
        self.sorting.ready = None;
        let batch = self.sorting.left.front();
        let of =
            batch.and_then(|b| Some((b.consoles.get(b.guess?)?.clone(), &b.loads.first()?.main)));
        let Some((console, main)) = of else { return };
        let setup = self.setup.clone();
        let rom = console.folder.join(main.file_name().unwrap_or_default());
        let looks = cx
            .background_executor()
            .spawn(async move { esde::can_play(&setup, &console.system, &rom) });
        self.sorting.asks = Some(cx.spawn(async move |board, cx| {
            let ready = looks.await;
            let _ = board.update(cx, |board, cx| {
                board.sorting.ready = Some(ready);
                cx.notify();
            });
        }));
    }

    pub(super) fn choose_console(&mut self, which: Option<usize>, cx: &mut Context<Self>) {
        let Some(batch) = self.sorting.left.front_mut() else {
            return;
        };
        if self.sorting.moving.is_some() || which.is_some_and(|w| w >= batch.consoles.len()) {
            return;
        }
        if which.is_none() {
            self.sorting.picked = batch.guess.unwrap_or(0);
        }
        batch.guess = which;
        self.sorting.chosen = which.is_some();
        self.look_for_emulator(cx);
        cx.notify();
    }

    /// The person said yes.
    pub(super) fn move_there(&mut self, cx: &mut Context<Self>) {
        let Some(batch) = self.sorting.left.front() else {
            return;
        };
        let console = batch.guess.and_then(|g| batch.consoles.get(g));
        let Some(console) = console.filter(|_| self.sorting.moving.is_none()) else {
            return;
        };
        let (folder, loads) = (console.folder.clone(), batch.loads.clone());
        // The first game of whoever has no folder for them yet.
        if self.roms.is_none() {
            // The one it goes to: what is made now may be called otherwise, in another language.
            let games = folder.parent().map(Into::into);
            if let Err(words) = settings::make(&self.folder, games) {
                return self.say(move || words.s(), cx);
            }
            crate::tell(&self.folder, &self.remote, None);
            self.look_around();
        }
        let moving = Moving {
            way: Arc::default(),
            over: Arc::default(),
            all: loads.iter().map(|l| l.size).sum(),
        };
        let (way, over) = (moving.way.clone(), moving.over.clone());
        self.sorting.moving = Some(moving);
        let kept = self.folder.clone();
        let moves = cx.background_executor().spawn(async move {
            let mut moved = Vec::new();
            let mut troubles = Vec::new();
            for load in loads {
                if way.stop.load(Ordering::Relaxed) {
                    let stopped = std::io::Error::from(std::io::ErrorKind::Interrupted);
                    troubles.push((find::name(&load.main), stopped.into()));
                    break;
                }
                let name = find::name(&load.main);
                let files = load.way(&folder);
                let begun = kept.begin_move(&files).map_err(Trouble::from);
                let done = begun.and_then(|()| carry(&files, &way));
                if !matches!(done, Err(Trouble::Apart(_))) {
                    let _ = kept.end_move(&files);
                }
                match done {
                    Ok(all) => {
                        moved.push(load.to(&folder, &load.main));
                        if !all {
                            troubles.push((name, Trouble::Stays));
                        }
                    }
                    Err(e) => troubles.push((name, e)),
                }
            }
            over.store(true, Ordering::Release);
            (moved, troubles)
        });
        let ticks = cx.spawn(async move |board, cx| {
            while board.update(cx, |_, cx| cx.notify()).is_ok() {
                cx.background_executor().timer(TICK).await;
            }
        });
        self.sorting.task = Some(cx.spawn(async move |board, cx| {
            let (moved, troubles) = moves.await;
            drop(ticks);
            let _ = board.update(cx, |board, cx| {
                board.sorting.moving = None;
                board.sorting.moved.extend(moved);
                board.sorting.troubles.extend(troubles);
                board.next_batch(cx);
            });
        }));
        cx.notify();
    }

    /// The first of them is done with, or the person does not want it moved.
    pub(super) fn next_batch(&mut self, cx: &mut Context<Self>) {
        self.sorting.left.pop_front();
        if !self.sorting.left.is_empty() {
            return self.ask_console(cx);
        }
        let moved = std::mem::take(&mut self.sorting.moved);
        self.page = self.home(match self.text.is_empty() {
            true => Page::Wall,
            false => Page::Results,
        });
        self.find();
        if !moved.is_empty() {
            // What is new is said when it was read, and what went wrong after it.
            self.fresh.extend(moved);
            self.look_for_games();
        } else {
            self.say_trouble(cx);
        }
        self.changed(cx);
    }

    pub(super) fn say_trouble(&mut self, cx: &mut Context<Self>) {
        let troubles = std::mem::take(&mut self.sorting.troubles);
        // Whoever has to bring something back, or to delete something, is told of all of it.
        let (apart, others): (Vec<_>, Vec<_>) = troubles
            .into_iter()
            .partition(|t| matches!(t.1, Trouble::Apart(_) | Trouble::Left(_)));
        let long = if apart.is_empty() { LONG } else { LONGER };
        if apart.is_empty() && others.is_empty() {
            return;
        }
        let words = move || {
            let more = match others.len() {
                0 | 1 => String::new(),
                n => trf!(
                    zh: ("。另外还有 {} 个也没有移好", n - 1),
                    en: (". {} also couldn’t be moved", lang::count(n - 1, "other", "others"))
                ),
            };
            let shown = apart.iter().chain(others.first());
            let words: Vec<_> = shown
                .map(|(name, trouble)| trf!("「{name}」：{}", "“{name}”: {}", why(trouble)))
                .collect();
            words.join(tr!("。", ". ")) + &more
        };
        self.say_for(long, words, cx);
    }

    /// A game may be in two places since the last time: this was ended in between. It is said until the person has it together.
    pub(super) fn tell_apart(&self, cx: &mut Context<Self>) {
        let kept = self.folder.clone();
        let apart = cx.background_executor().spawn(async move { kept.apart() });
        cx.spawn(async move |board, cx| {
            let apart = apart.await;
            if !apart.is_empty() {
                let apart = Trouble::Apart(apart);
                let words = move || trf!("上次移动游戏时{}", "From the last move: {}", why(&apart));
                let _ = board.update(cx, |board, cx| board.say_for(LONGER, words, cx));
            }
        })
        .detach();
    }

    pub(super) fn stop_moving(&self) {
        if let Some(moving) = &self.sorting.moving {
            moving.way.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Before the end of the program: what is not whole yet goes.
    pub(super) fn end_moving(&self) {
        self.stop_moving();
        let began = Instant::now();
        let goes = |m: &Moving| !m.over.load(Ordering::Acquire) && began.elapsed() < LAST;
        while self.sorting.moving.as_ref().is_some_and(goes) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub(super) fn key_sort(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(batch) = self.sorting.left.front() else {
            return;
        };
        let (known, count) = (batch.guess.is_some(), batch.consoles.len());
        let step = match key {
            "escape" | "backspace" if self.sorting.moving.is_some() => return self.stop_moving(),
            "escape" | "backspace" if self.sorting.chosen => return self.choose_console(None, cx),
            "escape" | "backspace" => return self.next_batch(cx),
            "enter" if known => return self.move_there(cx),
            "enter" => return self.choose_console(Some(self.sorting.picked), cx),
            _ if known => return,
            "left" => -1,
            "right" => 1,
            "up" => -(ACROSS as isize),
            "down" => ACROSS as isize,
            _ => return,
        };
        let next = self.sorting.picked as isize + step;
        if (0..count as isize).contains(&next) {
            self.sorting.picked = next as usize;
        }
        cx.notify();
    }

    /// Which games it is about, and how large they are.
    fn about_batch(batch: &Batch) -> SharedString {
        let names = batch.loads.iter().take(3).map(|l| {
            let name = l.main.file_name().unwrap_or_default().to_string_lossy();
            trf!("「{name}」", "“{name}”")
        });
        let names: Vec<_> = names.collect();
        let names = names.join(tr!("", ", "));
        let more = match batch.loads.len() {
            n if n > 3 => trf!(zh: ("等 {n} 个游戏"), en: (", and {} more", n - 3)),
            _ => String::new(),
        };
        let size = batch.loads.iter().map(|l| l.size).sum();
        format!("{names}{more} · {}", large(size)).into()
    }

    pub(super) fn sort_page(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(batch) = self.sorting.left.front() else {
            return layer().into_any_element();
        };
        let about = div()
            .mt(px(8.))
            .max_w(px(760.))
            .truncate()
            .text_size(px(15.))
            .line_height(px(22.))
            .text_color(theme::dim())
            .child(Self::about_batch(batch));
        let page = layer()
            .bg(theme::ground())
            .rounded_b(px(round(self.size)))
            .flex()
            .flex_col()
            .items_center()
            .justify_center();
        let console = batch.guess.and_then(|g| batch.consoles.get(g)).cloned();
        let page = match (console, &self.sorting.moving) {
            (Some(console), Some(moving)) => {
                let done = moving.way.done.load(Ordering::Relaxed);
                let part = (done as f32 / moving.all.max(1) as f32).min(1.);
                let words = match done {
                    0 => tr!("马上就好", "Just a moment").into(),
                    _ => trf!(
                        "{:.0}%。移完之前先别关面板",
                        "{:.0}%. Keep the panel open until it’s done",
                        part * 100.
                    ),
                };
                let stop = other(
                    "stop",
                    parts::close,
                    Some(tr!("停止", "Stop").into()),
                    On::Library,
                )
                .on_click(cx.listener(|b, _, _, _| b.stop_moving()));
                page.child(badge())
                    .child(title(30.).mt(px(26.)).child(trf!(
                        "正在移到 {}…",
                        "Moving to {}…",
                        console.called
                    )))
                    .child(about)
                    .child(
                        div()
                            .mt(px(28.))
                            .w(px(420.))
                            .h(px(6.))
                            .rounded_full()
                            .bg(theme::well_on())
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(part))
                                    .rounded_full()
                                    .bg(theme::accent()),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(10.))
                            .text_size(px(13.5))
                            .text_color(theme::dim())
                            .child(words),
                    )
                    .child(div().mt(px(26.)).child(stop))
            }
            (Some(console), None) => {
                let missing = (self.sorting.ready == Some(false)).then(|| {
                    let called = console.called;
                    trf!(
                        "这台电脑上还没有 {called} 的模拟器。先放好，打开时会告诉你装哪个",
                        "There’s no {called} emulator on this PC yet. You can move it now, and find out which one to install when you open it"
                    )
                });
                page.child(badge())
                    .child(title(30.).mt(px(26.)).child(trf!(
                        "移到 {} 文件夹？",
                        "Move to the {} folder?",
                        console.called
                    )))
                    .child(about)
                    .child(self.place(&console.folder))
                    .children(missing.map(|words| {
                        div()
                            .mt(px(10.))
                            .text_size(px(13.5))
                            .text_color(theme::ink())
                            .child(words)
                    }))
                    .child(
                        div()
                            .mt(px(30.))
                            .flex()
                            .gap(px(10.))
                            .child(
                                main("move", parts::folder, tr!("移过去", "Move"), On::Library)
                                    .on_click(cx.listener(|b, _, _, cx| b.move_there(cx))),
                            )
                            .child(
                                other(
                                    "which",
                                    parts::grid,
                                    Some(tr!("选别的主机", "Choose Another Console").into()),
                                    On::Library,
                                )
                                .on_click(cx.listener(|b, _, _, cx| b.choose_console(None, cx))),
                            )
                            .child(not_now(cx)),
                    )
            }
            (None, _) => {
                let picked = self.sorting.picked;
                let all = batch.consoles.iter().enumerate().map(|(n, console)| {
                    let ring = vec![
                        BoxShadow::new(px(0.), px(0.), theme::accent()).spread_radius(px(4.5)),
                        BoxShadow::new(px(0.), px(0.), theme::ground()).spread_radius(px(2.)),
                    ];
                    div()
                        .id(("console", n))
                        .w(px(144.))
                        .h(px(50.))
                        .rounded(px(14.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .bg(theme::key())
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(n == picked, |d| d.shadow(ring))
                        .hover(|d| d.bg(theme::well_on()))
                        .active(|d| d.opacity(0.75))
                        .on_click(cx.listener(move |b, _, _, cx| b.choose_console(Some(n), cx)))
                        .child(console.called.s())
                });
                let all: Vec<_> = all.collect();
                page.child(
                    title(28.).child(tr!("这是哪台主机的游戏？", "Which console is this for?")),
                )
                .child(about)
                .child(
                    div()
                        .mt(px(26.))
                        .w(px(144. * ACROSS as f32 + 12. * (ACROSS - 1) as f32))
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap(px(12.))
                        .children(all),
                )
                .child(div().mt(px(26.)).child(not_now(cx)))
            }
        };
        page.into_any_element()
    }

    fn place(&self, folder: &Path) -> Div {
        div()
            .mt(px(14.))
            .max_w(px(760.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.))
            .text_size(px(13.5))
            .line_height(px(20.))
            .text_color(theme::dim())
            .child(tr!(
                "文件会移过去，不再留在原来的地方",
                "The files are moved there, not copied"
            ))
            .child(
                div()
                    .max_w(px(760.))
                    .truncate()
                    .child(folder.to_string_lossy().into_owned()),
            )
    }
}

fn not_now(cx: &mut Context<Board>) -> impl IntoElement {
    other(
        "not",
        parts::close,
        Some(tr!("先不要", "Not Now").into()),
        On::Library,
    )
    .on_click(cx.listener(|b, _, _, cx| b.next_batch(cx)))
}

fn badge() -> Div {
    div()
        .size(px(96.))
        .rounded(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::accent())
        .child(icon(parts::folder, 48., gpui::white()))
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Sorting {
        pub fn goes_wrong(&mut self) {
            let there = std::io::Error::from(std::io::ErrorKind::AlreadyExists);
            let apart = Trouble::Apart(vec!["X:\\one".into(), "X:\\two".into()]);
            self.troubles = vec![("A".into(), there.into()), ("B".into(), apart)];
        }

        pub fn waits(&self) -> usize {
            self.left.len()
        }

        /// Whether it asks for games to be moved to this console now.
        pub fn is_at(&self, called: &str) -> bool {
            let batch = self.left.front();
            let console = batch.and_then(|b| b.consoles.get(b.guess?));
            self.moving.is_none() && console.is_some_and(|c| c.called == called)
        }
    }

    impl Board {
        /// For a picture of it.
        pub fn pretends_to_move(&mut self) {
            let moving = Moving {
                way: Arc::default(),
                over: Arc::new(true.into()),
                all: 100,
            };
            moving.way.done.store(42, Ordering::Relaxed);
            self.sorting.moving = Some(moving);
        }

        pub fn stops_pretending(&mut self, cx: &mut Context<Self>) {
            self.sorting.moving = None;
            self.next_batch(cx);
        }
    }

    #[test]
    fn a_size_is_said_as_people_say_it() {
        let said = [1, 5 << 20, 1023 << 20, 3 << 29].map(large);
        assert_eq!(said, ["1 KB", "5 MB", "1.0 GB", "1.5 GB"]);
    }
}
