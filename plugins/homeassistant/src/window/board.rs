//! What the window knows, and what comes of what is typed and pressed. How it looks is in [`super::view`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::ui::{Event, Kind as Component, Node, Tree};
use ft_plugin_guest::Remote;
use gpui::{Context, Image, ScrollHandle, ScrollStrategy, Task, UniformListScrollHandle};
use lang::{tr, Text};
use own_window::hosted::{self, LARGE};

use super::over::Drag;
use super::view::Moves;
use super::{Begin, Bell, Line, Place, Tools};
use crate::address::Address;
use crate::home::{self, Call, Home, Kind};
use crate::kept::{Account, Chosen, Folder};
use crate::link::{Link, Said, Status};
use crate::login;
use crate::net::Trouble;
use crate::page;
use crate::sign_in::{self, SignIn};
use crate::token;

/// How long what was done is said, and what Assist answers.
const SAID: Duration = Duration::from_secs(8);
/// A house says many things at once, which are drawn together.
const TOGETHER: Duration = Duration::from_millis(30);
/// A second press comes no sooner.
const TWICE: Duration = Duration::from_millis(600);
/// What is set with the keys is set once they rest.
const RESTS: Duration = Duration::from_millis(250);
/// Tiles at once. More are in the list of all, which draws only what is to be seen.
const MOST: usize = 200;
/// Houses to sign in to that there is room for.
const HOUSES: usize = 4;
/// How far Page Up and Page Down go.
const PAGE: isize = 6;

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

#[derive(Clone)]
pub struct Asks {
    pub what: Sure,
    /// Since then, or the last press that came too soon.
    pub since: Instant,
    /// The key that asked is not held down any more. Only then can it be the one that is sure.
    let_go: Arc<AtomicBool>,
}

/// What there is to go back from, the innermost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Sure,
    Menu,
    One,
    SignIn,
    Place,
}

/// What is on the right, in the order the keys go through it.
#[derive(Default)]
pub struct Lay {
    /// One under the other, each a row at a time.
    pub list: bool,
    /// What is used, in rows, and what is only read.
    pub used: Vec<Vec<String>>,
    pub read: Vec<Vec<String>>,
    /// How many are offline, where they can be folded, and how many there was no room for.
    pub offline: usize,
    pub more: usize,
}

impl Lay {
    fn rows(&self) -> impl Iterator<Item = &Vec<String>> {
        self.used.iter().chain(&self.read)
    }

    pub fn first(&self) -> Option<&String> {
        self.rows().next()?.first()
    }

    /// The row and the place in it.
    fn find(&self, id: &str) -> Option<(usize, usize)> {
        let mut rows = self.rows().enumerate();
        rows.find_map(|(at, row)| Some((at, row.iter().position(|own| own == id)?)))
    }
}

pub struct Board {
    pub folder: Folder,
    pub tools: Tools,
    pub remote: Remote,
    pub place: Place,
    pub account: Option<Account>,
    pub chosen: Chosen,
    pub link: Option<Arc<Link>>,
    /// Ends when there is another connection.
    _told: Task<()>,

    pub sign_in: SignIn,
    _signs: Task<()>,
    /// It was looked for them since the person is signed out.
    looked: bool,
    /// The person pastes a token, for which there are FinalTools' own components.
    pub token: Option<token::Page>,
    /// What is in FinalTools' box while it is an address, and the one of the houses the keys are at.
    pub address: String,
    pub house: usize,

    /// What is in the box to look for.
    pub words: String,
    /// The address somebody signed in to, or what is left of it, which is still in the box and nothing to look for. And
    /// whether some of it was taken away.
    pub(super) leftover: (String, bool),
    /// The panel was opened by Enter with a text: it is to be done once it is known what is meant.
    entered: bool,
    /// None until the person chose: then it is what there is.
    pub at: Option<At>,
    /// Of the list of all: only this kind, and what is aside, too.
    pub kind: Option<Kind>,
    pub aside: bool,
    /// What is offline is seen too, which is a lot where a device is gone for good.
    pub offline: bool,
    /// The one the keys are at.
    pub picked: Option<String>,
    /// How many tiles are side by side: of what is used, and of what is only read.
    pub cols: (usize, usize),
    /// The entities of the list as it is drawn.
    pub rows: Vec<String>,

