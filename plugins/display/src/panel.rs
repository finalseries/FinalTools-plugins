//! The panel: a slider for each monitor, what is for all of them, and a line at the foot that says what the keys do, with
//! the button for what is typed, the way back, and the way to a page for each monitor: what it is, the person's name for
//! it, HDR and its refresh rate.
//!
//! A slider or a button works at once, since the person sees on the monitor itself whether it is right. What is typed
//! waits for Enter or its button, since `30` is `3` on the way. A button filled with the accent is what Enter does, or
//! what is on. What the person set shows at once and stays while an older look at the monitor comes in. Another refresh
//! rate may leave the screen dark, so it goes back by itself unless the person says that they see it.
//!
//! The person looks at the picture and not at the panel, so the panel goes when they go to another window, but not from
//! under a thumb they hold or a name they are writing.

use std::collections::HashSet;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::{Level as Weight, PictureId, RequestId};
use ft_plugin_guest::core::ui::{Event, Kind, Node, Picture, TextStyle, Tree};
use ft_plugin_guest::Remote;
use lang::{tr, trf, Text};
use shown_pictures::Pictures;

use crate::desk::{News, Order, Screen};
use crate::maker;
use crate::names::{self, Names};
use crate::place::Place;
use crate::typed::{self, Typed};

/// How far a key moves a slider, and a button all monitors.
pub const STEP: i32 = 5;
/// Where sliders and buttons end: on many monitors less is hard to read. What is typed goes on to 0.
pub const FLOOR: i32 = 10;
/// How far from what was set a monitor may stay, since some have fewer steps than a hundred.
const ROUGH: i32 = 2;
/// Monitors shown.
const MAX_SCREENS: usize = 16;
/// Refresh rates there is room for.
const MAX_RATES: usize = 5;
const TURN_OFF_HDR: Text = Text::new("关闭 HDR", "Turn Off HDR");
const RESTORE_ALL: Text = Text::new("恢复原来的亮度", "Restore All");

/// How long the person has to say that they see the picture.
const TRIAL: Duration = Duration::from_secs(15);

pub struct Panel {
    remote: Remote,
    orders: Sender<Order>,
    /// Some when the worker acknowledges a screen-off request, true while one is pending.
    off_pending: Option<bool>,
    /// None until the thread has looked.
    screens: Option<Vec<One>>,
    /// How far all of them were moved together from their `base`.
    moved: i32,
    typed: Typed,
    /// Enter was pressed before every monitor had answered.
    waits: bool,
    /// None when the host does not keep them.
    names: Option<Names>,
    view: View,
    trial: Option<Trial>,
    /// Refresh rates that were asked for and not heard of yet.
    rates_out: u32,
    /// The logos that are in `pictures` for this theme, by their number.
    sent: HashSet<u32>,
    pictures: Pictures,
    /// The number of the last record sent.
    saves: u32,
    /// The slider the pointer holds.
    held: Option<u32>,
    /// The number of the last wish.
    last: u64,
    drawn: Option<Tree>,
    /// Before `begin` and after `close` nothing is drawn.
    live: bool,
}

enum View {
    Levels,
    /// All about monitor `id`, and the name the person is writing for it, if they are.
    One {
        id: u32,
        name: Option<Draft>,
    },
}

struct Draft {
    /// What the field began with. The host keeps what is written in it since, as long as this and the field stay.
    from: String,
    now: String,
}

/// A refresh rate the person has not said yet that they see.
struct Trial {
    id: u32,
    from: u32,
    to: u32,
    /// None until the monitor has it.
    until: Option<Instant>,
    /// Whole seconds.
    left: u64,
}

impl Trial {
    /// Whether Enter is for it, and not the press that asked for it, made twice.
    fn can_keep(&self) -> bool {
        self.left < TRIAL.as_secs()
    }
}

struct One {
    screen: Screen,
    level: Level,
    /// Where it was when all were last at a place of their own. Moving all goes from there, so that the ones that came to
    /// an end keep their distance from the others on the way back.
    base: i32,
    /// When the panel opened.
    before: Option<i32>,
    /// Where its slider begins.
    min: i32,
    /// The number of the last wish for it.
    asked: u64,
    /// Where that was, until the monitor says that it is somewhere else.
    goal: Option<i32>,
    /// It did not take the last one.
    refused: bool,
    /// How often HDR was turned on or off and not heard of yet, and what it was turned to last.
    hdr_out: u32,
    hdr_to: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    NotYet,
    /// It does not answer.
    Silent,
    At(i32),
}

impl One {
    fn new(screen: Screen) -> One {
        One {
            level: Level::NotYet,
            screen,
            base: 0,
            before: None,
            min: FLOOR,
            asked: 0,
            goal: None,
            refused: false,
            hdr_out: 0,
            hdr_to: false,
        }
    }

    /// Whether HDR is on, or will be when what was asked is done.
    fn hdr(&self) -> Option<bool> {
        let is = self.screen.hdr?;
        Some(if self.hdr_out > 0 { self.hdr_to } else { is })
    }

    fn at(&self) -> Option<i32> {
        match self.level {
            Level::At(percent) => Some(percent),
            Level::NotYet | Level::Silent => None,
        }
    }

    /// Where it is when all are moved by `by`: not under the floor, unless it was there.
    fn moved(&self, by: i32) -> i32 {
        (self.base + by).clamp(self.base.min(FLOOR), 100)
    }
}

impl Panel {
    pub fn new(remote: Remote, orders: Sender<Order>, names: Option<Names>) -> Panel {
        Panel {
            remote,
            orders,
            off_pending: None,
            screens: None,
            moved: 0,
            typed: Typed::Nothing,
            waits: false,
            names,
            view: View::Levels,
            trial: None,
            rates_out: 0,
            sent: HashSet::new(),
            pictures: Pictures::default(),
            saves: 0,
            held: None,
            last: 0,
            drawn: None,
            live: false,
        }
    }

    /// Whether every monitor has answered, or will not.
    pub fn settled(&self) -> bool {
        let known = |s: &Vec<One>| s.iter().all(|s| s.level != Level::NotYet);
        self.screens.as_ref().is_some_and(known)
    }

    pub fn begin(&mut self) {
        self.live = true;
        self.draw();
    }

    /// The theme is another: the logos go with it.
    pub fn theme(&mut self) {
        self.sent.clear();
        self.logos();
    }

    /// The language is another: all of it is said again.
    pub fn language(&mut self) {
        self.draw();
    }

    /// Nothing is drawn from here on: the next tree would be the next panel's.
    pub fn close(&mut self) {
        self.back();
        self.live = false;
        self.waits = false;
    }

    pub fn news(&mut self, news: News) {
        match news {
            News::Screens(screens) => {
                let known = |panel: &Panel| Vec::from_iter(panel.known().map(|o| o.screen.id));
                let before = known(self);
                let mut old = self.screens.take().unwrap_or_default();
                let mut one = |screen: Screen| {
                    let same = |o: &One| o.screen.id == screen.id;
                    match old.iter().position(same) {
                        Some(at) => One {
                            screen,
                            ..old.swap_remove(at)
                        },
                        None => One::new(screen),
                    }
                };
                let now = screens
                    .into_iter()
                    .take(MAX_SCREENS)
                    .map(&mut one)
                    .collect();
                self.screens = Some(now);
                let mut after = known(self);
                // The host tells nothing more of a slider that is gone.
                self.held = self.held.filter(|id| after.contains(id));
                // Only another desk ends what was moved together.
                after.retain(|id| before.contains(id));
                if after.len() < before.len() {
                    self.rest();
                }
            }
            News::Read {
                id,
                percent,
                through,
            } => self.read(id, percent, through),
            News::Set { id, number, took } => {
                if let Some(one) = self.one(id).filter(|o| o.asked == number) {
                    one.refused = !took;
                }
            }
            News::Rate { id, rate, took, at } => self.rate_is(id, rate, took.then_some(at)),
            News::Hdr { id, on, took } => {
                if let Some(one) = self.one(id) {
                    one.hdr_out = one.hdr_out.saturating_sub(1);
                    if took {
                        one.screen.hdr = Some(on);
                    }
                }
                if !took {
                    self.say(tr!(
                        "HDR 没有切换成功，请在 Windows 设置里试试",
                        "Couldn’t change HDR. Try it in Windows Settings"
                    ));
                }
            }
            News::Time(now) => {
                let Some(trial) = &mut self.trial else {
                    return;
                };
                if let Some(until) = trial.until {
                    let left = until.saturating_duration_since(now);
                    trial.left = left.as_millis().div_ceil(1000) as u64;
                    if left.is_zero() {
                        self.back();
                    }
                }
            }
            News::Left => return self.left(),
        }
        if self.waits && self.ready() {
            self.apply(None);
        }
        self.draw();
    }

    /// FinalTools puts its window away with the panel.
    fn left(&mut self) {
        let writes = matches!(self.view, View::One { name: Some(_), .. });
        if self.live && self.held.is_none() && self.trial.is_none() && !writes {
            self.leave();
        }
    }

    fn leave(&mut self) {
        self.live = false;
        self.waits = false;
        self.remote.close();
    }

    fn say(&self, text: &str) {
        self.remote.notify(text, Weight::Error);
    }

    fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }

    /// The monitor is asked for another refresh rate, for a while.
    fn try_rate(&mut self, id: u32, to: u32) {
        let Some(screen) = self.screen(id) else {
            return;
        };
        let from = screen.rate;
        // `from` is where it goes back to, so it must be known.
        let busy = self.trial.is_some() || self.rates_out > 0;
        if busy || from == to || !screen.rates.contains(&to) {
            return;
        }
        self.ask_rate(id, to, false);
        self.trial = Some(Trial {
            id,
            from,
            to,
            until: None,
            left: TRIAL.as_secs(),
        });
    }

    fn ask_rate(&mut self, id: u32, rate: u32, keep: bool) {
        self.rates_out += 1;
        self.order(Order::Rate { id, rate, keep });
    }

    /// It has it since `at`, or not at all.
    fn rate_is(&mut self, id: u32, rate: u32, at: Option<Instant>) {
        self.rates_out = self.rates_out.saturating_sub(1);
        if let Some(one) = self.one(id).filter(|_| at.is_some()) {
            one.screen.rate = rate;
        }
        let asked = |t: &&mut Trial| (t.id, t.to) == (id, rate) && t.until.is_none();
        match (self.trial.as_mut().filter(asked), at) {
            (Some(trial), Some(at)) => trial.until = Some(at + TRIAL),
            (_, Some(_)) => {}
            (trial, None) => {
                if trial.is_some() {
                    self.trial = None;
                }
                self.say(&trf!(
                    "没有改成 {rate} Hz，请在 Windows 设置里试试",
                    "Couldn’t change to {rate} Hz. Try it in Windows Settings"
                ));
            }
        }
    }

    /// The person sees the picture, and says so in time.
    fn keep(&mut self) {
        let Some(until) = self.trial.as_ref().and_then(|t| t.until) else {
            return;
        };
        if until <= Instant::now() {
            return self.back();
        }
        if let Some(Trial { id, to, .. }) = self.trial.take() {
            self.ask_rate(id, to, true);
        }
    }

    /// The refresh rate from before the trial.
    fn back(&mut self) {
        if let Some(Trial { id, from, .. }) = self.trial.take() {
            self.ask_rate(id, from, false);
        }
    }

    pub(crate) fn wait_for_off(&mut self) {
        self.off_pending = Some(false);
    }

    fn screens_off(&mut self) {
        if self.off_pending == Some(true) {
            return;
        }
        if self.orders.send(Order::Off).is_err() {
            self.off_ready(false);
        } else if let Some(pending) = &mut self.off_pending {
            *pending = true;
        } else {
            self.leave();
        }
    }

    pub(crate) fn off_ready(&mut self, ready: bool) {
        if self.live {
            if ready {
                self.leave();
            } else {
                self.off_pending = self.off_pending.map(|_| false);
                self.say(tr!(
                    "无法关闭屏幕，请重试",
                    "Couldn’t turn off the display. Try again"
                ));
            }
        }
    }

    fn read(&mut self, id: u32, percent: Option<i32>, through: u64) {
        let held = self.held == Some(id);
        let Some(one) = self.one(id).filter(|o| o.asked <= through && !held) else {
            return;
        };
        let level = percent.map_or(Level::Silent, Level::At);
        // One that was set is where it was set, though its own steps end beside it.
        let beside = |goal: i32| percent.is_some_and(|p| (p - goal).abs() <= ROUGH);
        if one.level == level || (!one.refused && one.goal.is_some_and(beside)) {
            return;
        }
        one.level = level;
        one.goal = None;
        one.before = one.before.or(percent);
        self.rest();
    }

    pub fn typed(&mut self, text: &str) {
        self.typed = typed::read(text);
        self.waits = false;
        // What it does is said under the sliders.
        if self.typed != Typed::Nothing {
            self.show(View::Levels);
        }
        self.draw();
    }

    /// Whether enough is known to do what is typed.
    fn ready(&self) -> bool {
        match self.typed {
            Typed::To(_) | Typed::By(_) => self.settled(),
            _ => self.screens.is_some(),
        }
    }

    /// Only an explicit click on the named alternative may change a different monitor.
    fn alternate(&self) -> Option<u32> {
        if !matches!(self.typed, Typed::Hdr(_) | Typed::Rate(_)) {
            return None;
        }
        let first = &self.first()?.screen;
        matches!(first.place, Place::There(..) | Place::Any(_)).then_some(first.id)
    }

    /// Does what is typed, when enough is known.
    fn apply(&mut self, alternate: Option<u32>) {
        self.waits = !self.ready();
        if self.waits || alternate != self.alternate() {
            return;
        }
        let first = self.first().map(|one| (one.screen.id, one.hdr()));
        match self.typed {
            Typed::To(to) => {
                self.set(|_| Some(to));
                self.rest();
            }
            Typed::By(by) => self.shift(by),
            Typed::Rate(rate) => {
                if let Some((id, _)) = first {
                    self.try_rate(id, rate);
                }
            }
            Typed::Hdr(to) => {
                if let Some((id, Some(is))) = first {
                    self.hdr(id, to.unwrap_or(!is));
                }
            }
            Typed::Off => self.screens_off(),
            Typed::Nothing | Typed::Unclear => {}
        }
    }

    /// The one the person looks at, which is meant when a word can be of only one.
    fn first(&self) -> Option<&One> {
        self.screens.as_ref()?.first()
    }

    fn screen(&self, id: u32) -> Option<&Screen> {
        let mut all = self.screens.iter().flatten().map(|o| &o.screen);
        all.find(|s| s.id == id)
    }

    /// The host could not keep the names.
    pub fn not_saved(&self) {
        self.say(tr!(
            "显示器的名字没有存下来，下次打开就没有了",
            "The alias couldn’t be saved, so it won’t be here next time"
        ));
    }

    pub fn event(&mut self, event: Event) {
        match event {
            Event::Slid { id, value, done } => {
                if let Some(id) = id.strip_prefix("level.").and_then(|id| id.parse().ok()) {
                    self.held = (!done).then_some(id);
                    // The person goes on from what was typed, if anything was.
                    self.typed = Typed::Nothing;
                    self.waits = false;
                    self.set(|one| (one.screen.id == id).then_some(value));
                    self.rest();
                }
            }
            Event::Entered { text } => {
                self.typed = typed::read(&text);
                match (&self.trial, &self.view) {
                    (Some(t), _) if t.can_keep() => self.keep(),
                    (None, View::Levels) => self.apply(None),
                    // A page says nothing of Enter in the input box.
                    _ => {}
                }
            }
            Event::Changed { value, .. } => {
                self.write(value);
            }
            Event::Submitted { value, .. } => {
                self.write(value);
                self.named();
            }
            Event::Clicked { id } => self.clicked(&id),
            _ => {}
        }
        self.draw();
    }

    fn clicked(&mut self, button: &str) {
        let (what, of) = button.split_once('.').unwrap_or((button, ""));
        let number = of.parse().ok();
        let shown = match self.view {
            View::One { id, .. } => Some(id),
            View::Levels => None,
        };
        match (what, shown, number) {
            ("apply", _, id) => self.apply(id),
            ("down", ..) => self.shift(-STEP),
            ("up", ..) => self.shift(STEP),
            ("restore", ..) => {
                self.set(|one| one.before);
                self.rest();
            }
            ("keep", ..) => self.keep(),
            ("back", ..) => self.back(),
            ("off", ..) => self.screens_off(),
            ("more", ..) => {
                if let Some(id) = self.first().map(|one| one.screen.id) {
                    self.show(View::One { id, name: None });
                }
            }
            ("see", _, Some(id)) => self.show(View::One { id, name: None }),
            ("return", ..) => self.show(View::Levels),
            ("alias", Some(id), _) => {
                let one = self.screens.iter().flatten().find(|o| o.screen.id == id);
                let now = one.and_then(|o| self.alias(o)).unwrap_or_default();
                let (from, now) = (now.to_string(), now.to_string());
                let name = Some(Draft { from, now });
                self.view = View::One { id, name };
            }
            ("save", ..) => self.named(),
            ("cancel", Some(id), _) => self.view = View::One { id, name: None },
            ("hdr", Some(id), _) => self.hdr(id, of == "on"),
            ("unlock", _, Some(id)) => self.hdr(id, false),
            ("rate", Some(id), Some(rate)) => self.try_rate(id, rate),
            _ => {}
        }
    }

    fn hdr(&mut self, id: u32, on: bool) {
        if let Some(one) = self.one(id).filter(|o| o.hdr() == Some(!on)) {
            one.hdr_out += 1;
            one.hdr_to = on;
            self.order(Order::Hdr { id, on });
        }
    }

    fn write(&mut self, value: String) {
        if let View::One { name: Some(it), .. } = &mut self.view {
            it.now = value;
        }
    }

    /// Goes to another view. A name that was written is kept.
    fn show(&mut self, view: View) {
        self.named();
        self.view = view;
    }

    /// The name that was written is kept.
    fn named(&mut self) {
        let View::One { id, name } = &mut self.view else {
            return;
        };
        let (id, Some(name)) = (*id, name.take()) else {
            return;
        };
        let there = self.paths();
        let Some(screen) = self.screen(id) else {
            return;
        };
        let name = names::clean(&name.now);
        // The maker and the model are what it is called anyway.
        let plain = screen.called().as_ref() == Some(&name);
        let (Some(path), Some(names)) = (screen.path.clone(), &mut self.names) else {
            return;
        };
        let name = if plain { "" } else { &name };
        if names.of(&path, &there).unwrap_or_default() != name {
            names.give(&path, &there, name);
            self.saves += 1;
            self.remote.save(RequestId(self.saves), &names.record());
        }
    }

    fn paths(&self) -> Vec<String> {
        let all = self.screens.iter().flatten();
        all.filter_map(|o| o.screen.path.clone()).collect()
    }

    /// The person's name for it.
    fn alias(&self, one: &One) -> Option<&str> {
        let path = one.screen.path.as_ref()?;
        self.names.as_ref()?.of(path, &self.paths())
    }

    /// What it is called: the person's name for it or its model, and where it is. A name of the person's own tells it from
    /// the others, but the one before them is still said to be that.
    fn title(&self, one: &One) -> String {
        self.with_place(one, one.screen.called().as_deref())
    }

    /// The same, beside its logo.
    fn beside_logo(&self, one: &One) -> String {
        let short = |name| maker::beside(one.screen.logo, name);
        self.with_place(one, one.screen.called().as_deref().map(short))
    }

    fn with_place(&self, one: &One, model: Option<&str>) -> String {
        let (place, here) = (one.screen.place.text(), one.screen.place == Place::Here);
        match (self.alias(one), model) {
            (Some(alias), _) if !here => alias.into(),
            (Some(name), _) | (None, Some(name)) if !place.is_empty() => {
                format!("{name} · {place}")
            }
            (_, Some(name)) => name.into(),
            (_, None) if !place.is_empty() => place,
            (_, None) if one.screen.built_in => tr!("自带的屏幕", "Built-in Display").into(),
            (_, None) => tr!("外接显示器", "External Display").into(),
        }
    }

    /// The least that tells it from the others.
    fn short(&self, one: &One) -> String {
        match self.alias(one) {
            Some(alias) => alias.into(),
            None => one.screen.place.text(),
        }
    }

    /// All together, each as far as it goes.
    fn shift(&mut self, by: i32) {
        // No further than the last one goes, or the way back would begin with nothing.
        let ends = |one: &One| (one.base.min(FLOOR) - one.base, 100 - one.base);
        let ends = self
            .known()
            .map(ends)
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
        let Some((least, most)) = ends else {
            return;
        };
        let to = (self.moved + by).clamp(least, most);
        // One that did not take it is asked again, though it is shown at the end already.
        let goes = |one: &One| one.refused || one.moved(to) != one.moved(self.moved);
        if self.known().any(goes) {
            self.moved = to;
            self.set(|one| Some(one.moved(to)));
            self.ends();
        }
    }

    /// Asks each monitor that answers for what `to` says of it.
    fn set(&mut self, to: impl Fn(&One) -> Option<i32>) {
        for one in self.screens.iter_mut().flatten() {
            let (Some(now), Some(to)) = (one.at(), to(one)) else {
                continue;
            };
            if to != now || one.refused {
                self.last += 1;
                one.level = Level::At(to);
                one.asked = self.last;
                one.goal = Some(to);
                one.refused = false;
                let _ = self.orders.send(Order::Set {
                    id: one.screen.id,
                    percent: to,
                    number: self.last,
                });
            }
        }
    }

    /// Each is at a place of its own from here on.
    fn rest(&mut self) {
        self.moved = 0;
        for one in self.screens.iter_mut().flatten() {
            one.base = one.at().unwrap_or(0);
        }
        self.ends();
    }

    /// Where the sliders begin: at the floor, or at 0 for a monitor that is under it. One that is held does not go back to
    /// the floor, or its track would change under the pointer for nothing.
    fn ends(&mut self) {
        let held = self.held;
        for one in self.screens.iter_mut().flatten() {
            if one.at().is_some_and(|at| at < FLOOR) {
                one.min = 0;
            } else if held != Some(one.screen.id) {
                one.min = FLOOR;
            }
        }
    }

    fn one(&mut self, id: u32) -> Option<&mut One> {
        self.screens
            .iter_mut()
            .flatten()
            .find(|o| o.screen.id == id)
    }

    /// Those that answer.
    fn known(&self) -> impl Iterator<Item = &One> {
        let all = self.screens.iter().flatten();
        all.filter(|o| o.at().is_some())
    }

    fn draw(&mut self) {
        if !self.live {
            return;
        }
        self.logos();
        let tree = self.tree();
        // A trial or the details page can hide a held slider without the host sending a release.
        if self
            .held
            .is_some_and(|id| tree.find(&format!("level.{id}")).is_none())
        {
            self.held = None;
            self.ends();
        }
        if self.drawn.as_ref() != Some(&tree) {
            self.pictures.show(&self.remote, tree.clone());
            // Where the field is not shown, as during a trial, it begins the next time with what was written.
            if let View::One { name: Some(it), .. } = &mut self.view {
                let field = tree.find("alias").map(|n| &n.kind);
                if !matches!(field, Some(Kind::TextField { .. })) {
                    it.from.clone_from(&it.now);
                }
            }
            self.drawn = Some(tree);
        }
    }

    /// Each logo is there before the first tree that shows it.
    fn logos(&mut self) {
        if !self.live {
            return;
        }
        for one in self.screens.iter().flatten() {
            let logo = one.screen.logo;
            if self.sent.insert(logo) {
                let picture = PictureId(logo);
                let bytes = maker::picture(logo, self.dark());
                self.pictures.put(&self.remote, picture, bytes);
            }
        }
    }

    #[cfg(windows)]
    fn dark(&self) -> bool {
        self.remote.dark()
    }

    #[cfg(not(windows))]
    fn dark(&self) -> bool {
        false
    }

    fn tree(&self) -> Tree {
        let screens = self.screens.as_deref().unwrap_or_default();
        let mut lines = Vec::new();
        if self.screens.is_none() {
            lines.push(hint(
                "state",
                tr!("正在读取显示器的亮度…", "Loading display brightness…"),
            ));
        } else if screens.is_empty() {
            lines.push(hint("state", tr!("没有找到显示器", "No displays found")));
        } else if let Some(trial) = &self.trial {
            self.trial_lines(trial, &mut lines);
        } else {
            match &self.view {
                View::Levels => {
                    for one in screens {
                        self.line(one, &mut lines);
                    }
                    self.foot(&mut lines);
                }
                // It may be gone since.
                View::One { id, .. } => match screens.iter().find(|o| o.screen.id == *id) {
                    Some(one) => self.about(one, &mut lines),
                    None => {
                        self.others(*id, &mut lines);
                        lines.push(foot(tr!(
                            "这个显示器已经断开",
                            "This display was disconnected"
                        )));
                    }
                },
            }
        }
        Tree {
            root: node("panel", Kind::Column { children: lines }),
        }
    }

    fn trial_lines(&self, trial: &Trial, lines: &mut Vec<Node>) {
        let Trial { from, to, left, .. } = trial;
        if trial.until.is_none() {
            lines.push(hint(
                "state",
                &trf!(
                    "正在改为 {to} Hz，画面会黑一下…",
                    "Changing to {to} Hz. The display goes black briefly…"
                ),
            ));
            return;
        }
        let one = self.screens.iter().flatten();
        let mut one = one.filter(|o| o.screen.id == trial.id);
        let who = one.next().map(|o| self.short(o)).unwrap_or_default();
        let asked = if who.is_empty() {
            trf!(
                "已改为 {to} Hz，画面正常吗？",
                "Now at {to} Hz. Does everything look right?"
            )
        } else {
            trf!(
                "{who}已改为 {to} Hz，画面正常吗？",
                "{who} is now at {to} Hz. Does everything look right?"
            )
        };
        lines.push(title("asked", &asked));
        let part = *left as f32 / TRIAL.as_secs() as f32;
        lines.push(node("left", Kind::Progress { value: Some(part) }));
        let seconds = lang::count(*left, "second", "seconds");
        let how = if trial.can_keep() {
            trf!(
                zh: ("{left} 秒后自动恢复 {from} Hz，按 Enter 保留"),
                en: ("Reverting in {seconds}. Press Enter to keep {to} Hz")
            )
        } else {
            trf!(
                zh: ("{left} 秒后自动恢复 {from} Hz"),
                en: ("Reverting to {from} Hz in {seconds}")
            )
        };
        let back = button("back", &trf!("恢复 {from} Hz", "Revert to {from} Hz"));
        let keep = strong("keep", tr!("保留", "Keep"), true);
        lines.push(row("foot", vec![hint("how", &how), keep, back]));
    }

    /// With several monitors a page begins with the way to the others'.
    fn others(&self, shown: u32, lines: &mut Vec<Node>) {
        let screens = self.screens.as_deref().unwrap_or_default();
        if screens.len() > 1 {
            let see = |one: &One| {
                let id = one.screen.id;
                choice(&format!("see.{id}"), &self.short(one), id == shown)
            };
            lines.push(row("others", screens.iter().map(see).collect()));
        }
    }

    /// The page of one monitor.
    fn about(&self, one: &One, lines: &mut Vec<Node>) {
        let screen = &one.screen;
        self.others(screen.id, lines);
        let can_name = self.names.is_some() && screen.path.is_some();
        let draft = match &self.view {
            View::One { name, .. } => name.as_ref(),
            View::Levels => None,
        };
        let mut head = vec![icon("logo", screen)];
        let model = screen.called();
        let model = model.as_deref().map(|m| maker::beside(screen.logo, m));
        // The field has the button's id, so that the host hands it the focus.
        if let Some(draft) = draft {
            let field = Kind::TextField {
                value: draft.from.clone(),
                placeholder: model.unwrap_or_default().into(),
                masked: false,
            };
            head.push(node("alias", field));
            head.push(strong("save", tr!("保存", "Save"), true));
            head.push(button("cancel", tr!("取消", "Cancel")));
        } else {
            // Where it is stands above, where there are several.
            let alias = self.alias(one);
            let called = match alias.or(model) {
                Some(name) => name.to_string(),
                None => self.title(one),
            };
            head.push(title("name", &called));
            // Not 重命名: the monitor and Windows keep their own name for it.
            if can_name {
                let what = match alias {
                    Some(_) => tr!("修改别名", "Edit Alias"),
                    None => tr!("设置别名", "Add Alias"),
                };
                head.push(button("alias", what));
            }
        }
        lines.push(row("title", head));
        // What it really is, where the person's name has taken the place of it.
        let model = self.alias(one).and_then(|_| screen.called());
        let model = model.map(|m| trf!("型号：{m}", "Model: {m}"));
        let about = model.into_iter().chain(spec(screen));
        for (at, text) in about.filter(|t| !t.is_empty()).enumerate() {
            lines.push(hint(&format!("spec.{at}"), &text));
        }
        lines.push(node("over", Kind::Divider));
        let mut blinks = false;
        if let Some(on) = one.hdr() {
            let (off, on) = (
                choice("hdr.off", tr!("关闭", "Off"), !on),
                choice("hdr.on", tr!("开启", "On"), on),
            );
            lines.push(row("hdr", vec![text("hdr-name", "HDR"), off, on]));
            blinks = true;
        }
        if screen.rates.len() > 1 {
            let mut rates = vec![text("rate-name", tr!("刷新率", "Refresh rate"))];
            let few = few(&screen.rates, screen.rate).into_iter();
            rates.extend(few.map(|rate| {
                let label = format!("{rate} Hz");
                choice(&format!("rate.{rate}"), &label, rate == screen.rate)
            }));
            lines.push(row("rates", rates));
            blinks = true;
        }
        if blinks {
            lines.push(node("under", Kind::Divider));
        }
        lines.push(foot(match (draft.is_some(), blinks) {
            (true, _) => tr!(
                "只在这里显示，不改 Windows 里的名称；留空就显示型号",
                "Shown only here, not in Windows. Leave empty to show the model"
            ),
            (_, true) => tr!(
                "切换 HDR 或刷新率时，画面会黑一下",
                "Changing HDR or the refresh rate makes the display go black briefly"
            ),
            _ => "",
        }));
    }

    fn line(&self, one: &One, lines: &mut Vec<Node>) {
        let screen = &one.screen;
        let id = screen.id;
        let mut called = self.beside_logo(one);
        let name = format!("name.{id}");
        let mut head = vec![icon(&format!("logo.{id}"), screen)];
        let value = match one.level {
            Level::At(value) => Some(value),
            Level::NotYet => {
                head.push(hint(
                    &name,
                    &trf!("{called}：正在读取…", "{called}: Loading…"),
                ));
                None
            }
            Level::Silent => {
                let locked = one.hdr() == Some(true);
                let why = match screen.built_in {
                    true => tr!("Windows 没有让它调亮度，更新显卡驱动后再试", "Windows can’t adjust its brightness. Update the graphics driver, then try again"),
                    false if locked => tr!("没有回应。HDR 开着时，有的显示器不让改亮度", "Not responding. Some displays lock brightness while HDR is on"),
                    false => tr!("没有回应，请在显示器自己的菜单里打开 DDC/CI", "Not responding. Turn on DDC/CI in the display’s own menu"),
                };
                head.push(hint(&name, &trf!("{called}：{why}", "{called}: {why}")));
                if locked && !screen.built_in {
                    head.push(button(&format!("unlock.{id}"), &TURN_OFF_HDR));
                }
                None
            }
        };
        let slider = value.map(|value| {
            let slider = Kind::Slider {
                value,
                min: one.min,
                max: 100,
                step: STEP,
                shown: true,
                unit: "%".into(),
                enabled: true,
                sounds: None,
                muted: false,
            };
            node(&format!("level.{id}"), slider)
        });
        let mut under = None;
        if let Some(slider) = slider {
            // One alone has a line for what it is, and its slider the next.
            if screen.place == Place::Alone {
                if screen.rate > 1 {
                    called += &format!(" · {} Hz", screen.rate);
                }
                if one.hdr() == Some(true) {
                    called += " · HDR";
                }
                under = Some(slider);
                head.push(text(&name, &called));
            } else {
                head.extend([text(&name, &called), slider]);
            }
        }
        lines.push(row(&format!("line.{id}"), head));
        lines.extend(under);
    }

    /// Under the sliders.
    fn foot(&self, lines: &mut Vec<Node>) {
        let known: Vec<&One> = self.known().collect();
        let several = known.len() > 1;
        let alone = self.screens.iter().flatten().count() == 1;
        let changed = |o: &&One| o.before.is_some() && (o.at() != o.before || o.refused);
        let restore = known.iter().any(changed).then(|| {
            let label = match known.first().and_then(|o| o.before) {
                Some(before) if !several => trf!("恢复 {before}%", "Restore {before}%"),
                _ => RESTORE_ALL.into(),
            };
            button("restore", &label)
        });
        let off = button("off", off_label(alone));
        lines.push(node("over", Kind::Divider));
        let refused = known.iter().filter(|o| o.refused);
        let refused: Vec<String> = refused.map(|o| self.title(o)).collect();
        if !refused.is_empty() {
            let text = trf!(
                "{} 没有接受刚才的调整，请再试一次",
                "{} didn’t accept the change. Try again",
                refused.join(lang::comma())
            );
            lines.push(hint("refused", &text));
        }
        let apply = self.apply_label(several);
        let alternate = self.alternate();
        let how = match (&apply, alternate) {
            (Some(_), Some(_)) => tr!(
                "此屏幕不可用，点击按钮调整其他屏幕",
                "This display isn’t available. Click to adjust another one"
            )
            .into(),
            (None, Some(_)) => tr!(
                "此屏幕不可用，请在「详情」里选择显示器",
                "This display isn’t available. Choose another one in Details"
            )
            .into(),
            (Some(_), None) => tr!("按 Enter 生效", "Press Enter to apply").into(),
            (None, None) => self.how(&known),
        };
        let mut foot = vec![hint("how", &how)];
        let apply = apply.map(|label| match alternate {
            Some(id) => button(&format!("apply.{id}"), &label),
            None => strong("apply", &label, true),
        });
        let more = button("more", tr!("详情", "Details"));
        // What comes and goes stands before what stays, so that nothing moves under the pointer.
        if alone {
            match apply {
                Some(apply) => foot.extend([apply].into_iter().chain(restore)),
                None => foot.extend(restore.into_iter().chain([more, off])),
            }
        } else {
            let mut all = vec![text("all-name", tr!("全部显示器", "All displays"))];
            all.extend(restore);
            if several {
                all.extend([
                    button("down", tr!("调暗", "Dim")),
                    button("up", tr!("调亮", "Brighten")),
                ]);
            }
            all.push(off);
            lines.push(row("all", all));
            foot.push(apply.unwrap_or(more));
        }
        lines.push(row("foot", foot));
    }

    /// What can be done, or why nothing comes of what is typed.
    fn how(&self, known: &[&One]) -> String {
        let first = self.first();
        match self.typed {
            Typed::Unclear => {
                return tr!(
                    "可以输入 30、-10、144hz、hdr 或 off",
                    "Type 30, -10, 144hz, hdr, or off"
                )
                .into()
            }
            Typed::Rate(rate) => {
                let rates = first.map_or(&[][..], |one| &one.screen.rates);
                let all: Vec<String> = rates.iter().map(u32::to_string).collect();
                return if first.is_some_and(|one| one.screen.rate == rate) {
                    trf!("已经是 {rate} Hz", "Already at {rate} Hz")
                } else if all.is_empty() {
                    tr!(
                        "这个显示器不能改刷新率",
                        "This display’s refresh rate can’t be changed"
                    )
                    .into()
                } else {
                    trf!(
                        "没有 {rate} Hz，可以选 {}",
                        "No {rate} Hz. Choose from {}",
                        all.join(lang::comma())
                    )
                };
            }
            Typed::Hdr(_) => {
                return match first.and_then(One::hdr) {
                    Some(true) => tr!("HDR 已经开着", "HDR is already on"),
                    Some(false) => tr!("HDR 已经关着", "HDR is already off"),
                    None => tr!("这个显示器不支持 HDR", "This display doesn’t support HDR"),
                }
                .into()
            }
            Typed::Nothing | Typed::To(_) | Typed::By(_) | Typed::Off => {}
        }
        match known {
            [] if self.settled() => tr!(
                "没有能调亮度的显示器，其他功能在「详情」里",
                "No display has adjustable brightness. See Details for more"
            ),
            [] => "",
            [_] => tr!(
                "← → 调整，或输入 30、-10、hdr、off",
                "← → to adjust, or type 30, -10, hdr, off"
            ),
            // The arrows move the first slider there is.
            [one, ..] if one.screen.place == Place::Here => tr!(
                "← → 调整此屏幕，输入 30、-10 调整全部",
                "← → adjusts this display. Type 30 or -10 for all"
            ),
            _ => tr!(
                "← → 调整最上面的滑杆，输入 30、-10 调整全部",
                "← → adjusts the top slider. Type 30 or -10 for all"
            ),
        }
        .into()
    }

    /// The button for what is typed says what it does. None when it would do nothing.
    fn apply_label(&self, several: bool) -> Option<String> {
        let screen = &self.first()?.screen;
        let (is, here) = (self.first()?.hdr(), screen.place.text());
        let some = self.known().next().is_some();
        match self.typed {
            Typed::To(to) if self.known().any(|o| o.at() != Some(to) || o.refused) => {
                Some(match several {
                    true => trf!("全部设为 {to}%", "Set All to {to}%"),
                    false => trf!("设为 {to}%", "Set to {to}%"),
                })
            }
            Typed::By(by) if some => {
                let much = by.abs();
                Some(match (several, by < 0) {
                    (true, true) => trf!("全部调暗 {much}%", "Dim All by {much}%"),
                    (true, false) => trf!("全部调亮 {much}%", "Brighten All by {much}%"),
                    (false, true) => trf!("调暗 {much}%", "Dim by {much}%"),
                    (false, false) => trf!("调亮 {much}%", "Brighten by {much}%"),
                })
            }
            // It says which, for it is another one when the one the person looks at does not answer.
            Typed::Rate(rate) if rate != screen.rate && screen.rates.contains(&rate) => {
                Some(match screen.place {
                    Place::Alone => trf!("改为 {rate} Hz", "Change to {rate} Hz"),
                    _ => trf!("{here}改为 {rate} Hz", "Change {here} to {rate} Hz"),
                })
            }
            Typed::Hdr(to) => {
                let on = !is?;
                if to.is_some_and(|to| to != on) {
                    return None;
                }
                Some(match (screen.place, on) {
                    (Place::Alone, true) => tr!("开启 HDR", "Turn On HDR").into(),
                    (Place::Alone, false) => TURN_OFF_HDR.into(),
                    (_, true) => trf!("{here}开启 HDR", "Turn On HDR on {here}"),
                    (_, false) => trf!("{here}关闭 HDR", "Turn Off HDR on {here}"),
                })
            }
            Typed::Off => Some(off_label(self.screens.iter().flatten().count() == 1).into()),
            _ => None,
        }
    }
}

