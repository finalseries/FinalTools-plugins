//! How the window looks: on the left the places to look at, on the right what is there, as tiles to press. What is typed is
//! looked for in the whole house. It has no ground and no frame: FinalTools' own shows through.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ft_plugin_guest::Remote;
use gpui::prelude::*;
use gpui::{
    canvas, div, img, px, uniform_list, AnyElement, Context, DispatchPhase, Div, FontWeight, Image,
    ImageFormat, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, SharedString, Stateful,
    WeakEntity, Window,
};
use lang::{tr, trf, Lang};

use super::board::{places, At, Board, Lay};
use super::over::{circle, has_more, Over};
use super::parts::{button, chip, faint, key, lit, round, MORE, NEXT};
use super::theme;
use crate::home::{self, Entity, Home, Kind};
use crate::icons;
use crate::link::{Link, Status, View};

const LOGO: &[u8] = include_bytes!("../../icon.png");

/// The places on the left, what is free around the rest, and what is between two tiles.
pub const SIDE: f32 = 196.;
const PAD: f32 = 20.;
const GAP: f32 = 10.;
/// The least a tile is wide: one that is used, and one that is only read.
const USED: f32 = 210.;
const READ: f32 = 150.;
/// “Living Room · Temperature” is longer than it is in Chinese.
const READ_EN: f32 = 200.;
const ROW: f32 = 52.;

/// From one page to the next, from off to on, and how far a page comes from.
const MOVES: Duration = Duration::from_millis(200);
const WAY: f32 = 8.;
/// What takes no longer than this is not told to be on its way.
const SOON: Duration = Duration::from_millis(400);

/// What is on the whole window.
#[derive(Clone, PartialEq)]
enum Page {
    SignIn(bool),
    Coming,
    At(At),
    Found,
}

/// What is on its way from how it was to how it is.
pub struct Moves {
    /// The person has Windows' animations on.
    on: bool,
    any: bool,
    page: Option<Page>,
    /// The page came then, from below or from above.
    came: Option<Instant>,
    from: f32,
    over: Option<(Over, Instant)>,
    /// What lay over the rest until then.
    gone: Option<(Over, Instant)>,
    /// What is on, and since when, where that was seen.
    flips: HashMap<String, (bool, Option<Instant>)>,
    /// It began to connect.
    began: Instant,
}

impl Moves {
    pub fn new(on: bool) -> Moves {
        Moves {
            on,
            any: false,
            page: None,
            came: None,
            from: 0.,
            over: None,
            gone: None,
            flips: HashMap::new(),
            began: Instant::now(),
        }
    }

    /// How much of the way is done: fast at first, and softly there.
    fn part(&mut self, since: Option<Instant>) -> f32 {
        let past = since.filter(|_| self.on).map(|s| s.elapsed());
        match past.filter(|p| *p < MOVES) {
            Some(past) => {
                self.any = true;
                let left = 1. - past.as_secs_f32() / MOVES.as_secs_f32();
                1. - left.powi(3)
            }
            None => 1.,
        }
    }

    /// The page that is seen now. How much of it is there, and how far it is from its place.
    fn turn(&mut self, page: Page, home: Option<&Home>) -> (f32, f32) {
        if self.page.as_ref() != Some(&page) {
            let at = |page: &Page| match page {
                Page::At(at) => places(home?).iter().position(|p| p == at),
                _ => None,
            };
            let old = self.page.take();
            self.from = match (old.as_ref().and_then(at), at(&page)) {
                (Some(old), Some(new)) if new < old => -WAY,
                // Back from what was found.
                (None, Some(_)) if old == Some(Page::Found) => -WAY,
                _ => WAY,
            };
            // The first one comes with the whole window.
            self.came = old.is_some().then(Instant::now);
            self.page = Some(page);
            self.flips.clear();
        }
        let part = self.part(self.came);
        (part, self.from * (1. - part))
    }

