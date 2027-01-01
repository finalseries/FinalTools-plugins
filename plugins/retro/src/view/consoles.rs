//! The consoles that there are games of, each a shelf to choose from. While there is none of another console yet: how it comes here.

use gpui::prelude::*;
use gpui::{
    canvas, div, fill, linear_color_stop, linear_gradient, point, px, size, AnyElement, Bounds,
    BoxShadow, ClickEvent, Context, Corners, Div, FontWeight, Stateful, Window,
};
use lang::{tr, trf};

use std::time::Duration;

use super::pages::{title, DISPLAY};
use super::parts::{self, icon, main, On};
use super::stage::{layer, night, round};
use super::{theme, Board, Game, Page};
use crate::esde;
use crate::kept::Face;

/// How often it is looked whether the person did what is asked of them.
const AGAIN: Duration = Duration::from_secs(3);

/// How many shelves stand side by side, and how large one is. A few are larger, in the middle of the page.
const ACROSS: usize = 4;
const SMALL: (f32, f32) = (208., 148.);
const LARGE: (f32, f32) = (272., 194.);
const FEW: usize = 3;
const GAP: f32 = 20.;
const ROUND: f32 = 20.;

pub struct Shelf {
    /// All of the console's name. Only this tells one from another.
    pub name: String,
    pub games: Vec<usize>,
}

/// A console as people say it: whoever made it goes without saying, and so do its other names.
pub fn short(name: &str) -> &str {
    let name = name.split_once(" (").map_or(name, |(name, _)| name);
    let makers = ["Sony ", "Microsoft "];
    makers
        .iter()
        .find_map(|m| name.strip_prefix(m))
        .unwrap_or(name)
}

impl Game {
    /// The console it is for.
    pub fn console(&self) -> &str {
        match &self.found.away {
            Some(away) => &away.console,
            None if self.found.shape == (240, 160) => "Game Boy Advance",
            None => "Game Boy",
        }
    }
}

impl Board {
    /// All consoles, the one with the most games first. In each the game that was played last is the first.
    pub fn shelves(&self) -> Vec<Shelf> {
        let mut shelves: Vec<Shelf> = Vec::new();
        for (n, game) in self.games.iter().enumerate() {
            let name = game.console();
            match shelves.iter_mut().find(|s| s.name == name) {
                Some(shelf) => shelf.games.push(n),
                None => shelves.push(Shelf {
                    name: name.into(),
                    games: vec![n],
                }),
            }
        }
        shelves.sort_by(|a, b| {
            let by = |s: &Shelf| (std::cmp::Reverse(s.games.len()), short(&s.name).to_owned());
            by(a).cmp(&by(b)).then_with(|| a.name.cmp(&b.name))
        });
        shelves
    }