    /// The one that all is seen of, and which of its lines the keys are at.
    pub one: Option<String>,
    pub line: Option<usize>,
    pub drag: Option<Drag>,
    /// By the pointer, not by the keys.
    pub pulls: bool,
    _rests: Task<()>,
    pub sure: Option<Asks>,
    pub menu: bool,
    /// Whether this FinalTools has a page for the settings, where the way out is.
    pub apart: bool,

    /// What was done, and whether it went wrong.
    pub said: Option<Said>,
    _unsaid: Task<()>,
    pub pictures: HashMap<&'static str, Arc<Image>>,
    pub tiles: ScrollHandle,
    pub table: UniformListScrollHandle,
    pub moves: Moves,
    /// What FinalTools shows.
    told: Option<Tree>,
    closed: bool,
}

impl Board {
    pub fn new(begin: Begin, place: Place, cx: &mut Context<Self>) -> Board {
        let bell = Bell::default();
        let rings = bell.clone();
        let sign_in = SignIn::new(begin.tools.ways.clone(), move || rings.ring());
        let apart = begin.remote.takes_settings();
        let mut board = Board {
            account: None,
            chosen: begin.folder.chosen(),
            folder: begin.folder,
            tools: begin.tools,
            remote: begin.remote,
            place,
            link: None,
            _told: Task::ready(()),
            sign_in,
            _signs: listen(bell, cx, Self::signs),
            looked: false,
            token: None,
            address: String::new(),
            house: 0,
            words: String::new(),
            leftover: Default::default(),
            entered: false,
            at: None,
            kind: None,
            aside: false,
            offline: false,
            picked: None,
            cols: (3, 4),
            rows: Vec::new(),
            one: None,
            line: None,
            drag: None,
            pulls: false,
            _rests: Task::ready(()),
            sure: None,
            menu: false,
            apart,
            said: None,
            _unsaid: Task::ready(()),
            pictures: HashMap::new(),
            tiles: ScrollHandle::new(),
            table: UniformListScrollHandle::new(),
            moves: Moves::new(hosted::moves()),
            told: None,
            closed: false,
        };
        match begin.line {
            Some(line) => board.enter(line, cx),
            None => board.look(),
        }
        board
    }

    /// Whether it can be in the panel.
    pub fn stands(&self) -> bool {
        self.place.stand.is_some()
    }

    /// Tells FinalTools what is the panel: this window, with Esc for it while there is something to go back from, or the page
    /// for a token.
    pub fn tell(&mut self) {
        if self.closed {
            return;
        }
        let tree = match (&self.token, self.place.window) {
            (Some(page), _) => page.tree(&self.sign_in),
            (None, Some(window)) => {
                let kind = Component::Window {
                    window,
                    height: LARGE.1 as u32,
                    back: self.layer().is_some(),
                    keys: false,
                    action: None,
                };
                let id = "window".into();
                Tree {
                    root: Node { id, kind },
                }
            }
            (None, None) => return,
        };
        if self.told.as_ref() != Some(&tree) {
            self.remote.ui(tree.clone());
            self.told = Some(tree);
        }
    }

    /// The panel is closed. What was pressed last may still be on its way.
    pub fn close(&mut self) -> Option<Arc<Link>> {
        self.settle();
        self.closed = true;
        self.sign_in.give_up();
        self.link.take()
    }

    /// The house of this line is the one that is shown from here on.
    fn enter(&mut self, line: Line, cx: &mut Context<Self>) {
        self.link = Some(line.link);
        self.account = Some(line.account);
        (self.at, self.picked, self.looked) = (None, None, false);
        self.drop_open();
        self._told = listen(line.bell, cx, Self::renewed);
        cx.notify();
    }

    /// What was begun with a house is over with it: another one may have a door of the same name.
    fn drop_open(&mut self) {
        (self.sure, self.drag, self.one) = (None, None, None);
        (self.menu, self.entered) = (false, false);
    }

