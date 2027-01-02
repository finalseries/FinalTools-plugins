//! What is over the stage: names and buttons, what was looked for, the last minute of a game, and the keys.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    canvas, div, fill, linear_color_stop, linear_gradient, point, px, rgba, size, AnyElement,
    Bounds, BoxShadow, ClickEvent, Context, Div, ExternalPaths, Font, FontFallbacks, FontWeight,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, SharedString, Stateful, Window,
};
use lang::{tr, trf, Lang};

use own_window::hosted::LARGE;

use super::consoles::back;
use super::parts::{self, float, icon, line, main, named, other, On};
use super::shell::Spot;
use super::stage::{layer, round};
use super::{lock, theme, Board, Page, LOUD};
use crate::hands::{key_name, pad_name, Button};
use crate::kept::{Case, Face};
use crate::play::{From, BACK};
use crate::wall::NEAR;
use crate::when;

/// How many covers of a search stand side by side, and how many are shown.
pub const ACROSS: usize = 5;
const MOST: usize = 60;

/// Where things were laid that are dragged on.
#[derive(Default)]
pub struct Laid {
    ruler: Bounds<Pixels>,
    volume: Bounds<Pixels>,
}

pub const DISPLAY: &str = "Segoe UI Variable Display";

fn font(family: &'static str) -> Font {
    Font {
        family: family.into(),
        features: Default::default(),
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            "Segoe UI".into(),
            "Microsoft YaHei UI".into(),
        ])),
        weight: FontWeight::NORMAL,
        style: Default::default(),
    }
}

pub fn title(size: f32) -> Div {
    div()
        .font_family(DISPLAY)
        .font_weight(FontWeight::BOLD)
        .text_size(px(size))
        .line_height(px((size * 1.25).round()))
}

/// One that ends in dots where there is no more room. What is cut off begins a little under its line: a g goes there.
fn one_line(size: f32) -> Div {
    title(size).truncate().pb(px(4.)).mb(px(-4.))
}

/// Measures where an element is, for the pointer.
fn measure(to: impl FnOnce(Bounds<Pixels>) + 'static) -> impl IntoElement {
    canvas(move |bounds, _, _| to(bounds), |_, (), _, _| {})
        .absolute()
        .size_full()
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        self.size = (size.width.into(), size.height.into());
        self.watch(cx);
        let moves = self.step(cx.reduce_motion());
        if moves || self.page == Page::Play || self.page == Page::Keys && self.asks.ask.is_none() {
            window.request_animation_frame();
        }
        let stage = self.stage(window, cx);
        let page = match self.page {
            Page::Wall if self.games.is_empty() => self.first(cx),
            Page::Wall => self.over_wall(cx),
            Page::Results => self.results(window, cx),
            Page::Play => self.over_play(),
            Page::Pause => self.pause(window, cx),
            Page::Keys => self.keys_page(cx),
            Page::Consoles => self.consoles(window, cx),
            Page::Sort => self.sort_page(cx),
            Page::Needs => self.needs_page(cx),
            Page::Link => self.link_page(cx),
            Page::Which => self.which_page(window, cx),
            Page::Friends => self.friends_page(window, cx),
        };
        // All that shows covers has asked for them.
        let more = self.faces.end(window);
        self.read_faces(cx);
        if more {
            window.request_animation_frame();
        }
        let said = self.said().map(|words| {
            layer()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(18.))
                .child(
                    div()
                        .max_w(px(760.))
                        .px(px(18.))
                        .py(px(9.))
                        .rounded(px(19.))
                        .bg(rgba(0x1c1c20f2))
                        .text_color(gpui::white())
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .shadow(float())
                        .child(words),
                )
        });
        let all = div()
            .relative()
            .size_full()
            .font(font("Segoe UI Variable Text"))
            .text_color(theme::ink())
            .child(stage)
            .child(page)
            .children(said)
            // The keyboard may be with another program, and this window cannot take it.
            .capture_any_mouse_down(cx.listener(|board, _: &MouseDownEvent, _, _| {
                if !board.test && crate::win::Place::of(lock(&board.reach).own).is_none() {
                    board.remote.front();
                }
            }))
            .on_drop(cx.listener(|board, paths: &ExternalPaths, _, cx| {
                board.add(paths.paths().to_vec(), cx);
            }));
        match &self.stand {
            Some(stand) => stand.comes(all).into_any_element(),
            None => all.into_any_element(),
        }
    }
}