/// Of one monitor alone, or of all there are.
fn off_label(alone: bool) -> &'static str {
    match alone {
        true => tr!("关闭屏幕", "Turn Off Display"),
        false => tr!("关闭屏幕", "Turn Off Displays"),
    }
}

/// What a monitor is, as two lines: what it is made of, and the rest. The second may be empty.
fn spec(screen: &Screen) -> Vec<String> {
    let size = |(wide, tall): (u32, u32)| format!("{wide}×{tall}");
    let spec = &screen.spec;
    let now = Some(screen.size).filter(|s| s.0 > 0);
    let own = spec.native.or(now);
    let first = [
        spec.inches().map(|i| trf!("{i} 英寸", "{i}-inch")),
        own.map(size),
        now.filter(|n| Some(*n) != own)
            .map(|n| trf!("现在 {}", "Now {}", size(n))),
        screen
            .rates
            .last()
            .map(|r| trf!("最高 {r} Hz", "Up to {r} Hz")),
        screen.link.map(String::from),
    ];
    let hdr = match (screen.hdr, spec.nits) {
        (Some(_), Some(nits)) => Some(trf!(
            "支持 HDR，最亮约 {nits} 尼特",
            "HDR, up to about {nits} nits"
        )),
        (Some(_), None) => Some(tr!("支持 HDR", "Supports HDR").into()),
        (None, _) => None,
    };
    let second = [hdr, spec.year.map(|y| trf!("{y} 年生产", "Made in {y}"))];
    let line = |parts: &[Option<String>]| {
        let there: Vec<&str> = parts.iter().flatten().map(String::as_str).collect();
        there.join(" · ")
    };
    vec![line(&first), line(&second)]
}

