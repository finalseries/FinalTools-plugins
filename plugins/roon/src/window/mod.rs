//! The window: on the left what plays, always; on the right what plays next, and in its place what was searched for. It is
//! as wide as both or as the left one alone. In FinalTools' panel it is drawn by [`panel`], with the words of the song, and
//! what is searched for is typed in FinalTools' input box.
//!
//! Nothing here speaks with the server. What there is to show is in [`Player`] and [`Finder`], and each change of them
//! comes as [`Board::changed`].

mod covers;
pub mod icons;
mod list;
mod now;
mod over;
mod panel;
mod parts;
pub mod theme;
mod tube;
mod words;

#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    canvas, div, px, size, Bounds, Context, Entity, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollHandle, Subscription, Task,
    UniformListScrollHandle, Window,
};
use line_field::{Field, Said};

use crate::finder::{Act, Entry, Finder, Section, Told};
use crate::kept::{Look, Source};
use crate::keys::Press;
use crate::link::{Order, Side};
use crate::player::{Picture, Player, View};
use crate::queue::Queued;
use crate::zones::Again;
use crate::{lock, Bell, Running};
use covers::Covers;
pub use panel::{Place, PANEL};
use theme::Tint;

pub const WIDE: f32 = 760.;
pub const SMALL: f32 = 320.;
pub const HIGH: f32 = 500.;
/// Narrower than this there is no room for the list.
const LEAST: f32 = 560.;
/// After the last letter, until it is searched for.
const PAUSE: Duration = Duration::from_millis(400);
/// YouTube counts what it is asked, and refuses all for a while when it is too much.
const LONGER: Duration = Duration::from_millis(700);
/// How long something is said.
const SAID: Duration = Duration::from_secs(3);
/// From here on a press on the volume is no click any more.
const MOVED: f32 = 3.;

/// What is on top of the rest.
#[derive(Clone)]
enum Over {
    /// Where to play.
    Devices,
    More,
    /// What can be done with something that was found, at this place.
    Entry(Box<Entry>, Point<Pixels>),
}

/// What is held with the pointer.
enum Held {
    /// The bar of this song, and the part of it.
    Song(u64, f32),
    Volume {
        /// The zone it is in, unless that is the one that is shown.
        zone: Option<String>,
        output: String,
        place: Bounds<Pixels>,
        from: Point<Pixels>,
        moved: bool,
    },
}

/// What the keys act on, from the same list as the buttons on screen.
#[derive(Default)]
enum Rows {
    #[default]
    Empty,
    Queued(Vec<(u64, u64)>),
    Entries(Arc<Vec<Entry>>),
}

impl Rows {
    fn len(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::Queued(items) => items.len(),
            Self::Entries(entries) => entries.len(),
        }
    }

    /// Keep the chosen item if it moved, including its whole way through the search.
    fn chosen(&self, previous: &Self, n: usize) -> Option<usize> {
        fn locate<T: PartialEq>(rows: &[T], old: &[T], n: usize) -> Option<usize> {
            let item = old.get(n)?;
            if rows.get(n) == Some(item) {
                Some(n)
            } else {
                rows.iter().position(|row| row == item)
            }
        }
        match (self, previous) {
            (Self::Entries(rows), Self::Entries(old)) => locate(rows, old, n),
            (Self::Queued(rows), Self::Queued(old)) => locate(rows, old, n),
            _ => None,
        }
    }
}

