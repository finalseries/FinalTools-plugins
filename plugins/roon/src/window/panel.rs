//! The window as FinalTools' panel: what plays on the left, its words or what plays next on the right, and in place of both
//! what was searched for. FinalTools puts it under its input row ([`own_window::hosted`]) and keeps the keyboard, so what is typed and
//! pressed comes by way of it.

use ft_plugin_guest::core::ui::{Event, Kind as Component, Node, Tree};
use ft_plugin_guest::Remote;
use gpui::{
    linear_color_stop, linear_gradient, AnyElement, ClickEvent, FontWeight, Keystroke, Modifiers,
    MouseDownEvent,
};
use own_window::hosted::{Stand, LARGE};

use super::icons::{self, icon};
use super::list::{faint, kind, note};
use super::over::{rule, small};
use super::parts::{bar, button, button_in, shadow, time, tip, tip_of, Line};
use super::source::{Shape, Turn};
use super::words::Sung;
use super::*;
use crate::finder::Kind;
use crate::zones::{Output, State, Zone};

/// What is not a list of rows is no wider.
const PAGE: f32 = 560.;
/// From one page of rows to the next.
const ROWS: isize = 6;

/// Where the panel is.
pub struct Place {
    pub remote: Remote,
    /// What FinalTools is told of it; none without a FinalTools, where it has a ground of its own.
    pub window: Option<u64>,
    /// How it comes each time it is shown.
    pub stand: Option<Stand>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Tab {
    Words,
    Next,
    /// The person's own, which only YouTube has.
    Lists,
}

pub(super) struct Panel {
    pub place: Place,
    /// It is to be seen: FinalTools opened it and did not close it since.
    pub open: bool,
    /// What FinalTools was told of the keys: see [`Board::stand`].
    told: Option<(bool, bool)>,
    pub tab: Tab,
    /// What is typed in FinalTools' box to search for.
    pub query: String,
    /// All that is in FinalTools' box, whatever it is for. Nothing here can take it out.
    pub(super) boxed: String,
    /// What is typed there while the server is asked for: its address, and nothing to search for once it is there.
    address: String,
    /// Of what was found, only these.
    pub only: Option<Kind>,
    /// What plays is looked at, and what was searched for is still there behind it.
    aside: bool,
    pub sung: Sung,
    pub turn: Turn,
    /// Nobody has chosen what is on the right since it was opened, nor is it known whether something plays.
    pub begins: bool,
    /// A song was chosen while nothing played: its words are on the right once it is there.
    pub sings: bool,
}

impl Panel {
    pub fn new(place: Place, lyrics: bool, source: Source) -> Panel {
        Panel {
            place,
            open: true,
            told: None,
            tab: if lyrics { Tab::Words } else { Tab::Next },
            query: String::new(),
            boxed: String::new(),
            address: String::new(),
            only: None,
            aside: false,
            sung: Sung::default(),
            turn: Turn::new(source),
            begins: true,
            sings: false,
        }
    }
}

impl Board {
    /// FinalTools opened the panel again.
    pub fn again_open(&mut self, remote: Remote, cx: &mut Context<Self>) {
        self.leave_search(cx);
        // They may be others by now.
        self.lists.clear();
        self.folded = true;
        (self.over, self.keys, self.setting, self.wrong) = (None, false, None, None);
        self.toast = None;
        if let Some(panel) = &mut self.panel {
            panel.place.remote = remote;
            (panel.open, panel.told) = (true, None);
            (panel.query, panel.address) = Default::default();
            panel.boxed.clear();
            (panel.only, panel.aside) = (None, false);
            (panel.begins, panel.sings) = (true, false);
        }
        // It may be another list by now.
        self.guess.forget();
        self.tastes = false;
        self.begin_tab();
        self.follow_guess();
        self.stand();
        cx.notify();
    }

    /// FinalTools closed it.
    pub fn closed(&mut self, cx: &mut Context<Self>) {
        self.held = None;
        self.setting = None;
        self.player().let_go();
        self.show_film(None);
        self.watch(false);
        self.shine.again();
        if let Some(panel) = &mut self.panel {
            panel.open = false;
        }
        self.leave_page(cx);
        cx.notify();
    }

    /// Tells FinalTools that this window is the panel, and which keys are for it: Esc while there is something to go back
    /// from, and all of them while a hotkey is set by pressing it or a TV's code is typed.
    pub fn stand(&mut self) {
        let back = self.over.is_some() || self.keys || self.is_searching();
        let back = back || self.signs || self.in_lists() && self.lists.depth() > 1;
        let back = back || self.tastes && self.is_guessing();
        let keys = self.setting.is_some() || matches!(self.over, Some(Over::Code));
        let Some(panel) = self.panel.as_mut().filter(|p| p.open) else {
            return;
        };
        let Some(window) = panel.place.window else {
            return;
        };
        if panel.told.replace((back, keys)) != Some((back, keys)) {
            let height = LARGE.1 as u32;
            let kind = Component::Window {
                window,
                height,
                back,
                keys,
                action: None,
            };
            let id = "window".into();
            panel.place.remote.ui(Tree {
                root: Node { id, kind },
            });
        }
    }

    /// `text` is in FinalTools' box now.
    pub fn typed(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = crate::zones::clean(text);
        // It may be a password that was meant for the page: it is not searched for, nor kept.
        let secret = self.signs && !text.is_empty();
        if let Some(panel) = &mut self.panel {
            panel.boxed = if secret { String::new() } else { text.clone() };
        }
        if secret {
            self.strays = true;
            return cx.notify();
        }
        if self.is_naming() {
            self.naming = Some(text);
            return cx.notify();
        }
        let lone = matches!(self.player().view(), View::Found { .. });
        if let Some(panel) = &mut self.panel {
            panel.aside = false;
            (panel.query, panel.address) = match lone {
                true => (String::new(), text.clone()),
                false => (text.clone(), String::new()),
            };
        }
        if text.is_empty() || lone {
            self.typed += 1;
            (self.waits, self.chosen) = (None, None);
            self.finder.clear();
            if let Some(panel) = &mut self.panel {
                panel.only = None;
            }
        } else {
            (self.keys, self.setting, self.over) = (false, None, None);
            self.search_soon(text, cx);
        }
        cx.notify();
    }