/// As many rates as there is room for: the one that is on, 60, and the highest.
fn few(rates: &[u32], now: u32) -> Vec<u32> {
    let mut over = rates.len().saturating_sub(MAX_RATES);
    let mut few = rates.to_vec();
    few.retain(|r| {
        let goes = over > 0 && *r != now && *r != 60;
        over -= usize::from(goes);
        !goes
    });
    few
}

fn foot(how: &str) -> Node {
    row(
        "foot",
        vec![hint("how", how), button("return", tr!("返回", "Back"))],
    )
}

fn icon(id: &str, screen: &Screen) -> Node {
    let picture = Picture::Sent {
        picture: PictureId(screen.logo),
    };
    node(id, Kind::Icon { picture })
}

fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

fn row(id: &str, children: Vec<Node>) -> Node {
    node(id, Kind::Row { children })
}

fn text(id: &str, text: &str) -> Node {
    let style = TextStyle::Body;
    let text = text.into();
    node(id, Kind::Text { text, style })
}

fn hint(id: &str, text: &str) -> Node {
    let style = TextStyle::Hint;
    let text = text.into();
    node(id, Kind::Text { text, style })
}

fn title(id: &str, text: &str) -> Node {
    let style = TextStyle::Title;
    let text = text.into();
    node(id, Kind::Text { text, style })
}