    /// What lies over the rest now. How much of the rest is still to be seen.
    fn cover(&mut self, over: Option<Over>) -> f32 {
        let same = match (&self.over, &over) {
            (Some((old, _)), Some(new)) => old.is(new),
            (None, None) => true,
            _ => false,
        };
        if !same {
            let now = Instant::now();
            self.gone = self.over.take().map(|(old, _)| (old, now));
            self.over = over.map(|new| (new, now));
        }
        let since = |over: &Option<(Over, Instant)>| over.as_ref().map(|(_, at)| *at);
        let (over, gone) = (since(&self.over), since(&self.gone));
        let (comes, goes) = (self.part(over), self.part(gone));
        if goes >= 1. {
            self.gone = None;
        }
        let dims = |over: &Option<(Over, Instant)>| match over {
            Some((Over::Menu, _)) | None => 1.,
            Some(_) => 0.28,
        };
        let (from, to) = (dims(&self.gone), dims(&self.over));
        from + (to - from) * if self.over.is_some() { comes } else { goes }
    }
}

impl Board {
    /// How much of the way from off to on, or back, something has gone since it was seen to change.
    pub fn flip(&mut self, id: &str, on: bool) -> f32 {
        let new = || (on, None);
        let own = self.moves.flips.entry(id.into()).or_insert_with(new);
        if own.0 != on {
            *own = (on, Some(Instant::now()));
        }
        let since = own.1;
        self.moves.part(since)
    }