    /// Something is new in the view.
    pub fn renewed(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.link.clone() else {
            return;
        };
        let said = link.view().take_said();
        for said in said {
            self.say(said, cx);
        }
        if self.signed_out() {
            self.drop_open();
            // Who is at it already is not disturbed.
            if !self.looked {
                self.look();
                self.sign_in.wrong(Some(Trouble::SignedOut.says()));
            }
        }
        if self.entered {
            self.do_entered(cx);
        }
        self.tell();
        cx.notify();
    }

    /// Something is new with who signs in.
    pub fn signs(&mut self, cx: &mut Context<Self>) {
        if let Some(account) = self.sign_in.take() {
            if !self.folder.keep_account(&account) {
                self.say(
                    Said::Wrong(Text::new(
                        "没能保存登录信息，下次要再登录一次",
                        "Couldn’t save your sign-in. You’ll need to sign in again next time",
                    )),
                    cx,
                );
            }
            self.leftover = (std::mem::take(&mut self.address), false);
            (self.token, self.words) = (None, String::new());
            let line = Line::new(account, self.tools.patience, Bell::default());
            self.enter(line, cx);
            self.remote.settings(page::page(&self.folder, false));
        }
        self.tell();
        cx.notify();
    }

    /// There is nobody Home Assistant would let in.
    pub fn signed_out(&self) -> bool {
        let link = self.link.as_ref();
        link.is_none_or(|l| l.view().status == Status::Not(Trouble::SignedOut))
    }

    pub fn look(&mut self) {
        (self.looked, self.house) = (true, 0);
        self.sign_in.look();
    }

    pub fn say(&mut self, said: Said, cx: &mut Context<Self>) {
        self.said = Some(said);
        self._unsaid = later(SAID, cx, |board, _| board.said = None);
        cx.notify();
    }

    pub fn favor(&mut self, id: &str, cx: &mut Context<Self>) {
        let own = &mut self.chosen.favorites;
        match own.iter().position(|f| f == id) {
            Some(at) => drop(own.remove(at)),
            None => own.push(id.into()),
        }
        if !self.folder.keep_chosen(&self.chosen) {
            self.say(
                Said::Wrong(Text::new(
                    "没能记住收藏，下次打开会是原来的样子",
                    "Couldn’t save your favorites. They’ll be back to how they were next time",
                )),
                cx,
            );
        }
        cx.notify();
    }

    /// Something was typed, or taken away, in FinalTools' box.
    pub fn typed(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim();
        self.settle();
        self.drop_open();
        self.picked = None;
        if self.signed_out() {
            self.address = text.into();
            if !self.sign_in.is_waiting() {
                self.sign_in.wrong(None);
            }
        } else if self.leftover.0.starts_with(text) && !text.is_empty() {
            // It is on its way out, as long as it gets less.
            self.leftover.1 |= text != self.leftover.0;
            self.leftover.0 = text.into();
        } else {
            self.leftover = Default::default();
            self.words = text.into();
            self.to_top();
        }
        cx.notify();
    }

    pub fn event(&mut self, event: Event, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.token {
            if page.event(&event, &self.sign_in) == token::Do::Back {
                self.sign_in.wrong(None);
                self.token = None;
            }
            return cx.notify();
        }
        match event {
            Event::Entered { text } if !self.signed_out() => {
                if text.trim() != self.words {
                    self.typed(&text, cx);
                }
                self.entered = !self.words.is_empty();
                self.do_entered(cx);
            }
            Event::Key {
                key,
                ctrl,
                alt: false,
                win: false,
                held,
                ..
            } => self.key(&key, ctrl, held, cx),
            _ => {}
        }
        cx.notify();
    }

    /// Who opened the panel with Enter has not seen yet what is found: only what is surely meant is done.
    fn do_entered(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.link.clone() else {
            return;
        };
        let call = {
            let view = link.view();
            if !self.entered || !view.known {
                return;
            }
            let meant = view.home.meant(&self.words, &self.chosen.favorites);
            meant.and_then(home::Entity::press)
        };
        self.entered = false;
        if let Some(call) = call {
            self.call(call, cx);
        }
    }