    /// What was searched for is there, or about to be, and in place of what plays.
    pub(super) fn is_searching(&self) -> bool {
        let Some(panel) = self.panel.as_ref().filter(|p| !p.aside) else {
            return false;
        };
        // A list that was opened stays while the server is looked for again, and all else is under what plays.
        if self.player().shown().is_none() {
            return self.finder.opened().is_some() && self.stays();
        }
        let lone = matches!(self.player().view(), View::Found { .. });
        let typed = !panel.query.is_empty() && !lone;
        let found = self.waits.is_some() || self.finder.found().is_some();
        typed || found || self.finder.opened().is_some()
    }

    /// There is something to go back to.
    pub(super) fn is_aside(&self) -> bool {
        let aside = self.panel.as_ref().is_some_and(|p| p.aside);
        aside && self.player().shown().is_some()
    }

    /// What plays is about to be there: what is around it keeps its place meanwhile.
    fn stays(&self) -> bool {
        let looks = matches!(self.player().view(), View::Looking | View::Lost(_));
        looks || self.tube().is_some()
    }

    /// To what plays, with the words still in FinalTools' box, or back to what was found.
    pub(super) fn go_aside(&mut self, aside: bool, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.panel {
            panel.aside = aside;
        }
        (self.chosen, self.over) = (None, None);
        cx.notify();
    }

    /// A key FinalTools' box had no use for.
    pub fn pressed(&mut self, event: &Event, window: &mut Window, cx: &mut Context<Self>) {
        let Event::Key {
            key,
            ctrl,
            alt,
            shift,
            win,
            held,
        } = event
        else {
            return;
        };
        if let Some(press) = self.setting {
            let modifiers = Modifiers {
                control: *ctrl,
                alt: *alt,
                shift: *shift,
                platform: *win,
                function: false,
            };
            let stroke = Keystroke {
                modifiers,
                key: key.clone(),
                key_char: None,
            };
            self.set_key(press, &stroke, window, cx);
            return self.stand();
        }
        if matches!(self.over, Some(Over::Code)) {
            if !(*alt || *win) {
                self.code_key(key, *ctrl, cx);
            }
            return self.stand();
        }
        // What else is pressed is not for what is under the page.
        if self.signs {
            match (ctrl, key.as_str()) {
                _ if *alt || *win => return,
                (true, "w") => self.leave(),
                (_, "escape") => self.leave_page(cx),
                _ => return,
            }
            return self.stand();
        }
        if self.name_key(key, cx) {
            return;
        }
        let query = self.panel.as_ref().map(|p| p.query.clone());
        let query = query.unwrap_or_default();
        let panel = self.panel.as_ref();
        let empty = panel.is_some_and(|p| p.query.is_empty() && p.address.is_empty());
        let plain = empty && self.over.is_none() && !self.keys;
        let plain = plain && !self.is_searching() && !held;
        match (ctrl, key.as_str()) {
            _ if *alt || *win => return,
            (true, "p") if !held => self.play_or_pause(),
            (true, "b") => self.skip(true),
            (true, "n") => self.skip(false),
            (true, "m") if *shift => self.shrink(cx),
            (true, "w") => self.leave(),
            (true, _) => return,
            (_, "enter") if matches!(self.player().view(), View::Found { .. }) => {
                // Typed before it was known that there is none.
                if !query.is_empty() {
                    self.typed(&query, cx);
                }
                let address = self.panel.as_ref().map(|p| p.address.clone());
                if let Some(address) = address.filter(|a| !a.is_empty()) {
                    self.player().order(Order::Address(address));
                }
            }
            (_, "enter") => self.entered(query, cx),
            (_, "space") => self.play_or_pause(),
            (_, "up") => self.choose(-1, cx),
            (_, "down") => self.choose(1, cx),
            // As their names are, from left to right.
            (_, "left") if plain => self.step_source(false, cx),
            (_, "right") if plain => self.step_source(true, cx),
            (_, "pageup") => self.choose(-ROWS, cx),
            (_, "pagedown") => self.choose(ROWS, cx),
            (_, "escape" | "backspace") => self.escape(window, cx),
            (_, "tab") if !self.is_searching() => {
                let lists = self.tube().is_some();
                let tab = self.panel.as_ref().map_or(Tab::Next, |p| p.tab);
                let to = match tab {
                    Tab::Words => Tab::Next,
                    Tab::Next if lists => Tab::Lists,
                    Tab::Next | Tab::Lists => Tab::Words,
                };
                self.turn_to(to, cx);
            }
            _ => return,
        }
        self.stand();
        cx.notify();
    }

    /// The panel closes, and nothing else.
    pub(super) fn leave(&self) {
        if let Some(panel) = &self.panel {
            panel.place.remote.close();
            // FinalTools does not say so of what the plug-in closed.
            crate::app::ask(crate::app::Ask::Leave);
        }
    }

    /// What plays goes on in a small window of its own.
    pub(super) fn shrink(&mut self, cx: &mut Context<Self>) {
        self.over = None;
        crate::app::ask(crate::app::Ask::Small);
        cx.notify();
    }

    /// While YouTube plays nothing there are no words, and what to play is on the right.
    pub(super) fn begin_tab(&mut self) {
        let tube = self.tube().is_some();
        let plays = self.player().live().map(|z| z.playing.is_some());
        let Some(panel) = self.panel.as_mut().filter(|p| p.open && p.begins) else {
            return;
        };
        if let (true, Some(plays)) = (tube, plays) {
            panel.begins = false;
            if !plays {
                panel.tab = Tab::Next;
            }
        }
    }

    /// A song was chosen of those that play next or may be liked: its words are what is looked at then, if they are wanted at all.
    pub(super) fn turn_to_words(&mut self, cx: &mut Context<Self>) {
        let (wanted, idle) = (self.wants_words(), self.is_idle());
        let Some(panel) = self.panel.as_mut().filter(|_| wanted) else {
            return;
        };
        if idle {
            // Until then there is nothing to say in place of the list, and it may not play at all.
            panel.sings = true;
        } else {
            self.turn_to(Tab::Words, cx);
        }
    }