    pub fn picture(&mut self, name: &'static str, size: f32) -> gpui::Img {
        let new = || {
            let png = icons::named(name).1.png;
            Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec()))
        };
        let picture = self.pictures.entry(name).or_insert_with(new);
        img(picture.clone()).flex_none().size(px(size))
    }

    pub fn logo(&mut self, size: f32) -> gpui::Img {
        let new = || Arc::new(Image::from_bytes(ImageFormat::Png, LOGO.to_vec()));
        let picture = self.pictures.entry("").or_insert_with(new);
        img(picture.clone()).flex_none().size(px(size))
    }

    fn side(
        &mut self,
        view: &View,
        overview: &home::Overview<'_>,
        now: &At,
        cx: &mut Context<Self>,
    ) -> Div {
        let home = &view.home;
        let searching = !self.words.is_empty();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (at, place) in places(home).into_iter().enumerate() {
            let head = match (&place, at) {
                (_, 1) if !home.areas.is_empty() => Some(tr!("区域", "Areas")),
                (At::Started, _) => Some(tr!("全部", "All")),
                _ => None,
            };
            if let Some(head) = head {
                let head = faint(head).text_size(px(11.)).flex_none();
                rows.push(head.px(px(10.)).pt(px(12.)).pb(px(3.)).into_any_element());
            }
            let (name, more) = self.sums_up(home, overview, &place, true);
            let on = place == *now && !searching;
            // With the keys at the tiles the place is only where they are.
            let ring = on && self.picked.is_none() && self.one.is_none();
            let row = div()
                .id(("place", at))
                .debug_selector(|| format!("place-{at}"))
                .flex_none()
                .h(px(32.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(9.))
                .cursor_pointer()
                .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
                .when(ring, |d| d.bg(theme::chosen()))
                .when(on && !ring, |d| d.bg(theme::fill()))
                .when(!on, |d| d.hover(|d| d.bg(theme::fill())))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(
                    faint(more)
                        .flex_none()
                        .text_size(px(11.))
                        .font_weight(FontWeight::NORMAL),
                )
                .on_click(cx.listener(move |board, _, _, cx| {
                    // What is typed stays in FinalTools' box, which nobody but the person can clear.
                    board.words.clear();
                    board.go(place.clone(), cx);
                }));
            rows.push(row.into_any_element());
        }
        let (state, color) = match view.status {
            Status::Ready => (tr!("已连接", "Connected"), theme::good()),
            Status::Connecting => (tr!("正在连接…", "Connecting…"), theme::faint()),
            Status::Not(_) => (tr!("没有连上", "Not connected"), theme::danger()),
        };
        div()
            .flex_none()
            .w(px(SIDE))
            .h_full()
            .pt(px(8.))
            .flex()
            .flex_col()
            .child(
                div()
                    .id("places")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(
                div()
                    .flex_none()
                    .h(px(44.))
                    .pl(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(div().size(px(7.)).rounded_full().bg(color))
                    .child(faint(state).flex_1())
                    .child(
                        round("menu", MORE, 28.).on_click(cx.listener(|board, _, _, cx| {
                            board.menu = !board.menu;
                            cx.notify();
                        })),
                    ),
            )
    }

    /// The name of a place, and how it is there at a glance.
    pub fn sums_up(
        &self,
        home: &Home,
        overview: &home::Overview<'_>,
        at: &At,
        brief: bool,
    ) -> (SharedString, String) {
        let count = |many: usize| match many {
            0 => String::new(),
            many => many.to_string(),
        };
        match at {
            At::Area(id) => {
                let Some(area) = home.area(id) else {
                    return Default::default();
                };
                let (warm, lights) = overview.glance(home, area);
                let lights = (lights > 0).then(|| match brief {
                    // Beside the name of the area there is little room.
                    true => trf!("{lights} 灯亮", "{lights} on"),
                    false => crate::panel::lit(lights),
                });
                let more: Vec<String> = warm.into_iter().chain(lights).collect();
                (area.name.clone().into(), more.join(" · "))
            }
            At::All => {
                let many = if self.aside {
                    home.count()
                } else {
                    overview.visible
                };
                (tr!("所有实体", "All Entities").into(), count(many))
            }
            At::Favorites => {
                let own = self.chosen.favorites.iter();
                let many = own.filter(|id| home.get(id).is_some()).count();
                (tr!("收藏", "Favorites").into(), count(many))
            }
            At::Nowhere => (tr!("没有区域", "No Area").into(), count(overview.nowhere)),
            At::Started => (
                tr!("场景和脚本", "Scenes and Scripts").into(),
                count(overview.started),
            ),
            At::Sensors => (tr!("传感器", "Sensors").into(), count(overview.sensors)),
        }
    }

    fn head(
        &self,
        view: &View,
        overview: &home::Overview<'_>,
        now: &At,
        found: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let (title, about): (SharedString, String) = match self.words.as_str() {
            "" => match (now, self.sums_up(&view.home, overview, now, false)) {
                (At::Area(_), sums) => sums,
                (_, (title, many)) if many.is_empty() => (title, many),
                (_, (title, many)) => {
                    let things = if many == "1" { "item" } else { "items" };
                    (title, trf!(zh: ("{many} 个"), en: ("{many} {things}")))
                }
            },
            words if found == 0 => (trf!("「{words}」", "“{words}”").into(), String::new()),
            words => (
                trf!("「{words}」", "“{words}”").into(),
                trf!("找到 {found} 个", "{found} found"),
            ),
        };
        let is_lit = match now {
            At::Area(id) if self.words.is_empty() => overview.lights(id) > 0,
            _ => false,
        };
        div()
            .flex_none()
            .h(px(30.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(20.))
                    .line_height(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                faint(about)
                    .flex_1()
                    .pt(px(5.))
                    .whitespace_nowrap()
                    .text_color(theme::soft()),
            )
            .when(is_lit, |d| {
                let off = button("dark", tr!("关掉这里的灯", "Turn Off Lights"));
                d.child(off.on_click(cx.listener(|board, _, _, cx| board.darken(cx))))
            })
            .when(!self.words.is_empty() && found > 0, |d| {
                let assist =
                    button("assist", tr!("让 Assist 执行", "Ask Assist")).child(key("Ctrl+J"));
                d.child(assist.on_click(cx.listener(|board, _, _, cx| board.assist(cx))))
            })
    }

    /// Only this kind, and what is aside, too.
    fn kinds(&self, view: &View, cx: &mut Context<Self>) -> Div {
        let mut kinds: Vec<(Option<Kind>, usize)> = Vec::new();
        let mut all = 0;
        for kind in Kind::ALL {
            let of = view.home.all().filter(|e| self.aside || !e.aside);
            let many = of.filter(|e| e.kind() == kind).count();
            all += many;
            if many > 0 {
                kinds.push((Some(kind), many));
            }
        }
        kinds.insert(0, (None, all));
        let chips = kinds.into_iter().enumerate().map(|(at, (kind, many))| {
            let name = kind.map_or(tr!("全部", "All"), Kind::names);
            chip(("kind", at), format!("{name} {many}"), kind == self.kind).on_click(cx.listener(
                move |board, _, _, cx| {
                    (board.kind, board.picked) = (kind, None);
                    board.to_top();
                    cx.notify();
                },
            ))
        });
        let chips = chips.collect::<Vec<_>>();
        let aside = chip(
            "aside",
            tr!("含隐藏和诊断", "Hidden and diagnostic"),
            self.aside,
        )
        .debug_selector(|| "aside".into())
        .on_click(cx.listener(|board, _, _, cx| {
            (board.aside, board.picked) = (!board.aside, None);
            board.to_top();
            cx.notify();
        }));
        div()
            .flex_none()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(chips)
            .child(aside)
    }

    /// One under the other, of which only what is to be seen is drawn.
    fn list(&mut self, lay: &Lay, cx: &mut Context<Self>) -> AnyElement {
        self.rows = lay.used.iter().flatten().cloned().collect();
        let rows = cx.processor(
            |board: &mut Board, range: std::ops::Range<usize>, window: &mut Window, cx| {
                let Some(link) = board.link.clone() else {
                    return Vec::new();
                };
                let view = link.view();
                let begins = range.start;
                // The rows are drawn after it was seen whether anything moves.
                let known = std::mem::take(&mut board.moves.any);
                let ids: Vec<String> = board.rows.get(range).unwrap_or_default().to_vec();
                let rows = ids.iter().enumerate().map(|(at, id)| {
                    let row = view.home.get(id);
                    let row = row.map(|e| board.row(&view, e, begins + at == 0, cx));
                    div().h(px(ROW)).w_full().children(row).into_any_element()
                });
                let rows = rows.collect();
                if board.moves.any && !known {
                    window.request_animation_frame();
                }
                board.moves.any |= known;
                rows
            },
        );
        uniform_list("table", self.rows.len(), rows)
            .flex_1()
            .min_h_0()
            .track_scroll(&self.table)
            .into_any_element()
    }

    fn row(
        &mut self,
        view: &View,
        entity: &Entity,
        first: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = entity.id.clone();
        let searches = !self.words.is_empty();
        // Enter takes the first, unless the keys went to another one.
        let on = match &self.picked {
            Some(picked) => *picked == id,
            None => first && searches,
        };
        let part = self.flip(&id, entity.is_on());
        let tone = theme::tone(entity).opacity(0.18);
        let says = match view.busy.contains(&id) {
            true => "…".into(),
            false => entity.says(),
        };
        let mut about = vec![view.home.area_of(entity).to_owned()];
        match searches {
            true => about.extend(entity.more()),
            false => about.push(id.clone()),
        }
        if about.iter().all(String::is_empty) {
            about = vec![entity.kind().name().into()];
        }
        about.retain(|a| !a.is_empty());
        let press = entity.press().map_or(tr!("查看", "View"), |c| c.label.s());
        let press = button(format!("press-{id}"), press);
        let press = match on {
            true => press.bg(theme::lit()).child(key("Enter")),
            false => press.invisible().group_hover("row", |d| d.visible()),
        };
        let (own, more) = (id.clone(), id.clone());
        let is_star = self.chosen.favorites.contains(&id);
        let star = self.star(&id, 26., cx);
        let picture = self.picture(icons::of(entity), 18.);
        div()
            .id(SharedString::from(format!("row-{id}")))
            .debug_selector(|| format!("row-{id}"))
            .group("row")
            .size_full()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(11.))
            .rounded(px(12.))
            .cursor_pointer()
            .when(on, |d| d.bg(theme::chosen()))
            .when(!on, |d| d.hover(|d| d.bg(theme::fill())))
            .when(!entity.is_there(), |d| d.opacity(0.55))
            .child(
                circle(34.)
                    .bg(theme::mix(theme::fill(), tone, lit(entity.is_on(), part)))
                    .child(picture),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .line_height(px(18.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(entity.name().to_owned()),
                    )
                    .child(faint(about.join(" · ")).text_size(px(11.)).truncate()),
            )
            .child(
                div()
                    .flex_none()
                    .max_w(px(170.))
                    .truncate()
                    .text_color(theme::soft())
                    .child(says),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(match lang::current() {
                        Lang::Zh => 104.,
                        Lang::En => 118.,
                    }))
                    .flex()
                    .justify_end()
                    .child(press),
            )
            .child(star.when(!is_star && !on, |d| {
                d.invisible().group_hover("row", |d| d.visible())
            }))
            .child(
                round(format!("more-{more}"), NEXT, 26.)
                    .when(!on && !has_more(entity), |d| {
                        d.invisible().group_hover("row", |d| d.visible())
                    })
                    .on_click(cx.listener(move |board, _, _, cx| {
                        cx.stop_propagation();
                        board.open(&more, false);
                        cx.notify();
                    })),
            )
            .on_click(cx.listener(move |board, _, _, cx| {
                board.press(&own, cx);
                cx.notify();
            }))
    }

    /// Something that is used: a press is what is mostly wanted of it.
    fn tile(
        &mut self,
        view: &View,
        entity: &Entity,
        in_area: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = entity.id.clone();
        let on = entity.is_on();
        let part = self.flip(&id, on);
        let part = lit(on, part);
        let tone = theme::tone(entity).opacity(0.18);
        let says = match view.busy.contains(&id) {
            true => "…".into(),
            false => entity.says(),
        };
        let area = view.home.area_of(entity).to_owned();
        let area = Some(area).filter(|a| !in_area && !a.is_empty());
        let says = Some(says).filter(|s| !s.is_empty());
        let started = entity.kind().is_started().then(|| entity.kind().name());
        let about = says.or(started.map(Into::into)).into_iter();
        let about: Vec<String> = match lang::current() {
            Lang::Zh => about.chain(entity.more()).chain(area).collect(),
            // There is not the room for both.
            Lang::En => about.chain(area.or_else(|| entity.more())).collect(),
        };
        let (own, more) = (id.clone(), id.clone());
        let picked = self.picked.as_ref() == Some(&id);
        let star = self.star(&id, 22., cx);
        let picture = self.picture(icons::of(entity), 20.);
        let hover = theme::mix(theme::fill_hover(), theme::lit_hover(), part);
        let below = theme::shadow().opacity(0.5 * part);
        div()
            .id(SharedString::from(format!("tile-{id}")))
            .debug_selector(|| format!("tile-{id}"))
            .group("tile")
            .min_w_0()
            .h(px(68.))
            .pl(px(10.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(15.))
            .border_2()
            .border_color(match picked {
                true => theme::accent(),
                false => gpui::transparent_black(),
            })
            .bg(theme::mix(theme::fill(), theme::lit(), part))
            .when(part > 0. && !theme::dark(), |d| {
                d.shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(1.), below).blur_radius(px(4.))
                ])
            })
            .cursor_pointer()
            .hover(|d| d.bg(hover))
            .active(|d| d.opacity(0.75))
            .when(!entity.is_there(), |d| d.opacity(0.55))
            .child(
                circle(36.)
                    .bg(theme::mix(theme::fill(), tone, part))
                    .child(picture),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .line_height(px(17.))
                            .line_clamp(2)
                            .font_weight(FontWeight::MEDIUM)
                            .child(view.home.name_in_area(entity).to_owned()),
                    )
                    .child(
                        faint(about.join(" · "))
                            .text_color(theme::soft())
                            .truncate(),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .h_full()
                    .py(px(7.))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(star.invisible().group_hover("tile", |d| d.visible()))
                    .child(
                        round(format!("more-{more}"), NEXT, 22.)
                            .when(!has_more(entity), |d| {
                                d.invisible().group_hover("tile", |d| d.visible())
                            })
                            .on_click(cx.listener(move |board, _, _, cx| {
                                cx.stop_propagation();
                                board.open(&more, false);
                                cx.notify();
                            })),
                    ),
            )
            .on_click(cx.listener(move |board, _, _, cx| {
                board.press(&own, cx);
                cx.notify();
            }))
    }

    /// Something that is only read.
    fn reading(
        &mut self,
        view: &View,
        entity: &Entity,
        in_area: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = entity.id.clone();
        let area = view.home.area_of(entity).to_owned();
        let mut name = view.home.name_in_area(entity).to_owned();
        if !in_area && !area.is_empty() {
            name = format!("{area} · {name}");
        }
        let picked = self.picked.as_ref() == Some(&id);
        let picture = self.picture(icons::of(entity), 18.);
        div()
            .id(SharedString::from(format!("tile-{id}")))
            .debug_selector(|| format!("tile-{id}"))
            .min_w_0()
            .h(px(56.))
            .px(px(11.))
            .flex()
            .items_center()
            .gap(px(9.))
            .rounded(px(13.))
            .border_2()
            .border_color(match picked {
                true => theme::accent(),
                false => gpui::transparent_black(),
            })
            .cursor_pointer()
            .hover(|d| d.bg(theme::fill()))
            .when(!entity.is_there(), |d| d.opacity(0.55))
            .child(picture)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(entity.says()),
                    )
                    .child(faint(name).text_size(px(11.)).truncate()),
            )
            .on_click(cx.listener(move |board, _, _, cx| {
                board.open(&id, false);
                cx.notify();
            }))
    }

    fn tiles(
        &mut self,
        view: &View,
        lay: &Lay,
        in_area: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows: Vec<AnyElement> = Vec::new();
        for (all, cols, is_read) in [
            (&lay.used, self.cols.0, false),
            (&lay.read, self.cols.1, true),
        ] {
            for (at, row) in all.iter().enumerate() {
                let tiles = row.iter().filter_map(|id| {
                    let entity = view.home.get(id)?;
                    Some(match is_read {
                        true => self.reading(view, entity, in_area, cx),
                        false => self.tile(view, entity, in_area, cx),
                    })
                });
                let tiles: Vec<_> = tiles.collect();
                let line = is_read && at == 0 && !lay.used.is_empty();
                rows.push(
                    div()
                        .flex_none()
                        .grid()
                        .grid_cols(cols as u16)
                        .gap(px(GAP))
                        .pb(px(if is_read { 2. } else { GAP }))
                        .when(line, |d| {
                            d.mt(px(4.))
                                .pt(px(12.))
                                .border_t_1()
                                .border_color(theme::line())
                        })
                        .children(tiles)
                        .into_any_element(),
                );
            }
        }
        let fold = (lay.offline > 0).then(|| {
            let label = match self.offline {
                true => tr!("收起离线的", "Hide Unavailable").into(),
                false => trf!("还有 {} 个离线", "Show {} Unavailable", lay.offline),
            };
            let fold = button("offline", label);
            div()
                .pt(px(6.))
                .pb(px(8.))
                .flex()
                .child(fold.on_click(cx.listener(|board, _, _, cx| {
                    board.offline = !board.offline;
                    cx.notify();
                })))
        });
        let more = (lay.more > 0).then(|| {
            let more = trf!(
                "还有 {} 个，打字或到「所有实体」里看",
                "{} more. Type to search, or look in All Entities",
                lay.more
            );
            faint(more).py(px(8.))
        });
        div()
            .id("tiles")
            // Room for the ring and the shadow of a tile at the edge.
            .mx(px(-4.))
            .px(px(4.))
            .pt(px(2.))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.tiles)
            .children(rows)
            .children(fold)
            .children(more)
            .into_any_element()
    }

    /// There is nothing to be seen, and why.
    fn nothing(&self, now: &At, view: &View, cx: &mut Context<Self>) -> Div {
        let words = !self.words.is_empty();
        let (says, hint) = match (words, now) {
            (true, _) => (
                tr!("没有找到", "Nothing Found"),
                tr!(
                    "换个词再试，或者把这句话交给 Home Assistant 的 Assist",
                    "Try another word, or hand this to Assist in Home Assistant"
                ),
            ),
            (_, At::Favorites) => (
                tr!("还没有收藏", "No Favorites Yet"),
                tr!(
                    "把鼠标移到一个设备上点星星，或者选中它按 Ctrl+D",
                    "Point to a device and click the star, or select it and press Ctrl+D"
                ),
            ),
            _ => (tr!("这里没有东西", "Nothing Here"), ""),
        };
        let assist = (words && !view.thinking).then(|| {
            let assist = button("assist", tr!("让 Assist 执行", "Ask Assist")).child(key("Enter"));
            assist.on_click(cx.listener(|board, _, _, cx| board.assist(cx)))
        });
        middle()
            .child(big(says))
            .when(!hint.is_empty(), |d| d.child(faint(hint)))
            .children(assist.map(|a| a.mt(px(8.))))
    }

    /// One line for what was done, what is wrong, and what the keys do.
    fn foot(&self, view: &View, now: &At, lay: &Lay, cx: &mut Context<Self>) -> Div {
        let trouble = match view.status {
            Status::Not(trouble) => Some(trouble),
            _ => None,
        };
        let said = match (&self.said, trouble) {
            (Some(said), _) => Some((SharedString::from(said.says()), said.is_wrong())),
            _ if view.thinking => {
                Some((tr!("Assist 正在想…", "Assist is thinking…").into(), false))
            }
            (None, Some(trouble)) => {
                let says = trf!(
                    "{}。显示的是断开前的状态",
                    "{}. Showing the last known states",
                    trouble.says()
                );
                Some((says.into(), true))
            }
            (None, None) => None,
        };
        let entity = self.picked.as_ref().and_then(|id| view.home.get(id));
        let press = entity.map(|e| e.press().map_or(tr!("查看", "View"), |c| c.label.s()));
        let mut keys: Vec<(&str, &str)> = Vec::new();
        if said.is_none() && lay.first().is_some() {
            match (press, self.words.is_empty()) {
                (Some(press), true) => keys.push(("Enter", press)),
                (None, true) => keys.extend([
                    ("↑ ↓", tr!("换地方", "Change list")),
                    ("→", tr!("选设备", "Select device")),
                ]),
                (_, false) => keys.push(("↑ ↓", tr!("选", "Select"))),
            }
            if press.is_some() || !self.words.is_empty() {
                keys.extend([
                    ("Tab", tr!("调节", "Adjust")),
                    ("Ctrl+D", tr!("收藏", "Favorite")),
                ]);
            }
            let link = self.link.as_ref();
            let away = link.is_some() && *now != self.usual(&view.home);
            if away && self.words.is_empty() {
                keys.push(("Esc", tr!("返回", "Back")));
            }
        }
        let keys = keys.into_iter().map(|(name, does)| {
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .child(key(name))
                .child(faint(does).text_size(px(11.)))
        });
        div()
            .flex_none()
            .min_h(px(44.))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(14.))
            .children(said.map(|(said, wrong)| {
                faint(said)
                    .flex_1()
                    .min_w_0()
                    .py(px(6.))
                    .max_h(px(64.))
                    .overflow_hidden()
                    .text_color(if wrong {
                        theme::danger()
                    } else {
                        theme::text()
                    })
            }))
            .when(trouble.is_some(), |d| {
                d.child(
                    button("retry", tr!("现在再试", "Try Again"))
                        .on_click(cx.listener(|b, _, _, _| b.retry())),
                )
            })
            .children(keys)
    }

    /// Until the house is known.
    fn coming(&mut self, view: &View, cx: &mut Context<Self>) -> Div {
        let Status::Not(trouble) = view.status else {
            // Mostly it is there before anybody could read this.
            let left = SOON.saturating_sub(self.moves.began.elapsed());
            if !left.is_zero() {
                self.moves.any = true;
                return middle();
            }
            return middle().child(big(tr!(
                "正在连接你的 Home Assistant…",
                "Connecting to your Home Assistant…"
            )));
        };
        middle()
            .child(big(trouble.says().s()))
            .child(faint(tr!("会自动再试", "FinalTools will try again")))
            .child(
                div()
                    .pt(px(10.))
                    .flex()
                    .gap(px(8.))
                    .child(
                        button("retry", tr!("现在再试", "Try Again"))
                            .on_click(cx.listener(|b, _, _, _| b.retry())),
                    )
                    .child(
                        button("browser", tr!("在浏览器打开", "Open in Browser"))
                            .child(key("Ctrl+B"))
                            .on_click(cx.listener(|b, _, _, cx| b.browse(cx))),
                    )
                    .child(button("sign-out", tr!("退出登录…", "Sign Out…")).on_click(
                        cx.listener(|board, _, _, cx| {
                            board.ask(super::board::Sure::SignOut);
                            cx.notify();
                        }),
                    )),
            )
    }

    fn home(&mut self, link: &Link, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let view = link.view();
        if !view.known {
            let (part, way) = self.moves.turn(Page::Coming, None);
            let coming = self.coming(&view, cx);
            return self.all(
                Some(&view),
                coming
                    .relative()
                    .top(px(way))
                    .opacity(part)
                    .into_any_element(),
                cx,
            );
        }
        let width = f32::from(window.viewport_size().width);
        let room = width - SIDE - 14. - 2. * PAD;
        let cols = |least: f32| ((room + GAP) / (least + GAP)).floor().max(1.) as usize;
        let read = match lang::current() {
            Lang::Zh => READ,
            Lang::En => READ_EN,
        };
        self.cols = (cols(USED), cols(read));
        let now = self.now(&view.home);
        let lay = self.lay(&view.home);
        let searches = !self.words.is_empty();
        let page = match searches {
            true => Page::Found,
            false => Page::At(now.clone()),
        };
        let (part, way) = self.moves.turn(page, Some(&view.home));
        let overview = view.home.overview();
        let side = self.side(&view, &overview, &now, cx);
        let found = if searches { lay.used.len() } else { 0 };
        let head = self.head(&view, &overview, &now, found, cx);
        let kinds = (now == At::All).then(|| self.kinds(&view, cx));
        let body = match (lay.first(), lay.list) {
            (None, _) if lay.offline == 0 => self.nothing(&now, &view, cx).into_any_element(),
            (_, true) => self.list(&lay, cx),
            _ => self.tiles(&view, &lay, matches!(now, At::Area(_)), cx),
        };
        let foot = self.foot(&view, &now, &lay, cx);
        let right = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .pt(px(8.))
            .px(px(PAD))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .top(px(way))
                    .opacity(part)
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(head)
                    .children(kinds)
                    .child(body),
            )
            .child(foot);
        let side = side.opacity(if searches { 0.55 } else { 1. });
        let both = div()
            .size_full()
            .pl(px(14.))
            .flex()
            .child(side)
            .child(right);
        self.all(Some(&view), both.into_any_element(), cx)
    }

    /// `under`, with what lies over it.
    fn all(&mut self, view: Option<&View>, under: AnyElement, cx: &mut Context<Self>) -> Div {
        let over = self.over();
        let seen = self.moves.cover(over);
        let gone = self.moves.gone.clone();
        let over = self.moves.over.clone();
        let goes = gone.and_then(|(over, at)| {
            let part = 1. - self.moves.part(Some(at));
            self.over_all(view, &over, part, true, cx)
        });
        let comes = over.and_then(|(over, at)| {
            let part = self.moves.part(Some(at));
            self.over_all(view, &over, part, false, cx)
        });
        div()
            .size_full()
            .relative()
            .child(div().size_full().opacity(seen).child(under))
            .children(goes)
            .children(comes)
    }
}

