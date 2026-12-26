//! What is in the window: on the left the places to look at, on the right what is there, each thing with what can be done
//! with it. What is typed in the box is looked for in the whole house.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    div, img, px, uniform_list, AnyElement, Context, Div, Entity, Focusable, FontWeight, Image,
    ImageFormat, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent, ScrollHandle,
    SharedString, Stateful, Subscription, Task, UniformListScrollHandle, Window,
};
use line_field::{Field, Said as Typed};
use own_window::beside::Listening;
use own_window::theme;

use super::card::Drag;
use super::sign_in::SignIn;
use super::Bell;
use crate::home::{self, Call, Home, Kind};
use crate::icons;
use crate::kept::{Account, Chosen, Folder};
use crate::link::{Link, Patience, Said, Status, View};
use crate::login::{self, Seen};
use crate::net::Trouble;

/// How often it looks whether the program is still the one that is installed.
const TICK: Duration = Duration::from_secs(60);
/// How long what was done is said, and what Assist answers.
const SAID: Duration = Duration::from_secs(8);
/// A house says many things at once, which are drawn together.
const TOGETHER: Duration = Duration::from_millis(30);
/// A second press comes no sooner.
const TWICE: Duration = Duration::from_millis(600);
/// Cards at once. More are in the table of all, which draws only what is to be seen.
const MOST_CARDS: usize = 200;

/// The places on the left, what is free around the cards and between them, and the least a card is wide.
const SIDE: f32 = 216.;
const PAD: f32 = 16.;
const GAP: f32 = 10.;
const CARD: f32 = 176.;
const ROW: f32 = 40.;

/// What the window needs of the computer.
#[derive(Clone)]
pub struct Tools {
    /// Those in the local network, on the thread that asks.
    pub find: Arc<dyn Fn() -> Vec<Seen> + Send + Sync>,
    pub browse: Rc<dyn Fn(&str) -> bool>,
    /// Brings FinalTools' input window up. Whether it could.
    pub summon: Rc<dyn Fn() -> bool>,
    /// The program was updated or removed.
    pub stale: Rc<dyn Fn() -> bool>,
    pub patience: Patience,
}

/// What is looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum At {
    Favorites,
    Area(String),
    /// Devices nobody put anywhere.
    Nowhere,
    Started,
    Sensors,
    All,
}

/// What is asked before it is done.
#[derive(Clone, Debug, PartialEq)]
pub enum Sure {
    Call(Call),
    SignOut,
}

pub struct Board {
    pub folder: Folder,
    pub tools: Tools,
    account: Option<Account>,
    pub chosen: Chosen,
    pub link: Option<Rc<Link>>,
    /// Ends when there is another connection.
    _told: Task<()>,
    pub sign_in: SignIn,
    pub search: Entity<Field>,
    /// None until the person chose: then it is what there is.
    pub at: Option<At>,
    /// Of the table of all: only this kind, and what is aside, too.
    pub kind: Option<Kind>,
    pub aside: bool,
    /// The cards of what is offline, which are many where a device is gone for good.
    pub offline: bool,
    /// The entities of the table.
    pub rows: Vec<String>,
    pub sure: Option<(Sure, Instant)>,
    pub drag: Option<Drag>,
    /// What was done, and whether it went wrong.
    pub said: Option<(SharedString, bool)>,
    unsaid: Task<()>,
    pictures: HashMap<&'static str, Arc<Image>>,
    cards: ScrollHandle,
    table: UniformListScrollHandle,
    /// The panel finds the window as long as this is here.
    pub listening: Option<Listening>,
    _kept: Vec<Subscription>,
    _tick: Task<()>,
}