    fn wants_words(&self) -> bool {
        let player = self.player();
        player.look().lyrics && player.sites().any()
    }

    /// The song that was chosen is there. The person may not want its words any more.
    pub(super) fn sing(&mut self) {
        let (wanted, idle) = (self.wants_words(), self.is_idle());
        let Some(panel) = self.panel.as_mut().filter(|p| p.open && p.sings && !idle) else {
            return;
        };
        panel.sings = false;
        if wanted {
            panel.tab = Tab::Words;
            self.chosen = None;
        }
    }

    pub(super) fn turn_to(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.panel {
            panel.tab = tab;
            (panel.begins, panel.sings) = (false, false);
        }
        self.chosen = None;
        if tab == Tab::Lists && self.in_lists() {
            // One may have been made since.
            if let Some(output) = self.player().output().map(String::from) {
                self.lists.library_again(&output);
            }
        }
        self.follow_lists(cx);
        self.follow_guess();
        cx.notify();
    }

    pub(super) fn in_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let over = self.over(window, cx);
        let toast = self.toast(true);
        let (view, live, shown) = {
            let player = self.player();
            let live = player.live().is_some();
            (player.view().clone(), live, player.shown().is_some())
        };
        let lost = matches!(view, View::Lost(_)) && shown;
        let chosen = self.begin_rows();
        let searches = self.is_searching();
        let stays = self.stays();
        let now = cx.background_executor().now();
        let panel = self.panel.as_mut();
        if panel.is_some_and(|p| p.turn.moves(now)) {
            window.request_animation_frame();
        }
        self.shine.frame();
        if self.shine.moves(now) {
            window.request_animation_frame();
        }
        let (shape, then) = self.shape(window, cx);
        let page = |body: AnyElement| {
            let page = div().w(px(PAGE)).h_full().mx_auto().pt(px(12.)).flex();
            page.flex_col().child(body).into_any_element()
        };
        self.filmed = false;
        let body = if self.signs {
            self.page(window, cx)
        } else if self.keys {
            page(self.hotkeys(cx))
        } else if !shown && !stays {
            page(self.before(view, cx))
        } else if let Some(opened) = self.finder.opened().filter(|_| searches) {
            let list = self.opened(opened, live, cx);
            let wide = div().size_full().flex().flex_col().px(px(12.));
            let all = div().relative().size_full().child(wide.child(list));
            all.children(self.foot(cx)).into_any_element()
        } else if searches && shown {
            self.results(live, cx).into_any_element()
        } else {
            self.shines(now, window, cx);
            let left = self.stage(shape, cx).into_any_element();
            let before = (!shown).then_some(view);
            // As wide as it will be all the while, so that no line of the words breaks anew.
            let wide = window.viewport_size().width - px(then.left);
            let right = self.right(before, live, wide.into(), window, cx);
            let right = div().w(wide).h_full().flex_none().flex().child(right);
            let right = right.opacity(self.came(cx));
            let right = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .child(right);
            let both = div().size_full().flex().child(left).child(right);
            both.into_any_element()
        };
        self.end_rows(chosen);
        self.stand();
        if !self.filmed {
            self.show_film(None);
        }
        // What is over it is gone in a moment, and the film is to be there then.
        let open = self.panel.as_ref().is_some_and(|p| p.open);
        self.watch(open && self.tube().is_some());
        let tint = self.tint().color;
        let much = if theme::dark() { 0.14 } else { 0.1 };
        let (from, to) = (tint.opacity(much), tint.opacity(0.));
        let place = self.panel.as_ref().map(|p| &p.place);
        let alone = place.is_none_or(|p| p.window.is_none());
        let remote = place.map(|p| p.remote.clone());
        let stand = place.and_then(|p| p.stand.clone());
        let signs = self.signs;
        let plan = self.paid(self.source);
        let shine = plan.and_then(|plan| self.shine.over(plan, cx));
        let all = div()
            .id("window")
            .relative()
            .size_full()
            .overflow_hidden()
            // FinalTools has a ground behind it; nobody else has.
            .when(stand.is_none(), |d| d.bg(theme::base()))
            .text_color(theme::text())
            .text_size(px(13.))
            .font_family("Microsoft YaHei UI")
            .cursor_default()
            .track_focus(&self.own)
            .on_key_down(cx.listener(|board, e: &KeyDownEvent, window, cx| {
                let k = &e.keystroke;
                let event = Event::Key {
                    key: k.key.clone(),
                    ctrl: k.modifiers.control,
                    alt: k.modifiers.alt,
                    shift: k.modifiers.shift,
                    win: k.modifiers.platform,
                    held: e.is_held,
                };
                board.pressed(&event, window, cx);
            }))
            // The keyboard may be with another program, and this window cannot take it.
            .capture_any_mouse_down(move |_: &MouseDownEvent, _, _| {
                if let Some(remote) = remote.as_ref().filter(|_| !alone && !signs) {
                    remote.front();
                }
            })
            .child(self.pointer(cx))
            .child(div().absolute().size_full().bg(linear_gradient(
                // From below, so that there is no edge under the input row.
                45.,
                linear_color_stop(from, 0.),
                linear_color_stop(to, 0.6),
            )))
            .children(self.sweep(window, cx))
            .child(div().relative().size_full().child(body))
            .children(shine)
            .when(!shown && !stays && !self.keys, |d| {
                let line = div().absolute().top(px(11.)).right(px(20.));
                let line = line.flex().items_center().gap(px(12.));
                let names = self.source_names(shape.broad, cx);
                d.child(line.child(names).child(self.more_button(cx)))
            })
            .when(lost, |d| {
                let words = tr!(
                    "和 Roon 的连接断开了，正在重新连接…",
                    "Lost the connection to Roon. Reconnecting…"
                );
                let told = div().px(px(14.)).py(px(7.)).rounded_full();
                let told = told.bg(theme::raised()).border_1();
                let told = told.border_color(theme::line()).child(words);
                let up = if self.has_foot() { foot::ROOM } else { 16. };
                let line = div().absolute().left_0().right_0().bottom(px(up));
                d.child(line.flex().justify_center().child(told))
            })
            .children(over)
            .children(toast);
        match stand {
            Some(stand) => stand.comes(all).into_any_element(),
            None => all.into_any_element(),
        }
    }