    /// A key FinalTools' box has no use for.
    fn key(&mut self, key: &str, ctrl: bool, held: bool, cx: &mut Context<Self>) {
        let moves = ["up", "down", "left", "right", "pageup", "pagedown"].contains(&key);
        if held && !moves {
            return;
        }
        if ctrl {
            match key {
                "b" => self.browse(cx),
                "j" if !self.signed_out() && self.sure.is_none() => self.assist(cx),
                "d" if self.sure.is_none() => {
                    if let Some(id) = self.one.clone().or_else(|| self.aim()) {
                        self.favor(&id, cx);
                    }
                }
                _ => {}
            }
            return;
        }
        if ["escape", "backspace"].contains(&key) {
            return self.back(cx);
        }
        if self.sure.is_some() {
            if key == "enter" {
                self.confirm(cx);
            }
            return;
        }
        self.menu = false;
        if self.signed_out() {
            return self.key_signing_in(key);
        }
        if let Some(id) = self.one.clone() {
            return self.key_on_one(&id, key, held, cx);
        }
        if self.picked.is_some() && self.aim().is_none() {
            // What the keys were at is not there any more, and nothing else was meant.
            self.picked = None;
            if ["enter", "space", "tab"].contains(&key) {
                return;
            }
        }
        if key == "enter" && self.leftover.1 {
            // It is meant after all.
            self.words = std::mem::take(&mut self.leftover).0;
            return self.to_top();
        }
        let typed = !self.words.is_empty();
        match key {
            "enter" if typed => self.take_first(cx),
            "enter" | "space" => match self.picked.clone() {
                Some(id) => self.press(&id, cx),
                None => self.step(0, 0),
            },
            "tab" => {
                if let Some(id) = self.aim() {
                    self.open(&id, true);
                }
            }
            "up" if self.picked.is_none() && !typed => self.turn(-1, cx),
            "down" if self.picked.is_none() && !typed => self.turn(1, cx),
            "up" => self.step(-1, 0),
            "down" => self.step(1, 0),
            "pageup" => self.step(-PAGE, 0),
            "pagedown" => self.step(PAGE, 0),
            "left" => self.step(0, -1),
            "right" => self.step(0, 1),
            _ => {}
        }
    }

    fn key_signing_in(&mut self, key: &str) {
        if self.sign_in.is_waiting() {
            return;
        }
        let many = self.houses().len();
        match key {
            "up" => self.house = self.house.saturating_sub(1),
            "down" => self.house = (self.house + 1).min(many.saturating_sub(1)),
            "enter" if !self.address.is_empty() => self.sign_in_there(),
            "enter" => {
                let house = self.houses().into_iter().nth(self.house);
                if let Some((_, address)) = house {
                    self.sign_in.to(address);
                }
            }
            _ => {}
        }
    }

    /// Those that can be signed in to with a press: the last one, and those there are around. All of them are shown.
    pub fn houses(&self) -> Vec<(String, Address)> {
        let state = self.sign_in.state();
        let seen = state.seen.iter().flatten();
        let mut all: Vec<_> = seen.map(|s| (s.name.clone(), s.address.clone())).collect();
        if let Some(own) = self.account.as_ref().map(|a| &a.address) {
            let at = all.iter().position(|(_, address)| address == own);
            let own = match at {
                Some(at) => all.remove(at),
                None => (
                    tr!("上次登录的 Home Assistant", "Last used Home Assistant").into(),
                    own.clone(),
                ),
            };
            all.insert(0, own);
        }
        all.truncate(HOUSES);
        all
    }

    /// To the address in FinalTools' box.
    pub fn sign_in_there(&mut self) {
        if sign_in::is_secret(&self.address) {
            let wrong = Text::new(
                "这像是一个令牌。请先清空输入框，再点「用长期访问令牌」贴上",
                "This looks like a token. Clear the box, then click Use Access Token to paste it",
            );
            return self.sign_in.wrong(Some(wrong));
        }
        match sign_in::read(&self.address) {
            Ok(address) => self.sign_in.to(address),
            Err(wrong) => self.sign_in.wrong(Some(wrong)),
        }
    }