    /// What a console is called here: all of its name only where another one would be called the same.
    pub fn called<'a>(&self, name: &'a str) -> &'a str {
        let mut all = self.games.iter().map(Game::console);
        match all.any(|n| n != name && short(n) == short(name)) {
            true => name,
            false => short(name),
        }
    }

    /// Whether there is no game of another console yet.
    pub fn is_bare(&self) -> bool {
        !self.games.iter().any(Game::is_away)
    }

    pub fn open_consoles(&mut self, cx: &mut Context<Self>) {
        (self.page, self.menu, self.said) = (Page::Consoles, false, None);
        // Whoever comes back from a console is where it was.
        let was = self.only.take();
        let was = was.and_then(|name| self.shelves().iter().position(|s| s.name == name));
        self.shelf = was.unwrap_or(0);
        self.shelves_at.scroll_to_item(self.shelf);
        self.look_for_games();
        // What the person puts into the folders is seen here by itself.
        self.checks = cx.spawn(async move |board, cx| loop {
            cx.background_executor().timer(AGAIN).await;
            let goes = board.update(cx, |board, _| {
                let goes = board.page == Page::Consoles;
                if goes && board.is_bare() && board.done {
                    board.look_for_games();
                }
                goes
            });
            if !goes.unwrap_or(false) {
                return;
            }
        });
        self.changed(cx);
    }

    pub fn close_consoles(&mut self, cx: &mut Context<Self>) {
        self.page = Page::Wall;
        self.changed(cx);
    }

    /// The games of one console.
    pub fn open_shelf(&mut self, name: String, cx: &mut Context<Self>) {
        self.only = Some(name);
        (self.page, self.picked) = (Page::Results, 0);
        self.find();
        self.changed(cx);
    }

    pub fn open_outside(&mut self, what: &str, cx: &mut Context<Self>) {
        if !self.test && !esde::open(what) {
            self.say(|| tr!("没能打开", "Couldn’t open it"), cx);
        }
    }

    /// Opens the folder for games, which is made for whoever has none.
    fn open_roms(&mut self, cx: &mut Context<Self>) {
        match self.roms.clone() {
            Some(roms) => self.open_outside(&roms.to_string_lossy(), cx),
            None => self.make_folder(cx),
        }
    }

    pub fn key_consoles(&mut self, key: &str, cx: &mut Context<Self>) {
        if matches!(key, "escape" | "backspace") {
            return self.close_consoles(cx);
        }
        if self.is_bare() {
            if key == "enter" {
                self.open_roms(cx);
            }
            return;
        }
        let mut shelves = self.shelves();
        let across = if shelves.len() <= FEW { FEW } else { ACROSS } as isize;
        let step = match key {
            "left" => -1,
            "right" => 1,
            "up" => -across,
            "down" => across,
            "enter" if self.shelf < shelves.len() => {
                return self.open_shelf(shelves.swap_remove(self.shelf).name, cx);
            }
            _ => return,
        };
        let next = self.shelf as isize + step;
        if (0..shelves.len() as isize).contains(&next) {
            self.shelf = next as usize;
            self.shelves_at.scroll_to_item(self.shelf);
        }
        cx.notify();
    }

    pub fn consoles(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let page = match self.is_bare() {
            true if !self.looked && self.games.is_empty() => layer(),
            true => self.bare_page(cx),
            false => self.shelves_page(window, cx),
        };
        layer()
            .bg(theme::ground())
            .rounded_b(px(round(self.size)))
            .child(page)
            .child(
                back("back").on_click(cx.listener(|b, _: &ClickEvent, _, cx| b.close_consoles(cx))),
            )
            .into_any_element()
    }

    fn shelves_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let shelves = self.shelves();
        let few = shelves.len() <= FEW;
        self.shelf = self.shelf.min(shelves.len().saturating_sub(1));
        let large = if few { LARGE } else { SMALL };
        let mut all = Vec::new();
        for (n, shelf) in shelves.into_iter().enumerate() {
            let art = self.shelf_art(&shelf, large, window);
            let on = n == self.shelf;
            let ring = vec![
                BoxShadow::new(px(0.), px(0.), theme::accent()).spread_radius(px(5.5)),
                BoxShadow::new(px(0.), px(0.), theme::ground()).spread_radius(px(2.5)),
            ];
            let count = trf!(
                zh: ("{} 个游戏", shelf.games.len()),
                en: ("{}", lang::count(shelf.games.len(), "game", "games"))
            );
            let called = self.called(&shelf.name).to_owned();
            let name = shelf.name;
            all.push(
                div()
                    .id(("shelf", n))
                    .w(px(large.0))
                    .flex_none()
                    .cursor_pointer()
                    .active(|d| d.opacity(0.8))
                    .on_click(cx.listener(move |board, _: &ClickEvent, _, cx| {
                        board.shelf = n;
                        board.open_shelf(name.clone(), cx);
                    }))
                    .child(
                        div()
                            .w(px(large.0))
                            .h(px(large.1))
                            .rounded(px(ROUND))
                            .when(on, |d| d.shadow(ring))
                            .child(art),
                    )
                    .child(
                        div()
                            .mt(px(12.))
                            .px(px(4.))
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .child(called),
                    )
                    .child(
                        div()
                            .px(px(4.))
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(theme::dim())
                            .child(count),
                    ),
            );
        }
        let list = div()
            .id("shelves")
            .absolute()
            .left(px(32.))
            .right(px(32.))
            .top(px(78.))
            .bottom_0()
            .px(px(12.))
            .pt(px(12.))
            .pb(px(28.))
            .flex()
            .flex_wrap()
            .gap(px(GAP))
            .overflow_y_scroll()
            .track_scroll(&self.shelves_at)
            .when(few, |d| {
                d.gap(px(28.)).justify_center().items_center().pb(px(66.))
            })
            .when(!few, |d| d.content_start())
            .children(all);
        layer()
            .child(list)
            .child(
                title(26.)
                    .absolute()
                    .left(px(76.))
                    .top(px(25.))
                    .child(tr!("主机", "Consoles")),
            )
            .when(self.roms.is_some(), |d| {
                let words = Some(tr!("打开游戏文件夹", "Open Games Folder").into());
                let button = parts::other("roms", parts::folder, words, On::Library)
                    .on_click(cx.listener(|b, _, _, cx| b.open_roms(cx)));
                d.child(div().absolute().right(px(28.)).top(px(20.)).child(button))
            })
    }

    /// Up to three of its covers, on a ground with a little of the colour of the first.
    fn shelf_art(&mut self, shelf: &Shelf, large: (f32, f32), window: &mut Window) -> AnyElement {
        let scale = window.scale_factor();
        let has = |n: &&usize| {
            let away = self.games[**n].found.away.as_ref();
            away.is_none_or(|a| a.art.is_some())
        };
        let mut games: Vec<usize> = shelf.games.iter().filter(has).take(3).copied().collect();
        // Without ES-DE there are no covers at all. One card then says the name of a game, as it does on the wall.
        let mut name = None;
        if games.is_empty() {
            games.extend(shelf.games.first());
            name = games.first().map(|n| self.games[*n].found.name.clone());
        }
        let mut color = theme::blank();
        let mut covers = Vec::new();
        for (n, game) in games.iter().enumerate() {
            let of = self.face(*game, Face::Cover);
            let most = match n {
                0 => (large.0 * 0.6, large.1 * 0.76),
                _ => (large.0 * 0.5, large.1 * 0.6),
            };
            let ratio = self.games[*game].ratio();
            let high = most.1.min(most.0 / ratio);
            let wide = high * ratio;
            let image = self.faces.get(&of, high * scale, window);
            if n == 0 {
                if let Some(picture) = self.faces.picture(&of) {
                    color = night(&picture);
                }
            }
            // The first is in the middle, and the others look out from behind it.
            let aside = (large.0 * 0.28).min((large.0 - wide) / 2. - 12.);
            let aside = [0., -aside, aside][n];
            covers.push((aside, wide, high, image));
        }
        let blank = theme::blank();
        let name = name.zip(covers.first()).map(|(name, (_, wide, high, _))| {
            div()
                .w(px(*wide))
                .max_h(px(*high))
                .px(px(10.))
                .overflow_hidden()
                .text_center()
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(theme::dim())
                .child(gpui::SharedString::from(name))
        });
        let art = canvas(
            |_, _, _| {},
            move |whole, (), window, _| {
                let bright = gpui::Hsla {
                    l: (color.l + 0.16).min(0.9),
                    ..color
                };
                let ground = linear_gradient(
                    180.,
                    linear_color_stop(bright, 0.),
                    linear_color_stop(color, 1.),
                );
                window.paint_quad(fill(whole, ground).corner_radii(px(ROUND)));
                let middle = whole.center();
                for (aside, wide, high, image) in covers.into_iter().rev() {
                    let at = point(middle.x + px(aside - wide / 2.), middle.y - px(high / 2.));
                    let bounds = Bounds::new(at, size(px(wide), px(high)));
                    let round = Corners::all(px(8.));
                    window.paint_layer(|window| {
                        let shade = BoxShadow::new(px(0.), px(6.), gpui::black().opacity(0.4));
                        window.paint_drop_shadows(bounds, round, &[shade.blur_radius(px(18.))]);
                        match image {
                            Some(image) => {
                                let _ = window.paint_image(bounds, bounds, round, image, 0, false);
                            }
                            None => window.paint_quad(fill(bounds, blank).corner_radii(round)),
                        }
                    });
                }
            },
        )
        .absolute()
        .size_full();
        div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(art)
            .children(name)
            .into_any_element()
    }

    fn bare_page(&mut self, cx: &mut Context<Self>) -> Div {
        let words = match self.roms {
            Some(_) => tr!("打开游戏文件夹", "Open Games Folder"),
            None => tr!("建一个游戏文件夹", "Create Games Folder"),
        };
        let button = main("next", parts::folder, words, On::Library)
            .on_click(cx.listener(|b, _, _, cx| b.open_roms(cx)));
        // Where there is less room, all of it goes up a little.
        let up = (self.size.1 - own_window::hosted::LARGE.1) * 0.5;
        let more = tr!(
            "也可以自己放：每台主机一个文件夹，比如 PSP 的放进 psp",
            "You can also put games in yourself. Each console has its own folder, such as psp for PSP"
        );
        layer()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .mt(px(84. + up))
                    .w(px(660.))
                    .h(px(168.))
                    .child(self.windows()),
            )
            .child(title(32.).mt(px(34.)).child(tr!(
                "其他主机的游戏，也拖进来",
                "Drag in games for other consoles, too"
            )))
            .child(
                div()
                    .mt(px(8.))
                    .max_w(px(620.))
                    .text_center()
                    .text_size(px(15.5))
                    .line_height(px(23.))
                    .text_color(theme::dim())
                    .child(
                        tr!(
                            "PSP、PS2、NDS 等都可以：会帮你放进对的文件夹，再用电脑上的模拟器打开。",
                            "PSP, PS2, NDS, and more. Each game goes in the right folder and opens in an emulator."
                        ),
                    ),
            )
            .child(div().mt(px(26.)).h(px(44.)).child(button))
            .child(
                div()
                    .mt(px(16.))
                    .text_size(px(12.5))
                    .text_color(theme::dim())
                    .child(more),
            )
    }

    /// The town at dusk, seen through covers of as many shapes as there are consoles.
    fn windows(&mut self) -> AnyElement {
        let (image, ratio) = self.dusk_image();
        const SHAPES: [(f32, f32); 5] = [
            (84., 118.),
            (112., 112.),
            (168., 168.),
            (150., 106.),
            (72., 122.),
        ];
        canvas(
            |_, _, _| {},
            move |whole, (), window, _| {
                let high = whole.size.width / ratio;
                let scene = Bounds::new(
                    point(whole.origin.x, whole.center().y - high * 0.56),
                    size(whole.size.width, high),
                );
                let sum: f32 = SHAPES.iter().map(|s| s.0).sum();
                let gap = (f32::from(whole.size.width) - sum) / (SHAPES.len() - 1) as f32;
                let mut left = whole.origin.x;
                for (wide, high) in SHAPES {
                    let at = point(left, whole.center().y - px(high / 2.));
                    let bounds = Bounds::new(at, size(px(wide), px(high)));
                    let round = Corners::all(px(14.));
                    let shade = BoxShadow::new(px(0.), px(8.), gpui::black().opacity(0.2));
                    window.paint_drop_shadows(bounds, round, &[shade.blur_radius(px(22.))]);
                    let _ = window.paint_image(bounds, scene, round, image.clone(), 0, false);
                    left += px(wide + gap);
                }
            },
        )
        .size_full()
        .into_any_element()
    }
}

/// The way back, at the top on the left.
pub fn back(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .left(px(28.))
        .top(px(24.))
        .size(px(36.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .bg(theme::well())
        .hover(|d| d.bg(theme::well_on()))
        .active(|d| d.opacity(0.75))
        .font_family(DISPLAY)
        .child(icon(parts::back, 18., theme::ink()))
}