pub struct Board {
    player: Arc<Mutex<Player>>,
    finder: Finder,
    covers: Covers,
    /// Of the connection the covers were asked for by.
    losses: u64,
    /// What was searched for was there.
    source: Source,
    search: Entity<Field>,
    address: Entity<Field>,
    /// The place of the keys while there is no field.
    own: FocusHandle,
    /// Counts what is typed, so that only the last is searched for.
    typed: u64,
    /// Searched for once there is a zone to play it in.
    waits: Option<String>,
    /// The hotkeys are shown, and the one that is being set.
    keys: bool,
    setting: Option<Press>,
    wrong: Option<&'static str>,
    over: Option<Over>,
    held: Option<Held>,
    /// The rows that are there, as they were drawn last, and the one that is chosen.
    rows: Rows,
    chosen: Option<usize>,
    toast: Option<Told>,
    toasts: u64,
    /// Where the bars were drawn.
    song_bar: Rc<Cell<Bounds<Pixels>>>,
    follows: Option<Task<()>>,
    sections: ScrollHandle,
    list: UniformListScrollHandle,
    /// How wide it is with the list.
    wide: f32,
    /// It is in FinalTools' panel.
    panel: Option<panel::Panel>,
    /// It is in front of all other windows.
    front: bool,
    _kept: Vec<Subscription>,
}

impl Board {
    pub fn new(
        running: Running,
        bell: Bell,
        place: Rc<Cell<Option<Bounds<Pixels>>>>,
        panel: Option<Place>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Board {
        let search =
            |cx: &mut Context<Field>| Field::new("", "搜索音乐", 13., theme::field, cx).spaceless();
        let search = cx.new(search);
        let address = cx.new(|cx| Field::new("", "地址，例如 192.168.1.10", 13., theme::field, cx));
        let mut kept = vec![
            cx.subscribe_in(&search, window, Self::said),
            cx.subscribe_in(&address, window, Self::address_said),
        ];
        if panel.is_none() {
            kept.push(cx.observe_window_bounds(window, move |board, window, cx| {
                place.set(Some(window.bounds()));
                let wide = f32::from(window.viewport_size().width);
                if wide >= LEAST {
                    board.wide = wide;
                }
                if wide < LEAST {
                    // Nobody would see what the keys are taken for.
                    (board.setting, board.wrong) = (None, None);
                }
                board.looks(wide < LEAST);
                board.focus(window, cx);
                cx.notify();
            }));
        }
        let (look, source) = {
            let player = lock(&running.player);
            (player.look(), player.source())
        };
        let mut board = Board {
            finder: Finder::new(running.orders, bell),
            player: running.player,
            covers: Covers::default(),
            losses: 0,
            source,
            search,
            address,
            own: cx.focus_handle(),
            typed: 0,
            waits: None,
            keys: false,
            setting: None,
            wrong: None,
            over: None,
            held: None,
            rows: Rows::Empty,
            chosen: None,
            toast: None,
            toasts: 0,
            song_bar: Rc::default(),
            follows: None,
            sections: ScrollHandle::new(),
            list: UniformListScrollHandle::new(),
            wide: WIDE,
            front: look.front,
            panel: panel.map(|place| panel::Panel::new(place, look.lyrics)),
            _kept: kept,
        };
        board.heard((Vec::new(), Vec::new()), window, cx);
        if board.panel.is_some() {
            window.focus(&board.own, cx);
        }
        board
    }

    fn player(&self) -> MutexGuard<'_, Player> {
        lock(&self.player)
    }

    fn looks(&self, small: bool) {
        let mut player = self.player();
        let look = player.look();
        player.set_look(Look { small, ..look });
    }

    fn is_small(window: &Window) -> bool {
        f32::from(window.viewport_size().width) < LEAST
    }

