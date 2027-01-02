//! A game that was played here and with another emulator, each from where the other knows nothing of: the person says with which of
//! the saves it goes on. The others are kept.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    canvas, div, fill, px, AnyElement, BoxShadow, Context, FontWeight, SharedString, Window,
};
use lang::{tr, trf, Text};

use super::pages::title;
use super::parts::{self, main, other, On};
use super::stage::{layer, round};
use super::{theme, Board, Page};
use crate::kept::{Face, CANNOT};
use crate::play::{From, UNREADABLE};
use crate::share::{Newer, Theirs, Who};
use crate::when;

const NOT_TAKEN: [Text; 2] = [
    Text::new(
        "读不出上次停下的地方，所以没有开始",
        "Couldn’t read where you left off, so the game didn’t start",
    ),
    Text::new(
        "没能先存下原来的进度，所以没有开始",
        "Couldn’t save your old progress first, so the game didn’t start",
    ),
];

/// What the save is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Then {
    Play(From),
    /// To open a room for a friend, or to come to theirs with what they sent.
    Room,
    Join(String),
}

pub struct Which {
    game: Arc<str>,
    name: String,
    newer: Newer,
    /// Each with whose it is and when it was saved, the newest first. None is the one that is here.
    saves: Vec<(Option<Theirs>, u64)>,
    picked: usize,
    then: Then,
}

impl Board {
    /// Somebody else went on with a game that is about to begin. It does when that is settled.
    pub(super) fn settle(&mut self, game: usize, newer: Newer, then: Then, cx: &mut Context<Self>) {
        if newer.sure {
            return self.take_theirs(game, &newer, &newer.theirs[0], then, cx);
        }
        let theirs = newer.theirs.iter().map(|t| (Some(t.clone()), t.at));
        let mut saves: Vec<_> = newer.ours.map(|at| (None, at)).into_iter().collect();
        saves.extend(theirs);
        saves.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        self.which = Some(Which {
            game: self.games[game].id.clone(),
            name: self.games[game].found.name.clone(),
            newer,
            saves,
            picked: 0,
            then,
        });
        (self.page, self.grows, self.menu, self.said) = (Page::Which, false, false, None);
        self.changed(cx);
    }

    /// The game goes on with a save from elsewhere, from where it is switched on. Where it was left becomes a spot.
    fn take_theirs(
        &mut self,
        game: usize,
        newer: &Newer,
        theirs: &Theirs,
        then: Then,
        cx: &mut Context<Self>,
    ) {
        // Whoever starts over has it among the spots already.
        let kept = match then == Then::Play(From::Start) {
            true => Some(false),
            false => self.keep_left(game, NOT_TAKEN, cx),
        };
        let Some(kept) = kept else {
            self.linking = None;
            return;
        };
        let one = self.order(game, From::Start).one();
        // First this: it would take the game back to before the new save.
        let done = self.folder.forget_left(&one.id);
        if done.and_then(|()| one.take(newer, theirs)).is_err() {
            self.linking = None;
            self.leave(cx);
            return self.say(|| UNREADABLE.s(), cx);
        }
        let then = match then {
            Then::Play(_) => Then::Play(From::Start),
            then => then,
        };
        self.said = None;
        self.settled(game, then, cx);
        let taken = theirs.who.taken();
        let words = move || match kept {
            true => trf!(
                "{}。这里原来停下的地方在「存档」里",
                "{}. Where you left off here is in Saves",
                taken.s()
            ),
            false => taken.s().into(),
        };
        // Unless there is something else to say, as that there is no network.
        if self.said.is_none() {
            self.say(words, cx);
        }
    }

    fn settled(&mut self, game: usize, then: Then, cx: &mut Context<Self>) {
        self.which = None;
        match then {
            Then::Play(from) => self.begin(game, from, cx),
            Then::Room => {
                self.page = Page::Link;
                self.open_room(cx);
            }
            Then::Join(text) => {
                self.page = Page::Link;
                self.join_with(&text, cx);
            }
        }
        self.changed(cx);
    }

    fn take_picked(&mut self, cx: &mut Context<Self>) {
        let Some(which) = self.which.take() else {
            return;
        };
        let Some(game) = self.games.iter().position(|g| g.id == which.game) else {
            return self.leave(cx);
        };
        match which.saves.into_iter().nth(which.picked) {
            Some((Some(theirs), _)) => {
                self.take_theirs(game, &which.newer, &theirs, which.then, cx)
            }
            _ => match self.order(game, From::Start).one().stay(&which.newer) {
                Ok(()) => self.settled(game, which.then, cx),
                Err(_) => {
                    self.linking = None;
                    self.leave(cx);
                    self.say(|| CANNOT.s(), cx);
                }
            },
        }
    }

    fn close_which(&mut self, cx: &mut Context<Self>) {
        match self.which.take().map(|w| w.then) {
            Some(Then::Room | Then::Join(_)) => {
                self.page = Page::Link;
                self.changed(cx);
            }
            _ => self.leave(cx),
        }
    }

