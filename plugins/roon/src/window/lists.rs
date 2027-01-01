//! The person's own lists, in the panel's right column: as covers, or the songs of one, with what plays next folded into a bar
//! under them. And who that person is: their picture at the top, and the page they sign in with, which is in the panel too.

use gpui::{AnyElement, ClickEvent, FontWeight};

use super::icons::{self, icon};
use super::list::{faint, note, waiting};
use super::over::sheet;
use super::panel::Tab;
use super::parts::{button, cover, tip};
use super::tube::pill;
use super::*;
use crate::stage::{Frame as Spot, Nest, Stage};
use crate::tube::{close_page, move_page, next_page, Standing};

/// Covers beside each other, the room between them, and beside all of them.
const ACROSS: usize = 3;
const GAP: f32 = 14.;
const EDGE: f32 = 20.;
/// What plays next while it is folded, and how much more there is of it when it is not.
const BAR: f32 = 58.;
const NEXT: f32 = 212.;
const UNFOLDS: Duration = Duration::from_millis(260);
/// The room over the page to sign in with, and around it.
const HEAD: f32 = 54.;
const AROUND: f32 = 14.;

/// Where in its window these bounds are, for a window of Windows' own.
pub(super) fn spot(bounds: Bounds<Pixels>, round: f32, window: &Window) -> Spot {
    let scale = window.scale_factor();
    let points = |of: Pixels| (f32::from(of) * scale).round() as i32;
    let (left, top) = (points(bounds.left()), points(bounds.top()));
    Spot {
        left,
        top,
        wide: points(bounds.right()) - left,
        high: points(bounds.bottom()) - top,
        round: round * scale,
    }
}

impl Board {
    /// The lists are what is on the right, and nothing that was searched for is in their place.
    pub(super) fn in_lists(&self) -> bool {
        let tab = self.panel.as_ref().is_some_and(|p| p.tab == Tab::Lists);
        let typed = self.panel.as_ref().is_some_and(|p| !p.query.is_empty());
        let finds = self.waits.is_some() || self.finder.found().is_some();
        let finds = typed || finds || self.finder.opened().is_some();
        tab && (!finds || self.is_aside())
    }

    /// What answers for the rows that are there.
    pub(super) fn finds(&self) -> &Finder {
        match self.in_lists() {
            true => &self.lists,
            false if self.is_guessing() => &self.guess,
            false => &self.finder,
        }
    }

    pub(super) fn rows_at(&self) -> &UniformListScrollHandle {
        match self.in_lists() {
            true => &self.lists_at,
            false if self.is_guessing() => &self.guess_list,
            false => &self.list,
        }
    }

    /// The lists are there as soon as they are looked at, and go with whoever has them.
    pub(super) fn follow_lists(&mut self, cx: &mut Context<Self>) {
        let standing = self.tube();
        let signed = standing.as_ref().is_some_and(|s| s.signed);
        if !signed && self.lists.depth() > 0 {
            self.lists.clear();
        }
        // Something went into one of them. Who is in one stays there.
        let saved = standing.as_ref().map_or(0, |s| s.saved);
        if self.lists.depth() <= 1 && std::mem::replace(&mut self.saved_seen, saved) != saved {
            self.lists.forget();
        }
        if signed && self.in_lists() && self.lists.depth() == 0 {
            let output = self.player().output().map(String::from);
            if let Some(output) = output {
                self.lists.library(&output);
            }
        }
        if standing.is_none_or(|s| !s.signing) {
            // It is gone already, unless the music comes from elsewhere now.
            self.leave_page(cx);
        }
    }