    /// To the field that is there.
    fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let to = match () {
            () if self.panel.is_some() => self.own.clone(),
            () if Self::is_small(window) || self.setting.is_some() => self.own.clone(),
            () if self.keys || self.player().shown().is_some() => self.search.focus_handle(cx),
            () if matches!(self.player().view(), View::Found { .. }) => {
                self.address.focus_handle(cx)
            }
            () => self.own.clone(),
        };
        if !to.is_focused(window) {
            window.focus(&to, cx);
        }
    }

    /// Something changed at the server, or in what was found.
    pub fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let news = {
            let mut player = self.player();
            (player.take_pictures(), player.take_told())
        };
        self.heard(news, window, cx);
    }

    /// The same with what came for all windows there are.
    pub fn heard(
        &mut self,
        (pictures, told): (Vec<Picture>, Vec<Told>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (losses, wanted, look) = {
            let player = self.player();
            let playing = player.shown().and_then(|z| z.playing.as_ref());
            let wanted = playing.and_then(|p| p.image.clone());
            let live = player.live().is_some();
            (player.losses(), wanted.map(|w| (w, live)), player.look())
        };
        if self.panel.is_none() && self.front != look.front {
            // It was chosen in the panel.
            self.front = look.front;
            crate::win::front(window, look.front);
        }
        self.follow_source();
        if self.losses != losses {
            self.losses = losses;
            self.covers.lost();
        }
        for picture in pictures {
            self.read(picture, window, cx);
        }
        match wanted {
            None => {
                self.covers.want(None);
                let_go_of(self.covers.show(None), window);
            }
            Some((key, true)) => {
                if let Some(ask) = self.covers.want(Some(&key)) {
                    let side = Side::Large;
                    self.player().order(Order::Picture { key, side, ask });
                }
            }
            Some(_) => {}
        }
        for told in told.into_iter().chain(self.finder.told()) {
            self.say(told, cx);
        }
        self.search_if_waiting();
        if self.panel.is_none() {
            self.focus(window, cx);
        }
        cx.notify();
    }

    /// A cover came: it is made what is drawn, on another thread.
    fn read(
        &mut self,
        (key, side, ask, picture): Picture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |board, cx| match side {
            Side::Large => {
                let of = key.clone();
                let large = async move { covers::large(of, &picture?) };
                let large = executor.spawn(large).await;
                let _ = board.update_in(cx, |board, window, cx| {
                    // A song later, it is the wrong one.
                    if board.covers.wanted(&key, ask) {
                        let_go_of(board.covers.show(large), window);
                        cx.notify();
                    }
                });
            }
            Side::Small => {
                let small = async move { covers::small(&picture?) };
                let small = executor.spawn(small).await;
                let _ = board.update_in(cx, |board, window, cx| {
                    let_go_of(board.covers.came(key, ask, small), window);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn tint(&self) -> Tint {
        theme::tint(self.covers.large().and_then(|l| l.hue))
    }

    fn say(&mut self, told: Told, cx: &mut Context<Self>) {
        self.toasts += 1;
        let number = self.toasts;
        self.toast = Some(told);
        cx.spawn(async move |board, cx| {
            cx.background_executor().timer(SAID).await;
            let _ = board.update(cx, |board, cx| {
                if board.toasts == number {
                    board.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// `text` was typed after the plug-in's keyword.
    pub fn enter(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = crate::zones::clean(text);
        if text.is_empty() {
            return;
        }
        self.widen(window, cx);
        self.search.update(cx, |field, cx| field.set(&text, cx));
        self.search_for(text, cx);
    }

    fn search_for(&mut self, text: String, cx: &mut Context<Self>) {
        self.typed += 1;
        (self.keys, self.setting, self.over) = (false, None, None);
        self.waits = Some(text);
        self.search_if_waiting();
        cx.notify();
    }

    fn search_if_waiting(&mut self) {
        let output = self.player().output().map(String::from);
        let Some(output) = output else { return };
        if let Some(text) = self.waits.take() {
            self.chosen = None;
            self.sections.set_offset(Point::default());
            self.finder.search(&text, &output);
        }
    }

    fn said(
        &mut self,
        field: &Entity<Field>,
        said: &Said,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = crate::zones::clean(field.read(cx).text());
        match said {
            Said::Changed if text.is_empty() => self.clear_search(),
            Said::Changed => self.search_soon(text, cx),
            Said::Enter => self.entered(text, cx),
            Said::Space => self.play_or_pause(),
            Said::Up => self.choose(-1, cx),
            Said::Down => self.choose(1, cx),
            Said::Escape => self.escape(window, cx),
            Said::Tab => {}
            Said::Lines => {
                let text = "一次只能搜索一行文字".into();
                self.say(Told { text, wrong: true }, cx);
            }
        }
        cx.notify();
    }

    /// `text` is searched for once nothing more is typed.
    fn search_soon(&mut self, text: String, cx: &mut Context<Self>) {
        self.typed += 1;
        // Enter is for what is typed now.
        self.chosen = None;
        let number = self.typed;
        let pause = match self.player().source() {
            Source::YouTube => LONGER,
            Source::Roon => PAUSE,
        };
        cx.spawn(async move |board, cx| {
            cx.background_executor().timer(pause).await;
            let _ = board.update(cx, |board, cx| {
                if board.typed == number {
                    board.search_for(text, cx);
                }
            });
        })
        .detach();
    }

    /// Enter, with `text` in the field.
    fn entered(&mut self, text: String, cx: &mut Context<Self>) {
        match self.chosen.filter(|&n| n < self.rows.len()) {
            Some(n) => self.enter_row(n, cx),
            None if text.is_empty() => self.play_or_pause(),
            None => {
                let found = self.finder.found();
                let same = found.is_some_and(|f| f.text == text && !f.failed);
                if !same && self.waits.as_ref() != Some(&text) {
                    self.search_for(text, cx);
                }
            }
        }
    }

    fn address_said(
        &mut self,
        field: &Entity<Field>,
        said: &Said,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = crate::zones::clean(field.read(cx).text());
        match said {
            Said::Enter if !text.is_empty() => self.player().order(Order::Address(text)),
            Said::Escape => self.escape(window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// One thing back each time, and the window at last.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setting.take().is_some() || self.over.take().is_some() {
            self.wrong = None;
        } else if self.keys {
            self.keys = false;
        } else if self.finder.back() {
            self.chosen = None;
        } else if !self.search.read(cx).text().is_empty() || self.finder.found().is_some() {
            self.leave_search(cx);
        } else if self.panel.is_none() {
            window.remove_window();
        }
        self.focus(window, cx);
        cx.notify();
    }

    fn clear_search(&mut self) {
        self.typed += 1;
        self.waits = None;
        self.chosen = None;
        self.finder.clear();
    }

    fn leave_search(&mut self, cx: &mut Context<Self>) {
        self.clear_search();
        self.search.update(cx, |field, cx| field.set("", cx));
    }

    fn choose(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.rows.len();
        self.chosen = match self.chosen {
            _ if count == 0 => None,
            None if by > 0 => Some(0),
            None | Some(0) if by < 0 => None,
            Some(n) => Some(n.saturating_add_signed(by).min(count - 1)),
            None => None,
        };
        if let Some(n) = self.chosen {
            self.show_row(n);
        }
        cx.notify();
    }

    /// A row that was chosen with the keys, and then Enter: a list opens, all else plays.
    fn enter_row(&mut self, n: usize, cx: &mut Context<Self>) {
        match &self.rows {
            Rows::Empty => {}
            Rows::Queued(items) => {
                let (ask, item) = items[n];
                self.player().play_from(ask, item);
            }
            Rows::Entries(entries) => {
                let entries = entries.clone();
                if entries[n].opens {
                    self.open(&entries[n], cx);
                } else {
                    self.act(&entries[n], Act::Now, cx);
                }
            }
        }
    }

    fn open(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        let output = self.player().output().map(String::from);
        if let Some(output) = output {
            self.chosen = None;
            self.list = UniformListScrollHandle::new();
            self.finder.open(entry, &output);
        }
        cx.notify();
    }

    fn open_all(&mut self, section: &Section, cx: &mut Context<Self>) {
        let output = self.player().output().map(String::from);
        if let Some(output) = output {
            self.chosen = None;
            self.list = UniformListScrollHandle::new();
            self.finder.open_all(section, &output);
        }
        cx.notify();
    }

    fn act(&mut self, entry: &Entry, act: Act, cx: &mut Context<Self>) {
        self.over = None;
        let output = self.player().output().map(String::from);
        if let Some(output) = output {
            self.finder.act(entry, act, &output);
        }
        cx.notify();
    }

    fn play_or_pause(&self) {
        let player = self.player();
        if let Some(what) = player.live().and_then(|z| z.main()) {
            player.control(what);
        }
    }

    fn skip(&self, back: bool) {
        let player = self.player();
        let may = player
            .live()
            .is_some_and(|z| if back { z.previous } else { z.next });
        if may {
            player.control(if back { "previous" } else { "next" });
        }
    }

    fn widen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if Self::is_small(window) {
            self.fold(window, cx);
        }
    }

    /// With the list, or without.
    fn fold(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.over = None;
        let high = window.viewport_size().height;
        let wide = if Self::is_small(window) {
            self.wide
        } else {
            SMALL
        };
        window.resize(size(px(wide), high));
        cx.notify();
    }

    fn front(&mut self, window: &Window, cx: &mut Context<Self>) {
        let look = {
            let mut player = self.player();
            let look = player.look();
            let front = !look.front;
            player.set_look(Look { front, ..look });
            front
        };
        if self.panel.is_none() {
            self.front = look;
            crate::win::front(window, look);
        }
        self.over = None;
        cx.notify();
    }

    /// The words over FinalTools' input box, or none. Whoever switches them on is told what that sends.
    fn lyrics(&mut self, cx: &mut Context<Self>) {
        {
            let mut player = self.player();
            let look = player.look();
            let lyrics = !look.lyrics;
            player.set_look(Look { lyrics, ..look });
        }
        self.over = None;
        cx.notify();
    }

    /// Keys that work wherever the caret is.
    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if let Some(press) = self.setting {
            cx.stop_propagation();
            self.set_key(press, k, window, cx);
            return;
        }
        let (ctrl, shift) = (k.modifiers.control, k.modifiers.shift);
        if k.modifiers.alt || k.modifiers.platform {
            return;
        }
        // With no field.
        let own = self.own.is_focused(window);
        match (ctrl, k.key.as_str()) {
            (true, "p") if !e.is_held => self.play_or_pause(),
            (true, "b") => self.skip(true),
            (true, "n") => self.skip(false),
            (true, "f") => {
                self.widen(window, cx);
                self.keys = false;
                self.focus(window, cx);
                self.search.update(cx, |field, cx| field.select_all(cx));
            }
            (true, "w") => window.remove_window(),
            (true, "m") if shift => self.fold(window, cx),
            (false, "space" | "enter") if own && !e.is_held => self.play_or_pause(),
            (false, "escape") if own => self.escape(window, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn set_key(
        &mut self,
        press: Press,
        k: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = k.modifiers;
        let plain = !(mods.control || mods.alt || mods.shift || mods.platform);
        let keys = self.player().keys().map(|k| k.0.clone());
        let Some(keys) = keys else { return };
        let new = match k.key.as_str() {
            "escape" if plain => {
                (self.setting, self.wrong) = (None, None);
                self.focus(window, cx);
                return cx.notify();
            }
            "backspace" | "delete" if plain => String::new(),
            key => match over::combo(&mods, key) {
                Ok(combo) => combo,
                Err(why) => {
                    self.wrong = Some(why);
                    return cx.notify();
                }
            },
        };
        let others = Press::ALL.into_iter().filter(|p| *p != press);
        if !new.is_empty() && others.into_iter().any(|p| keys.of(p) == new) {
            self.wrong = Some("这个已经用在别的操作上了");
            return cx.notify();
        }
        self.player().set_key(press, new);
        (self.setting, self.wrong) = (None, None);
        self.focus(window, cx);
        cx.notify();
    }

    fn moved(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(held) = &mut self.held else { return };
        if e.pressed_button != Some(MouseButton::Left) {
            // It was let go of outside.
            return self.let_go(e.position, cx);
        }
        let bar = self.song_bar.get();
        match held {
            Held::Song(_, part) => *part = parts::part(bar, e.position),
            Held::Volume {
                zone,
                output,
                place,
                from,
                moved,
            } => {
                *moved |= f32::from(e.position.x - from.x).abs() > MOVED;
                if *moved {
                    let (zone, output) = (zone.clone(), output.clone());
                    let part = parts::part(*place, e.position).into();
                    self.player().hold_in(zone.as_deref(), &output, part);
                    self.follow(window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Hears where the pointer goes, also over what is on top.
    fn pointer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let moves = me.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase.bubble() {
                        moves.update(cx, |board, cx| board.moved(e, window, cx));
                    }
                });
                // Before what was pressed hears of it, and keeps it to itself.
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase.capture() {
                        me.update(cx, |board, cx| {
                            if e.button == MouseButton::Left {
                                board.let_go(e.position, cx);
                            }
                            // A press beside the field is not to take the keys from it.
                            board.focus(window, cx);
                        });
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    fn let_go(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        match self.held.take() {
            Some(Held::Song(song, part)) => {
                let player = self.player();
                let length = player.shown().and_then(|z| z.playing.as_ref()?.length);
                if let Some(length) = length {
                    player.seek(song, (length * f64::from(part)) as i32);
                }
            }
            Some(Held::Volume { moved: true, .. }) => self.player().let_go(),
            // A click is one step, to the side it is on.
            Some(Held::Volume {
                zone,
                output,
                place,
                ..
            }) => {
                let mut player = self.player();
                let zones = player.view().zones();
                let volume = zones.and_then(|z| z.output(&output)?.volume.as_ref());
                if let Some(now) = volume.and_then(|v| v.part()) {
                    let up = f64::from(parts::part(place, at)) > now;
                    player.nudge_in(zone.as_deref(), &output, up);
                }
            }
            None => return,
        }
        cx.notify();
    }

    /// While the volume is held, it goes on towards where it is.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.follows.is_some() {
            return;
        }
        self.follows = Some(cx.spawn_in(window, async move |board, cx| loop {
            let timer = cx.background_executor().timer(Duration::from_millis(60));
            timer.await;
            let goes_on = board.update(cx, |board, _| {
                let mut player = board.player();
                player.follow();
                let holds = player.holds();
                drop(player);
                if !holds {
                    board.follows = None;
                }
                holds
            });
            if !matches!(goes_on, Ok(true)) {
                return;
            }
        }));
    }

    /// The small covers of these, those that are not there yet asked for.
    fn small(&mut self, key: Option<&String>) -> Option<Arc<gpui::RenderImage>> {
        let key = key?;
        let live = self.player().live().is_some();
        if !live {
            // Nobody could be asked, and it is not to be taken for asked.
            return self.covers.there(key);
        }
        let (picture, ask) = self.covers.small(key);
        if let Some(ask) = ask {
            let (key, side) = (key.clone(), Side::Small);
            self.player().order(Order::Picture { key, side, ask });
        }
        picture
    }
}

/// The window keeps what it drew until it is told.
fn let_go_of(pictures: Vec<Arc<gpui::RenderImage>>, window: &mut Window) {
    for picture in pictures {
        let _ = window.drop_image(picture);
    }
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.covers.next_frame();
        if self.panel.is_some() {
            return self.in_panel(window, cx).into_any_element();
        }
        let small = Self::is_small(window);
        let over = self.over(window, cx);
        let toast = self.toast(small);
        let now = self.now(small, cx).into_any_element();
        let beside = (!small).then(|| self.beside(cx).into_any_element());
        div()
            .id("window")
            .group("window")
            .relative()
            .size_full()
            .flex()
            .overflow_hidden()
            .bg(theme::base())
            .text_color(theme::text())
            .text_size(px(13.))
            .font_family("Microsoft YaHei UI")
            .cursor_default()
            .track_focus(&self.own)
            .on_key_down(cx.listener(Self::key))
            .child(self.pointer(cx))
            .child(now)
            .children(beside)
            .children(over)
            .children(toast)
            .into_any_element()
    }
}