    pub(super) fn key_which(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(which) = &mut self.which else { return };
        match key {
            "escape" | "backspace" => self.close_which(cx),
            "enter" => self.take_picked(cx),
            "left" | "up" => which.picked = which.picked.saturating_sub(1),
            "right" | "down" => which.picked = (which.picked + 1).min(which.saves.len() - 1),
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn which_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        const HIGH: f32 = 132.;
        let Some(which) = &self.which else {
            return layer().into_any_element();
        };
        let ratio = self.games.iter().find(|g| g.id == which.game);
        let ratio = ratio.map_or(1., super::Game::ratio);
        let of = (which.game.clone(), Face::Cover);
        let image = self.faces.get(&of, HIGH * window.scale_factor(), window);
        let cover = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let round = gpui::Corners::all(px(12.));
                match image {
                    Some(image) => {
                        let _ = window.paint_image(bounds, bounds, round, image, 0, false);
                    }
                    None => window.paint_quad(fill(bounds, theme::blank()).corner_radii(round)),
                }
            },
        );
        let now = when::clock(when::now());
        let newest = which.saves[0].1;
        let several = which.saves.iter().filter(|(_, at)| *at == newest).count() > 1;
        let cards = which.saves.iter().enumerate().map(|(n, (theirs, at))| {
            let is = n == which.picked;
            let whose = theirs.as_ref().map_or(Who::Here, |t| t.who);
            let whose = match whose {
                Who::Here => tr!("这里的存档", "Saved here").into(),
                Who::Beside | Who::Folder => whose.name().into(),
                _ => trf!("{} 的存档", "Saved in {}", whose.name()),
            };
            let ring = match is {
                true => BoxShadow::new(px(0.), px(0.), theme::accent()).spread_radius(px(2.5)),
                false => BoxShadow::new(px(0.), px(0.), theme::line()).spread_radius(px(1.)),
            };
            let newer = (*at == newest && !several).then(|| {
                div()
                    .px(px(8.))
                    .rounded_full()
                    .bg(theme::accent())
                    .text_color(gpui::white())
                    .text_size(px(11.5))
                    .line_height(px(19.))
                    .child(tr!("较新", "Newer"))
            });
            div()
                .id(("save", n))
                .w(px(232.))
                .px(px(18.))
                .py(px(15.))
                .rounded(px(14.))
                .bg(theme::key())
                .shadow(vec![ring])
                .cursor_pointer()
                .flex()
                .flex_col()
                .gap(px(4.))
                .on_click(cx.listener(move |board, _, _, cx| {
                    if let Some(which) = &mut board.which {
                        which.picked = n;
                    }
                    cx.notify();
                }))
                .child(
                    div()
                        .text_size(px(15.))
                        .line_height(px(21.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(SharedString::from(whose)),
                )
                .child(
                    div()
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(13.5))
                        .line_height(px(20.))
                        .text_color(theme::dim())
                        .child(when::say(when::clock(*at), now))
                        .children(newer),
                )
        });
        let text = |words: SharedString, large: f32| {
            div()
                .max_w(px(660.))
                .text_center()
                .text_size(px(large))
                .line_height(px((large * 1.5).round()))
                .text_color(theme::dim())
                .child(words)
        };
        let words = trf!(
            "「{}」在不同的地方都往下玩过，只能接着其中一份玩。",
            "You played “{}” in more than one place. Choose the save to continue with.",
            which.name
        );
        layer()
            .bg(theme::ground())
            .rounded_b(px(round(self.size)))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(
                div()
                    .h(px(HIGH))
                    .w(px(HIGH * ratio))
                    .child(cover.size_full()),
            )
            .child(
                title(30.)
                    .mt(px(20.))
                    .child(tr!("用哪个存档？", "Which save?")),
            )
            .child(text(words.into(), 15.).mt(px(8.)))
            .child(
                div()
                    .mt(px(24.))
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(16.))
                    .children(cards),
            )
            .child(
                div()
                    .mt(px(26.))
                    .flex()
                    .gap(px(10.))
                    .child(
                        main(
                            "use",
                            parts::play,
                            tr!("用这份", "Use This Save"),
                            On::Library,
                        )
                        .on_click(cx.listener(|b, _, _, cx| b.take_picked(cx))),
                    )
                    .child(
                        other(
                            "not",
                            parts::close,
                            Some(tr!("先不玩", "Not Now").into()),
                            On::Library,
                        )
                        .on_click(cx.listener(|b, _, _, cx| b.close_which(cx))),
                    ),
            )
            .child(
                text(
                    tr!(
                        "没选的也会留着，在设置的「存档」里可以找到。",
                        "The others are kept. You can find them in Settings, under Saves."
                    )
                    .into(),
                    13.,
                )
                .mt(px(20.)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
impl Board {
    /// Whose save is picked. None is the one that is here.
    pub fn which_is_picked(&self) -> Option<Who> {
        let which = self.which.as_ref()?;
        which.saves[which.picked].0.as_ref().map(|t| t.who)
    }

    /// For a picture of it.
    pub fn pretends_to_differ(&mut self, cx: &mut Context<Self>) {
        let (now, game) = (when::now(), self.game().unwrap());
        let newer = crate::share::tests::newer(now - 2 * 86_400, now - 3 * 3_600);
        self.settle(game, newer, Then::Room, cx);
    }
}