    pub(super) fn my_lists(&mut self, wide: f32, live: bool, cx: &mut Context<Self>) -> AnyElement {
        let next = self.folded_next(live, cx);
        let standing = self.tube().unwrap_or_default();
        let body = match self.lists.opened() {
            _ if !standing.signed => self.way_in(&standing, cx),
            Some(opened) if !opened.own => self.opened(opened, live, cx),
            Some(opened) if !opened.entries.is_empty() => {
                let entries = opened.entries;
                self.rows = Rows::Entries(entries.clone());
                self.covers_of(&entries, wide, live, cx)
            }
            Some(opened) if opened.failed => {
                let again = cx.listener(|board, _: &ClickEvent, _, cx| {
                    board.lists.clear();
                    board.follow_lists(cx);
                    cx.notify();
                });
                let what = note(
                    tr!("没能打开你的歌单", "Couldn’t open your playlists"),
                    tr!("YouTube 没有回答", "YouTube didn’t respond."),
                );
                what.child(
                    pill("lists-again", tr!("重试", "Try Again"))
                        .mt(px(8.))
                        .on_click(again),
                )
                .into_any_element()
            }
            Some(opened) if !opened.busy => {
                let how = tr!(
                    "在 YouTube Music 里建立或收藏的歌单会显示在这里",
                    "Playlists you create or save in YouTube Music appear here."
                );
                note(tr!("还没有歌单", "No playlists yet"), how).into_any_element()
            }
            _ => waiting().into_any_element(),
        };
        let body = div().flex_1().min_h_0().flex().flex_col().child(body);
        let all = div().flex_1().min_h_0().flex().flex_col();
        all.child(body).child(next).into_any_element()
    }