impl Board {
    pub fn new(folder: Folder, tools: Tools, window: &mut Window, cx: &mut Context<Self>) -> Board {
        let search = cx.new(|cx| Field::new("", "搜索设备", 13., theme::field, cx));
        let sign_in = SignIn::new(cx);
        let kept = vec![
            cx.subscribe_in(&search, window, Self::search_said),
            cx.subscribe_in(&sign_in.address, window, Self::address_said),
        ];
        let tick = cx.spawn_in(window, async move |board, cx| loop {
            cx.background_executor().timer(TICK).await;
            let tick = |b: &mut Board, w: &mut Window, _: &mut Context<Board>| {
                if !w.is_window_active() && b.sign_in.waits.is_none() && (b.tools.stale)() {
                    b.close(w);
                }
            };
            if board.update_in(cx, tick).is_err() {
                return;
            }
        });
        let mut board = Board {
            account: None,
            chosen: folder.chosen(),
            folder,
            tools,
            link: None,
            _told: Task::ready(()),
            sign_in,
            search,
            at: None,
            kind: None,
            aside: false,
            offline: false,
            rows: Vec::new(),
            sure: None,
            drag: None,
            said: None,
            unsaid: Task::ready(()),
            pictures: HashMap::new(),
            cards: ScrollHandle::new(),
            table: UniformListScrollHandle::new(),
            listening: None,
            _kept: kept,
            _tick: tick,
        };
        match board.folder.account() {
            Some(account) => board.enter(account, window, cx),
            None => {
                board.look(cx);
                board.focus(window, cx);
            }
        }
        board
    }

    /// The house of this account is the one that is shown from here on.
    pub fn enter(&mut self, account: Account, window: &mut Window, cx: &mut Context<Self>) {
        let bell = Bell::default();
        let rings = bell.clone();
        let patience = self.tools.patience;
        let link = Link::new(account.clone(), patience, move || rings.ring());
        self.link = Some(Rc::new(link));
        self.account = Some(account);
        self.at = None;
        self.drop_open();
        self._told = cx.spawn(async move |board, cx| loop {
            bell.rung().await;
            cx.background_executor().timer(TOGETHER).await;
            if board.update(cx, Self::renewed).is_err() {
                return;
            }
        });
        self.focus(window, cx);
        cx.notify();
    }

    /// What was begun with a house is over with it: another one may have a door of the same name.
    fn drop_open(&mut self) {
        self.sure = None;
        self.drag = None;
    }

    /// Something is new in the view.
    pub fn renewed(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.link.clone() else {
            return;
        };
        let said = link.view().take_said();
        for said in said {
            match said {
                Said::Wrong(why) => self.say(why, true, cx),
                Said::Assist(answer) => self.say(format!("Assist：{answer}"), false, cx),
            }
        }
        if self.signed_out() {
            self.drop_open();
            // Who is at it already is not disturbed.
            if self.sign_in.wrong.is_none() && self.sign_in.waits.is_none() {
                self.sign_in.wrong = Some(Trouble::SignedOut.says().into());
                if let Some(account) = &self.account {
                    let address = account.address.to_string();
                    let field = &self.sign_in.address;
                    field.update(cx, |f, cx| f.set(&address, cx));
                }
                self.look(cx);
            }
        }
        cx.notify();
    }

    /// There is nobody Home Assistant would let in.
    pub fn signed_out(&self) -> bool {
        let link = self.link.as_ref();
        link.is_none_or(|l| l.view().status == Status::Not(Trouble::SignedOut))
    }