/// What of the pointer is for the whole window, whatever lies over the rest.
fn pointer(board: WeakEntity<Board>, remote: Remote) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            // The keyboard may be with another program, and this window cannot take it.
            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
                if phase == DispatchPhase::Capture {
                    remote.front();
                }
            });
            // A slider is held wherever the pointer goes.
            let own = board.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let _ = own.update(cx, |board, cx| match e.pressed_button {
                    _ if !board.pulls => {}
                    Some(MouseButton::Left) => board.pull(e.position.x, cx),
                    _ => board.let_go(cx),
                });
            });
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture || e.button != MouseButton::Left {
                    return;
                }
                // It may be let go where no move was told of.
                let _ = board.update(cx, |board, cx| {
                    if board.pulls {
                        board.pull(e.position.x, cx);
                        board.let_go(cx);
                    }
                });
            });
        },
    )
    .absolute()
}

fn middle() -> Div {
    div()
        .flex_1()
        .min_h_0()
        .size_full()
        .pb(px(30.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.))
}

fn big(text: &'static str) -> Div {
    div()
        .text_size(px(17.))
        .line_height(px(24.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.moves.any = false;
        let link = self.link.clone().filter(|_| !self.signed_out());
        let inside = match link {
            Some(link) => self.home(&link, window, cx),
            None => {
                let waits = self.sign_in.is_waiting();
                let (part, way) = self.moves.turn(Page::SignIn(waits), None);
                let page = self.sign_in_page(cx).relative().top(px(way)).opacity(part);
                self.all(None, page.into_any_element(), cx)
            }
        };
        if self.moves.any {
            window.request_animation_frame();
        }
        self.tell();
        let alone = self.place.stand.is_none();
        let all = div()
            .size_full()
            .relative()
            .overflow_hidden()
            .cursor_default()
            .font_family("Microsoft YaHei UI")
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(theme::text())
            .when(alone, |d| d.bg(theme::ground()))
            .child(pointer(cx.weak_entity(), self.remote.clone()))
            .child(inside);
        match &self.place.stand {
            Some(stand) => stand.comes(all).into_any_element(),
            None => all.into_any_element(),
        }
    }
}