    /// Nobody signed in yet.
    fn way_in(&self, standing: &Standing, cx: &mut Context<Self>) -> AnyElement {
        let color = self.tint();
        let open = cx.listener(|board, _: &ClickEvent, window, cx| board.sign_in(window, cx));
        let words = match standing.signing {
            true => tr!("正在登录…", "Signing in…"),
            false => tr!("登录 Google", "Sign In to Google"),
        };
        let press = div()
            .id("lists-sign")
            .debug_selector(|| "lists-sign".into())
            .mt(px(10.))
            .h(px(34.))
            .px(px(20.))
            .flex()
            .items_center()
            .rounded_full()
            .bg(color.color)
            .text_color(color.on)
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|s| s.opacity(0.88))
            .on_click(open)
            .child(words);
        let how = tr!(
            "登录后，你在 YouTube Music 的歌单就在这里",
            "After you sign in, your YouTube Music playlists appear here."
        );
        note(tr!("听自己的歌单", "Play your own playlists"), how)
            .child(press)
            .into_any_element()
    }

    /// Each list as its cover, as wide as leaves room for the others beside it.
    fn covers_of(
        &mut self,
        entries: &Arc<Vec<Entry>>,
        wide: f32,
        live: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = (wide - 2. * EDGE - (ACROSS - 1) as f32 * GAP) / ACROSS as f32;
        let side = side.floor().max(40.);
        let tint = self.tint();
        let mut tiles = Vec::new();
        for (n, entry) in entries.iter().enumerate() {
            let picture = self.middle(entry.image.as_ref());
            let (opens, plays) = (entries.clone(), entries.clone());
            let open = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.open(&opens[n], cx);
            });
            let play = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                board.play(&plays[n], cx);
            });
            let of = self.main_of(entry).unwrap_or(icons::play);
            let chosen = self.chosen == Some(n);
            let round = div()
                .id("list-play")
                .debug_selector(|| format!("list-play-{n}"))
                .absolute()
                .right(px(6.))
                .bottom(px(6.))
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(tint.color)
                .shadow(super::parts::shadow(gpui::black().opacity(0.35), 3., 10.))
                .when(!chosen && !self.is_on(entry), |d| {
                    d.invisible().group_hover("tile", |s| s.visible())
                })
                .hover(|s| s.opacity(0.88))
                .child(icon(of, 15., tint.on))
                .on_click(play);
            tiles.push(
                div()
                    .id(("list", n))
                    .debug_selector(|| format!("list-{n}"))
                    .group("tile")
                    .w(px(side))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .when(live, |d| d.cursor_pointer().on_click(open))
                    .child(
                        div()
                            .relative()
                            .size(px(side))
                            .rounded(px(9.))
                            .when(chosen, |d| {
                                d.shadow(vec![gpui::BoxShadow::new(px(0.), px(0.), tint.color)
                                    .spread_radius(px(2.))])
                            })
                            .child(cover(picture, side, 9.))
                            .when(live, |d| d.child(round)),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .truncate()
                            .text_size(px(12.5))
                            .line_height(px(17.))
                            .child(entry.title.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .text_color(theme::soft())
                            .child(entry.subtitle.clone()),
                    ),
            );
        }
        div()
            .id("lists")
            .debug_selector(|| "lists".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.lists_grid)
            .px(px(EDGE))
            .pt(px(4.))
            .pb(px(12.))
            .flex()
            .flex_wrap()
            .content_start()
            .gap_x(px(GAP))
            .gap_y(px(14.))
            .children(tiles)
            .into_any_element()
    }

    /// What plays next as one line, and the rest of it once that is pressed.
    fn folded_next(&mut self, live: bool, cx: &mut Context<Self>) -> AnyElement {
        let (rows, count) = self.next_up(live, cx);
        // The keys are for the lists.
        self.rows = Rows::Empty;
        let first = {
            let player = self.player();
            match player.queue().map(|q| &q.items) {
                Some(crate::player::Items::Told(all)) => all.iter().find(|i| !i.first).cloned(),
                _ => None,
            }
        };
        let picture = first
            .as_ref()
            .and_then(|f| f.image.clone())
            .and_then(|key| self.small(Some(&key)));
        let title = first.and_then(|f| f.lines.line1);
        let title = title.unwrap_or(tr!("后面没有歌曲了", "Nothing else in the queue").into());
        let folded = self.folded;
        let turn = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.folded = !board.folded;
            cx.notify();
        });
        let of = if folded { icons::up } else { icons::down };
        let bar = div()
            .id("next-bar")
            .debug_selector(|| "next-bar".into())
            .h(px(BAR))
            .flex_none()
            .px(px(EDGE))
            .flex()
            .items_center()
            .gap(px(12.))
            .cursor_pointer()
            .hover(|s| s.bg(theme::fill()))
            .on_click(turn)
            .child(cover(picture, 36., 6.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .text_color(theme::soft())
                            .child(match count {
                                0 => tr!("接下来", "Queue").into(),
                                count => trf!(
                                    zh: ("接下来 · {count} 首"),
                                    en: ("Queue · {}", lang::count(count, "song", "songs"))
                                ),
                            }),
                    )
                    .child(div().truncate().line_height(px(19.)).child(title)),
            )
            .child(icon(of, 18., theme::soft()));
        let rows = div().h(px(NEXT)).flex_none().px(px(8.)).flex().child(rows);
        let (from, to) = if folded { (NEXT, 0.) } else { (0., NEXT) };
        // It folds as the lists come.
        let how = Animation::new(UNFOLDS).with_easing(eased);
        let moves = !cx.reduce_motion();
        let rows = div()
            .id("next-rows")
            .flex_none()
            .overflow_hidden()
            .child(rows)
            .with_animation(("unfolds", usize::from(folded)), how, move |d, t| {
                d.h(px(between(from, to, if moves { t } else { 1. })))
            });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(theme::line())
            .bg(theme::fill())
            .child(bar)
            .child(rows)
            .into_any_element()
    }

    /// The person's picture, or the way for them to come in.
    pub(super) fn who(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let standing = self.tube()?;
        if !standing.signed {
            let words = match standing.signing {
                true => tr!("正在登录…", "Signing in…"),
                false => tr!("登录", "Sign In"),
            };
            let open = cx.listener(|board, _: &ClickEvent, window, cx| board.sign_in(window, cx));
            let way = pill("sign-in", words).on_click(open);
            return Some(way.into_any_element());
        }
        let name = standing.who.as_ref().map(|w| w.name.clone());
        let press = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.over = Some(Over::Who);
            cx.notify();
        });
        let name = name.unwrap_or(tr!("已登录 Google", "Signed in to Google").into());
        let round = div()
            .id("who")
            .debug_selector(|| "who".into())
            .size(px(32.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .hover(|s| s.bg(theme::fill()))
            .when(self.over.is_none(), |d| d.tooltip(tip(name)))
            .on_click(press)
            .relative()
            .child(super::shine::mark(&self.shine.places.face))
            .child(self.face(&standing, 26.));
        Some(round.into_any_element())
    }

    /// Their picture, or the first letter of their name until it is there.
    fn face(&mut self, standing: &Standing, size: f32) -> gpui::Div {
        let who = standing.who.as_ref();
        let picture = who.and_then(|w| self.small(w.image.as_ref()));
        if let Some(picture) = picture {
            return cover(Some(picture), size, size / 2.);
        }
        let letter = who.and_then(|w| w.name.chars().next());
        let color = theme::tint(Some(super::source::hue(Source::YouTube)));
        let round = div().size(px(size)).flex_none().rounded_full();
        let round = round.flex().items_center().justify_center();
        let round = round.bg(color.color).text_color(color.on);
        round
            .text_size(px(size * 0.45))
            .child(letter.map_or("·".into(), |l| l.to_uppercase().to_string()))
    }

    /// Who signed in, and the way out.
    pub(super) fn who_sheet(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let standing = self.tube().unwrap_or_default();
        let name = standing.who.as_ref().map(|w| w.name.clone());
        let plan = standing.who.as_ref().and_then(|w| w.plan);
        let under = match plan {
            Some(plan) => trf!("尊贵的 {} 用户", "{} member", plan.name()),
            None => "YouTube".into(),
        };
        let leave = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.over = None;
            board.finder.clear();
            board.player().order(Order::SignOut);
            cx.notify();
        });
        let wide = 252.;
        sheet()
            .debug_selector(|| "who-sheet".into())
            .left(window.viewport_size().width - px(wide + 20.))
            .top(px(50.))
            .w(px(wide))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .p(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(self.face(&standing, 44.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name.unwrap_or(tr!("已登录", "Signed in").into())),
                            )
                            .child(faint(under)),
                    ),
            )
            .child(super::over::rule())
            .child(
                super::over::item("sign-out", tr!("退出登录", "Sign Out"), false).on_click(leave),
            )
            .into_any_element()
    }

    /// Where the page to sign in with is in the panel.
    fn page_at(window: &Window) -> Spot {
        let size = window.viewport_size();
        let (left, top) = (px(AROUND), px(HEAD));
        let within = gpui::size(size.width - left * 2., size.height - top - left);
        spot(Bounds::new(gpui::point(left, top), within), 0., window)
    }

    /// The panel's own window, where FinalTools shows it.
    fn own_window(&self) -> Option<isize> {
        let window = self.panel.as_ref()?.place.window?;
        isize::try_from(window).ok()
    }

    /// The page for it is in the panel. The small window has no room for one, which then has a window of its own.
    pub(super) fn sign_in(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.over = None;
        if self.signs {
            return;
        }
        let frame = Self::page_at(window);
        let nest = self.own_window().map(|window| Nest {
            window,
            frame,
            ask: next_page(),
        });
        self.player().sign_in(nest);
        if nest.is_some() {
            (self.signs, self.strays) = (true, false);
            self.keyboard(true, cx);
        } else if self.panel.is_some() {
            self.leave();
        }
        cx.notify();
    }

    /// The page goes, if there is one, and what was under it is there at once: the browser may take a while to end.
    pub(super) fn leave_page(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.signs) {
            return;
        }
        if let Some(window) = self.own_window() {
            close_page(window);
        }
        self.keyboard(false, cx);
        cx.notify();
    }

    /// Who signs in types into this window, and all else into FinalTools', which does not come to the front for a panel that is
    /// closed.
    fn keyboard(&self, own: bool, cx: &mut Context<Self>) {
        let place = self.panel.as_ref().map(|p| &p.place);
        let stand = place.and_then(|p| p.stand.clone());
        let open = self.panel.as_ref().is_some_and(|p| p.open);
        let remote = place.filter(|_| open).map(|p| p.remote.clone());
        // The window is told at once, and this is in the middle of it.
        cx.spawn(async move |_, _| {
            if let Some(stand) = stand {
                stand.activate(own);
            }
            if let Some(remote) = remote.filter(|_| !own) {
                remote.front();
            }
        })
        .detach();
    }

    /// The page, with who asks over it.
    pub(super) fn page(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let standing = self.tube().unwrap_or_default();
        if let Some(own) = self.own_window() {
            let frame = Self::page_at(window);
            if self.page_was.replace(frame) != Some(frame) {
                move_page(own, frame);
            }
        }
        let back = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.leave_page(cx);
            board.stand();
        });
        let asks = Some(standing.asks).filter(|a| !a.is_empty());
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(HEAD))
                    .flex_none()
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(button(
                        "page-back",
                        icons::back,
                        (32., 18.),
                        tr!("取消登录", "Cancel sign-in"),
                        Some(back),
                    ))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr!("登录 Google", "Sign In to Google")),
                    )
                    // Who is asked for a password should see by whom.
                    .children(asks.map(|host| {
                        div()
                            .debug_selector(|| "page-host".into())
                            .h(px(24.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .rounded_full()
                            .bg(theme::fill())
                            .text_size(px(12.))
                            .text_color(theme::soft())
                            .child(icon(icons::lock, 13., theme::soft()))
                            .child(host)
                    }))
                    .child(div().flex_1())
                    .child(match self.strays {
                        false => faint(tr!(
                            "登录后只在这台电脑上保存",
                            "Your sign-in is kept only on this PC"
                        ))
                        .pr(px(8.)),
                        // What was typed into FinalTools' box may have been meant for the page.
                        true => div()
                            .debug_selector(|| "page-strays".into())
                            .pr(px(8.))
                            .text_size(px(12.))
                            .child(tr!(
                                "要在网页里输入，先点一下网页里的框",
                                "To type on the webpage, click its text field first"
                            )),
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .mx(px(AROUND))
                    .mb(px(AROUND))
                    .rounded(px(10.))
                    .bg(theme::fill())
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme::soft())
                    .child(tr!("正在打开登录页…", "Opening the sign-in page…")),
            )
            .into_any_element()
    }

    /// The film is to be seen in the place of the cover, or not at all. It is over all that is drawn here.
    pub(super) fn show_film(&mut self, at: Option<Spot>) {
        if at.is_some() && self.film.is_none() {
            self.film = self.own_window().and_then(Stage::within);
        }
        let Some(film) = &mut self.film else { return };
        film.place(at);
    }

    /// Whether there is a place where a film would be seen. Without one there is only its sound.
    pub(super) fn watch(&mut self, on: bool) {
        if std::mem::replace(&mut self.watched, on) != on {
            self.player().order(Order::Watch(on));
        }
    }

    /// Whether songs are played as in their films. A film that is one by itself needs no such question.
    pub(super) fn films_pill(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let now = self.tube().filter(|t| !t.is_film)?;
        let playing = self.player().shown().is_some_and(|z| z.playing.is_some());
        if !playing {
            return None;
        }
        let color = theme::tint(Some(super::source::hue(Source::YouTube)));
        let on = now.films;
        let turn = cx.listener(move |board: &mut Board, _: &ClickEvent, _, _| {
            board.player().order(Order::Film(!on));
        });
        let words = match (on, now.looks) {
            (_, true) => tr!("正在找 MV…", "Looking for the music video…"),
            (true, _) => tr!(
                "正在放 MV，没有的放歌曲。按一下只听歌曲",
                "Playing music videos when there are any. Click for audio only"
            ),
            (false, _) => tr!("放这首歌的 MV", "Play this song’s music video"),
        };
        let (back, front) = match on {
            true => (color.color, color.on),
            false => (theme::fill(), theme::soft()),
        };
        let pill = div()
            .id("films")
            .debug_selector(|| "films".into())
            .h(px(24.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded_full()
            .bg(back)
            .text_color(front)
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|s| s.opacity(0.85))
            .tooltip(tip(words))
            .on_click(turn)
            .child(icon(icons::film, 14., front))
            .child("MV");
        Some(match now.looks {
            false => pill.into_any_element(),
            true => pill
                .with_animation(
                    "looks",
                    Animation::new(Duration::from_millis(900)).repeat(),
                    |d, t| d.opacity(0.55 + 0.45 * (t * std::f32::consts::TAU).cos().abs()),
                )
                .into_any_element(),
        })
    }
}