    /// To the page for a token.
    pub fn paste(&mut self) {
        let typed = Some(self.address.clone());
        let typed = typed.filter(|a| !a.is_empty() && !sign_in::is_secret(a));
        let first = || Some(self.houses().into_iter().next()?.1.to_string());
        let address = typed.or_else(first).unwrap_or_default();
        self.sign_in.give_up();
        self.sign_in.wrong(None);
        self.token = Some(token::Page::new(&address));
    }

    /// What Esc goes back from, if it does not close the panel.
    pub fn layer(&self) -> Option<Layer> {
        if self.sure.is_some() {
            return Some(Layer::Sure);
        }
        if self.menu {
            return Some(Layer::Menu);
        }
        if self.signed_out() {
            return self.sign_in.is_waiting().then_some(Layer::SignIn);
        }
        if self.one.is_some() {
            return Some(Layer::One);
        }
        let link = self.link.as_ref()?;
        let view = link.view();
        let away = self.now(&view.home) != self.usual(&view.home);
        (away && self.words.is_empty()).then_some(Layer::Place)
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        match self.layer() {
            Some(Layer::Sure) => self.sure = None,
            Some(Layer::Menu) => self.menu = false,
            Some(Layer::One) => {
                self.settle();
                self.one = None;
            }
            Some(Layer::SignIn) => self.sign_in.give_up(),
            Some(Layer::Place) => {
                (self.at, self.picked, self.offline) = (None, None, false);
                self.to_top();
            }
            None => {}
        }
        cx.notify();
    }

    /// The one that Tab is for: where the keys are, or else what Enter would take. None if the one the keys were at is gone.
    fn aim(&self) -> Option<String> {
        let link = self.link.as_ref()?;
        let view = link.view();
        let lay = self.lay(&view.home);
        match &self.picked {
            Some(picked) => lay.find(picked).and(Some(picked)),
            None => lay.first(),
        }
        .cloned()
    }

    /// Enter with words: the one the keys are at, or the first, as it is found now, which may be before it was drawn.
    fn take_first(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.link.clone() else {
            return;
        };
        if !link.view().known {
            // Nobody has seen yet what is found.
            self.entered = true;
            return;
        }
        match self.aim() {
            Some(id) => self.press(&id, cx),
            None => self.assist(cx),
        }
    }

    /// Does what a press does, or else shows what there is.
    pub fn press(&mut self, id: &str, cx: &mut Context<Self>) {
        let link = self.link.as_ref();
        match link.and_then(|l| l.view().home.get(id)?.press()) {
            Some(call) => self.call(call, cx),
            None => self.open(id, false),
        }
    }

    /// All of one. `keys` begin at its first line.
    pub fn open(&mut self, id: &str, keys: bool) {
        self.settle();
        self.menu = false;
        self.one = Some(id.into());
        self.line = keys.then_some(0);
    }

    pub fn call(&mut self, call: Call, cx: &mut Context<Self>) {
        self.said = None;
        if call.careful {
            self.ask(Sure::Call(call));
        } else if let Some(link) = &self.link {
            link.call(call);
        }
        cx.notify();
    }

    pub fn ask(&mut self, what: Sure) {
        self.menu = false;
        self.sure = Some(Asks {
            what,
            since: Instant::now(),
            let_go: (self.tools.let_go)(),
        });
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

    /// The person is sure, unless it is still the press that asked.
    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        let Some(asks) = &mut self.sure else {
            return;
        };
        if asks.since.elapsed() < TWICE || !asks.let_go.load(Ordering::Relaxed) {
            asks.since = Instant::now();
            return;
        }
        let what = asks.what.clone();
        self.sure = None;
        match what {
            Sure::Call(call) => {
                let careful = false;
                self.call(Call { careful, ..call }, cx);
            }
            Sure::SignOut => self.sign_out(cx),
        }
        cx.notify();
    }

