//! The window: on the left what plays, always; on the right what plays next, and in its place what was searched for. It is
//! as wide as both or as the left one alone. In FinalTools' panel it is drawn by [`panel`], with the words of the song, and
//! what is searched for is typed in FinalTools' input box.
//!
//! Nothing here speaks with the server. What there is to show is in [`Player`] and [`Finder`], and each change of them
//! comes as [`Board::changed`].

mod covers;
mod effects;
mod foot;
mod guess;
pub mod icons;
mod list;
mod lists;
mod now;
mod over;
mod panel;
mod parts;
mod save;
mod screens;
mod shine;
mod source;
pub mod theme;
mod tube;
mod tvs;
mod words;

#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    canvas, div, px, size, Animation, AnimationExt, Bounds, Context, Entity, FocusHandle,
    Focusable, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollHandle, Subscription, Task, UniformListScrollHandle, Window,
};
use lang::{tr, trf, Text};
use line_field::{Field, Said};

use crate::finder::{Act, Entry, Finder, Section, Told, QUEUED};
use crate::kept::{Look, Source};
use crate::keys::Press;
use crate::link::{Order, Side};
use crate::phrase::Phrase;
use crate::player::{Picture, Player, View};
use crate::queue::Queued;
use crate::rest::{Now, Rest};
use crate::stage::{Frame as Spot, Stage};
use crate::tube::Picks;
use crate::win::Frame;
use crate::zones::Again;
use crate::{lock, Bell, Running};
use covers::Covers;
pub use panel::Place;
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
/// Whoever only passes over a song with the pointer is faster.
const LOOKS: Duration = Duration::from_millis(100);
/// How long the button of a song that was put into the queue says so.
const ADDED: Duration = Duration::from_millis(1600);
/// How long something is said.
const SAID: Duration = Duration::from_secs(3);

/// How long it takes to unfold and to fold.
const FOLDS: Duration = Duration::from_millis(220);
/// From one step of it to the next. Windows shows no more than one in each of its frames.
const STEP: Duration = Duration::from_millis(5);
/// How long what is in the small window takes to come.
const COMES: Duration = Duration::from_millis(200);
/// It was time to go while the person was at it: until it is looked again.
const BUSY: Duration = Duration::from_secs(2);

/// What a window has that is not in the panel.
pub struct Alone {
    /// None in a test, where it has its size at once.
    pub frame: Option<Frame>,
    /// For one that goes by itself once nothing plays any more.
    pub rest: Option<Rest>,
}

/// On its way from the one width to the other.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fold {
    /// Where it goes to.
    small: bool,
    /// How much of the list is there, from 0 to 1.
    part: f32,
    /// How wide what plays is meanwhile, and the window. What is in it is laid out as with the list all the while.
    left: f32,
    edge: f32,
}

