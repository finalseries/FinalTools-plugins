//! With whom ES-DE is the panel, there is no wall to choose a game on that two can play. This is where FinalTools' bar leads from
//! there: the person's games for the GBA, the one that was played last first. From it one comes to a friend as from the wall,
//! and back to ES-DE when it is over.

use std::cmp::Reverse;

use gpui::prelude::*;
use gpui::{
    canvas, div, fill, linear_color_stop, linear_gradient, px, AnyElement, BoxShadow, ClickEvent,
    Context, FontWeight, SharedString, Window,
};
use lang::{tr, trf};

use super::consoles::back;
use super::pages::{title, ACROSS};
use super::parts::{self, icon};
use super::stage::{layer, round};
use super::{theme, Board, Page};
use crate::app::{ask, Ask};
use crate::kept::Face;

/// How high a cover is, and a row with what is under it.
const HIGH: f32 = 112.;
const ROW: f32 = 182.;
const GAP: f32 = 18.;
/// Where the rows begin.
const TOP: f32 = 102.;

impl Board {
    /// Where one comes back to: the page that was there first.
    pub(super) fn home(&self, otherwise: Page) -> Page {
        match self.friends {
            true => Page::Friends,
            false => otherwise,
        }
    }

    /// The games that two can play and that have the words in their name.
    pub(super) fn find_for_two(&mut self) {
        let words = self.text.to_lowercase();
        let all = 0..self.games.len();
        let has = |n: &usize| self.games[*n].found.name.to_lowercase().contains(&words);
        let mut found: Vec<_> = all.filter(|n| self.is_for_two(*n)).filter(has).collect();
        found.sort_by_key(|n| {
            let game = &self.games[*n];
            (Reverse(game.played), game.found.name.to_lowercase())
        });
        // More may have been found since it was picked.
        let same = self.friend.as_ref();
        let same = same.and_then(|id| found.iter().position(|n| self.games[*n].id == *id));
        (self.matches, self.picked) = (found, same.unwrap_or(0));
    }

    fn pick_for_two(&mut self, n: usize) {
        let Some(game) = self.matches.get(n) else {
            return;
        };
        self.friend = Some(self.games[*game].id.clone());
        self.picked = n;
        self.friends_at.scroll_to_item(n);
    }

    /// The person's ES-DE is the panel again.
    pub(super) fn back_to_es_de(&mut self) {
        #[cfg(test)]
        {
            self.went_back = true;
        }
        if !self.test {
            ask(Ask::Back(self.remote.clone()));
        }
    }

    pub(super) fn key_friends(&mut self, key: &str, cx: &mut Context<Self>) {
        let step = match key {
            "left" => -1,
            "right" => 1,
            "up" => -(ACROSS as isize),
            "down" => ACROSS as isize,
            "enter" => return self.open_link(cx),
            // Not backspace too: words are typed here, and one too many would end it.
            "escape" => return self.back_to_es_de(),
            _ => return,
        };
        if let Ok(next) = usize::try_from(self.picked as isize + step) {
            self.pick_for_two(next);
        }
        cx.notify();
    }