    fn sign_out(&mut self, cx: &mut Context<Self>) {
        if !self.folder.forget_account() {
            self.say(
                Said::Wrong(Text::new(
                    "没能删掉登录信息，请再试一次",
                    "Couldn’t delete your sign-in. Try again",
                )),
                cx,
            );
            return;
        }
        let account = self.account.take();
        self.signed_off(cx);
        self.remote.settings(page::page(&self.folder, false));
        if let Some(account) = account {
            // It is gone from this computer whether or not Home Assistant hears of it.
            let told = cx
                .background_executor()
                .spawn(async move { login::sign_out(&account) });
            cx.spawn(async move |board, cx| {
                if told.await.is_err() {
                    let _ = board.update(cx, |board, cx| {
                        board.sign_in.wrong(Some(page::UNTOLD));
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    /// The account is gone from this computer, and so is what was seen with it.
    pub fn signed_off(&mut self, cx: &mut Context<Self>) {
        (self.link, self.account) = (None, None);
        self.drop_open();
        (self.said, self.words, self.leftover) = Default::default();
        self._told = Task::ready(());
        self.sign_in.wrong(None);
        self.look();
        cx.notify();
    }

    pub fn to_top(&self) {
        self.tiles.set_offset(Default::default());
        self.table.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// The next one of the places.
    fn turn(&mut self, by: isize, cx: &mut Context<Self>) {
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
        (self.at, self.picked, self.offline) = (Some(at), None, false);
        self.to_top();
        cx.notify();
    }

    /// So many rows down, and so many to the right. Left of the first is nothing, where the keys turn to the places again.
    fn step(&mut self, down: isize, right: isize) {
        let Some(link) = self.link.clone() else {
            return;
        };
        let lay = self.lay(&link.view().home);
        let from = match (&self.picked, lay.first()) {
            (Some(picked), _) => lay.find(picked),
            // With words the first is picked as it is.
            (None, Some(first)) if !self.words.is_empty() => lay.find(first),
            _ => None,
        };
        let Some((row, col)) = from else {
            if (down, right) != (0, -1) {
                self.picked = lay.first().cloned();
            }
            return;
        };
        if right < 0 && col == 0 {
            self.picked = None;
            return;
        }
        let rows: Vec<_> = lay.rows().collect();
        let row = row.saturating_add_signed(down).min(rows.len() - 1);
        let col = col.saturating_add_signed(right).min(rows[row].len() - 1);
        self.picked = Some(rows[row][col].clone());
        match lay.list {
            true => self.table.scroll_to_item(row, ScrollStrategy::Nearest),
            false => self.tiles.scroll_to_item(row),
        }
    }

    /// Where the person is: what they chose, as long as it is there, or else where most is to be seen.
    pub fn now(&self, home: &Home) -> At {
        match &self.at {
            Some(At::Area(id)) if home.area(id).is_none() => self.usual(home),
            Some(at) => at.clone(),
            None => self.usual(home),
        }
    }

    /// Where it begins.
    pub fn usual(&self, home: &Home) -> At {
        let has = self.chosen.favorites.iter().any(|f| home.get(f).is_some());
        match home.areas.first() {
            Some(area) if !has => At::Area(area.id.clone()),
            _ => At::Favorites,
        }
    }

    /// Hands the sentence to Assist.
    pub fn assist(&mut self, cx: &mut Context<Self>) {
        if let Some(link) = self.link.as_ref().filter(|_| !self.words.is_empty()) {
            self.said = None;
            link.say(&self.words);
        }
        cx.notify();
    }

    pub fn browse(&mut self, cx: &mut Context<Self>) {
        self.menu = false;
        let address = self.account.as_ref().map(|a| a.address.to_string());
        if address.is_some_and(|a| !(self.tools.ways.browse)(&a)) {
            self.say(
                Said::Wrong(Text::new("没能打开浏览器", "Couldn’t open your browser")),
                cx,
            );
        }
    }

    pub fn retry(&self) {
        if let Some(link) = &self.link {
            link.retry();
        }
    }

    /// Turns off each light that is on where the person is.
    pub fn darken(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.link.clone() else {
            return;
        };
        let calls = {
            let view = link.view();
            let At::Area(id) = self.now(&view.home) else {
                return;
            };
            lit(&view.home, &id)
        };
        for call in calls {
            self.call(call, cx);
        }
    }

    /// The slider is set where it was left. On the way there it would be a hundred times.
    pub fn settle(&mut self) {
        (self._rests, self.pulls) = (Task::ready(()), false);
        if let (Some(drag), Some(link)) = (self.drag.take(), &self.link) {
            link.dial(&drag.entity, drag.dial.what, drag.dial.value);
        }
    }

    pub fn let_go(&mut self, cx: &mut Context<Self>) {
        self.settle();
        cx.notify();
    }

    /// The same once the keys rest.
    pub fn settle_soon(&mut self, cx: &mut Context<Self>) {
        self._rests = later(RESTS, cx, |board, _| {
            let drag = board.drag.take();
            if let (Some(drag), Some(link)) = (drag, &board.link) {
                link.dial(&drag.entity, drag.dial.what, drag.dial.value);
            }
        });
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
                let kinds: Vec<_> = Kind::ALL.into_iter().filter(|k| k.is_started()).collect();
                home.of_kinds(&kinds, false)
            }
            At::Sensors => home.of_kinds(&[Kind::Binary, Kind::Sensor], false),
            At::All => match self.kind {
                Some(kind) => home.of_kinds(&[kind], self.aside),
                None => home.of_kinds(&Kind::ALL, self.aside),
            },
        }
    }

    /// What is meant by the words, the likeliest first.
    fn found<'a>(&self, home: &'a Home) -> Vec<&'a home::Entity> {
        let all = self.now(home) == At::All;
        let mut found = home.find(&self.words, &self.chosen.favorites, all && self.aside);
        found.retain(|e| !all || self.kind.is_none_or(|k| k == e.kind()));
        found
    }

    /// What is to be seen on the right.
    pub fn lay(&self, home: &Home) -> Lay {
        let now = self.now(home);
        let ids = |all: Vec<&home::Entity>| -> Vec<String> {
            all.into_iter().map(|e| e.id.clone()).collect()
        };
        let searches = !self.words.is_empty();
        if searches || now == At::All {
            let all = match searches {
                true => self.found(home),
                false => self.within(home, &now),
            };
            return Lay {
                list: true,
                used: ids(all).into_iter().map(|id| vec![id]).collect(),
                ..Lay::default()
            };
        }
        let mut all = self.within(home, &now);
        // Those the person has chosen are to be seen all the same.
        let gone = all.iter().filter(|e| !e.is_there()).count();
        let offline = if now == At::Favorites { 0 } else { gone };
        if offline > 0 && !self.offline {
            all.retain(|e| e.is_there());
        }
        let more = all.len().saturating_sub(MOST);
        all.truncate(MOST);
        let (used, read) = all.into_iter().partition(|e| e.kind() < Kind::Binary);
        let rows = |all, cols: usize| {
            let all = ids(all);
            all.chunks(cols.max(1)).map(<[_]>::to_vec).collect()
        };
        Lay {
            list: false,
            used: rows(used, self.cols.0),
            read: rows(read, self.cols.1),
            offline,
            more,
        }
    }
}

/// Has `heard` called each time the bell rings.
fn listen(
    bell: Bell,
    cx: &mut Context<Board>,
    heard: fn(&mut Board, &mut Context<Board>),
) -> Task<()> {
    cx.spawn(async move |board, cx| loop {
        bell.rung().await;
        cx.background_executor().timer(TOGETHER).await;
        if board.update(cx, heard).is_err() {
            return;
        }
    })
}

/// Does something after a while, unless the task is dropped.
pub fn later(
    wait: Duration,
    cx: &mut Context<Board>,
    what: impl FnOnce(&mut Board, &mut Context<Board>) + 'static,
) -> Task<()> {
    cx.spawn(async move |board, cx| {
        cx.background_executor().timer(wait).await;
        let _ = board.update(cx, |board, cx| {
            what(board, cx);
            cx.notify();
        });
    })
}

/// All that can be looked at, in its order.
pub fn places(home: &Home) -> Vec<At> {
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