    fn more_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let more = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.over = Some(Over::More);
            cx.notify();
        });
        // Not over the menu that it opens.
        let words = if self.over.is_none() {
            tr!("更多", "More")
        } else {
            ""
        };
        button("more", icons::more, (32., 18.), words, Some(more))
    }

    /// What plays, and what is done with it most.
    fn stage(&mut self, shape: Shape, cx: &mut Context<Self>) -> impl IntoElement {
        // All that is under the cover is as wide.
        let film = self.tube().is_some();
        let (zone, live) = {
            let player = self.player();
            (player.shown().cloned(), player.live().is_some())
        };
        let zone = zone.as_ref();
        let plays = zone.is_some_and(|z| matches!(z.state, State::Playing | State::Loading));
        let picture = self.picture(shape, plays, cx);
        let playing = zone.and_then(|z| z.playing.as_ref());
        let (title, by) = match playing {
            Some(playing) => {
                let lines = &playing.lines;
                let by = [&lines.line2, &lines.line3].into_iter().flatten();
                let by: Vec<&str> = by.map(String::as_str).filter(|b| !b.is_empty()).collect();
                let title = lines.line1.clone();
                (
                    title.unwrap_or(tr!("未知曲目", "Unknown Track").into()),
                    by.join(" · "),
                )
            }
            None => self.instead(zone),
        };
        let settings = zone.and_then(|z| z.settings);
        let main = zone.filter(|_| live).and_then(Zone::main);
        let (of, words) = match main {
            Some("pause") => (icons::pause, tr!("暂停", "Pause")),
            Some("stop") => (icons::stop, tr!("停止", "Stop")),
            _ => (icons::play, tr!("播放", "Play")),
        };
        let control = |what: &'static str| {
            cx.listener(move |board: &mut Board, _: &ClickEvent, _, _| {
                board.player().control(what);
            })
        };
        let back = zone.is_some_and(|z| z.previous) && live;
        let on = zone.is_some_and(|z| z.next) && live;
        let previous = back.then(|| control("previous"));
        let next = on.then(|| control("next"));
        let main = main.map(control);
        let round = div()
            .id("main")
            .debug_selector(|| "main".into())
            .size(px(50.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(if main.is_some() {
                theme::text()
            } else {
                theme::faint()
            })
            .child(icon(of, 23., theme::pane()))
            .when_some(main, |d, press| {
                d.hover(|s| s.opacity(0.88))
                    .active(|s| s.opacity(0.7))
                    .tooltip(tip_of("main", words))
                    .on_click(press)
            });
        let empty = || div().size(px(32.)).into_any_element();
        let shuffle = settings.map(|s| self.shuffle(s, 32., live, cx).into_any_element());
        let again = settings.map(|s| self.again(s, 32., live, cx).into_any_element());
        let transport = div()
            .w_full()
            .h(px(50.))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .px(px(6.))
            .child(shuffle.unwrap_or_else(empty))
            .child(button(
                "previous",
                icons::previous,
                (40., 24.),
                tr!("上一首", "Previous"),
                previous,
            ))
            .child(round)
            .child(button(
                "next",
                icons::next,
                (40., 24.),
                tr!("下一首", "Next"),
                next,
            ))
            .child(again.unwrap_or_else(empty));
        let few = |narrow: usize, wide: usize| if film { wide } else { narrow };
        let song = playing.and_then(|p| p.lines.written());
        let tells = |whole: &str, most: usize| match whole.chars().count() > most {
            true => Some(whole.to_string()),
            false => song
                .as_ref()
                .map(|_| tr!("复制歌手和歌名", "Copy Artist and Title").into()),
        };
        let (title_tip, by_tip) = (tells(&title, few(12, 28)), tells(&by, few(18, 42)));
        // They are no wider than they are written, so that nothing beside them is pressed.
        let title = div()
            .id("title")
            .debug_selector(|| "title".into())
            .min_w_0()
            .h(px(26.))
            .truncate()
            .text_size(px(19.))
            .line_height(px(26.))
            .font_weight(FontWeight::SEMIBOLD)
            .when_some(title_tip, |d, words| d.tooltip(tip(words)))
            .child(title);
        let title = div()
            .w_full()
            .h(px(26.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(self.copies(title, song.clone(), cx))
            .children(self.heart(cx))
            .children(self.save_button(cx));
        let by = div()
            .id("by")
            .debug_selector(|| "by".into())
            .max_w_full()
            .h(px(20.))
            .truncate()
            .line_height(px(20.))
            .text_color(theme::soft())
            .when_some(by_tip, |d, words| d.tooltip(tip(words)))
            .child(by);
        let words = div().flex().flex_col().items_start();
        let words = words.child(title).child(self.copies(by, song.clone(), cx));
        let loudness = self.loudness(zone, live, cx);
        let place = self.place_button(zone, cx);
        let trouble = self.tube().is_some_and(|t| t.trouble.is_some());
        let under = div()
            .flex_1()
            .min_h_0()
            .mt(px(6.))
            .flex()
            .flex_col()
            .opacity(self.came(cx))
            // On the way the row is wider than the cover.
            .when(shape.broad > 0. && shape.broad < 1., |d| {
                d.overflow_hidden()
            })
            .child(words.w_full().flex_none())
            .child(self.progress(zone, live, cx))
            .map(|d| match film {
                false => d
                    .child(transport.mt(px(12.)))
                    .child(loudness.w_full().mt(px(10.)))
                    .child(div().flex_1())
                    .child(place.w_full().mb(px(18.))),
                // There is the width for all of it in one row.
                true => d.child(
                    div()
                        .w_full()
                        .mt(px(10.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .child(transport.w(px(214.)).px_0())
                        .child(loudness.flex_1().min_w_0())
                        // What can be done about it needs the room.
                        .when(!trouble, |d| d.child(place.w(px(140.)))),
                ),
            });
        div()
            .w(px(shape.left))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .px(px((shape.left - shape.wide) / 2.))
            .border_r_1()
            .border_color(theme::line())
            .child(
                div()
                    .debug_selector(|| "cover".into())
                    .mt(px(between(14., 20., shape.broad)))
                    .w(px(shape.wide))
                    .h(px(shape.high))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .relative()
                    .child(super::shine::mark(&self.shine.places.cover))
                    .child(picture)
                    .children(self.film_over(shape, cx)),
            )
            .child(self.source_names(shape.broad, cx).mt(px(10.)))
            .child(under)
    }

    /// What the person pays for comes once the cover is there, and all that it flies between.
    fn shines(&mut self, now: std::time::Instant, window: &mut Window, cx: &mut Context<Self>) {
        let ready = |p: &Panel| p.open && p.turn.there(now);
        let ready = self.panel.as_ref().is_some_and(ready);
        let plan = self.paid(self.source).is_some();
        if self.shine.stands(plan, ready, cx) {
            // Nothing else may move now.
            window.request_animation_frame();
        }
        if ready && plan && self.shine.waits.is_none() {
            self.shine.waits = Some(cx.spawn(async move |board, cx| loop {
                cx.background_executor().timer(super::shine::RESTS).await;
                let asked = board.update(cx, |board, cx| {
                    if board.shine_with_song(cx) {
                        cx.notify();
                    }
                });
                if asked.is_err() {
                    break;
                }
            }));
        }
    }

    /// The song may be another. Whether a light goes over the letters now.
    pub(super) fn shine_with_song(&mut self, cx: &mut Context<Self>) -> bool {
        let (song, plays) = {
            let player = self.player();
            let plays = player.shown().is_some_and(|z| z.state == State::Playing);
            (player.song(), plays)
        };
        let open = self.panel.as_ref().is_some_and(|p| p.open);
        self.shine.heard(song, open && plays, cx)
    }

    /// Puts the film over the cover once it is known where that is.
    fn film_over(&mut self, shape: Shape, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let open = self.panel.as_ref().is_some_and(|p| p.open);
        let seen = self.tube().is_some_and(|t| t.film);
        self.filmed = open && seen && shape.broad >= 1.;
        let me = cx.entity();
        self.filmed.then(|| {
            canvas(
                move |bounds, window, cx| {
                    let at = super::lists::spot(bounds, 12., window);
                    me.update(cx, |board, _| board.show_film(Some(at)));
                },
                |_, _, _, _| (),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        })
    }

    fn progress(&self, zone: Option<&Zone>, live: bool, cx: &mut Context<Self>) -> gpui::Div {
        let playing = zone.and_then(|z| z.playing.as_ref());
        let whole = div().w_full().h(px(32.)).mt(px(8.)).flex_none();
        if let Some(words) = self.no_bar(zone, false) {
            let line = div().h_full().flex().items_center().text_size(px(12.));
            let line = line
                .text_color(theme::soft())
                .justify_between()
                .child(words);
            return whole.child(line.children(self.ad_pills(cx)));
        }
        let look = Line::of(self.tint().color);
        let Some((at, length, line)) = self.wind(zone, live, look, cx) else {
            // What has no end has no bar, and all else keeps its place.
            let dot = div().size(px(6.)).rounded_full().bg(theme::live());
            let on_air = div().flex().h_full().items_center().gap(px(6.));
            let on_air = on_air.text_size(px(12.)).text_color(theme::live());
            return whole.when(playing.is_some(), |d| {
                d.child(on_air.child(dot).child(tr!("直播", "Live")))
            });
        };
        let times = div()
            .w_full()
            .flex()
            .justify_between()
            .text_size(px(11.))
            .line_height(px(15.))
            .text_color(theme::soft())
            .child(time(at))
            .child(format!("−{}", time(length - at)));
        whole.child(div().flex().child(line)).child(times)
    }

    /// Where in the song it is, how long that is, and the bar to go elsewhere in it. None when it has no end.
    pub(super) fn wind(
        &self,
        zone: Option<&Zone>,
        live: bool,
        look: Line,
        cx: &mut Context<Self>,
    ) -> Option<(f64, f64, gpui::Stateful<gpui::Div>)> {
        let playing = zone.and_then(|z| z.playing.as_ref())?;
        let length = playing.length.filter(|l| *l >= 1.)?;
        let at = playing.position.unwrap_or(0.);
        let song = self.player().song();
        let held = match self.held {
            Some(Held::Song(of, part)) if of == song => Some(part),
            _ => None,
        };
        let part = held.unwrap_or((at / length) as f32);
        let at = held.map_or(at, |h| f64::from(h) * length).min(length);
        let may = live && zone.is_some_and(|z| z.seek);
        let place = self.song_bar.clone();
        let of = place.clone();
        let press = cx.listener(move |board, e: &MouseDownEvent, _, cx| {
            let part = super::parts::part(of.get(), e.position);
            board.held = Some(Held::Song(song, part));
            cx.notify();
        });
        let held = held.is_some();
        let look = Line { held, ..look };
        let line = bar("song", part, place, look, may.then_some(press));
        Some((at, length, line))
    }

    fn loudness(&self, zone: Option<&Zone>, live: bool, cx: &mut Context<Self>) -> gpui::Div {
        let outputs = zone.map_or(&[][..], |z| &z.outputs);
        let line = div().h(px(28.)).flex_none();
        let line = line.flex().items_center().gap(px(8.));
        if let Some(ways) = self.ways_out(cx) {
            return line.child(ways);
        }
        let look = Line::of(theme::text().opacity(0.62));
        match outputs {
            [] => line,
            // One has its own volume here. How loud several are is not one number.
            [one] => line
                .child(self.mute_button(zone, live, cx))
                .child(self.volume("volume", None, one, look, live, cx))
                .children(number(one)),
            _ => line
                .child(self.mute_button(zone, live, cx))
                .child(self.all_volumes(None, outputs, live, cx))
                .child(faint(speakers(outputs.len()))),
        }
    }

    pub(super) fn mute_button(
        &self,
        zone: Option<&Zone>,
        live: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let muted = zone.and_then(Zone::muted).filter(|_| live);
        let (of, words) = match muted {
            Some(true) => (icons::muted, tr!("取消静音", "Unmute")),
            _ => (icons::sound, tr!("静音", "Mute")),
        };
        let mute = muted.map(|muted| {
            cx.listener(move |board: &mut Board, _: &ClickEvent, _, _| {
                board.player().mute(!muted);
            })
        });
        div()
            .ml(px(-6.))
            .child(button("mute", of, (30., 18.), words, mute))
    }

    /// Where it plays, and the way to other places.
    fn place_button(
        &self,
        zone: Option<&Zone>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let tint = self.tint();
        let (name, more) = match zone {
            None => (tr!("选择音箱", "Choose Speaker").into(), None),
            Some(zone) => (zone.name.clone(), device(zone)),
        };
        let open = matches!(self.over, Some(Over::Devices | Over::Code));
        div()
            .id("devices")
            .debug_selector(|| "devices".into())
            .h(px(38.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .rounded(px(10.))
            .border_1()
            .border_color(theme::line())
            .bg(theme::fill())
            .when(!open, |d| d.hover(|s| s.border_color(theme::faint())))
            .child(icon(self.place_icon(), 16., tint.color))
            .child(match more {
                None => div().flex_1().min_w_0().truncate().child(name),
                Some(_) => div().flex_none().max_w(px(150.)).truncate().child(name),
            })
            .children(more.map(|more| {
                let more = div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(format!("· {more}"));
                more.text_color(theme::soft())
            }))
            .child(icon(icons::down, 16., theme::soft()))
            .on_click(cx.listener(|board, _: &ClickEvent, _, cx| {
                board.over = Some(Over::Devices);
                cx.notify();
            }))
    }

    /// The words, or what plays next; until something can play, what there is to say `before`.
    fn right(
        &mut self,
        before: Option<View>,
        live: bool,
        wide: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab = self.panel.as_ref().map_or(Tab::Next, |p| p.tab);
        let settings = self.player().shown().and_then(|z| z.settings);
        let lists = self.tube().is_some();
        let one = |of: Tab, id: &'static str, words: &'static str, cx: &mut Context<Self>| {
            let on = tab == of;
            let turn = cx.listener(move |board, _: &ClickEvent, _, cx| board.turn_to(of, cx));
            div()
                .id(id)
                .debug_selector(|| id.into())
                .h(px(28.))
                .px(px(if lists { 12. } else { 16. }))
                .flex()
                .items_center()
                .rounded(px(7.))
                .text_color(if on { theme::text() } else { theme::soft() })
                .when(on, |d| {
                    let shade = shadow(gpui::black().opacity(0.12), 1., 3.);
                    d.bg(theme::raised())
                        .font_weight(FontWeight::SEMIBOLD)
                        .shadow(shade)
                })
                .when(!on, |d| d.hover(|s| s.text_color(theme::text())))
                .on_click(turn)
                .child(words)
        };
        let tabs = div()
            .p(px(3.))
            .flex()
            .gap(px(2.))
            .rounded(px(9.))
            .bg(theme::fill())
            .child(one(Tab::Words, "tab-words", tr!("歌词", "Lyrics"), cx))
            .child(one(Tab::Next, "tab-next", tr!("接下来", "Queue"), cx))
            .when(lists, |d| {
                d.child(one(Tab::Lists, "tab-lists", tr!("歌单", "Playlists"), cx))
            });
        // It is about what comes after all that plays next, and said under that too.
        let radio = settings.filter(|_| !lists || tab == Tab::Next);
        let radio = radio.map(|s| self.radio(s, (icons::on_and_on, 32.), live, cx));
        let who = self.who(cx);
        let found = self.is_aside().then(|| {
            let back = cx.listener(|board, _: &ClickEvent, _, cx| board.go_aside(false, cx));
            let words = tr!("回到搜索结果", "Back to Search Results");
            button("to-found", icons::find, (32., 18.), words, Some(back))
        });
        let top = div()
            .h(px(54.))
            .flex_none()
            .pl(px(if lists { 20. } else { 28. }))
            .pr(px(20.))
            .flex()
            .items_center()
            .gap(px(4.))
            .child(tabs)
            .child(div().flex_1())
            .children(found)
            .children(radio)
            .children(who)
            .child(self.more_button(cx));
        let body = match (before, tab) {
            (Some(view), _) => self.before(view, cx),
            (None, Tab::Words) => self.words(live, window, cx),
            (None, Tab::Lists) => self.my_lists(wide, live, cx),
            (None, Tab::Next) if self.is_guessing() => self.guessed(36., live, cx),
            (None, Tab::Next) => {
                let (list, count) = self.next_up(live, cx);
                let line = faint(
                    trf!(zh: ("{count} 首"), en: ("{}", lang::count(count, "song", "songs"))),
                )
                .px(px(36.))
                .pb(px(4.));
                let list = div().flex_1().min_h_0().px(px(16.)).flex().child(list);
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .when(count > 0, |d| d.child(line))
                    .child(list)
                    .into_any_element()
            }
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(top)
            .child(body)
    }

    /// Under the last of what plays next: what comes then.
    pub(super) fn after_all(&self, live: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.player().shown().and_then(|z| z.settings);
        let on = settings.is_some_and(|s| s.radio);
        let source = self.player().source();
        if settings.is_none() || source == Source::External {
            return div().h(px(52.));
        }
        let tint = self.tint();
        let set = cx.listener(move |board: &mut Board, _: &ClickEvent, _, _| {
            board.player().set("auto_radio", (!on).into());
        });
        let after = tr!(
            "队列播完后，继续放类似的音乐",
            "Starts when the queue ends."
        );
        let (title, how, words) = match (on, self.tube().is_some()) {
            (true, false) => (
                tr!("之后由 Roon Radio 继续", "Roon Radio plays next"),
                after,
                tr!("已开启", "On"),
            ),
            (true, true) => (
                tr!("之后继续放相似音乐", "Similar music plays next"),
                after,
                tr!("已开启", "On"),
            ),
            (false, false) => (
                tr!("播完就停", "Playback stops after the queue"),
                tr!(
                    "打开 Roon Radio，会继续放类似的音乐",
                    "Turn on Roon Radio to keep playing similar music."
                ),
                tr!("开启", "Turn On"),
            ),
            (false, true) => (
                tr!("播完就停", "Stops after the queue"),
                tr!("打开后，会继续放类似的音乐", "Turn on for similar music."),
                tr!("开启", "Turn On"),
            ),
        };
        let (back, front) = match on {
            true => (tint.color.opacity(0.15), tint.color),
            false => (theme::fill(), theme::soft()),
        };
        let line = div().h(px(52.)).w_full().px(px(8.)).flex().items_center();
        let line = line.gap(px(12.)).border_t_1().border_color(theme::line());
        line.child(
            div()
                .size(px(40.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(icons::on_and_on, 20., front)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().line_height(px(18.)).child(title))
                .child(small(how)),
        )
        .child(
            div()
                .id("after-all")
                .debug_selector(|| "after-all".into())
                .px(px(12.))
                .py(px(5.))
                .rounded_full()
                .bg(back)
                .text_size(px(12.))
                .text_color(front)
                .when(live, |d| d.hover(|s| s.opacity(0.8)).on_click(set))
                .child(words),
        )
    }

    /// What was searched for, with the kinds to choose from.
    fn results(&mut self, live: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let only = self.panel.as_ref().and_then(|p| p.only);
        let own = match self.player().source() {
            Source::Roon => &[Kind::Composer, Kind::Work, Kind::Playlist][..],
            Source::YouTube => &[Kind::Playlist, Kind::Video],
            Source::External => &[Kind::Playlist],
        };
        let kinds = [Kind::Track, Kind::Album, Kind::Artist];
        let kinds = kinds.iter().chain(own).copied().map(Some);
        let chip = |(n, of): (usize, Option<Kind>)| {
            let on = only == of;
            let choose = cx.listener(move |board, _: &ClickEvent, _, cx| {
                if let Some(panel) = &mut board.panel {
                    panel.only = of;
                }
                board.chosen = None;
                board.sections.set_offset(Point::default());
                cx.notify();
            });
            div()
                .id(("kind", n))
                .debug_selector(|| format!("kind-{n}"))
                .h(px(28.))
                .px(px(13.))
                .flex()
                .items_center()
                .rounded_full()
                .bg(if on { theme::text() } else { theme::fill() })
                .text_color(if on { theme::pane() } else { theme::soft() })
                .when(!on, |d| d.hover(|s| s.text_color(theme::text())))
                .on_click(choose)
                .child(if of.is_none() {
                    tr!("全部", "All")
                } else {
                    kind(of)
                })
        };
        let chips: Vec<_> = [None]
            .into_iter()
            .chain(kinds)
            .enumerate()
            .map(chip)
            .collect();
        let how = tr!("按封面播放，再按一次暂停", "Click a cover to play or pause");
        let back = cx.listener(|board, _: &ClickEvent, _, cx| board.go_aside(true, cx));
        let back = button(
            "to-playing",
            icons::back,
            (32., 18.),
            tr!("回到播放器", "Back to Player"),
            Some(back),
        );
        let body = self.found(live, cx);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .h(px(54.))
                    .pl(px(14.))
                    .pr(px(24.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(back)
                    .border_b_1()
                    .border_color(theme::line())
                    .children(chips)
                    .child(div().flex_1())
                    .child(faint(how)),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(px(12.))
                    .flex()
                    .flex_col()
                    .child(body),
            )
            .children(self.foot(cx))
    }

    /// Where it plays: the outputs that play it, and the other zones, each as loud as it is.
    pub(super) fn places(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(standing) = self.tube() {
            return self.tube_places(standing, window, cx);
        }
        let (zone, joinable, others, live) = {
            let player = self.player();
            let zone = player.shown().cloned();
            let joinable = player.joinable().into_iter();
            let joinable: Vec<String> = joinable.map(|(_, o)| o.id.clone()).collect();
            let all = player.view().zones().map(|z| z.all.clone());
            let shown = zone.as_ref().map(|z| z.id.clone());
            let other = |z: &Zone| Some(&z.id) != shown.as_ref();
            let others: Vec<Zone> = all.unwrap_or_default().into_iter().filter(other).collect();
            let live = matches!(player.view(), View::Zones(_));
            (zone, joinable, others, live)
        };
        let tint = self.tint();
        let mut lines: Vec<AnyElement> = Vec::new();
        let outputs = zone.as_ref().map_or(&[][..], |z| &z.outputs);
        for (n, output) in outputs.iter().enumerate() {
            let id = output.id.clone();
            let part = cx.listener(move |board, _: &ClickEvent, _, cx| {
                board.player().part(&id);
                cx.notify();
            });
            let id = output.id.clone();
            let sleeps = output.sleeps();
            let power = sleeps.filter(|_| live).map(|sleeps| {
                let words = if sleeps {
                    tr!("唤醒", "Wake")
                } else {
                    tr!("待机", "Standby")
                };
                let switch = cx.listener(move |board: &mut Board, _: &ClickEvent, _, _| {
                    board.player().sleep(&id, !sleeps);
                });
                let said = format!("power-{n}").into();
                button_in(said, "power", icons::power, (28., 16.), words, Some(switch))
            });
            let does = match sleeps {
                Some(true) => tr!("待机中", "On standby"),
                _ if outputs.len() > 1 => tr!("一起播放中", "Playing in the group"),
                _ => tr!("正在这里播放", "Playing here"),
            };
            let own = act(
                ("part", n),
                tr!("移出", "Ungroup"),
                tr!("不再一起播放", "Remove from the group"),
                part,
            );
            let own = own.debug_selector(|| format!("part-{n}"));
            let head = head(icons::speaker, &output.name, does, tint.color)
                .children(power)
                .when(outputs.len() > 1 && live, |d| d.child(own));
            let look = Line::of(tint.color);
            let volume = self.volume(&format!("volume-{n}"), None, output, look, live, cx);
            // Each has a button and a volume of the same names.
            let card = card(head).id(("output", n));
            let card = card.bg(tint.color.opacity(0.1));
            lines.push(card.child(loud(output, volume)).into_any_element());
        }
        let moves = live && zone.as_ref().is_some_and(|z| z.queue != Some(0));
        let mut joins = 0;
        let mut join = |output: &Output, cx: &mut Context<Self>| {
            let (id, n) = (output.id.clone(), joins);
            joins += 1;
            let join = cx.listener(move |board: &mut Board, _: &ClickEvent, _, _| {
                board.player().join(&id);
            });
            act(
                ("join", n),
                tr!("一起播放", "Group"),
                tr!(
                    "和现在的音箱放一样的音乐",
                    "Play the same music as the current speaker"
                ),
                join,
            )
            .debug_selector(|| format!("join-{n}"))
        };
        for (n, other) in others.iter().enumerate() {
            let id = other.id.clone();
            let choose = cx.listener(move |board, _: &ClickEvent, window, cx| {
                board.over = None;
                board.player().choose_zone(&id);
                board.heard(Default::default(), window, cx);
            });
            let id = other.id.clone();
            let transfer = cx.listener(move |board: &mut Board, _: &ClickEvent, _, cx| {
                board.over = None;
                board.player().transfer(&id);
                cx.notify();
            });
            let song = other.playing.as_ref().and_then(|p| p.lines.line1.clone());
            let does = match (other.state, song) {
                (State::Playing, Some(song)) => trf!("正在播放「{song}」", "Playing “{song}”"),
                (State::Playing, None) => tr!("正在播放", "Playing").into(),
                _ => device(other).unwrap_or(tr!("未在播放", "Not playing").into()),
            };
            let can = |o: &&Output| live && joinable.contains(&o.id);
            let one = match other.outputs.as_slice() {
                [one] => Some(one),
                _ => None,
            };
            let joins = one.filter(can).map(|one| join(one, cx));
            let to = tr!("把现在的音乐转到这里", "Move the current music here");
            let to = act(("move", n), tr!("转到这里", "Move Here"), to, transfer);
            let to = to.debug_selector(|| format!("move-{n}"));
            let head = head(icons::speaker, &other.name, &does, theme::soft())
                .children(joins)
                .when(moves, |d| d.child(to));
            let volume = one.filter(|o| o.volume.is_some()).map(|one| {
                let (id, look) = (format!("other-{n}"), Line::of(theme::text().opacity(0.5)));
                let volume = self.volume(&id, Some(&other.id), one, look, live, cx);
                loud(one, volume)
            });
            let card = card(head)
                .id(("zone", n))
                .debug_selector(|| format!("zone-{n}"))
                .children(volume)
                .when(live, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(theme::fill()))
                        .on_click(choose)
                });
            lines.push(card.into_any_element());
            // Of a group each by itself.
            for output in other.outputs.iter().filter(|_| other.outputs.len() > 1) {
                if can(&output) {
                    let name = div().flex_1().min_w_0().truncate();
                    let line = div()
                        .flex()
                        .items_center()
                        .h(px(34.))
                        .pl(px(42.))
                        .pr(px(8.));
                    let line = line.child(name.child(output.name.clone()));
                    lines.push(line.child(join(output, cx)).into_any_element());
                }
            }
        }
        if lines.is_empty() {
            lines.push(
                note(
                    tr!("没有播放区域", "No zones"),
                    tr!("Roon 里没有可用的音箱", "Roon has no speakers available."),
                )
                .into_any_element(),
            );
        }
        let is_roon = self.player().source() == Source::Roon;
        let here = (live && is_roon).then(|| div().child(rule()).child(self.here_line(cx)));
        // Under the list, which is as high as it may be.
        let under = if here.is_some() { 64. } else { 0. };
        let high = window.viewport_size().height - px(96. + under);
        self.places_sheet(window, cx)
            .child(
                div()
                    .px(px(10.))
                    .py(px(4.))
                    .child(faint(tr!("在哪里播放", "Play on")).text_size(px(11.5))),
            )
            .child(rule().mt(px(2.)))
            .child(
                div()
                    .id("places")
                    .max_h(high)
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(lines),
            )
            .children(here)
            .into_any_element()
    }
}

/// How loud it is, as Roon writes it.
fn number(output: &Output) -> Option<impl IntoElement> {
    let volume = output.volume.as_ref()?;
    let words = match volume.muted {
        Some(true) => tr!("静音", "Muted").into(),
        _ => volume.shown()?,
    };
    let number = div().min_w(px(28.)).flex_none().text_right();
    Some(
        number
            .text_size(px(12.))
            .text_color(theme::soft())
            .child(words),
    )
}

pub(super) fn speakers(count: usize) -> String {
    trf!(zh: ("{count} 个音箱"), en: ("{}", lang::count(count, "speaker", "speakers")))
}

/// The device of a zone that has one with a name of its own.
fn device(zone: &Zone) -> Option<String> {
    match zone.outputs.as_slice() {
        [one] => Some(one.name.clone()).filter(|n| !n.is_empty() && *n != zone.name),
        _ => None,
    }
}

pub(super) fn head(of: &'static str, name: &str, does: &str, color: gpui::Hsla) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(icon(of, 18., color))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .line_height(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name.to_string()),
                )
                .child(small(does)),
        )
}

pub(super) fn card(head: gpui::Div) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .px(px(8.))
        .py(px(7.))
        .rounded(px(9.))
        .child(head)
}

/// The volume under what it is the volume of. A press on it is for nothing else.
pub(super) fn loud(output: &Output, volume: impl IntoElement) -> impl IntoElement {
    div()
        .id("loud")
        .pl(px(26.))
        .h(px(24.))
        .flex()
        .items_center()
        .gap(px(8.))
        // Nor is one that is let go beside it.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(volume)
        .children(number(output))
}

/// Something to do with a place.
fn act(
    id: (&'static str, usize),
    words: &'static str,
    how: &'static str,
    press: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(9.))
        .py(px(4.))
        .rounded(px(7.))
        .border_1()
        .border_color(theme::line())
        .text_size(px(12.))
        .hover(|s| s.bg(theme::fill()))
        .tooltip(tip(how))
        .on_click(move |e, window, cx| {
            cx.stop_propagation();
            press(e, window, cx);
        })
        .child(words)
}