/// Fast at first, and gently to its end.
fn eased(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

fn between(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// What is on top of the rest.
#[derive(Clone)]
enum Over {
    /// Where to play.
    Devices,
    /// The code of a TV that is to be linked.
    Code,
    More,
    /// Whom the words are asked of.
    Sites,
    /// The TV that is to show what plays.
    Screens,
    /// Who signed in.
    Who,
    /// The lists that a song can go into.
    Save,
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
        /// How far from the middle of its knob it was taken.
        off: Pixels,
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
        fn locate<T>(
            rows: &[T],
            old: &[T],
            n: usize,
            is: impl Fn(&T, &T) -> bool,
        ) -> Option<usize> {
            let item = old.get(n)?;
            if rows.get(n).is_some_and(|row| is(row, item)) {
                Some(n)
            } else {
                rows.iter().position(|row| is(row, item))
            }
        }
        match (self, previous) {
            (Self::Entries(rows), Self::Entries(old)) => {
                locate(rows, old, n, Entry::eq).or_else(|| locate(rows, old, n, Entry::is_again))
            }
            (Self::Queued(rows), Self::Queued(old)) => locate(rows, old, n, PartialEq::eq),
            _ => None,
        }
    }
}

/// What the two fields are for.
const SEARCH: Text = Text::new("搜索音乐", "Search music");
const ADDRESS: Text = Text::new("地址，例如 192.168.1.10", "Address, such as 192.168.1.10");

pub struct Board {
    player: Arc<Mutex<Player>>,
    finder: Finder,
    covers: Covers,
    /// Of the connection the covers were asked for by.
    losses: u64,
    /// What was searched for was there.
    source: Source,
    /// Selected external source ID, when `source == Source::External`.
    ext_active: Option<String>,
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
    wrong: Option<Text>,
    over: Option<Over>,
    /// So much of a TV's code is typed.
    code: String,
    /// A song was to go into a list, and this window asked which there are.
    saves: bool,
    /// The number it was asked about with that was seen last, and how many went into lists by then.
    save_seen: u64,
    saved_seen: u64,
    /// So much of the name of a new list is typed.
    naming: Option<String>,
    held: Option<Held>,
    /// The rows that are there, as they were drawn last, and the one that is chosen.
    rows: Rows,
    chosen: Option<usize>,
    toast: Option<Told>,
    toasts: u64,
    shine: shine::Shine,
    /// Where the bars were drawn.
    song_bar: Rc<Cell<Bounds<Pixels>>>,
    follows: Option<Task<()>>,
    /// How far the wheel was turned over a volume and it was no whole step yet.
    turned: f64,
    sections: ScrollHandle,
    list: UniformListScrollHandle,
    /// The person's own lists, which stay there while something is searched for.
    lists: Finder,
    lists_at: UniformListScrollHandle,
    lists_grid: ScrollHandle,
    /// Songs the person may like, the number of their list, whose they are, and those that they do not want.
    guess: Finder,
    guess_at: u64,
    guess_signed: bool,
    /// What was forgotten when it was asked for ([`crate::tube::Standing::forgot`]).
    guess_forgot: u64,
    /// How far Claude was with choosing for them when that was looked at last.
    picks: Picks,
    /// What is known of their taste is there instead.
    tastes: bool,
    guess_list: UniformListScrollHandle,
    unwanted: Vec<Entry>,
    /// What plays next is one line under them.
    folded: bool,
    /// Songs that were put into the queue a moment ago.
    added: Vec<Entry>,
    /// What the person last chose here to play.
    played: Option<Entry>,
    /// What they look at, and when they have done so for long enough.
    looked: Option<Entry>,
    looks: Option<(Entry, Task<()>)>,
    /// The person signs in on a page in the panel, which is there.
    signs: bool,
    /// And something was typed into FinalTools' box meanwhile.
    strays: bool,
    page_was: Option<Spot>,
    /// The film over the cover, and whether it was said that it is seen.
    film: Option<Stage>,
    watched: bool,
    /// There is one in what is drawn just now.
    filmed: bool,
    /// How wide it is with the list.
    wide: f32,
    /// It is in FinalTools' panel.
    panel: Option<panel::Panel>,
    /// It is in front of all other windows.
    front: bool,
    /// Where the window was last, for the next one.
    place: Rc<Cell<Option<Bounds<Pixels>>>>,
    frame: Option<Frame>,
    fold: Option<Fold>,
    folds: Option<Task<()>>,
    rest: Option<Rest>,
    rests: Option<Task<()>>,
    /// Whether the pointer is on the window.
    pointed: Box<dyn Fn() -> bool>,
    _kept: Vec<Subscription>,
    /// What the fields say.
    _heard: [Subscription; 2],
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
        let ([search, address], heard) = Self::fields(window, cx);
        let mut kept = vec![];
        if panel.is_none() {
            kept.push(cx.observe_window_bounds(window, |board, window, cx| {
                // What it passes on its way is no size of its own.
                if board.fold.is_none() {
                    board.sized(window, cx);
                }
            }));
        }
        let (look, source, ext_active, standing) = {
            let player = lock(&running.player);
            (
                player.look(),
                player.source(),
                player.ext_active().map(String::from),
                player.tube(),
            )
        };
        // What was done before is nothing new to this one.
        let standing = standing.unwrap_or_default();
        let mut board = Board {
            lists: Finder::named("finaltools-lists", running.orders.clone(), bell.clone()),
            guess: Finder::named("finaltools-guess", running.orders.clone(), bell.clone()),
            finder: Finder::new(running.orders, bell),
            player: running.player,
            covers: Covers::default(),
            losses: 0,
            source,
            ext_active,
            search,
            address,
            own: cx.focus_handle(),
            typed: 0,
            waits: None,
            keys: false,
            setting: None,
            wrong: None,
            over: None,
            code: String::new(),
            saves: false,
            save_seen: standing.saving.map_or(0, |s| s.ask),
            saved_seen: standing.saved,
            naming: None,
            held: None,
            rows: Rows::Empty,
            chosen: None,
            toast: None,
            toasts: 0,
            shine: shine::Shine::default(),
            song_bar: Rc::default(),
            follows: None,
            turned: 0.,
            sections: ScrollHandle::new(),
            list: UniformListScrollHandle::new(),
            lists_at: UniformListScrollHandle::new(),
            lists_grid: ScrollHandle::new(),
            guess_at: 0,
            guess_signed: false,
            guess_forgot: 0,
            picks: standing.picks,
            tastes: false,
            guess_list: UniformListScrollHandle::new(),
            unwanted: Vec::new(),
            folded: true,
            added: Vec::new(),
            played: None,
            looked: None,
            looks: None,
            signs: false,
            strays: false,
            page_was: None,
            film: None,
            watched: false,
            filmed: false,
            wide: WIDE,
            front: look.front,
            place,
            frame: None,
            fold: None,
            folds: None,
            rest: None,
            rests: None,
            pointed: Box::new(|| false),
            panel: panel.map(|place| panel::Panel::new(place, look.lyrics, source)),
            _kept: kept,
            _heard: heard,
        };
        board.heard((Vec::new(), Vec::new()), window, cx);
        if board.panel.is_some() {
            window.focus(&board.own, cx);
        }
        board
    }

    /// The field for what is searched for and the one for a server's address.
    fn fields(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ([Entity<Field>; 2], [Subscription; 2]) {
        let field = |hint: Text, cx: &mut Context<Field>| {
            Field::new("", hint.s(), 13., theme::field, cx).named(hint.s())
        };
        let search = cx.new(|cx| field(SEARCH, cx).spaceless());
        let address = cx.new(|cx| field(ADDRESS, cx));
        let heard = [
            cx.subscribe_in(&search, window, Self::said),
            cx.subscribe_in(&address, window, Self::address_said),
        ];
        ([search, address], heard)
    }

    /// The interface is in another language. All but this is drawn from what it is about each time.
    pub fn relabel(&mut self, cx: &mut Context<Self>) {
        for (field, hint) in [(&self.search, SEARCH), (&self.address, ADDRESS)] {
            field.update(cx, |f, cx| f.rename(hint.s(), hint.s(), cx));
        }
        if self.source == Source::YouTube {
            for finder in [&self.finder, &self.lists, &self.guess] {
                finder.anew();
            }
            if let Some(Over::Entry(entry, _)) = &mut self.over {
                entry.anew();
            }
        } else {
            self.finder.relabel();
            self.played.iter_mut().for_each(Entry::relabel);
        }
        cx.notify();
    }

    /// It is not in the panel.
    pub fn stands_alone(&mut self, alone: Alone, window: &mut Window, cx: &mut Context<Self>) {
        let Alone { frame, rest } = alone;
        if let Some(frame) = frame {
            self.pointed = Box::new(move || frame.is_pointed());
        }
        (self.frame, self.rest) = (frame, rest);
        self.rest(window, cx);
    }

    /// The person asked for the small window: the time until it goes begins now.
    pub fn begin_rest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rest = self.rest.take().map(|_| Rest::begun());
        self.rest(window, cx);
    }

    /// The small window goes by itself once nothing plays any more, but not while the person is at it.
    fn rest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let small = self.is_small(window);
        let now = Now::of(&self.player());
        let Some(rest) = &mut self.rest else { return };
        self.rests = None;
        if !small {
            // With the list it is there to choose something.
            *rest = Rest::begun();
            return;
        }
        let Some(mut left) = rest.left(now, cx.background_executor().now()) else {
            return;
        };
        if left.is_zero() {
            if self.held.is_none() && !(self.pointed)() {
                return window.remove_window();
            }
            left = BUSY;
        }
        self.rests = Some(cx.spawn_in(window, async move |board, cx| {
            cx.background_executor().timer(left).await;
            let _ = board.update_in(cx, |board, window, cx| board.rest(window, cx));
        }));
    }

    /// It has this place and size now.
    fn sized(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.place.set(Some(window.bounds()));
        let wide = f32::from(window.viewport_size().width);
        if wide >= LEAST {
            self.wide = wide;
        } else {
            // Nobody would see what the keys are taken for.
            (self.setting, self.wrong) = (None, None);
        }
        self.looks(wide < LEAST);
        self.focus(window, cx);
        self.rest(window, cx);
        cx.notify();
    }

    fn player(&self) -> MutexGuard<'_, Player> {
        lock(&self.player)
    }

    fn looks(&self, small: bool) {
        let mut player = self.player();
        let look = player.look();
        player.set_look(Look { small, ..look });
    }

    /// Without the list, or about to be.
    fn is_small(&self, window: &Window) -> bool {
        match &self.fold {
            Some(fold) => fold.small,
            None => f32::from(window.viewport_size().width) < LEAST,
        }
    }

    /// To the field that is there.
    fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let to = match () {
            () if self.panel.is_some() => self.own.clone(),
            () if self.is_small(window) || self.setting.is_some() => self.own.clone(),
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
        self.follow_source(cx);
        self.shine_with_song(cx);
        self.code_done();
        if self.losses != losses {
            self.losses = losses;
            self.covers.lost();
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
        // A change of song and the previous cover can arrive together.
        for picture in pictures {
            self.read(picture, window, cx);
        }
        self.begin_tab();
        self.sing();
        self.follow_lists(cx);
        self.follow_guess();
        self.follow_save();
        let found = self.finder.told().into_iter().chain(self.lists.told());
        let found = found.chain(self.guess.told());
        for told in told.into_iter().chain(found) {
            self.say(told, cx);
        }
        self.search_if_waiting();
        if self.panel.is_none() {
            self.focus(window, cx);
            self.rest(window, cx);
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
        // Both windows hear every answer. Check again after decoding in case the request changed.
        let key = if side == Side::Middle {
            middle(&key)
        } else {
            key
        };
        let requested = match side {
            Side::Large => self.covers.wanted(&key, ask),
            // It is for a TV, and does not come here.
            Side::Screen => false,
            Side::Middle | Side::Small => self.covers.asked(&key, ask),
        };
        if !requested {
            return;
        }
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |board, cx| match side {
            Side::Screen | Side::Large => {
                let of = key.clone();
                let large = async move { covers::large(of, &picture?) };
                let large = executor.spawn(large).await;
                let _ = board.update_in(cx, |board, window, cx| {
                    // A song later, it is the wrong one.
                    if board.covers.wanted(&key, ask) {
                        if let Some(panel) = &mut board.panel {
                            if board.covers.large().is_none() {
                                panel.turn.shown(cx);
                            }
                        }
                        let_go_of(board.covers.show(large), window);
                        cx.notify();
                    }
                });
            }
            Side::Middle | Side::Small => {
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
        theme::tint(match self.covers.large() {
            Some(large) => large.hue,
            // It is told by the colour too where the music is to come from.
            None => self.panel.as_ref().map(|_| source::hue(self.source)),
        })
    }

    /// A colour for each who sings.
    fn singers(&self) -> [gpui::Hsla; 4] {
        let large = self.covers.large();
        theme::singers(
            large.and_then(|l| l.hue).map(|h| h.0),
            large.and_then(|l| l.other),
        )
    }

    /// The name of a song and who it is by: pressed, both are on the clipboard. `song` is what is copied, None while
    /// something else is said there.
    fn copies(
        &self,
        name: gpui::Stateful<gpui::Div>,
        song: Option<String>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        name.when_some(song, |d, song| {
            let copy = cx.listener(move |board: &mut Board, _: &gpui::ClickEvent, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(song.clone()));
                let text = Phrase::new(|| trf!("已复制：{song}", "Copied “{song}”"));
                board.say(Told { text, wrong: false }, cx);
            });
            d.cursor_pointer().hover(|s| s.opacity(0.7)).on_click(copy)
        })
    }

    fn say(&mut self, told: Told, cx: &mut Context<Self>) {
        // The button that was pressed shows it.
        if told.text == QUEUED.into() && !self.added.is_empty() {
            return;
        }
        if let Some(panel) = self.panel.as_mut().filter(|_| told.wrong) {
            // What comes later is not what was chosen.
            panel.sings = false;
        }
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
                let text = Text::new(
                    "一次只能搜索一行文字",
                    "Search for one line of text at a time",
                )
                .into();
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
            Source::YouTube | Source::External => LONGER,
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
            None if self.is_aside() => self.go_aside(false, cx),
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
        } else if !self.is_aside() && self.finder.back()
            || self.in_lists() && self.lists.depth() > 1 && self.lists.back()
            || self.back_from_taste(cx)
        {
            self.chosen = None;
        } else if self.is_searching() {
            self.go_aside(true, cx);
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
        let entry = match (&self.rows, self.chosen) {
            (Rows::Entries(entries), Some(n)) => entries.get(n).cloned(),
            _ => None,
        };
        if let Some(entry) = entry {
            self.look_at(&entry, cx);
        }
        cx.notify();
    }

    /// A row that was chosen with the keys, and then Enter: a list opens, all else plays.
    fn enter_row(&mut self, n: usize, cx: &mut Context<Self>) {
        match &self.rows {
            Rows::Empty => {}
            Rows::Queued(items) => {
                let (ask, item) = items[n];
                self.play_queued(ask, item, cx);
            }
            Rows::Entries(entries) => {
                let entries = entries.clone();
                if entries[n].opens {
                    self.open(&entries[n], cx);
                } else {
                    self.play(&entries[n], cx);
                }
            }
        }
    }

    fn open(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        let output = self.player().output().map(String::from);
        if let Some(output) = output {
            self.chosen = None;
            if self.in_lists() {
                self.lists_at = UniformListScrollHandle::new();
            } else if self.is_guessing() {
                self.guess_list = UniformListScrollHandle::new();
            } else {
                self.list = UniformListScrollHandle::new();
            }
            self.finds().open(entry, &output);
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

    /// There is nothing that anything could come after.
    fn is_idle(&self) -> bool {
        let player = self.player();
        player.live().is_none_or(|z| z.playing.is_none())
    }

    /// What plays, or rests, is this one, or was chosen as part of it.
    fn is_on(&self, entry: &Entry) -> bool {
        let player = self.player();
        let Some(playing) = player.live().and_then(|z| z.playing.as_ref()) else {
            return false;
        };
        let last = self.played.as_ref();
        let alike = |of: &Entry| {
            let of_it = (&of.title, &of.subtitle, &of.image);
            of_it == (&entry.title, &entry.subtitle, &entry.image) || of.is(entry)
        };
        if entry.opens {
            return last.is_some_and(alike);
        }
        let is = |of: &Entry| {
            let by = playing.lines.line2.as_deref().unwrap_or_default();
            // It may be of several, who are not written in the same way everywhere.
            // One language: what stands between names.
            let first = by.split([',', '、', '&', '/']).next().unwrap_or_default();
            playing.lines.line1.as_ref() == Some(&of.title) && of.subtitle.contains(first.trim())
        };
        // Of several of the same name it is the one that was pressed.
        is(entry) && last.filter(|l| is(l)).is_none_or(alike)
    }

    /// The icon of what a press on its cover does then.
    fn main_of(&self, entry: &Entry) -> Option<&'static str> {
        let on = self.is_on(entry);
        let main = self.player().live().filter(|_| on)?.main()?;
        Some(match main {
            "pause" => icons::pause,
            "stop" => icons::stop,
            _ => icons::play,
        })
    }

    /// The pointer or the keys came to it. What stays there for a moment is most likely played next, and begins at once then.
    fn look_at(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        if self.looked.as_ref() == Some(entry) || self.is_on(entry) {
            self.looks = None;
            return;
        }
        let own = entry.clone();
        let waits = cx.spawn(async move |board, cx| {
            cx.background_executor().timer(LOOKS).await;
            let _ = board.update(cx, |board, _| {
                let output = board.player().output().map(String::from);
                if let Some(output) = output {
                    board.finds().look_at(&own, &output);
                }
                board.looked = Some(own);
            });
        });
        self.looks = Some((entry.clone(), waits));
    }

    /// The pointer left it. It may be told only after it came to another.
    fn look_away(&mut self, entry: &Entry) {
        self.looks = self.looks.take().filter(|(of, _)| of != entry);
    }

    /// Plays it, or pauses and goes on when it is what plays.
    fn play(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        match self.main_of(entry) {
            Some(_) => self.play_or_pause(),
            None => self.act(entry, Act::Now, cx),
        }
        cx.notify();
    }

    /// It plays now, and what is after it stays.
    fn play_queued(&mut self, ask: u64, item: u64, cx: &mut Context<Self>) {
        self.played = None;
        self.player().play_from(ask, item);
        self.turn_to_words(cx);
        cx.notify();
    }

    fn act(&mut self, entry: &Entry, act: Act, cx: &mut Context<Self>) {
        self.over = None;
        let output = self.player().output().map(String::from);
        if let Some(output) = output {
            if matches!(act, Act::Now | Act::Shuffle) {
                self.played = Some(entry.clone());
            }
            self.saves = act == Act::Save;
            self.finds().act(entry, act, &output);
            // Not for what plays later or goes into a list.
            let plays = matches!(act, Act::Now | Act::Shuffle | Act::Radio);
            if plays && self.is_guessing() {
                self.turn_to_words(cx);
            }
        }
        cx.notify();
    }

    /// To the end of the queue. Its button says so for a moment, in which it does not do it again.
    fn add(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        if self.added.contains(entry) {
            return;
        }
        self.added.push(entry.clone());
        self.act(entry, Act::Queue, cx);
        cx.spawn(async move |board, cx| {
            cx.background_executor().timer(ADDED).await;
            let _ = board.update(cx, |board, cx| {
                // The first is the oldest, and each has a time of its own.
                board.added.remove(0);
                cx.notify();
            });
        })
        .detach();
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
        if self.is_small(window) {
            self.fold(window, cx);
        }
    }

    /// With the list, or without.
    fn fold(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.over = None;
        let small = !self.is_small(window);
        let to = if small { SMALL } else { self.wide };
        match self.frame.filter(|_| !cx.reduce_motion()) {
            Some(frame) if !window.is_maximized() => self.go_to(small, to, frame, window, cx),
            _ => window.resize(size(px(to), window.viewport_size().height)),
        }
        cx.notify();
    }

    /// The window's edge goes over the list bit by bit, which comes or goes meanwhile.
    fn go_to(
        &mut self,
        small: bool,
        to: f32,
        frame: Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edge = f32::from(window.viewport_size().width);
        // From wherever it is, when it was on its way back.
        let from = self.fold.unwrap_or(Fold {
            small,
            part: if small { 1. } else { 0. },
            left: if small { SMALL } else { edge },
            edge,
        });
        let (part, scale) = (if small { 0. } else { 1. }, window.scale_factor());
        let points = move |wide: f32| (wide * scale).round() as i32;
        let wide = self.wide;
        self.fold = Some(Fold { small, ..from });
        self.focus(window, cx);
        self.rest(window, cx);
        let clock = cx.background_executor().clone();
        // The frame's part is outside of all else, since Windows tells the window of it at once.
        self.folds = Some(cx.spawn_in(window, async move |board, cx| {
            frame.draw_as(points(wide));
            let began = clock.now();
            loop {
                let gone = clock.now().saturating_duration_since(began);
                let t = eased(gone.as_secs_f32() / FOLDS.as_secs_f32());
                let step = Fold {
                    small,
                    part: between(from.part, part, t),
                    left: between(from.left, SMALL, t),
                    edge: between(from.edge, to, t),
                };
                let stepped = board.update_in(cx, |board, _, cx| {
                    board.fold = Some(step);
                    cx.notify();
                });
                if stepped.is_err() {
                    // It was closed meanwhile.
                    return;
                }
                frame.widen(points(step.edge));
                if gone >= FOLDS {
                    break;
                }
                clock.timer(STEP).await;
            }
            if board.update_in(cx, |board, _, _| board.fold = None).is_ok() {
                frame.settle();
            }
        }));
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

    /// Something else in how it looks, which the person chose.
    fn chose(&mut self, what: impl FnOnce(&mut Look), cx: &mut Context<Self>) {
        {
            let mut player = self.player();
            let mut look = player.look();
            what(&mut look);
            player.set_look(look);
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
            self.wrong = Some(Text::new(
                "这个已经用在别的操作上了",
                "Another action already uses this shortcut",
            ));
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
            return self.let_go(cx);
        }
        let bar = self.song_bar.get();
        match held {
            Held::Song(_, part) => *part = parts::part(bar, e.position),
            Held::Volume { .. } => self.pull(e.position, window, cx),
        }
        cx.notify();
    }

    /// The volume that is held goes to where the pointer is.
    fn pull(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Held::Volume {
            zone,
            output,
            place,
            off,
        }) = &self.held
        else {
            return;
        };
        let part = parts::part(*place, gpui::point(at.x - *off, at.y)).into();
        self.player().hold_in(zone.as_deref(), output, part);
        self.follow(window, cx);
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
                                board.let_go(cx);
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

    fn let_go(&mut self, cx: &mut Context<Self>) {
        match self.held.take() {
            Some(Held::Song(song, part)) => {
                let player = self.player();
                let length = player.shown().and_then(|z| z.playing.as_ref()?.length);
                if let Some(length) = length {
                    player.seek(song, (length * f64::from(part)) as i32);
                }
            }
            Some(Held::Volume { .. }) => self.player().let_go(),
            None => return,
        }
        cx.notify();
    }

    /// While the volume is held, it is sent where it is.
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
                let waits = player.waits();
                drop(player);
                if !waits {
                    board.follows = None;
                }
                waits
            });
            if !matches!(goes_on, Ok(true)) {
                return;
            }
        }));
    }

    /// The small covers of these, those that are not there yet asked for.
    fn small(&mut self, key: Option<&String>) -> Option<Arc<gpui::RenderImage>> {
        self.cover_of(key?, Side::Small)
    }

    /// The same of those that are larger.
    fn middle(&mut self, key: Option<&String>) -> Option<Arc<gpui::RenderImage>> {
        self.cover_of(key?, Side::Middle)
    }

    fn cover_of(&mut self, of: &str, side: Side) -> Option<Arc<gpui::RenderImage>> {
        let key = &if side == Side::Middle {
            middle(of)
        } else {
            of.into()
        };
        let live = self.player().live().is_some();
        if !live {
            // Nobody could be asked, and it is not to be taken for asked.
            return self.covers.there(key);
        }
        let (picture, ask) = self.covers.small(key);
        if let Some(ask) = ask {
            let key = of.to_string();
            self.player().order(Order::Picture { key, side, ask });
        }
        picture
    }
}