fn button(id: &str, label: &str) -> Node {
    pressed(id, label, true, false)
}

/// Filled with the accent.
fn strong(id: &str, label: &str, enabled: bool) -> Node {
    pressed(id, label, enabled, true)
}

/// One of several, of which one is on. That one has nothing to do.
fn choice(id: &str, label: &str, on: bool) -> Node {
    pressed(id, label, !on, on)
}

fn pressed(id: &str, label: &str, enabled: bool, strong: bool) -> Node {
    let label = label.into();
    node(
        id,
        Kind::Button {
            label,
            enabled,
            strong,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::Side;
    use ft_plugin_guest::core::protocol::FromPlugin;
    use ft_plugin_guest::{sent, Host};
    use std::sync::mpsc::{channel, Receiver};

    struct Test {
        panel: Panel,
        orders: Receiver<Order>,
    }

    /// One alone is `s0`; of several the first is `s0 · 此屏幕`.
    fn screens(ids: &[u32]) -> Vec<Screen> {
        let screen = |(at, id): (usize, &u32)| Screen {
            id: *id,
            place: match at {
                _ if ids.len() == 1 => Place::Alone,
                0 => Place::Here,
                _ => Place::There(Side::Right, Some(at)),
            },
            model: Some(format!("s{id}")),
            path: Some(path(*id)),
            rate: 144,
            rates: vec![60, 100, 144],
            hdr: Some(false),
            ..Screen::default()
        };
        ids.iter().enumerate().map(screen).collect()
    }

    fn path(id: u32) -> String {
        format!("DISPLAY#S{id}#{id}")
    }

    fn unread(count: u32, names: Option<Names>) -> Test {
        let (tx, orders) = channel();
        let mut panel = Panel::new(Host::default().remote(), tx, names);
        panel.news(News::Screens(screens(&Vec::from_iter(0..count))));
        Test { panel, orders }
    }

    /// Open, with monitors at these levels.
    fn open(levels: &[i32]) -> Test {
        let mut test = unread(levels.len() as u32, Some(Names::default()));
        for (id, level) in levels.iter().enumerate() {
            assert!(!test.panel.settled());
            test.reads(id as u32, Some(*level), 0);
        }
        assert!(test.panel.settled());
        assert!(sent().is_empty(), "nothing is drawn before it begins");
        test.panel.begin();
        test
    }

    impl Test {
        fn reads(&mut self, id: u32, percent: Option<i32>, through: u64) {
            self.panel.news(News::Read {
                id,
                percent,
                through,
            });
        }

        fn click(&mut self, id: &str) {
            self.panel.event(Event::Clicked { id: id.into() });
        }

        fn slide(&mut self, id: u32, value: i32, done: bool) {
            let id = format!("level.{id}");
            self.panel.event(Event::Slid { id, value, done });
        }

        /// As the host tells it: the text, then the key.
        fn enter(&mut self, text: &str) {
            self.panel.typed(text);
            self.panel.event(Event::Entered { text: text.into() });
        }

        /// Another rate was asked for, and the monitor has it, or not.
        fn rate_is(&mut self, rate: u32, took: bool) -> Instant {
            let at = Instant::now();
            let id = 0;
            self.panel.news(News::Rate { id, rate, took, at });
            at
        }

        fn write(&mut self, value: &str) {
            let (id, value) = ("alias".into(), value.into());
            self.panel.event(Event::Changed { id, value });
        }

        /// The brightness asked of the monitors since the call before.
        fn asked(&self) -> Vec<(u32, i32)> {
            let asked = |o| match o {
                Order::Set { id, percent, .. } => (id, percent),
                other => panic!("{other:?}"),
            };
            self.orders.try_iter().map(asked).collect()
        }

        fn ordered(&self) -> Vec<Order> {
            self.orders.try_iter().collect()
        }
    }

    /// The last tree sent since the call before, as lines of text.
    fn drawn() -> Option<Vec<String>> {
        lines(sent().pop()?.0)
    }

    fn lines(message: FromPlugin) -> Option<Vec<String>> {
        let FromPlugin::Ui { tree } = message else {
            panic!("{message:?}")
        };
        assert_eq!(tree.check(), Ok(()));
        let Kind::Column { children } = tree.root.kind else {
            panic!()
        };
        let line = |n: &&Node| !matches!(n.kind, Kind::Divider);
        Some(children.iter().filter(line).map(said).collect())
    }

    fn said(node: &Node) -> String {
        match &node.kind {
            Kind::Row { children } => {
                let icon = |n: &&Node| matches!(n.kind, Kind::Icon { .. });
                let others = children.iter().filter(|n| !icon(n)).map(said);
                others.collect::<Vec<_>>().join(" ")
            }
            Kind::Progress { value } => format!("{:.1}", value.unwrap()),
            // At rest.
            Kind::Text { text, .. } if text.starts_with("← →") => "·".into(),
            Kind::Text { text, .. } => text.clone(),
            Kind::Slider { value, min, .. } => format!("{min}<{value}%"),
            // The one that is on, what Enter does, and the others.
            Kind::Button {
                label,
                enabled,
                strong,
            } => match (enabled, strong) {
                (false, true) => format!("({label})"),
                (true, true) => format!("[{label}!]"),
                (true, false) => format!("[{label}]"),
                (false, false) => panic!("{label}"),
            },
            Kind::TextField { value, .. } => format!("<{value}>"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_slider_works_at_once_and_the_way_back_comes_with_it() {
        let mut t = open(&[80]);
        assert_eq!(
            drawn().unwrap(),
            ["s0 · 144 Hz", "10<80%", "· [详情] [关闭屏幕]"]
        );
        t.slide(0, 60, false);
        t.slide(0, 60, false);
        t.slide(0, 45, true);
        assert_eq!(t.asked(), [(0, 60), (0, 45)]);
        let shown = drawn().unwrap();
        assert_eq!(shown[1..], ["10<45%", "· [恢复 80%] [详情] [关闭屏幕]"]);
        t.click("restore");
        assert_eq!(t.asked(), [(0, 80)]);
        assert_eq!(drawn().unwrap()[2], "· [详情] [关闭屏幕]");
    }

    fn refuse(t: &mut Test, id: u32) {
        let (number, took) = (t.panel.one(id).unwrap().asked, false);
        t.panel.news(News::Set { id, number, took });
    }

    #[test]
    fn what_waits_for_the_monitors_goes_with_the_panel() {
        for host in [true, false] {
            let mut t = unread(1, None);
            t.panel.begin();
            t.enter("50");
            if host {
                t.panel.close();
            } else {
                t.panel.news(News::Left);
            }
            t.reads(0, Some(80), 0);
            assert_eq!(t.asked(), []);
        }
    }

    #[test]
    fn a_monitor_that_was_moved_by_hand_is_followed_from_there() {
        let mut t = open(&[80]);
        t.enter("50");
        let through = t.panel.last;
        // Its own steps end beside it.
        for (says, shown) in [(51, 50), (49, 50), (80, 80), (82, 82), (51, 51)] {
            t.reads(0, Some(says), through);
            assert_eq!(t.panel.one(0).unwrap().at(), Some(shown));
        }
    }

    #[test]
    fn what_a_monitor_did_not_take_can_be_asked_again() {
        let mut t = open(&[15]);
        t.enter("-10");
        assert_eq!(t.asked(), [(0, 10)]);
        refuse(&mut t, 0);
        t.enter("-10");
        assert_eq!(t.asked(), [(0, 10)]);
        t.enter("-10");
        assert_eq!(t.asked(), [], "it was not refused this time");
        sent();
        let mut t = open(&[80]);
        t.enter("50");
        t.click("restore");
        assert_eq!(t.asked(), [(0, 50), (0, 80)]);
        refuse(&mut t, 0);
        assert!(drawn().unwrap().iter().any(|l| l.contains("恢复 80%")));
        t.click("restore");
        assert_eq!(t.asked(), [(0, 80)]);
    }

    #[test]
    fn a_slider_that_is_held_makes_room_for_what_is_typed() {
        let mut t = open(&[30]);
        t.slide(0, 20, false);
        t.enter("0");
        assert_eq!(t.asked(), [(0, 20), (0, 0)]);
        let tree = t.panel.drawn.as_ref().unwrap();
        assert_eq!(tree.check(), Ok(()));
        assert_eq!(t.panel.one(0).unwrap().min, 0);
    }

    #[test]
    fn what_is_typed_waits_for_enter_or_its_button() {
        let mut t = open(&[80]);
        for (text, foot) in [
            ("3", "按 Enter 生效 [设为 3%!]"),
            ("30", "按 Enter 生效 [设为 30%!]"),
            (
                "300",
                "可以输入 30、-10、144hz、hdr 或 off [详情] [关闭屏幕]",
            ),
            ("+5", "按 Enter 生效 [调亮 5%!]"),
            ("-10", "按 Enter 生效 [调暗 10%!]"),
        ] {
            t.panel.typed(text);
            assert_eq!(drawn().unwrap()[2], foot);
        }
        assert_eq!(t.asked(), []);
        t.click("apply");
        t.enter("-10");
        t.enter("-10");
        assert_eq!(t.asked(), [(0, 70), (0, 60), (0, 50)]);
        let foot = "按 Enter 生效 [调暗 10%!] [恢复 80%]";
        assert_eq!(drawn().unwrap()[2], foot);
        for text in ["+100", "-10", "30", "30"] {
            t.enter(text);
        }
        assert_eq!(t.asked(), [(0, 100), (0, 90), (0, 30)]);
        // It is there: the button would do nothing.
        let rest = "· [恢复 80%] [详情] [关闭屏幕]";
        assert_eq!(drawn().unwrap()[2], rest);
        // The arrows go on from there, and what is typed is done with, though it stays in the box.
        t.slide(0, 35, true);
        assert_eq!(drawn().unwrap()[2], rest);
        t.enter("30");
        assert_eq!(t.asked(), [(0, 35), (0, 30)]);
        for text in ["x", ""] {
            t.enter(text);
            t.click("apply");
        }
        assert_eq!(t.asked(), []);
    }

    #[test]
    fn enter_before_the_monitors_answer_is_done_when_all_have() {
        let mut t = unread(2, None);
        t.panel.begin();
        t.enter("-10");
        t.reads(0, Some(80), 0);
        assert_eq!(t.asked(), []);
        t.reads(1, Some(60), 0);
        assert_eq!(t.asked(), [(0, 70), (1, 50)]);
        t.reads(1, Some(50), 2);
        assert_eq!(t.asked(), [], "once");
        // Not when something else was typed since.
        let mut t = unread(1, None);
        t.enter("3");
        t.panel.typed("30");
        t.reads(0, Some(80), 0);
        assert_eq!(t.asked(), []);
    }

    #[test]
    fn only_a_typed_number_goes_under_the_floor() {
        let mut t = open(&[15]);
        t.enter("-10");
        t.enter("-10");
        assert_eq!(t.asked(), [(0, 10)]);
        t.enter("0");
        assert_eq!(t.asked(), [(0, 0)]);
        assert_eq!(drawn().unwrap()[1], "0<0%");
        // The track stays as it is until the thumb is let go.
        t.slide(0, 50, false);
        assert_eq!(drawn().unwrap()[1], "0<50%");
        t.slide(0, 50, true);
        assert_eq!(drawn().unwrap()[1], "10<50%");
    }

    #[test]
    fn all_together_keep_their_distance_through_the_ends() {
        let mut t = open(&[80, 20]);
        let shown = drawn().unwrap();
        assert_eq!(
            shown,
            [
                "s0 · 此屏幕 10<80%",
                "s1 · 右侧屏幕 1 10<20%",
                "全部显示器 [调暗] [调亮] [关闭屏幕]",
                "· [详情]"
            ]
        );
        for _ in 0..3 {
            t.click("down");
        }
        let down = [(0, 75), (1, 15), (0, 70), (1, 10), (0, 65)];
        assert_eq!(t.asked(), down);
        let all = "全部显示器 [恢复原来的亮度] [调暗] [调亮] [关闭屏幕]";
        assert_eq!(drawn().unwrap()[2..], [all, "· [详情]"]);
        for _ in 0..3 {
            t.click("up");
        }
        let up = [(0, 70), (0, 75), (1, 15), (0, 80), (1, 20)];
        assert_eq!(t.asked(), up);
        // No further than the last one goes, so that the way back begins at once.
        t.enter("+100");
        t.enter("+100");
        assert_eq!(t.asked(), [(0, 100), (1, 100)]);
        t.enter("-10");
        assert_eq!(t.asked(), [(1, 90)], "80 and 70 more is 100 still");
        t.enter("+100");
        t.asked();
        t.panel.typed("40");
        let foot = "按 Enter 生效 [全部设为 40%!]";
        assert_eq!(drawn().unwrap()[2..], [all, foot]);
        t.enter("40");
        assert_eq!(t.asked(), [(0, 40), (1, 40)]);
        // From there on they are together.
        t.click("down");
        assert_eq!(t.asked(), [(0, 35), (1, 35)]);
        t.click("restore");
        assert_eq!(t.asked(), [(0, 80), (1, 20)]);
    }

    #[test]
    fn an_older_look_does_not_undo_what_was_set() {
        let mut t = open(&[80]);
        t.slide(0, 50, true);
        drawn();
        t.reads(0, Some(80), 0);
        // Its own steps end beside it.
        t.reads(0, Some(49), 1);
        assert_eq!(drawn(), None);
        // Its own buttons were used. The way back is to where it was at the opening.
        t.reads(0, Some(90), 1);
        let shown = drawn().unwrap();
        assert_eq!(shown[1..], ["10<90%", "· [恢复 80%] [详情] [关闭屏幕]"]);
        // Nor does a look move the thumb that is held.
        t.slide(0, 70, false);
        drawn();
        t.reads(0, Some(20), 2);
        assert_eq!(drawn(), None);
    }

    #[test]
    fn a_wish_that_is_not_taken_is_said_and_may_be_made_again() {
        let mut t = open(&[80]);
        t.enter("50");
        t.panel.news(News::Set {
            id: 0,
            number: 1,
            took: false,
        });
        let shown = drawn().unwrap();
        assert_eq!(shown[2], "s0 没有接受刚才的调整，请再试一次");
        assert_eq!(shown[3], "按 Enter 生效 [设为 50%!] [恢复 80%]");
        t.reads(0, Some(80), 1);
        assert_eq!(drawn().unwrap()[1], "10<80%");
        t.enter("50");
        assert_eq!(t.asked(), [(0, 50), (0, 50)]);
        assert_eq!(drawn().unwrap().len(), 3);
    }

    #[test]
    fn monitors_come_and_go_and_some_do_not_answer() {
        let mut t = open(&[80, 60]);
        t.slide(0, 50, true);
        t.panel.news(News::Screens(screens(&[2, 0])));
        let shown = drawn().unwrap();
        let expected = [
            "s2 · 此屏幕：正在读取…",
            "s0 · 右侧屏幕 1 10<50%",
            "全部显示器 [恢复 80%] [关闭屏幕]",
            "· [详情]",
        ];
        assert_eq!(shown, expected);
        t.reads(2, None, 1);
        assert!(drawn().unwrap()[0].starts_with("s2 · 此屏幕：没有回应"));
        t.asked();
        // Nothing is asked of one that does not answer, until it does.
        t.enter("20");
        assert_eq!(t.asked(), [(0, 20)]);
        t.reads(2, Some(70), 2);
        assert_eq!(drawn().unwrap()[0], "s2 · 此屏幕 10<70%");
        t.panel.news(News::Screens(vec![]));
        assert_eq!(drawn().unwrap(), ["没有找到显示器"]);
        t.panel.close();
        t.panel.news(News::Screens(screens(&[0])));
        assert_eq!(drawn(), None);
    }

    #[test]
    fn it_says_what_it_cannot_do() {
        let (tx, _orders) = channel();
        let mut panel = Panel::new(Host::default().remote(), tx, None);
        assert!(!panel.settled());
        panel.begin();
        assert_eq!(drawn().unwrap(), ["正在读取显示器的亮度…"]);
        let own = Screen {
            built_in: true,
            ..Screen::default()
        };
        panel.news(News::Screens(vec![own]));
        assert!(!panel.settled(), "it is asked as the others are");
        assert_eq!(drawn().unwrap()[0], "自带的屏幕：正在读取…");
        panel.news(News::Read {
            id: 0,
            percent: None,
            through: 0,
        });
        assert!(panel.settled());
        let shown = drawn().unwrap();
        let no = "没有能调亮度的显示器，其他功能在「详情」里 [详情] [关闭屏幕]";
        let why = "自带的屏幕：Windows 没有让它调亮度，更新显卡驱动后再试";
        assert_eq!(shown, [why, no]);
        for (text, foot) in [
            ("144hz", "这个显示器不能改刷新率 [详情] [关闭屏幕]"),
            ("hdr", "这个显示器不支持 HDR [详情] [关闭屏幕]"),
            ("off", "按 Enter 生效 [关闭屏幕!]"),
        ] {
            panel.typed(text);
            assert_eq!(drawn().unwrap()[1], foot);
        }
        panel.typed("");
        // Nothing is known of it, and there is nothing to keep a name in.
        panel.event(Event::Clicked { id: "more".into() });
        let shown = drawn().unwrap();
        assert_eq!(shown, ["自带的屏幕", " [返回]"]);
    }

    #[test]
    fn a_page_for_each_monitor_with_the_way_to_the_others() {
        let mut t = open(&[80, 60]);
        drawn();
        t.click("more");
        let page = |others: &str, name: &str| {
            let rest = [
                "最高 144 Hz",
                "支持 HDR",
                "HDR (关闭) [开启]",
                "刷新率 [60 Hz] [100 Hz] (144 Hz)",
                "切换 HDR 或刷新率时，画面会黑一下 [返回]",
            ];
            let mut page = vec![others.to_string(), format!("{name} [设置别名]")];
            page.extend(rest.map(String::from));
            page
        };
        let first = page("(此屏幕) [右侧屏幕 1]", "s0");
        assert_eq!(drawn().unwrap(), first);
        t.click("see.1");
        assert_eq!(drawn().unwrap(), page("[此屏幕] (右侧屏幕 1)", "s1"));
        t.click("hdr.off");
        t.click("hdr.on");
        t.click("rate.144");
        assert_eq!(t.ordered(), [Order::Hdr { id: 1, on: true }]);
        // It went meanwhile.
        t.panel.news(News::Screens(screens(&[0, 2])));
        let gone = ["[此屏幕] [右侧屏幕 1]", "这个显示器已经断开 [返回]"];
        assert_eq!(drawn().unwrap(), gone);
        // What is typed is answered under the sliders.
        t.panel.typed("30");
        assert_eq!(drawn().unwrap()[3], "按 Enter 生效 [设为 30%!]");
        t.panel.typed("");
        t.click("more");
        t.click("return");
        assert_eq!(drawn().unwrap()[3], "· [详情]");
    }

    #[test]
    fn a_monitor_is_given_a_name() {
        let mut t = open(&[80, 60]);
        t.click("more");
        t.click("alias");
        let shown = drawn().unwrap();
        assert_eq!(shown[1], "<> [保存!] [取消]");
        assert_eq!(
            shown[6],
            "只在这里显示，不改 Windows 里的名称；留空就显示型号 [返回]"
        );
        t.write("书");
        t.write("书桌屏 ");
        // Enter in the input box does nothing meanwhile.
        t.panel.event(Event::Entered { text: "".into() });
        assert_eq!((t.ordered(), drawn()), (vec![], None));
        let (id, value) = ("alias".into(), "书桌屏 ".into());
        t.panel.event(Event::Submitted { id, value });
        let mut out = sent();
        let shown = lines(out.pop().unwrap().0).unwrap();
        let named = ["(书桌屏) [右侧屏幕 1]", "书桌屏 [修改别名]", "型号：s0"];
        assert_eq!(shown[..3], named);
        let (save, record) = out.pop().unwrap();
        let request = RequestId(1);
        assert_eq!((save, out.len()), (FromPlugin::Save { request }, 0));
        t.click("alias");
        assert_eq!(drawn().unwrap()[1], "<书桌屏> [保存!] [取消]");
        t.write("别的");
        t.click("cancel");
        t.click("see.1");
        t.click("alias");
        // Its model is no name.
        t.write("s1");
        t.click("save");
        let out = sent();
        assert!(out.iter().all(|m| matches!(m.0, FromPlugin::Ui { .. })));
        let names = Names::read(&record);
        assert_eq!(names.of(&path(0), &[]), Some("书桌屏"));
        assert_eq!(names.of(&path(1), &[]), None);
        let current = t.panel.names.as_ref().unwrap();
        assert_eq!(current.of(&path(0), &[]), Some("书桌屏"));
        assert_eq!(current.of(&path(1), &[]), None);
        // Its own name tells one that is elsewhere from the others.
        t.click("alias");
        t.write("竖屏");
        t.click("return");
        let shown = drawn().unwrap();
        assert_eq!(shown[..2], ["书桌屏 · 此屏幕 10<80%", "竖屏 10<60%"]);

        // The next time it is there, and may be taken away.
        let mut t = unread(1, Some(names));
        t.reads(0, Some(80), 0);
        t.panel.begin();
        assert_eq!(drawn().unwrap()[0], "书桌屏 · 144 Hz");
        t.click("more");
        t.click("alias");
        t.click("return");
        assert_eq!(sent().len(), 3, "nothing to keep, only drawn");
        t.click("more");
        t.click("alias");
        t.write("");
        t.click("return");
        assert_eq!(drawn().unwrap()[0], "s0 · 144 Hz");
    }

    #[test]
    fn a_name_that_is_being_written_is_there_again_after_a_trial() {
        let mut t = open(&[80]);
        t.click("more");
        t.click("alias");
        t.write("书桌");
        assert_eq!(
            drawn().unwrap()[0],
            "<> [保存!] [取消]",
            "the host has the rest"
        );
        t.click("rate.60");
        t.rate_is(60, true);
        t.click("back");
        assert_eq!(drawn().unwrap()[0], "<书桌> [保存!] [取消]");
        t.click("save");
        assert_eq!(drawn().unwrap()[0], "书桌 [修改别名]");
    }

    #[test]
    fn another_look_at_the_same_desk_ends_nothing_the_person_does() {
        let mut t = open(&[80, 20]);
        for _ in 0..3 {
            t.click("down");
        }
        t.panel.news(News::Screens(screens(&[0, 1])));
        t.asked();
        for _ in 0..3 {
            t.click("up");
        }
        assert_eq!(t.asked().last(), Some(&(1, 20)), "they keep their distance");
        // One goes with its thumb held: the host says nothing more of it.
        t.slide(1, 40, false);
        t.panel.news(News::Screens(screens(&[0])));
        t.panel.news(News::Left);
        assert_eq!(sent().pop(), Some((FromPlugin::Close, vec![])));
        t.panel.begin();
        t.panel.news(News::Screens(screens(&[0, 1])));
        t.reads(1, Some(50), 99);
        assert_eq!(drawn().unwrap()[1], "s1 · 右侧屏幕 1 10<50%");
    }

    #[test]
    fn one_that_hdr_may_lock_has_the_way_out_beside_it() {
        let mut t = unread(1, None);
        let mut now = screens(&[0]);
        now[0].hdr = Some(true);
        t.panel.news(News::Screens(now));
        t.reads(0, None, 0);
        t.panel.begin();
        let why = "s0：没有回应。HDR 开着时，有的显示器不让改亮度 [关闭 HDR]";
        assert_eq!(drawn().unwrap()[0], why);
        t.click("unlock.0");
        assert_eq!(t.ordered(), [Order::Hdr { id: 0, on: false }]);
        t.reads(0, Some(40), 1);
        assert_eq!(drawn().unwrap()[0], "s0 · 144 Hz", "HDR is as good as off");
    }

    #[test]
    fn a_trial_releases_the_slider_it_hides() {
        let mut t = open(&[5]);
        t.slide(0, 50, false);
        t.enter("60hz");
        t.rate_is(60, true);
        t.click("back");
        t.rate_is(144, true);
        // The slider disappeared, so the host never sent the release.
        t.reads(0, Some(70), 1);
        assert_eq!(drawn().unwrap()[1], "10<70%");
        t.panel.news(News::Left);
        assert_eq!(sent(), [(FromPlugin::Close, vec![])]);
    }

    #[test]
    fn enter_never_changes_another_screens_hdr_or_rate() {
        let (tx, orders) = channel();
        let panel = Panel::new(Host::default().remote(), tx, None);
        let mut t = Test { panel, orders };
        t.panel.begin();
        t.enter("hdr");
        let mut other = screens(&[7]);
        other[0].place = Place::There(Side::Right, None);
        t.panel.news(News::Screens(other.clone()));
        assert_eq!(t.ordered(), [], "Enter before discovery");
        let label = |t: &Test| said(t.panel.drawn.as_ref().unwrap().find("apply.7").unwrap());
        assert_eq!(label(&t), "[右侧屏幕开启 HDR]");
        t.click("apply.7");
        assert_eq!(t.ordered(), [Order::Hdr { id: 7, on: true }]);
        t.enter("60hz");
        assert_eq!(t.ordered(), [], "Enter after discovery");
        assert_eq!(label(&t), "[右侧屏幕改为 60 Hz]");
        t.panel.news(News::Screens(screens(&[8])));
        t.click("apply.7");
        assert_eq!(t.ordered(), [], "the labeled monitor has gone");
        t.panel.news(News::Screens(other));
        t.click("apply.7");
        assert_eq!(
            t.ordered(),
            [Order::Rate {
                id: 7,
                rate: 60,
                keep: false
            }]
        );
    }

    #[test]
    fn a_refresh_rate_goes_back_unless_the_person_keeps_it() {
        let (id, keep) = (0, false);
        let order = |rate, keep| vec![Order::Rate { id, rate, keep }];
        let mut t = open(&[80]);
        t.click("more");
        t.click("rate.60");
        t.click("rate.100");
        assert_eq!(t.ordered(), order(60, false), "one at a time");
        assert_eq!(drawn().unwrap(), ["正在改为 60 Hz，画面会黑一下…"]);
        let at = t.rate_is(60, true);
        let shown = drawn().unwrap();
        let foot = "15 秒后自动恢复 144 Hz [保留!] [恢复 144 Hz]";
        assert_eq!(shown, ["已改为 60 Hz，画面正常吗？", "1.0", foot]);
        // Not the Enter that asked for it, nor does the panel go while the screen is dark.
        t.enter("60hz");
        t.panel.news(News::Left);
        t.panel.news(News::Time(at + Duration::from_millis(14_500)));
        let foot = "1 秒后自动恢复 144 Hz，按 Enter 保留 [保留!] [恢复 144 Hz]";
        assert_eq!(drawn().unwrap()[1..], ["0.1", foot]);
        assert_eq!(t.ordered(), []);
        t.panel.news(News::Time(at + TRIAL));
        assert_eq!(t.ordered(), order(144, false));
        assert_eq!(drawn().unwrap()[0], "s0 · 60 Hz", "until it is done");
        t.rate_is(144, true);
        assert_eq!(drawn().unwrap()[0], "s0 · 144 Hz");

        // Kept.
        t.click("return");
        t.enter("60 hz");
        let at = t.rate_is(60, true);
        t.panel.news(News::Time(at + Duration::from_secs(2)));
        t.enter("60 hz");
        // Not before it is known where another one would go back to.
        t.enter("100hz");
        let kept = [order(60, false), order(60, true)].concat();
        assert_eq!(t.ordered(), kept);
        t.rate_is(60, true);

        // The panel closed before the person said so.
        t.enter("100hz");
        t.rate_is(100, true);
        t.panel.close();
        assert_eq!(t.ordered(), [order(100, keep), order(60, keep)].concat());

        // Too late, though the time was not told yet.
        sent();
        let mut t = open(&[80]);
        t.enter("60hz");
        let at = Instant::now().checked_sub(TRIAL).unwrap();
        let (rate, took) = (60, true);
        t.panel.news(News::Rate { id, rate, took, at });
        t.click("keep");
        assert_eq!(t.ordered(), [order(60, keep), order(144, keep)].concat());
    }

    #[test]
    fn a_refresh_rate_that_is_not_taken_is_said() {
        let mut t = open(&[80]);
        t.enter("60hz");
        sent();
        t.rate_is(60, false);
        let out = sent();
        let text = "没有改成 60 Hz，请在 Windows 设置里试试".into();
        let level = Weight::Error;
        assert_eq!(out[0].0, FromPlugin::Notify { text, level });
        t.ordered();
        for (text, foot) in [
            (
                "165hz",
                "没有 165 Hz，可以选 60、100、144 [详情] [关闭屏幕]",
            ),
            ("144hz", "已经是 144 Hz [详情] [关闭屏幕]"),
            ("60hz", "按 Enter 生效 [改为 60 Hz!]"),
        ] {
            t.panel.typed(text);
            assert_eq!(drawn().unwrap()[2], foot);
        }
        t.enter("165hz");
        assert_eq!(t.ordered(), []);
    }

    #[test]
    fn a_failed_screen_off_leaves_the_panel_open_for_retry() {
        let mut t = open(&[80]);
        t.panel.wait_for_off();
        sent();
        t.click("off");
        t.click("off");
        assert_eq!(t.ordered(), [Order::Off]);
        assert!(sent().is_empty());
        t.panel.off_ready(false);
        assert!(matches!(
            sent()[0].0,
            FromPlugin::Notify {
                level: Weight::Error,
                ..
            }
        ));
        t.click("off");
        assert_eq!(t.ordered(), [Order::Off]);
        t.panel.off_ready(true);
        assert_eq!(sent(), [(FromPlugin::Close, vec![])]);
    }

    #[test]
    fn hdr_and_the_screens_go_on_and_off() {
        let mut t = open(&[80, 60]);
        t.panel.typed("hdr");
        assert_eq!(drawn().unwrap()[3], "按 Enter 生效 [此屏幕开启 HDR!]");
        t.enter("hdr");
        assert_eq!(drawn().unwrap()[3], "按 Enter 生效 [此屏幕关闭 HDR!]");
        // The last word counts, though the first is not done yet.
        t.enter("hdr off");
        assert_eq!(drawn().unwrap()[3], "HDR 已经关着 [详情]");
        let id = 0;
        let (on, off) = (Order::Hdr { id, on: true }, Order::Hdr { id, on: false });
        assert_eq!(t.ordered(), [on, off]);
        let done = |on, took| News::Hdr { id, on, took };
        t.panel.news(done(true, true));
        t.enter("hdr off");
        assert_eq!(t.ordered(), []);
        t.panel.news(done(false, false));
        assert_eq!(
            drawn().unwrap()[3],
            "按 Enter 生效 [此屏幕关闭 HDR!]",
            "it is on still"
        );
        let mut now = screens(&[0, 1]);
        now[0].hdr = Some(true);
        t.panel.news(News::Screens(now));
        t.enter("hdr");
        assert_eq!(t.ordered(), [Order::Hdr { id, on: false }]);
        t.click("more");
        assert_eq!(drawn().unwrap()[4], "HDR (关闭) [开启]");
        t.click("return");
        sent();
        t.click("off");
        assert_eq!(t.ordered(), [Order::Off]);
        assert_eq!(sent(), [(FromPlugin::Close, vec![])]);
    }

    #[test]
    fn a_monitor_says_what_it_is() {
        let mut screen = Screen {
            size: (1920, 1080),
            rates: vec![60, 144],
            link: Some(Text::same("HDMI")),
            hdr: Some(true),
            ..Screen::default()
        };
        assert_eq!(
            spec(&screen),
            ["1920×1080 · 最高 144 Hz · HDMI", "支持 HDR"]
        );
        screen.spec = crate::edid::Spec {
            maker: None,
            size: Some((597, 336)),
            native: Some((2560, 1440)),
            year: Some(2023),
            nits: Some(455),
        };
        let first = "27 英寸 · 2560×1440 · 现在 1920×1080 · 最高 144 Hz · HDMI";
        let second = "支持 HDR，最亮约 455 尼特 · 2023 年生产";
        assert_eq!(spec(&screen), [first, second]);
        assert_eq!(spec(&Screen::default()), ["", ""]);
        let many = [24, 48, 60, 100, 120, 144, 165, 240];
        assert_eq!(few(&many, 48), [48, 60, 144, 165, 240]);
        assert_eq!(few(&many[..3], 60), [24, 48, 60]);
    }

    #[test]
    fn the_host_gets_each_logo_once_and_again_with_another_theme() {
        let mut t = unread(2, None);
        let pictures = || {
            let sent = sent().into_iter();
            let picture = |(m, bytes)| match m {
                FromPlugin::Picture { picture } => Some((picture.0, bytes)),
                _ => None,
            };
            sent.filter_map(picture).collect::<Vec<_>>()
        };
        t.panel.begin();
        let plain = (maker::PLAIN, maker::picture(maker::PLAIN, false).to_vec());
        assert_eq!(pictures(), std::slice::from_ref(&plain));
        t.reads(0, Some(5), 0);
        assert_eq!(pictures(), []);
        t.panel.theme();
        assert_eq!(pictures(), [plain]);
        let mut now = screens(&[0, 1]);
        now[1].logo = 4;
        t.panel.news(News::Screens(now));
        assert_eq!(pictures().len(), 1);
    }

    #[test]
    fn it_goes_when_the_person_does_but_not_from_under_their_hand() {
        let mut t = open(&[80]);
        sent();
        t.slide(0, 60, false);
        t.panel.news(News::Left);
        t.slide(0, 60, true);
        t.click("more");
        t.click("alias");
        t.panel.news(News::Left);
        t.click("return");
        assert!(sent().iter().all(|m| m.0 != FromPlugin::Close));
        t.panel.news(News::Left);
        t.panel.news(News::Left);
        assert_eq!(sent(), [(FromPlugin::Close, vec![])]);
    }

    #[test]
    fn all_of_it_is_in_english_too() {
        let seen = || {
            let (mut english, mut shown) = (true, None);
            for (message, _) in sent() {
                english &= !lang::has_chinese(&format!("{message:?}"));
                if matches!(message, FromPlugin::Ui { .. }) {
                    shown = lines(message);
                }
            }
            assert!(english, "{shown:?}");
            shown.unwrap_or_default()
        };
        let mut t = open(&[80, 50]);
        // All of it is said again when the language changes.
        sent();
        lang::with(lang::Lang::En, || {
            t.panel.language();
            assert_eq!(seen()[0], "s0 · This Display 10<80%");
            t.click("up");
            let all = "All displays [Restore All] [Dim] [Brighten] [Turn Off Displays]";
            assert_eq!(seen()[2], all);
            let apply = |t: &mut Test, text: &str| {
                t.panel.typed(text);
                seen()[3].clone()
            };
            for (text, foot) in [
                ("40", "Press Enter to apply [Set All to 40%!]"),
                ("-10", "Press Enter to apply [Dim All by 10%!]"),
                ("+5", "Press Enter to apply [Brighten All by 5%!]"),
                (
                    "60hz",
                    "Press Enter to apply [Change This Display to 60 Hz!]",
                ),
                ("144hz", "Already at 144 Hz [Details]"),
                ("165hz", "No 165 Hz. Choose from 60, 100, 144 [Details]"),
                ("hdr", "Press Enter to apply [Turn On HDR on This Display!]"),
                ("hdr off", "HDR is already off [Details]"),
                ("off", "Press Enter to apply [Turn Off Displays!]"),
                ("what", "Type 30, -10, 144hz, hdr, or off [Details]"),
            ] {
                assert_eq!(apply(&mut t, text), foot, "{text}");
            }
            t.click("more");
            assert_eq!(seen()[1], "s0 [Add Alias]");
            t.click("alias");
            t.write("Desk");
            seen();
            t.click("save");
            assert_eq!(seen()[1..3], ["Desk [Edit Alias]", "Model: s0"]);
            t.click("rate.60");
            seen();
            let at = t.rate_is(60, true);
            assert_eq!(
                seen()[0],
                "Desk is now at 60 Hz. Does everything look right?"
            );
            t.panel.news(News::Time(at + Duration::from_millis(14_500)));
            let foot =
                "Reverting in 1 second. Press Enter to keep 60 Hz [Keep!] [Revert to 144 Hz]";
            assert_eq!(seen()[2], foot);
            t.click("back");
            t.rate_is(144, false);
            seen();
            t.click("return");
            refuse(&mut t, 0);
            assert_eq!(
                seen()[2],
                "Desk · This Display didn’t accept the change. Try again"
            );
            let mut one = screens(&[5]);
            one[0].model = None;
            one[0].spec.maker = Some("BNQ".into());
            one[0].spec.nits = Some(455);
            one[0].spec.year = Some(2023);
            t.panel.news(News::Screens(one));
            assert_eq!(seen()[0], "BenQ Display: Loading…");
            t.reads(5, None, 0);
            seen();
            t.click("more");
            assert!(seen().contains(&"HDR, up to about 455 nits · Made in 2023".into()));
            t.panel.news(News::Screens(Vec::new()));
            assert_eq!(seen(), ["No displays found"]);
        });
    }

    #[test]
    #[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
    fn store_shots() {
        let Some(mut shots) = ft_plugin_run::shots::Shots::of("display") else {
            return;
        };
        let mut all = screens(&[0, 1]);
        let there: Vec<String> = all.iter().filter_map(|s| s.path.clone()).collect();
        let mut names = Names::default();
        for (screen, name) in all.iter_mut().zip([
            lang::tr!("主屏幕", "Main Display"),
            lang::tr!("竖屏", "Portrait Display"),
        ]) {
            names.give(screen.path.as_ref().unwrap(), &there, name);
            screen.model = None;
        }
        let first = &mut all[0];
        first.link = Some(Text::same("DisplayPort"));
        first.size = (3840, 2160);
        first.hdr = Some(true);
        first.spec = crate::edid::Spec {
            maker: None,
            size: Some((597, 336)),
            native: Some((3840, 2160)),
            year: Some(2025),
            nits: Some(600),
        };
        let (tx, orders) = channel();
        let panel = Panel::new(Host::default().remote(), tx, Some(names));
        let mut test = Test { panel, orders };
        test.panel.news(News::Screens(all));
        test.reads(0, Some(70), 0);
        test.reads(1, Some(45), 0);
        test.panel.begin();
        shots.take(sent());
        shots.save("levels", "");
        test.click("more");
        shots.take(sent());
        shots.save("about", "");
    }
}