impl Board {
    /// Without a game.
    fn first(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if !self.all {
            return layer()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(16.))
                .text_color(theme::dim())
                .child(tr!("正在读取游戏…", "Loading games…"))
                .into_any_element();
        }
        let dusk = (self.dusk.clone(), super::stage::night(&self.dusk));
        let picture = self.first_picture(dusk.0);
        let shade = linear_gradient(
            0.,
            linear_color_stop(dusk.1.opacity(0.98), 0.3),
            linear_color_stop(dusk.1.opacity(0.), 1.),
        );
        let there = self.roms.clone();
        let hint: SharedString = match &there {
            Some(roms) => {
                trf!(
                    "哪台主机的都行，会帮你放进对的文件夹：{}",
                    "Drop in games for any console. Each goes in the right folder: {}",
                    roms.display()
                )
                .into()
            }
            None => tr!(
                "GBA、GB、GBC 直接在这里玩，PSP、PS2 等用你电脑上的模拟器打开",
                "GBA, GB, and GBC games play right here. PSP, PS2, and others open in an emulator on this PC"
            ).into(),
        };
        layer()
            .child(picture)
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .w_full()
                    .h(px(340.))
                    .rounded_b(px(round(self.size)))
                    .bg(shade),
            )
            .child(
                layer()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_end()
                    .pb(px(22.))
                    .text_color(gpui::white())
                    .child(title(44.).child(tr!("把游戏拖进来", "Drag your games here")))
                    .child(
                        div()
                            .mt(px(6.))
                            .text_size(px(15.5))
                            .text_color(gpui::white().opacity(0.84))
                            .child(hint),
                    )
                    .child(
                        div()
                            .mt(px(22.))
                            .flex()
                            .gap(px(10.))
                            .child(
                                main(
                                    "files",
                                    parts::file,
                                    tr!("选择文件…", "Choose Files…"),
                                    On::Game,
                                )
                                .on_click(cx.listener(|b, _, _, cx| b.choose(false, cx))),
                            )
                            .child(
                                other(
                                    "folder",
                                    parts::grid,
                                    Some(tr!("选择文件夹…", "Choose Folder…").into()),
                                    On::Game,
                                )
                                .on_click(cx.listener(|b, _, _, cx| b.choose(true, cx))),
                            )
                            .child({
                                let words = match there {
                                    Some(_) => tr!("打开游戏文件夹", "Open Games Folder"),
                                    None => tr!("建一个文件夹", "Create Folder"),
                                };
                                other("place", parts::folder, Some(words.into()), On::Game)
                                    .on_click(cx.listener(move |b, _, _, cx| match &there {
                                        Some(place) => b.open_outside(&place.to_string_lossy(), cx),
                                        None => b.make_folder(cx),
                                    }))
                            }),
                    )
                    .child(
                        div()
                            .id("consoles")
                            .mt(px(16.))
                            .px(px(12.))
                            .py(px(4.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .gap(px(3.))
                            .cursor_pointer()
                            .text_size(px(14.5))
                            .hover(|d| d.bg(On::Game.well().0))
                            .active(|d| d.opacity(0.75))
                            .on_click(cx.listener(|b, _, _, cx| b.open_consoles(cx)))
                            .child(tr!(
                                "添加 PSP、PS2 等其他主机的游戏",
                                "Add games for PSP, PS2, and other consoles"
                            ))
                            .child(icon(parts::onward, 15., gpui::white())),
                    )
                    .child(
                        div()
                            .mt(px(16.))
                            .text_size(px(12.5))
                            .text_color(gpui::white().opacity(0.68))
                            .child(tr!(
                                "请用你自己的游戏文件。存档只留在这台电脑上。",
                                "Use your own game files. Saves stay on this PC."
                            )),
                    ),
            )
            .into_any_element()
    }

    /// The town at dusk, and how wide it is for its height. It is made ready once.
    pub(super) fn dusk_image(&mut self) -> (Arc<gpui::RenderImage>, f32) {
        let ratio = self.dusk.ratio();
        let image = self
            .dusk_ready
            .get_or_insert_with(|| super::faces::ready(&self.dusk, 6));
        (image.clone(), ratio)
    }

    /// The town at dusk over the whole panel.
    fn first_picture(&mut self, dusk: Arc<crate::picture::Picture>) -> AnyElement {
        let low = round(self.size);
        let (image, _) = self.dusk_image();
        canvas(
            |_, _, _| {},
            move |whole, (), window, _| {
                let high = whole.size.width / dusk.ratio();
                let top = whole.origin.y + whole.size.height - high;
                let place = Bounds::new(point(whole.origin.x, top), size(whole.size.width, high));
                let mut part = whole;
                part.size.height -= px(low);
                let mask = gpui::ContentMask { bounds: part };
                window.with_content_mask(Some(mask), |window| {
                    let _ = window.paint_image(place, place, Default::default(), image, 0, false);
                });
            },
        )
        .absolute()
        .size_full()
        .into_any_element()
    }

    /// When it was played last, and for how long.
    pub(super) fn about(&self, game: usize) -> SharedString {
        let kept = self.kept.games.get(&*self.games[game].id);
        let kept = kept.filter(|k| k.played > 0);
        if let Some(away) = &self.games[game].found.away {
            // How long it was played only its emulator knows.
            let last = kept.map(|k| when::inside(when::clock(k.played), when::clock(when::now())));
            let last = last.map_or(tr!("还没打开过", "Not opened yet").into(), |last| {
                trf!("上次打开 {last}", "Last opened {last}")
            });
            return format!("{} · {last}", self.called(&away.console)).into();
        }
        match kept {
            Some(kept) => {
                let (then, now) = (when::clock(kept.played), when::clock(when::now()));
                let (last, long) = (when::inside(then, now), when::long(kept.seconds));
                trf!("上次玩到 {last} · {long}", "Last played {last} · {long}").into()
            }
            None => tr!("还没玩过", "Not played yet").into(),
        }
    }

    fn over_wall(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(game) = self.game() else {
            return layer().into_any_element();
        };
        let begins = if self.games[game].is_away() {
            tr!("打开", "Open")
        } else if self.was_left(game) {
            tr!("继续", "Continue")
        } else {
            tr!("开始", "Play")
        };
        let spots = self.count_spots(game);
        let name = self.games[game].found.name.clone();
        let words = div()
            .absolute()
            .left(px(36.))
            .bottom(px(26.))
            // The buttons beside it are wider in English.
            .w(px(match lang::current() {
                Lang::Zh => 540.,
                Lang::En => 450.,
            }))
            .child(one_line(25.).child(name))
            .child(
                div()
                    .text_size(px(14.5))
                    .line_height(px(21.))
                    .text_color(theme::dim())
                    .child(self.about(game)),
            );
        let buttons = div()
            .absolute()
            .right(px(36.))
            .bottom(px(27.))
            .flex()
            .gap(px(10.))
            .child(
                other("more", parts::dots, None, On::Library).on_click(cx.listener(
                    |board, _, _, cx| {
                        board.menu = !board.menu;
                        board.changed(cx);
                    },
                )),
            )
            .child(
                other(
                    "consoles",
                    parts::pad,
                    Some(tr!("主机", "Consoles").into()),
                    On::Library,
                )
                .on_click(cx.listener(|board, _, _, cx| board.open_consoles(cx))),
            )
            .when(spots > 0, |d| {
                let words = saves(spots).into();
                d.child(
                    other("spots", parts::spots, Some(words), On::Library)
                        .on_click(cx.listener(|board, _, _, cx| board.open_spots(cx))),
                )
            })
            .child(
                main("play", parts::play, begins, On::Library)
                    .on_click(cx.listener(|board, _, _, cx| board.play(From::Left, cx))),
            );
        let far = self.wall.far();
        let part = (self.look.zoom / far).ln() / (NEAR / far).ln();
        let crown = div()
            .absolute()
            .right(px(9.))
            .top(px(self.size.1 / 2. - 80.))
            .w(px(5.))
            .h(px(80.))
            .rounded_full()
            .bg(theme::ink().opacity(0.2))
            .child(
                div()
                    .absolute()
                    .top(px(56. * (1. - part.clamp(0., 1.))))
                    .w(px(5.))
                    .h(px(24.))
                    .rounded_full()
                    .bg(theme::ink()),
            );
        layer()
            .child(words)
            .child(buttons)
            .when(self.crown, |d| d.child(crown))
            .when(self.menu, |d| d.child(self.menu(cx)))
            .into_any_element()
    }

    fn menu(&self, cx: &mut Context<Self>) -> AnyElement {
        type Does = fn(&mut Board, &mut Context<Board>);
        type Line = (&'static str, &'static str, &'static str, Does);
        let played = self.game().is_some_and(|g| self.was_left(g));
        let over: Option<Line> = Some((
            "over",
            parts::again,
            tr!("从头开始", "Start Over"),
            Board::start_over,
        ));
        let two: Option<Line> = Some((
            "two",
            parts::friends,
            tr!("和朋友联机…", "Play with a Friend…"),
            Board::open_link,
        ));
        let for_two = self.game().is_some_and(|g| self.is_for_two(g));
        let groups: [Vec<Line>; 4] = [
            over.filter(|_| played)
                .into_iter()
                .chain(two.filter(|_| for_two))
                .collect(),
            vec![
                (
                    "files",
                    parts::file,
                    tr!("添加游戏…", "Add Games…"),
                    |b, cx| b.choose(false, cx),
                ),
                (
                    "folder",
                    parts::folder,
                    tr!("添加文件夹…", "Add Folder…"),
                    |b, cx| b.choose(true, cx),
                ),
            ],
            vec![(
                "keys",
                parts::keys,
                tr!("按键…", "Controls…"),
                Board::open_keys,
            )],
            vec![(
                "away",
                parts::remove,
                tr!("从游戏库移除", "Remove from Library"),
                Board::remove,
            )],
        ];
        let mut lines = Vec::new();
        for group in groups.into_iter().filter(|g| !g.is_empty()) {
            if !lines.is_empty() {
                let between = div().mx(px(12.)).my(px(5.)).h(px(1.)).bg(theme::line());
                lines.push(between.into_any_element());
            }
            for (id, name, words, does) in group {
                let color = if id == "away" {
                    theme::red()
                } else {
                    theme::ink()
                };
                let line = line(id, name, words, color)
                    .on_click(cx.listener(move |board, _, _, cx| does(board, cx)));
                lines.push(line.into_any_element());
            }
        }
        div()
            .absolute()
            .right(px(36.))
            .bottom(px(80.))
            .w(px(208.))
            .p(px(6.))
            .rounded(px(14.))
            .bg(theme::menu())
            .shadow(float())
            .occlude()
            .children(lines)
            .into_any_element()
    }

    fn results(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let count = self.matches.len();
        if count == 0 {
            return layer()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .pb(px(24.))
                .child(icon(parts::look, 46., theme::dim()))
                .child(one_line(24.).mt(px(16.)).max_w(px(760.)).child(trf!(
                    "没有找到「{}」",
                    "No results for “{}”",
                    self.text
                )))
                .child(
                    div()
                        .mt(px(5.))
                        .text_size(px(15.))
                        .text_color(theme::dim())
                        .child(tr!(
                            "试试游戏名里的几个字，或主机名，比如 PSP",
                            "Try part of the game’s name, or a console such as PSP"
                        )),
                )
                .into_any_element();
        }
        const HIGH: f32 = 112.;
        let scale = window.scale_factor();
        let mut tiles = Vec::new();
        // The row of the one that is picked is always there.
        let first = (self.picked / ACROSS).saturating_sub(1) * ACROSS;
        for n in first..count.min(first + MOST.min(ACROSS * 4)) {
            let game = self.matches[n];
            let of = self.face(game, Face::Cover);
            let image = self.faces.get(&of, HIGH * scale, window);
            let wide = HIGH * self.games[game].ratio();
            let on = n == self.picked;
            let ring = vec![
                BoxShadow::new(px(0.), px(0.), theme::accent()).spread_radius(px(5.5)),
                BoxShadow::new(px(0.), px(0.), theme::ground()).spread_radius(px(2.5)),
            ];
            let picture = canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let round = gpui::Corners::all(px(10.));
                    match image {
                        Some(image) => {
                            let _ = window.paint_image(bounds, bounds, round, image, 0, false);
                        }
                        None => {
                            window.paint_quad(fill(bounds, theme::blank()).corner_radii(round));
                        }
                    }
                },
            );
            tiles.push(
                div()
                    .id(("tile", n))
                    .w(px(168.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .cursor_pointer()
                    .on_click(cx.listener(move |board, _: &ClickEvent, _, cx| {
                        board.picked = n;
                        board.play(From::Left, cx);
                    }))
                    .child(
                        div()
                            .w(px(wide))
                            .h(px(HIGH))
                            .rounded(px(10.))
                            .when(on, |d| d.shadow(ring))
                            .child(picture.size_full()),
                    )
                    .child(
                        div()
                            .mt(px(11.))
                            .w_full()
                            .text_center()
                            .truncate()
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .when(!on, |d| d.text_color(theme::dim()))
                            .child(self.games[game].found.name.clone()),
                    ),
            );
        }
        let head = match &self.only {
            Some(console) => layer()
                .child(
                    back("shelves")
                        .on_click(cx.listener(|b, _: &ClickEvent, _, cx| b.open_consoles(cx))),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(76.))
                        .top(px(25.))
                        .flex()
                        .items_baseline()
                        .gap(px(10.))
                        .child(title(26.).child(self.called(console).to_owned()))
                        .child(
                            div()
                                .text_size(px(15.))
                                .text_color(theme::dim())
                                .child(trf!(
                                    zh: ("{count} 个游戏"),
                                    en: ("{}", lang::count(count, "game", "games"))
                                )),
                        ),
                ),
            None => layer().child(title(26.).absolute().left(px(44.)).top(px(25.)).child(trf!(
                zh: ("{count} 个结果"),
                en: ("{}", lang::count(count, "result", "results"))
            ))),
        };
        // A row that is cut off fades out: there is more below.
        let ground = theme::ground();
        let fade = linear_gradient(
            0.,
            linear_color_stop(ground, 0.),
            linear_color_stop(ground.opacity(0.), 1.),
        );
        layer()
            .child(
                div()
                    .absolute()
                    .left(px(24.))
                    .top(px(84.))
                    .px(px(12.))
                    .w(px(932.))
                    .bottom_0()
                    .overflow_hidden()
                    .pt(px(8.))
                    .flex()
                    .flex_wrap()
                    .content_start()
                    .gap_x(px(16.))
                    .gap_y(px(22.))
                    .children(tiles),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .w_full()
                    .h(px(64.))
                    .rounded_b(px(round(self.size)))
                    .bg(fade),
            )
            .child(head)
            .into_any_element()
    }

    fn over_play(&self) -> AnyElement {
        let fast = self.session.as_ref().is_some_and(|s| s.fast);
        let fast = fast.then(|| {
            div()
                .absolute()
                .right(px(20.))
                .top(px(16.))
                .h(px(30.))
                .px(px(13.))
                .flex()
                .items_center()
                .rounded_full()
                .bg(rgba(0x0000008c))
                .text_color(gpui::white())
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr!("4 倍速", "4× speed"))
        });
        let waits = self.session.as_ref().and_then(|s| s.waits).map(|words| {
            layer().flex().items_center().justify_center().child(
                div()
                    .px(px(22.))
                    .py(px(12.))
                    .rounded_full()
                    .bg(rgba(0x000000b8))
                    .text_color(gpui::white())
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(words.s()),
            )
        });
        layer().children(fast).children(waits).into_any_element()
    }

    fn pause(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(session) = &self.session else {
            return layer().into_any_element();
        };
        let begun = session.play.is_some();
        // Nobody goes back or begins again without the other.
        let linked = session.linked;
        let ago = session.past.len().saturating_sub(1 + session.cut);
        let night = self
            .screen
            .picture
            .as_ref()
            .map_or(gpui::black(), |p| super::stage::night(p));
        let shade = linear_gradient(
            0.,
            // What is under the ruler and the buttons is not to be read through them.
            linear_color_stop(night, 0.5),
            linear_color_stop(night.opacity(0.), 1.),
        );
        let strong = self.grown;
        let scrubs = self.slides == Some(true);
        let words = match ago {
            _ if !begun => tr!("上次停下的地方", "Where you left off").into(),
            _ if linked => tr!("已暂停，对方也停着", "Paused for both of you").into(),
            0 => tr!("已暂停", "Paused").into(),
            n => trf!(
                zh: ("{n} 秒前"),
                en: ("{} ago", lang::count(n, "second", "seconds"))
            ),
        };
        let goes = if ago > 0 {
            tr!("从这里继续", "Continue Here")
        } else {
            tr!("继续", "Continue")
        };
        let middle = if self.cases {
            self.case_row(window, cx)
        } else if self.spots {
            self.spot_row(window, cx)
        } else {
            layer()
                .child(
                    title(30.)
                        .absolute()
                        .w_full()
                        .bottom(px(192.))
                        .text_center()
                        .child(words),
                )
                .when(begun && !linked, |d| d.child(self.ruler(cx)))
                .into_any_element()
        };
        let spots = self.game().map_or(0, |g| self.count_spots(g));
        let left = div()
            .absolute()
            .left(px(36.))
            .bottom(px(24.))
            .flex()
            .gap(px(6.))
            .when(begun, |d| {
                d.child(
                    named("save", parts::save, tr!("存下这里", "Save"))
                        .on_click(cx.listener(|b, _, _, cx| b.keep_spot(cx))),
                )
            })
            .child(
                named(
                    "spots",
                    parts::spots,
                    match spots {
                        0 => tr!("存档", "Saves").to_string(),
                        n => saves(n),
                    },
                )
                .on_click(cx.listener(|b, _, _, cx| {
                    (b.spots, b.cases) = (!b.spots, false);
                    b.changed(cx);
                })),
            )
            .child(
                named("over", parts::again, tr!("从头开始", "Start Over"))
                    .on_click(cx.listener(|b, _, _, cx| b.start_over(cx))),
            )
            .when(begun, |d| {
                d.child(
                    named("cover", parts::cover, tr!("设为封面", "Set Cover"))
                        .on_click(cx.listener(|b, _, _, cx| b.set_cover(cx))),
                )
            });
        let right = div()
            .absolute()
            .right(px(36.))
            .bottom(px(24.))
            .flex()
            .gap(px(6.))
            .child(self.volume(cx))
            .child(
                named("cases", parts::shell, tr!("外壳", "Shell"))
                    .on_click(cx.listener(|b, _, _, cx| b.open_cases(cx))),
            )
            .child(
                named("keys", parts::keys, tr!("按键", "Controls"))
                    .on_click(cx.listener(|b, _, _, cx| b.open_keys(cx))),
            )
            .child(
                match linked {
                    true => named("wall", parts::close, tr!("结束联机", "End Session")),
                    false => named("wall", parts::grid, tr!("游戏库", "Library")),
                }
                .on_click(cx.listener(|b, _, _, cx| b.leave(cx))),
            );
        let go = div()
            .absolute()
            .w_full()
            .bottom(px(44.))
            .flex()
            .justify_center()
            .child(
                main("go", parts::play, goes, On::Game)
                    .on_click(cx.listener(|b, _, _, cx| b.go_on(cx))),
            );
        layer()
            .opacity(strong)
            .text_color(gpui::white())
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .w_full()
                    .h(px(400.))
                    .rounded_b(px(round(self.size)))
                    .when(scrubs, |d| d.opacity(0.4))
                    .bg(shade),
            )
            .child(middle)
            .child(
                layer()
                    .when(scrubs, |d| d.opacity(0.))
                    .child(go)
                    .when(!linked, |d| d.child(left))
                    .child(right),
            )
            .on_mouse_move(cx.listener(Self::slide))
            .on_mouse_up(MouseButton::Left, cx.listener(|b, _, _, cx| b.slid(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|b, _, _, cx| b.slid(cx)))
            .into_any_element()
    }

    /// The last minute, a line for each second.
    fn ruler(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(session) = &self.session else {
            return div().into_any_element();
        };
        let (count, cut) = (session.past.len(), session.cut);
        let laid = self.laid.clone();
        let lines = canvas(
            move |bounds, _, _| laid.borrow_mut().ruler = bounds,
            move |bounds, (), window, _| {
                let x = |n: usize| f32::from(bounds.size.width) * n as f32 / BACK as f32;
                let mut bar = |n: usize, wide: f32, high: f32, color: gpui::Hsla| {
                    let at = point(
                        bounds.origin.x + px(x(n) - wide / 2.),
                        bounds.origin.y + px(53. - high),
                    );
                    let bounds = Bounds::new(at, size(px(wide), px(high)));
                    window.paint_quad(fill(bounds, color).corner_radii(px(wide / 2.)));
                };
                let white = gpui::white();
                let first = (BACK + 1).saturating_sub(count);
                for n in 0..=BACK {
                    let at = n as f32 - (first + cut) as f32;
                    let near = (-at * at / 14.).exp();
                    let ten = if (BACK - n).is_multiple_of(10) {
                        5.
                    } else {
                        0.
                    };
                    let strong = match n {
                        n if n < first => 0.12,
                        n if n > first + cut => 0.3,
                        _ => 0.66 + near * 0.34,
                    };
                    bar(n, 2.5, 10. + near * 24. + ten, white.opacity(strong));
                }
                bar(first + cut, 5., 47., white);
            },
        );
        div()
            .id("ruler")
            .absolute()
            .left(px(100.))
            .bottom(px(122.))
            .w(px(780.))
            .h(px(60.))
            .cursor(gpui::CursorStyle::ResizeLeftRight)
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|board, e: &MouseDownEvent, _, cx| {
                    board.slides = Some(true);
                    board.slide_to(e.position, cx);
                }),
            )
            .child(lines.size_full())
            .into_any_element()
    }

    fn slide(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.slides.is_none() {
            return;
        }
        if e.pressed_button == Some(MouseButton::Left) {
            self.slide_to(e.position, cx);
        } else {
            self.slid(cx);
        }
    }

    fn slide_to(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let part = |b: Bounds<Pixels>| {
            let wide = f32::from(b.size.width).max(1.);
            (f32::from(at.x - b.origin.x) / wide).clamp(0., 1.)
        };
        match self.slides {
            Some(true) => {
                let part = part(self.laid.borrow().ruler);
                let count = self.session.as_ref().map_or(0, |s| s.past.len());
                let first = (BACK + 1).saturating_sub(count);
                let line = (part * BACK as f32).round() as usize;
                self.cut(line.saturating_sub(first), cx);
            }
            Some(false) => {
                let part = part(self.laid.borrow().volume);
                self.loud((part * 100.).round() as u8, cx);
            }
            None => {}
        }
    }

    fn slid(&mut self, cx: &mut Context<Self>) {
        if self.slides.take() == Some(false) {
            self.write(cx);
        }
        cx.notify();
    }

    fn volume(&self, cx: &mut Context<Self>) -> AnyElement {
        let volume = self.kept.volume.unwrap_or(LOUD);
        let part = f32::from(volume.min(100)) / 100.;
        let laid = self.laid.clone();
        let name = if volume == 0 {
            parts::muted
        } else {
            parts::sound
        };
        const WIDE: f32 = 84.;
        div()
            .h(px(46.))
            .mr(px(8.))
            .flex()
            .items_center()
            .gap(px(11.))
            .child(icon(name, 21., gpui::white()))
            .child(
                div()
                    .id("volume")
                    .relative()
                    .w(px(WIDE))
                    .h(px(46.))
                    .cursor_pointer()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|board, e: &MouseDownEvent, _, cx| {
                            board.slides = Some(false);
                            board.slide_to(e.position, cx);
                        }),
                    )
                    .child(measure(move |b| laid.borrow_mut().volume = b))
                    .child(groove().w_full().bg(rgba(0xffffff47)))
                    .child(groove().w(px(WIDE * part)).bg(gpui::white()))
                    .child(
                        div()
                            .absolute()
                            .top(px(14.))
                            .left(px(WIDE * part - 9.5))
                            .size(px(19.))
                            .rounded_full()
                            .bg(gpui::white())
                            .shadow(vec![BoxShadow::new(
                                px(0.),
                                px(1.),
                                rgba(0x00000066).into(),
                            )
                            .blur_radius(px(6.))]),
                    ),
            )
            .into_any_element()
    }

    /// What may be around the game, each as it would be.
    fn case_row(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(game) = self.game() else {
            return layer().into_any_element();
        };
        const HIGH: f32 = 92.;
        let small = (HIGH * self.size.0 / self.size.1, HIGH);
        let ratio = self.games[game].ratio();
        let of = self.face(game, Face::Cover);
        let picture = self.faces.get(&of, HIGH * window.scale_factor(), window);
        let all = Case::ALL.map(|case| {
            let around = self.around(case, small, ratio);
            let spot = around.as_ref().map_or(Spot::full(small), |a| a.spot(small));
            let corners = gpui::Corners::all(px(10.));
            let bounds = spot.bounds(ratio);
            let around = around.map(|a| a.paint(bounds, 0, true, corners));
            let image = picture.clone();
            let game = canvas(
                |_, _, _| {},
                move |whole, (), window, _| {
                    let mut bounds = bounds;
                    bounds.origin += whole.origin;
                    if let Some(image) = image {
                        let none = gpui::Corners::default();
                        let _ = window.paint_image(bounds, bounds, none, image, 0, false);
                    }
                },
            );
            let is = case == self.kept.case();
            let ring = |strong| {
                let color = gpui::white().opacity(strong);
                vec![BoxShadow::new(px(0.), px(0.), color).spread_radius(px(2.5))]
            };
            div()
                .id(("case", case as usize))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .occlude()
                .on_click(cx.listener(move |b, _, _, cx| b.set_case(case, cx)))
                .child(
                    div()
                        .relative()
                        .w(px(small.0))
                        .h(px(small.1))
                        .rounded(px(10.))
                        .overflow_hidden()
                        .bg(rgba(0x000000ff))
                        .shadow(ring(if is { 1. } else { 0.16 }))
                        .when(!is, |d| d.hover(|d| d.shadow(ring(0.5))))
                        .children(around)
                        .child(layer().child(game.size_full())),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(gpui::white().opacity(if is { 1. } else { 0.7 }))
                        .child(case.name()),
                )
        });
        layer()
            .child(
                div()
                    .absolute()
                    .w_full()
                    .bottom(px(140.))
                    .flex()
                    .justify_center()
                    .gap(px(22.))
                    .children(all),
            )
            .child(Self::small_print(tr!(
                "「真机样子」的图由 mezzb 绘制，来自 libretro，CC BY 4.0",
                "“Photo” artwork by mezzb, from libretro, CC BY 4.0"
            )))
            .into_any_element()
    }

    /// Under what is chosen from while the game stands.
    fn small_print(words: &'static str) -> Div {
        div()
            .absolute()
            .w_full()
            .bottom(px(111.))
            .text_center()
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(gpui::white().opacity(0.45))
            .child(words)
    }

    /// The moments that were kept, the newest first.
    fn spot_row(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let row = layer()
            .flex()
            .items_end()
            .justify_center()
            .gap(px(16.))
            .pb(px(140.));
        let about = Self::small_print(tr!(
            "这里的存档只能在这里用。想换 RetroArch 等模拟器接着玩，先在游戏里存一次",
            "These saves only work here. To continue in RetroArch or another emulator, save in the game first"
        ));
        let Some(game) = self.game() else {
            return row.into_any_element();
        };
        let id = self.games[game].id.clone();
        let spots = self.kept.games.get(&*id).map(|k| k.spots.clone());
        let spots = spots.unwrap_or_default();
        if spots.is_empty() {
            let words = tr!(
                "还没有存档。点「存下这里」就有了",
                "No saves yet. Click Save to keep this moment"
            );
            return row
                .pb(px(150.))
                .text_size(px(16.))
                .child(words)
                .child(about)
                .into_any_element();
        }
        let scale = window.scale_factor();
        let now = when::clock(when::now());
        // As many as there is room for.
        let high = if spots.len() > 6 { 58. } else { 92. };
        let gap = if spots.len() > 6 { 9. } else { 16. };
        let mut tiles = Vec::new();
        for spot in spots.iter().rev() {
            let number = spot.number;
            let of = (id.clone(), Face::Spot(number));
            let image = self.faces.get(&of, high * scale, window);
            let picture = canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let round = gpui::Corners::all(px(9.));
                    match image {
                        Some(image) => {
                            let _ = window.paint_image(bounds, bounds, round, image, 0, false);
                        }
                        None => {
                            let ground = rgba(0xffffff22);
                            window.paint_quad(fill(bounds, ground).corner_radii(round));
                        }
                    }
                },
            );
            let group = SharedString::from(format!("spot{number}"));
            let away = div()
                .id(("away", number))
                .absolute()
                .top(px(-7.))
                .right(px(-7.))
                .size(px(22.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x2a2a30ff))
                .cursor_pointer()
                .invisible()
                .group_hover(group.clone(), |d| d.visible())
                .on_click(cx.listener(move |board, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    board.forget_spot(number, cx);
                }))
                .child(icon(parts::close, 13., gpui::white()));
            let ring = BoxShadow::new(px(0.), px(0.), gpui::white()).spread_radius(px(2.5));
            let name = when::say(when::clock(spot.at), now);
            tiles.push(
                div()
                    .id(("spot", number))
                    .group(group)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(7.))
                    .cursor_pointer()
                    .occlude()
                    .on_click(cx.listener(move |board, _: &ClickEvent, _, cx| {
                        if let Some(game) = board.game() {
                            board.begin(game, From::Spot(number), cx);
                        }
                    }))
                    .child(
                        div()
                            .relative()
                            .h(px(high))
                            .w(px(high * self.games[game].ratio()))
                            .rounded(px(9.))
                            .hover(move |d| d.shadow(vec![ring.clone()]))
                            .child(picture.size_full())
                            .child(away),
                    )
                    .child(
                        div()
                            .text_size(px(if high > 60. { 12.5 } else { 10.5 }))
                            .line_height(px(18.))
                            // In English it is longer than the small pictures are wide.
                            .when(high < 60. && lang::current() == Lang::En, |d| {
                                d.w(px(high * self.games[game].ratio()))
                                    .h(px(36.))
                                    .text_center()
                            })
                            .child(name),
                    ),
            );
        }
        let row = row.gap(px(gap)).children(tiles);
        row.child(about).into_any_element()
    }

    fn keys_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let keys = self.keys();
        let ask = self.asks.ask;
        let held = |button: Button| match (self.asks.pad, self.test) {
            (_, true) => false,
            (true, _) => self.pads.1 & keys.of(button) != 0,
            (false, _) => crate::win::is_down(keys.of(button) as u16),
        };
        let mut all = Vec::new();
        // A little closer together where there is less room.
        let up = ((self.size.1 - LARGE.1) * 0.55).clamp(-40., 0.);
        all.push(cross(up));
        for (button, (left, top, wide, high)) in PLACES {
            let top = top + up;
            let asked = ask == Some(button);
            let on = asked || ask.is_none() && held(button);
            let name: SharedString = match (asked, self.asks.pad) {
                (true, _) => "…".into(),
                (_, true) => pad_name(keys.of(button)).into(),
                (_, false) => key_name(keys.of(button)).into(),
            };
            let arrow = matches!(
                button,
                Button::Up | Button::Down | Button::Left | Button::Right
            );
            let small = name.chars().count() > 1;
            all.push(
                div()
                    .id(("key", button as usize))
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(wide))
                    .h(px(high))
                    .rounded(px(if arrow { 18. } else { high / 2. }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .font_family(DISPLAY)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(if small { 15.5 } else { 22. }))
                    .when(!arrow, |d| {
                        d.bg(theme::key()).shadow(vec![
                            BoxShadow::new(px(0.), px(6.), theme::shade()).blur_radius(px(16.)),
                            BoxShadow::new(px(0.), px(0.), theme::line()).spread_radius(px(0.5)),
                        ])
                    })
                    .map(|d| match on {
                        true => d.bg(theme::accent()).text_color(gpui::white()),
                        false => d.hover(|d| d.text_color(theme::accent())),
                    })
                    .on_click(cx.listener(move |board, _: &ClickEvent, _, cx| {
                        board.asks.ask = (board.asks.ask != Some(button)).then_some(button);
                        board.asks.free = false;
                        cx.notify();
                    }))
                    .child(name)
                    .into_any_element(),
            );
            if !arrow {
                all.push(
                    div()
                        .absolute()
                        .left(px(left + wide / 2. - 60.))
                        .top(px(top + high + 9.))
                        .w(px(120.))
                        .text_center()
                        .text_size(px(12.5))
                        .text_color(theme::dim())
                        .child(button.name())
                        .into_any_element(),
                );
            }
        }
        let (head, words): (SharedString, SharedString) = match ask {
            None => (
                tr!("按键", "Controls").into(),
                tr!("点哪个，就换哪个", "Click a button to change it").into(),
            ),
            Some(button) => (
                if self.asks.pad {
                    tr!("按一下手柄上的键", "Press a button on the controller")
                } else {
                    tr!("按一下新的键", "Press the new key")
                }
                .into(),
                trf!(
                    zh: ("给「{}」换一个，Esc 不换", button.name()),
                    en: (
                        "Choose a new {} for {}. Press Esc to cancel",
                        if self.asks.pad { "button" } else { "key" },
                        button.name()
                    )
                )
                .into(),
            ),
        };
        let choice = |id: &'static str, words: &'static str, pad: bool| {
            let on = self.asks.pad == pad;
            div()
                .id(id)
                .w(px(92.))
                .h(px(34.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(14.))
                .when(on, |d| {
                    d.bg(theme::key())
                        .font_weight(FontWeight::SEMIBOLD)
                        .shadow(vec![
                            BoxShadow::new(px(0.), px(1.), theme::shade()).blur_radius(px(4.))
                        ])
                })
                .child(words)
                .on_click(cx.listener(move |board, _: &ClickEvent, _, cx| {
                    (board.asks.pad, board.asks.ask) = (pad, None);
                    cx.notify();
                }))
        };
        layer()
            .bg(theme::ground())
            .rounded_b(px(round(self.size)))
            .child(
                div()
                    .absolute()
                    .top(px(34. + up))
                    .w_full()
                    .text_center()
                    .child(title(30.).child(head))
                    .child(
                        div()
                            .mt(px(3.))
                            .text_size(px(14.5))
                            .text_color(theme::dim())
                            .child(words),
                    ),
            )
            .children(all)
            .child(
                div()
                    .absolute()
                    .bottom(px(28.))
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .flex()
                            .p(px(3.))
                            .rounded_full()
                            .bg(theme::well())
                            .child(choice("keyboard", tr!("键盘", "Keyboard"), false))
                            .child(choice("pad", tr!("手柄", "Controller"), true)),
                    ),
            )
            .child(
                link("reset", tr!("恢复默认", "Restore Defaults"))
                    .left(px(44.))
                    .on_click(cx.listener(|b, _, _, cx| b.reset_keys(cx))),
            )
            .child(
                link("done", tr!("完成", "Done"))
                    .right(px(44.))
                    .text_color(theme::accent())
                    .font_weight(FontWeight::SEMIBOLD)
                    .on_click(cx.listener(|b, _, _, cx| b.close_keys(cx))),
            )
            .into_any_element()
    }
}