/// What a cover of the larger ones is kept by. No other has a line break.
fn middle(key: &str) -> String {
    format!("{key}\n")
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
        let small = self.is_small(window);
        let over = self.over(window, cx);
        let toast = self.toast(small);
        let fold = self.fold;
        let now = self.now(small || fold.is_some(), cx).into_any_element();
        let (now, beside) = match fold {
            // Each has the size it will have, and the window's edge goes over them.
            Some(fold) => {
                let now = div().flex_none().h_full().w(px(fold.left)).child(now);
                let beside = div()
                    .flex_none()
                    .flex()
                    .h_full()
                    .w(px(self.wide - SMALL))
                    .opacity(fold.part)
                    .child(self.beside(cx));
                (now.into_any_element(), Some(beside.into_any_element()))
            }
            None => {
                let beside = (!small).then(|| self.beside(cx).into_any_element());
                (now, beside)
            }
        };
        let all = div()
            .size_full()
            .flex()
            .child(now)
            .children(beside)
            .children(over)
            .children(toast);
        // In place of the panel it comes as softly as that went.
        let all = match self.rest {
            Some(_) => all
                .with_animation(
                    "comes",
                    Animation::new(COMES).with_easing(eased),
                    |all, t| all.opacity(t),
                )
                .into_any_element(),
            None => all.into_any_element(),
        };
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
            .child(all)
            .into_any_element()
    }
}