    /// The box that is to be typed in.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let field = match self.signed_out() {
            true => &self.sign_in.address,
            false => &self.search,
        };
        let focus = field.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    }

    /// What the panel left: something to look for, or nothing.
    pub fn take_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((text, dark)) = self.folder.take_ask() {
            theme::set_dark(dark);
            if !text.trim().is_empty() && !self.signed_out() {
                self.search.update(cx, |f, cx| f.set(text.trim(), cx));
                self.search_changed();
            }
        }
        // The panel may have changed it.
        self.chosen = self.folder.chosen();
        self.focus(window, cx);
        cx.notify();
    }

    pub fn say(&mut self, text: impl Into<SharedString>, wrong: bool, cx: &mut Context<Self>) {
        self.said = Some((text.into(), wrong));
        self.unsaid = cx.spawn(async move |board, cx| {
            cx.background_executor().timer(SAID).await;
            let _ = board.update(cx, |board, cx| {
                board.said = None;
                cx.notify();
            });
        });
        cx.notify();
    }

    /// Changes what is chosen, where the panel may have changed it meanwhile. Whether that is kept.
    pub fn choose(&mut self, cx: &mut Context<Self>, how: impl FnOnce(&mut Chosen)) -> bool {
        let mut chosen = self.folder.chosen();
        how(&mut chosen);
        let kept = self.folder.keep_chosen(&chosen);
        if !kept {
            self.say("没能记住这次的改动", true, cx);
        }
        self.chosen = chosen;
        cx.notify();
        kept
    }

    pub fn favor(&mut self, id: &str, cx: &mut Context<Self>) {
        self.choose(cx, |c| match c.favorites.iter().position(|f| f == id) {
            Some(at) => drop(c.favorites.remove(at)),
            None => c.favorites.push(id.into()),
        });
    }

    pub fn call(&mut self, call: Call, cx: &mut Context<Self>) {
        if call.careful {
            self.sure = Some((Sure::Call(call), Instant::now()));
        } else if let Some(link) = &self.link {
            link.call(call);
        }
        cx.notify();
    }

    /// Does something with an entity as it is now, which may be another than was drawn.
    pub fn with(
        &mut self,
        id: &str,
        what: impl FnOnce(&home::Entity) -> Option<Call>,
        cx: &mut Context<Self>,
    ) {
        let link = self.link.as_ref();
        if let Some(call) = link.and_then(|l| what(l.view().home.get(id)?)) {
            self.call(call, cx);
        }
    }

    /// The person is sure.
    pub fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((sure, since)) = self.sure.take() else {
            return;
        };
        if since.elapsed() < TWICE {
            self.sure = Some((sure, Instant::now()));
            return;
        }
        match sure {
            Sure::Call(call) => {
                let careful = false;
                self.call(Call { careful, ..call }, cx);
            }
            Sure::SignOut => self.sign_out(window, cx),
        }
        cx.notify();
    }

    fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.folder.forget_account() {
            self.say("没能删掉登录信息，请再试一次", true, cx);
            return;
        }
        self.link = None;
        self.drop_open();
        self.said = None;
        self._told = Task::ready(());
        if let Some(account) = self.account.take() {
            // It is gone from this computer whether or not Home Assistant hears of it.
            let told = async move { login::sign_out(&account) };
            let told = cx.background_executor().spawn(told);
            cx.spawn(async move |board, cx| {
                if told.await.is_err() {
                    let _ = board.update(cx, |board, cx| {
                        let text = "这台电脑已退出。没能告诉 Home Assistant，可以在它的「个人资料 › 安全」里删掉这次登录";
                        board.sign_in.wrong = Some(text.into());
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        self.sign_in.wrong = None;
        self.look(cx);
        self.focus(window, cx);
    }

    pub fn words(&self, cx: &Context<Self>) -> String {
        self.search.read(cx).text().trim().to_owned()
    }

    fn search_changed(&mut self) {
        self.sure = None;
        self.cards.set_offset(Default::default());
        self.to_top();
    }

    fn search_said(
        &mut self,
        _: &Entity<Field>,
        said: &Typed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match said {
            Typed::Changed => self.search_changed(),
            Typed::Enter if self.sure.is_some() => self.confirm(window, cx),
            Typed::Enter => {
                let words = self.words(cx);
                let first = self.link.as_ref().and_then(|l| {
                    let view = l.view();
                    let now = self.now(&view.home);
                    let found = self.found(&view.home, &now, &words);
                    found.first().map(|e| e.id.clone())
                });
                if let Some(id) = first {
                    self.with(&id, home::Entity::press, cx);
                }
            }
            Typed::Escape if self.sure.is_some() => self.sure = None,
            Typed::Escape => self.search.update(cx, |f, cx| f.set("", cx)),
            Typed::Up => self.step(-1, cx),
            Typed::Down => self.step(1, cx),
            Typed::Lines => self.say("复制的有好几行，这里只能贴一行", true, cx),
            Typed::Tab | Typed::Space => {}
        }
        cx.notify();
    }

    fn to_top(&self) {
        self.table.scroll_to_item(0, gpui::ScrollStrategy::Top);
    }

    /// The next one of the places.
    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(link) = self.link.clone() else {
            return;
        };
        let (places, now) = {
            let view = link.view();
            (places(&view.home), self.now(&view.home))
        };
        let at = places.iter().position(|p| *p == now).unwrap_or(0) as isize;
        let at = (at + by).rem_euclid(places.len() as isize);
        self.go(places[at as usize].clone(), cx);
    }

    pub fn go(&mut self, at: At, cx: &mut Context<Self>) {
        self.at = Some(at);
        self.offline = false;
        if !self.search.read(cx).text().is_empty() {
            self.search.update(cx, |f, cx| f.set("", cx));
        }
        self.cards.set_offset(Default::default());
        self.to_top();
        cx.notify();
    }

    /// Where the person is: what they chose, as long as it is there, or else where most is to be seen.
    pub fn now(&self, home: &Home) -> At {
        match &self.at {
            Some(At::Area(id)) if home.area(id).is_none() => {}
            Some(at) => return at.clone(),
            None => {}
        }
        let has = self.chosen.favorites.iter().any(|f| home.get(f).is_some());
        match home.areas.first() {
            Some(area) if !has => At::Area(area.id.clone()),
            _ => At::Favorites,
        }
    }

    /// Hands the sentence to Assist.
    pub fn assist(&mut self, cx: &mut Context<Self>) {
        let words = self.words(cx);
        if let Some(link) = self.link.as_ref().filter(|_| !words.is_empty()) {
            link.say(&words);
        }
        cx.notify();
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        let address = self.account.as_ref().map(|a| a.address.to_string());
        if address.is_some_and(|a| !(self.tools.browse)(&a)) {
            self.say("没能打开浏览器", true, cx);
        }
    }

    /// From now on the panel opens, not this.
    fn back_to_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The next time it would be the window again.
        if !self.choose(cx, |c| c.window = false) {
            return;
        }
        if (self.tools.summon)() {
            self.close(window);
        } else {
            let text = "下次打开就是小面板。没能叫出 FinalTools，请按它的快捷键";
            self.say(text, true, cx);
        }
    }

    fn close(&mut self, window: &mut Window) {
        self.listening = None;
        window.remove_window();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if !k.modifiers.control || k.modifiers.alt || k.modifiers.shift {
            return;
        }
        match k.key.as_str() {
            "w" => self.close(window),
            "o" => self.back_to_panel(window, cx),
            _ if self.signed_out() => return,
            "f" => self.focus(window, cx),
            "b" => self.browse(cx),
            "j" => self.assist(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    pub fn picture(&mut self, name: &'static str, size: f32) -> gpui::Img {
        let new = || {
            let png = icons::named(name).1.png;
            Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec()))
        };
        let picture = self.pictures.entry(name).or_insert_with(new);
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
        let searching = !self.words(cx).is_empty();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (at, place) in places(home).into_iter().enumerate() {
            let head = match (&place, at) {
                (_, 1) if !home.areas.is_empty() => Some("区域"),
                (At::Started, _) => Some("全部"),
                _ => None,
            };
            if let Some(head) = head {
                let head = faint(head).flex_none().px(px(10.)).pt(px(10.)).pb(px(2.));
                rows.push(head.into_any_element());
            }
            let (name, more) = self.sums_up(home, overview, &place);
            let on = place == *now && !searching;
            let row = div()
                .id(("place", at))
                .flex_none()
                .h(px(32.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(7.))
                .cursor_pointer()
                .when(on, |d| {
                    d.bg(theme::chosen()).font_weight(FontWeight::SEMIBOLD)
                })
                .when(!on, |d| d.hover(|d| d.bg(theme::hover())))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(faint(more).flex_none().font_weight(FontWeight::NORMAL))
                .on_click(cx.listener(move |board, _, window, cx| {
                    board.go(place.clone(), cx);
                    board.focus(window, cx);
                }));
            rows.push(row.into_any_element());
        }
        let search = boxed(self.search.clone()).mx(px(10.));
        div()
            .flex_none()
            .w(px(SIDE))
            .h_full()
            .pt(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .bg(theme::side())
            .border_r_1()
            .border_color(theme::line())
            .child(search)
            .child(
                div()
                    .id("places")
                    .flex_1()
                    .min_h_0()
                    .px(px(6.))
                    .pb(px(8.))
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .children(rows),
            )
    }

    /// The name of a place, and how it is there at a glance.
    fn sums_up(
        &self,
        home: &Home,
        overview: &home::Overview<'_>,
        at: &At,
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
                let lights = (lights > 0).then(|| format!("{lights} 灯亮"));
                let more: Vec<String> = warm.into_iter().chain(lights).collect();
                (area.name.clone().into(), more.join(" · "))
            }
            At::All => {
                let many = if self.aside {
                    home.count()
                } else {
                    overview.visible
                };
                ("所有实体".into(), count(many))
            }
            At::Favorites => {
                let many = self
                    .chosen
                    .favorites
                    .iter()
                    .filter(|id| home.get(id).is_some())
                    .count();
                ("收藏".into(), count(many))
            }
            At::Nowhere => ("没有区域".into(), count(overview.nowhere)),
            At::Started => ("场景和脚本".into(), count(overview.started)),
            At::Sensors => ("传感器".into(), count(overview.sensors)),
        }
    }

    pub fn within<'a>(&self, home: &'a Home, at: &At) -> Vec<&'a home::Entity> {
        match at {
            At::Favorites => {
                let own = self.chosen.favorites.iter();
                own.filter_map(|f| home.get(f)).collect()
            }
            At::Area(id) => home.in_area(Some(id)),
            At::Nowhere => {
                let mut all = home.in_area(None);
                all.retain(|e| e.kind().is_device());
                all
            }
            At::Started => {
                let mut all = home.of_kinds(&Kind::ALL, false);
                all.retain(|e| e.kind().is_started());
                all
            }
            At::Sensors => home.of_kinds(&[Kind::Binary, Kind::Sensor], false),
            At::All => {
                let own = self.kind;
                let mut all = home.of_kinds(&Kind::ALL, self.aside);
                all.retain(|e| own.is_none_or(|k| k == e.kind()));
                all
            }
        }
    }

    /// What is meant by the words there, of which Enter takes the first. Without words it is nothing.
    fn found<'a>(&self, home: &'a Home, now: &At, words: &str) -> Vec<&'a home::Entity> {
        let all = *now == At::All;
        let mut found = home.find(words, &self.chosen.favorites, all && self.aside);
        found.retain(|e| !all || self.kind.is_none_or(|k| k == e.kind()));
        found
    }

    fn head(
        &self,
        view: &View,
        overview: &home::Overview<'_>,
        now: &At,
        words: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let title: SharedString = match words {
            "" => self.sums_up(&view.home, overview, now).0,
            words => format!("找「{words}」").into(),
        };
        let dark = match now {
            At::Area(id) if words.is_empty() => overview.lights(id) == 0,
            _ => true,
        };
        div()
            .flex_none()
            .min_h(px(28.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .when(!dark, |d| {
                let off = button("dark", "关掉这里的灯");
                d.child(off.on_click(cx.listener(move |board, _, _, cx| {
                    let Some(link) = board.link.clone() else {
                        return;
                    };
                    let At::Area(id) = board.now(&link.view().home) else {
                        return;
                    };
                    let calls = lit(&link.view().home, &id);
                    for call in calls {
                        board.call(call, cx);
                    }
                })))
            })
            .when(!words.is_empty(), |d| {
                let label = match view.thinking {
                    true => "Assist 正在想…",
                    false => "让 Assist 执行这句话　Ctrl+J",
                };
                let assist = button("assist", label);
                d.child(assist.on_click(cx.listener(|b, _, _, cx| b.assist(cx))))
            })
    }

    /// The table of all, of which only what is to be seen is drawn.
    fn table(&mut self, view: &View, cx: &mut Context<Self>) -> Div {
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
            let name = kind.map_or("全部", Kind::name);
            chip(("kind", at), format!("{name} {many}"), kind == self.kind).on_click(cx.listener(
                move |board, _, _, cx| {
                    board.kind = kind;
                    board.to_top();
                    cx.notify();
                },
            ))
        });
        let chips = chips.collect::<Vec<_>>();
        let aside = chip("aside", "含隐藏和诊断", self.aside)
            .debug_selector(|| "aside".into())
            .on_click(cx.listener(|board, _, _, cx| {
                board.aside = !board.aside;
                board.to_top();
                cx.notify();
            }));
        let rows = cx.processor(|board: &mut Board, range: std::ops::Range<usize>, _, cx| {
            let Some(link) = board.link.clone() else {
                return Vec::new();
            };
            let view = link.view();
            let ids: Vec<String> = board.rows.get(range).unwrap_or_default().to_vec();
            let rows = ids.iter().map(|id| match view.home.get(id) {
                Some(entity) => board.row(&view, entity, cx).into_any_element(),
                None => div().h(px(ROW)).into_any_element(),
            });
            rows.collect()
        });
        let list = uniform_list("table", self.rows.len(), rows)
            .flex_1()
            .min_h_0()
            .track_scroll(&self.table);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(chips)
                    .child(aside),
            )
            .child(list)
    }

    fn row(&mut self, view: &View, entity: &home::Entity, cx: &mut Context<Self>) -> Stateful<Div> {
        let id: SharedString = entity.id.clone().into();
        let area = view.home.area_of(entity).to_owned();
        let says = match view.busy.contains(&entity.id) {
            true => "…".into(),
            false => entity.says(),
        };
        let press = entity.press().map(|call| {
            let id = id.clone();
            button(format!("press-{id}"), call.label).on_click(cx.listener(
                move |board, _, _, cx| {
                    board.with(&id, home::Entity::press, cx);
                },
            ))
        });
        div()
            .id(SharedString::from(format!("row-{id}")))
            .group("row")
            .w_full()
            .h(px(ROW))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_b_1()
            .border_color(theme::line())
            .hover(|d| d.bg(theme::hover()))
            .child(self.picture(icons::of(entity), 20.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_height(px(17.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .child(entity.name().to_owned()),
                    )
                    .child(faint(id.clone()).text_size(px(11.)).truncate()),
            )
            .child(faint(area).flex_none().w(px(80.)).truncate())
            .child(
                div()
                    .flex_none()
                    .w(px(130.))
                    .truncate()
                    .text_right()
                    .text_size(px(13.))
                    .child(says),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(52.))
                    .flex()
                    .justify_end()
                    .children(press),
            )
            .child(self.star(entity, cx))
    }

    pub fn star(&mut self, entity: &home::Entity, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.chosen.favorites.contains(&entity.id);
        let id = entity.id.clone();
        div()
            .id(SharedString::from(format!("star-{id}")))
            .debug_selector(|| format!("star-{id}"))
            .flex_none()
            .size(px(20.))
            .p(px(2.))
            .rounded(px(5.))
            .cursor_pointer()
            .when(!on, |d| d.invisible().group_hover("row", |d| d.visible()))
            .hover(|d| d.bg(theme::chosen()))
            .child(self.picture(icons::star(on), 16.))
            .on_click(cx.listener(move |board, _, _, cx| board.favor(&id, cx)))
    }

    fn foot(&self, view: &View, cx: &mut Context<Self>) -> Div {
        let (state, good): (SharedString, bool) = match view.status {
            Status::Ready => ("已连接，状态即时更新".into(), true),
            Status::Connecting => ("正在连接…".into(), false),
            Status::Not(trouble) if view.known => {
                let says = format!("{}。显示的是断开前的状态", trouble.says());
                (says.into(), false)
            }
            Status::Not(trouble) => (trouble.says().into(), false),
        };
        let (said, color) = match &self.said {
            Some((said, true)) => (said.clone(), theme::danger()),
            Some((said, false)) => (said.clone(), theme::text()),
            None if good => (state, theme::faint()),
            None => (state, theme::danger()),
        };
        let trouble = matches!(view.status, Status::Not(_));
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                faint(said)
                    .flex_1()
                    .min_w_0()
                    .text_color(color)
                    .max_h(px(68.))
                    .overflow_hidden(),
            )
            .when(trouble, |d| {
                let retry = cx.listener(|board: &mut Board, _: &gpui::ClickEvent, _, _| {
                    if let Some(link) = &board.link {
                        link.retry();
                    }
                });
                d.child(button("retry", "现在再试").on_click(retry))
            })
            .child(
                button("sign-out", "退出登录").on_click(cx.listener(|b, _, _, cx| {
                    b.sure = Some((Sure::SignOut, Instant::now()));
                    cx.notify();
                })),
            )
            .child(
                button("browser", "在浏览器打开　Ctrl+B")
                    .on_click(cx.listener(|b, _, _, cx| b.browse(cx))),
            )
            .child(
                button("panel", "改用小面板　Ctrl+O")
                    .on_click(cx.listener(|b, _, window, cx| b.back_to_panel(window, cx))),
            )
    }

    /// Asks over everything else.
    fn asks(&self, home: &Home, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (sure, _) = self.sure.as_ref()?;
        let (asks, hint, yes) = match sure {
            Sure::Call(call) => {
                let name = home.get(&call.entity).map_or(&*call.entity, |e| e.name());
                (
                    format!("要{}「{name}」吗？", call.label),
                    "会让人进得来，所以再按一次才执行",
                    format!("确认{}", call.label),
                )
            }
            Sure::SignOut => (
                "要退出登录吗？".into(),
                "会删掉这台电脑上的登录信息，收藏会留着",
                "退出登录".into(),
            ),
        };
        let card = div()
            .w(px(340.))
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .rounded(px(12.))
            .border_1()
            .border_color(theme::line())
            .bg(theme::card())
            .shadow_lg()
            .child(
                div()
                    .text_size(px(16.))
                    .line_height(px(23.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(asks),
            )
            .child(faint(hint))
            .child(
                div()
                    .pt(px(6.))
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(button("not", "不要").on_click(cx.listener(|b, _, _, cx| {
                        b.sure = None;
                        cx.notify();
                    })))
                    .child(
                        button("sure", yes)
                            .border_color(theme::danger())
                            .text_color(theme::danger())
                            .on_click(cx.listener(|b, _, window, cx| b.confirm(window, cx))),
                    ),
            );
        Some(
            div()
                .id("asks")
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::black().opacity(0.35))
                .child(card),
        )
    }

    fn home(&mut self, link: &Link, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let view = link.view();
        let words = self.words(cx);
        let now = self.now(&view.home);
        let overview = view.home.overview();
        let side = self.side(&view, &overview, &now, cx);
        let head = self.head(&view, &overview, &now, &words, cx);
        let mut found = match words.as_str() {
            "" => self.within(&view.home, &now),
            words => self.found(&view.home, &now, words),
        };
        let press = found.first().filter(|_| !words.is_empty());
        let press = press.and_then(|e| Some((e.press()?.label, e.name())));
        let enter = press.map(|(label, name)| format!("按 Enter：{label} {name}"));
        let none = match (&now, words.is_empty(), view.known) {
            _ if !found.is_empty() => enter,
            (_, _, false) => Some("正在读取你家的设备…".into()),
            (_, false, _) => Some("没有找到。可以换个词，或者让 Assist 执行这句话".into()),
            (At::Favorites, ..) => Some("还没有收藏。把鼠标移到一个设备上，点它的星星".into()),
            _ => Some("这里没有东西".into()),
        };
        let body: AnyElement = if now == At::All {
            self.rows = found.iter().map(|e| e.id.clone()).collect();
            self.table(&view, cx).into_any_element()
        } else {
            let gone = found.iter().filter(|e| !e.is_there()).count();
            // Those the person looks for or has chosen are to be seen all the same.
            let folds = gone > 0 && words.is_empty() && now != At::Favorites;
            if folds && !self.offline {
                found.retain(|e| e.is_there());
            }
            let fold = folds.then(|| {
                let label = match self.offline {
                    true => "收起离线的".into(),
                    false => format!("还有 {gone} 个离线"),
                };
                button("offline", label).on_click(cx.listener(|board, _, _, cx| {
                    board.offline = !board.offline;
                    cx.notify();
                }))
            });
            let more = found.len().saturating_sub(MOST_CARDS);
            let shown = found.into_iter().take(MOST_CARDS);
            let room = width - SIDE - 2. * PAD;
            let cols = ((room + GAP) / (CARD + GAP)).floor().max(1.) as u16;
            // Beside its area's name an entity needs no more of it.
            let short = matches!(now, At::Area(_)) && words.is_empty();
            // What is only read is as high as it needs, below what is used.
            let used = |e: &&home::Entity| !short || e.kind() < Kind::Binary;
            let (used, read): (Vec<_>, Vec<_>) = shown.partition(used);
            let grids = [used, read].into_iter().filter(|g| !g.is_empty());
            let grids = grids.map(|all| {
                let cards: Vec<_> = all
                    .into_iter()
                    .map(|e| self.card(&view, e, short, cx))
                    .collect();
                div().grid().grid_cols(cols).gap(px(GAP)).children(cards)
            });
            let grids: Vec<_> = grids.collect();
            div()
                .id("cards")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.cards)
                .child(div().flex().flex_col().gap(px(GAP)).children(grids))
                .children(fold.map(|f| div().pt(px(GAP)).flex().child(f)))
                .when(more > 0, |d| {
                    let more = format!("还有 {more} 个，搜索或到「所有实体」里看");
                    d.child(faint(more).pt(px(10.)))
                })
                .into_any_element()
        };
        let right = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .p(px(PAD))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(head)
            .when_some(none, |d, none| d.child(faint(none).flex_none()))
            .child(body)
            .child(self.foot(&view, cx));
        let asks = self.asks(&view.home, cx);
        div()
            .size_full()
            .flex()
            .child(side)
            .child(right)
            .children(asks)
            .into_any_element()
    }
}