/// Where the buttons are on the keys page.
const PLACES: [(Button, (f32, f32, f32, f32)); 11] = [
    (Button::L, (126., 122., 150., 46.)),
    (Button::R, (704., 122., 150., 46.)),
    (Button::Up, (168., 212., 66., 66.)),
    (Button::Down, (168., 344., 66., 66.)),
    (Button::Left, (102., 278., 66., 66.)),
    (Button::Right, (234., 278., 66., 66.)),
    (Button::B, (672., 302., 94., 94.)),
    (Button::A, (780., 226., 94., 94.)),
    (Button::Select, (306., 414., 120., 46.)),
    (Button::Start, (436., 414., 108., 46.)),
    (Button::Fast, (554., 414., 108., 46.)),
];

/// The cross that the four directions are on.
fn cross(up: f32) -> AnyElement {
    let bar = |left: f32, top: f32, wide: f32, high: f32| {
        div()
            .absolute()
            .left(px(left))
            .top(px(top + up))
            .w(px(wide))
            .h(px(high))
            .rounded(px(18.))
            .bg(theme::key())
    };
    let shadow = || {
        vec![
            BoxShadow::new(px(0.), px(6.), theme::shade()).blur_radius(px(16.)),
            BoxShadow::new(px(0.), px(0.), theme::line()).spread_radius(px(0.5)),
        ]
    };
    layer()
        .child(bar(168., 212., 66., 198.).shadow(shadow()))
        .child(bar(102., 278., 198., 66.).shadow(shadow()))
        // The shadow of the second is not on the first.
        .child(bar(168.5, 260., 65., 100.).rounded(px(0.)))
        .into_any_element()
}

fn saves(n: usize) -> String {
    trf!(zh: ("存档 {n}"), en: ("{}", lang::count(n, "Save", "Saves")))
}

fn groove() -> Div {
    div()
        .absolute()
        .left_0()
        .top(px(21.))
        .h(px(5.))
        .rounded_full()
}

fn link(id: &'static str, words: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .bottom(px(37.))
        .cursor_pointer()
        .text_size(px(14.))
        .text_color(theme::dim())
        .hover(|d| d.text_color(theme::ink()))
        .child(words)
}