    pub(super) fn friends_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ground = theme::ground();
        let list = match self.matches.is_empty() {
            true => self.none_for_two(),
            false => self.all_for_two(window, cx),
        };
        // A row that is cut off fades out: there is more below.
        let fade = linear_gradient(
            0.,
            linear_color_stop(ground, 0.),
            linear_color_stop(ground.opacity(0.), 1.),
        );
        let says = tr!(
            "朋友那边也要有一样的游戏文件，而且游戏要支持连接线联机。",
            "Your friend needs the same game file, and the game has to support the link cable."
        );
        layer()
            .bg(ground)
            .rounded_b(px(round(self.size)))
            .child(list)
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .w_full()
                    .h(px(44.))
                    .rounded_b(px(round(self.size)))
                    .bg(fade),
            )
            .child(back("es-de").on_click(cx.listener(|b, _: &ClickEvent, _, _| b.back_to_es_de())))
            .child(
                div()
                    .absolute()
                    .left(px(76.))
                    .top(px(23.))
                    .child(title(26.).child(tr!("选一个 GBA 游戏", "Choose a GBA Game")))
                    .child(
                        div()
                            .mt(px(3.))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .text_color(theme::dim())
                            .child(says),
                    ),
            )
            .into_any_element()
    }

    fn none_for_two(&self) -> AnyElement {
        let (head, words): (SharedString, _) = if !self.text.is_empty() {
            let head = trf!("没有找到「{}」", "No results for “{}”", self.text);
            (
                head.into(),
                tr!("这里只有 GBA 游戏", "Only GBA games are shown here"),
            )
        } else if !self.looked {
            (tr!("正在找游戏…", "Looking for games…").into(), "")
        } else {
            (
                tr!("还没有 GBA 游戏", "No GBA games yet").into(),
                tr!(
                    "把游戏文件拖进来就会出现",
                    "Drag a game file here to add it"
                ),
            )
        };
        layer()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(icon(parts::look, 46., theme::dim()))
            .child(title(24.).mt(px(16.)).child(head))
            .child(
                div()
                    .mt(px(5.))
                    .text_size(px(15.))
                    .text_color(theme::dim())
                    .child(words),
            )
            .into_any_element()
    }

    fn all_for_two(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let scale = window.scale_factor();
        // Only those that can be seen are read, and a row more on both sides.
        let above = (-f32::from(self.friends_at.offset().y) / (ROW + GAP)).max(0.) as usize;
        let seen = above.saturating_sub(1)..above + (self.size.1 / (ROW + GAP)) as usize + 3;
        let mut tiles = Vec::new();
        for (n, game) in self.matches.clone().into_iter().enumerate() {
            let image = match seen.contains(&(n / ACROSS)) {
                true => {
                    let of = self.face(game, Face::Cover);
                    self.faces.get(&of, HIGH * scale, window)
                }
                false => None,
            };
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
            let on = n == self.picked;
            let ring = vec![
                BoxShadow::new(px(0.), px(0.), theme::accent()).spread_radius(px(5.5)),
                BoxShadow::new(px(0.), px(0.), theme::ground()).spread_radius(px(2.5)),
            ];
            let found = &self.games[game].found;
            // Two of one name are told apart by this.
            let make = self.kept.known.get(&found.path).and_then(|k| k.make);
            let edition = make.and_then(|m| m.edition()).unwrap_or_default();
            let line = || div().w_full().text_center().truncate();
            tiles.push(
                div()
                    .id(("for-two", n))
                    .w(px(168.))
                    .h(px(ROW))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .cursor_pointer()
                    .active(|d| d.opacity(0.8))
                    .on_click(cx.listener(move |board, _: &ClickEvent, _, cx| {
                        board.pick_for_two(n);
                        board.open_link(cx);
                    }))
                    .child(
                        div()
                            .w(px(HIGH * self.games[game].ratio()))
                            .h(px(HIGH))
                            .rounded(px(10.))
                            .when(on, |d| d.shadow(ring))
                            .child(picture.size_full()),
                    )
                    .child(
                        line()
                            .mt(px(11.))
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(found.name.clone()),
                    )
                    .child(
                        line()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(theme::dim())
                            .child(edition),
                    ),
            );
        }
        div()
            .id("friends")
            .absolute()
            .left(px(24.))
            .top(px(TOP))
            .w(px(932.))
            .bottom_0()
            .px(px(12.))
            .pt(px(8.))
            .pb(px(40.))
            .flex()
            .flex_wrap()
            .content_start()
            .gap_x(px(16.))
            .gap_y(px(GAP))
            .overflow_y_scroll()
            .track_scroll(&self.friends_at)
            .children(tiles)
            .into_any_element()
    }
}