/// All that can be looked at, in its order.
fn places(home: &Home) -> Vec<At> {
    let areas = home.areas.iter().map(|a| At::Area(a.id.clone()));
    let mut all = vec![At::Favorites];
    all.extend(areas);
    all.extend([At::Nowhere, At::Started, At::Sensors, At::All]);
    all
}

/// What turns off each light that is on in an area.
fn lit(home: &Home, area: &str) -> Vec<Call> {
    let all = home.in_area(Some(area)).into_iter();
    let lit = all.filter(|e| e.kind() == Kind::Light && e.is_on());
    lit.filter_map(home::Entity::press).collect()
}

pub fn faint(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(17.))
        .text_color(theme::faint())
        .child(text.into())
}

/// The frame of a box for text.
pub fn boxed(field: Entity<Field>) -> Div {
    div()
        .flex_none()
        .h(px(32.))
        .px(px(10.))
        .rounded(px(7.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::card())
        .child(field)
}

pub fn button(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Stateful<Div> {
    let id = id.into();
    div()
        .id(id.clone())
        .debug_selector(|| id.into())
        .flex_none()
        .h(px(26.))
        .px(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .border_1()
        .border_color(theme::line())
        .bg(theme::card())
        .text_size(px(12.))
        .cursor_pointer()
        .hover(|d| d.border_color(theme::accent()))
        .child(label.into())
}

/// One of a few, of which some are chosen.
pub fn chip(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    on: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(24.))
        .px(px(9.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .text_size(px(12.))
        .cursor_pointer()
        .when(on, |d| d.bg(theme::chosen()))
        .when(!on, |d| d.bg(theme::side()).hover(|d| d.bg(theme::hover())))
        .child(label.into())
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = f32::from(window.viewport_size().width);
        let link = self.link.clone().filter(|_| !self.signed_out());
        let inside = match link {
            Some(link) => self.home(&link, width, cx),
            None => self.sign_in_page(cx).into_any_element(),
        };
        div()
            .size_full()
            .relative()
            .font_family("Microsoft YaHei UI")
            .text_size(px(13.))
            .line_height(px(20.))
            .bg(theme::paper())
            .text_color(theme::text())
            .on_key_down(cx.listener(Self::key))
            // A slider is held wherever the pointer goes.
            .on_mouse_move(cx.listener(|board, e: &MouseMoveEvent, _, cx| {
                if board.drag.is_some() {
                    match e.pressed_button {
                        Some(MouseButton::Left) => board.pull(e.position.x, cx),
                        _ => board.let_go(cx),
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|board, e: &MouseUpEvent, _, cx| {
                    // It may be let go where no move was told of.
                    board.pull(e.position.x, cx);
                    board.let_go(cx);
                }),
            )
            .child(inside)
    }
}
