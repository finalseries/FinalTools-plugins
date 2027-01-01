//! The panel for a FinalTools that has no place for the window ([`crate::window`]): a device is typed and Enter turns it on
//! or off. With nothing typed the favourites are there, or what is in one of the areas. What needs more than a press has a page of its own, and what lets somebody in asks first.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::{Level, PictureId};
use ft_plugin_guest::core::ui::{
    is_id, Action, Event, Kind as Ui, ListRow, Node, Picture, RowButton, TextStyle, Tree,
    MAX_SELECT,
};
use ft_plugin_guest::Remote;
use lang::{tr, trf, Text};
use shown_pictures::Pictures;

use crate::home::{Call, Entity, Home, Kind, What};
use crate::icons;
use crate::kept::{Account, Chosen, Folder};
use crate::link::{Link, Said, Status, View};
use crate::net::Trouble;
use crate::sign_in::{self, SignIn, Waits, Ways};
use crate::token;

/// Rows at once. Who does not find it among them types another word.
const MAX_ROWS: usize = 100;
/// Characters of a name: more than a row has room for.
const MAX_NAME: usize = 120;
/// A second press comes no sooner.
const TWICE: Duration = Duration::from_millis(600);

/// What the panel needs of the computer.
pub trait Desktop: Send {
    /// To sign in, and to show Home Assistant's own page.
    fn ways(&self) -> Ways;
    /// Has [`Panel::renewed`] called.
    fn wake(&self) -> Sender<()>;
    /// True inside once Enter is not held down.
    fn let_go(&self) -> Arc<AtomicBool>;
    fn link(&self, account: Account) -> Link;
}

enum Page {
    List,
    /// Of an entity, all that can be done with it.
    One(String),
    /// Asks whether it is to be done, since then or the last press that came too soon. Only once the key that asked
    /// was let go of can it be pressed again.
    Sure(Call, Instant, Arc<AtomicBool>),
}

pub struct Panel {
    remote: Remote,
    desktop: Box<dyn Desktop>,
    folder: Folder,
    account: Option<Account>,
    /// As it is in its field, and as the field began.
    address: String,
    first: String,
    chosen: Chosen,
    pub link: Option<Link>,
    text: String,
    /// The panel was opened by Enter with a text: it is to be done once it is known what is meant.
    entered: bool,
    page: Page,
    /// What is shown with nothing typed: an area by [`AREA`] and its own id, or one of [`FAVORITES`], [`STARTED`] and [`SENSORS`].
    from: Option<String>,
    /// The ids of the areas as they were drawn last, which is what the person chose from.
    areas: Vec<String>,
    said: Option<Said>,
    sign_in: SignIn,
    /// Where it is looked for them already.
    looks: bool,
    /// The person pastes a token.
    token: Option<token::Page>,
    pictures: Pictures,
    /// Which of the icons are among them.
    icons: HashSet<usize>,
    /// The entities of the rows, by the rows' ids.
    rows: Vec<(String, String)>,
    drawn: Option<Tree>,
    closed: bool,
}

const FAVORITES: &str = "favorites";
const STARTED: &str = "started";
const SENSORS: &str = "sensors";
const NOWHERE: &str = "nowhere";
/// Before the number of an area: its own id may be anything.
const AREA: &str = "area-";
const ASSIST: &str = "assist";

impl Panel {
    pub fn new(remote: Remote, desktop: Box<dyn Desktop>, folder: Folder) -> Panel {
        let account = folder.account();
        let wake = desktop.wake();
        let sign_in = SignIn::new(desktop.ways(), move || {
            let _ = wake.send(());
        });
        let mut panel = Panel {
            chosen: folder.chosen(),
            link: None,
            remote,
            desktop,
            folder,
            account,
            address: String::new(),
            first: String::new(),
            text: String::new(),
            entered: false,
            page: Page::List,
            from: None,
            areas: Vec::new(),
            said: None,
            sign_in,
            looks: false,
            token: None,
            pictures: Pictures::default(),
            icons: HashSet::new(),
            rows: Vec::new(),
            drawn: None,
            closed: false,
        };
        if let Some(account) = panel.account.clone() {
            panel.link = Some(panel.desktop.link(account));
        }
        panel
    }

    /// Nothing is drawn from here on: the next tree would be the next panel's.
    pub fn close(&mut self) -> Option<Link> {
        self.closed = true;
        self.sign_in.give_up();
        self.link.take()
    }

    pub fn typed(&mut self, text: &str) {
        self.text = text.into();
        self.page = Page::List;
        (self.said, self.entered) = (None, false);
        self.draw();
    }

    /// Nobody Home Assistant would let in is here.
    fn signed_out(&self) -> bool {
        let link = self.link.as_ref();
        link.is_none_or(|l| l.view().status == Status::Not(Trouble::SignedOut))
    }

    /// Something is new in the view, or with who signs in.
    pub fn renewed(&mut self) {
        if let Some(account) = self.sign_in.take() {
            if !self.folder.keep_account(&account) {
                let text = tr!(
                    "没能保存登录信息，下次要再登录一次",
                    "Couldn’t save your sign-in. You’ll need to sign in again next time"
                );
                self.remote.notify(text, Level::Warning);
            }
            self.link = Some(self.desktop.link(account.clone()));
            self.account = Some(account);
            (self.token, self.looks, self.page) = (None, false, Page::List);
            // What the panel was opened with was not meant for this house.
            self.entered = false;
        }
        if let Some(link) = &self.link {
            let said = link.view().take_said();
            self.said = said.into_iter().next_back().or(self.said.take());
        }
        if self.entered {
            self.do_entered();
        }
        self.draw();
    }

    /// Who opened the panel with Enter has not seen yet what is found: only what is surely meant is done.
    fn do_entered(&mut self) {
        let Some(link) = &self.link else { return };
        let view = link.view();
        if !view.known {
            return;
        }
        let target = view.home.meant(&self.text, &self.chosen.favorites);
        let call = target.and_then(Entity::press);
        drop(view);
        self.entered = false;
        if let Some(call) = call {
            self.call(call);
        }
    }

    fn call(&mut self, call: Call) {
        self.said = None;
        if call.careful {
            self.page = Page::Sure(call, Instant::now(), self.desktop.let_go());
        } else if let Some(link) = &self.link {
            link.call(call);
        }
    }

    /// Does something with an entity as it is now.
    fn with(&mut self, id: &str, what: impl FnOnce(&Entity) -> Option<Call>) {
        let link = self.link.as_ref();
        let call = link.and_then(|l| what(l.view().home.get(id)?));
        if let Some(call) = call {
            self.call(call);
        }
    }

    fn choose(&mut self, how: impl FnOnce(&mut Chosen)) {
        how(&mut self.chosen);
        if !self.folder.keep_chosen(&self.chosen) {
            self.said = Some(Said::Wrong(Text::new(
                "没能保存，下次打开会是原来的样子",
                "Couldn’t save this. It’ll be back to how it was next time",
            )));
        }
    }

    pub fn event(&mut self, event: Event) {
        if let Some(page) = &mut self.token {
            if page.event(&event, &self.sign_in) == token::Do::Back {
                self.token = None;
            }
            return self.draw();
        }
        match event {
            Event::Entered { text } => {
                self.entered = !text.trim().is_empty();
                self.text = text;
                self.do_entered();
            }
            Event::Changed { id, value } if id == "address" => self.address = value,
            Event::Submitted { id, value } if id == "address" => {
                self.address = value;
                self.act("typed");
            }
            Event::Acted { action, .. } => self.act(&action),
            Event::Clicked { id } => match id.strip_prefix("do-") {
                Some(what) => self.act_on_page(what),
                None => self.act(&id),
            },
            Event::RowClicked { list, row } if list == "houses" => {
                let at = row.strip_prefix("house-").and_then(|at| at.parse().ok());
                let address = at.and_then(|at: usize| {
                    let state = self.sign_in.state();
                    let seen = state.seen.as_ref()?.get(at)?;
                    Some(seen.address.clone())
                });
                if let Some(address) = address {
                    self.sign_in.to(address);
                }
            }
            Event::RowClicked { row, .. } if row == ASSIST => self.act(ASSIST),
            Event::RowClicked { row, .. } => {
                if let Some(id) = self.of_row(&row) {
                    self.press(&id);
                }
            }
            Event::RowButton { row, button, .. } => {
                if let Some(id) = self.of_row(&row) {
                    self.act_on(&id, &button);
                }
            }
            Event::Chosen { id, option } if id == "from" => {
                let at = option.strip_prefix(AREA).and_then(|at| at.parse().ok());
                let area = at.and_then(|at: usize| self.areas.get(at));
                self.from = Some(area.map_or(option, |id| format!("{AREA}{id}")));
            }
            Event::Chosen { id, option } if id == "mode" => {
                if let Page::One(id) = &self.page {
                    let id = id.clone();
                    self.with(&id, |e| e.set_mode(&option));
                }
            }
            Event::Switched { id, on } => {
                let Page::One(of) = &self.page else { return };
                let of = of.clone();
                match id.as_str() {
                    "favorite" => self.choose(|c| {
                        c.favorites.retain(|f| *f != of);
                        if on {
                            c.favorites.push(of);
                        }
                    }),
                    "enable" => self.with(&of, |e| e.enable().filter(|_| e.is_on() != on)),
                    _ => self.with(&of, |e| e.press().filter(|_| e.is_on() != on)),
                }
            }
            Event::Slid {
                id,
                value,
                done: true,
            } => {
                let what = What::ALL.into_iter().find(|w| w.id() == id);
                if let (Page::One(of), Some(what), Some(link)) = (&self.page, what, &self.link) {
                    link.dial(of, what, value);
                }
            }
            _ => return,
        }
        self.draw();
    }

    fn of_row(&self, row: &str) -> Option<String> {
        let own = self.rows.iter().find(|(r, _)| r == row);
        own.map(|(_, id)| id.clone())
    }

    /// Does what a press does, or else shows what there is.
    fn press(&mut self, id: &str) {
        let link = self.link.as_ref();
        let call = link.and_then(|l| l.view().home.get(id)?.press());
        match call {
            Some(call) => self.call(call),
            None => self.page = Page::One(id.into()),
        }
    }

    fn act_on(&mut self, id: &str, what: &str) {
        match what {
            "more" => self.page = Page::One(id.into()),
            "press" => self.press(id),
            "open" => self.with(id, Entity::open),
            "close" => self.with(id, Entity::close),
            "stop" => self.with(id, Entity::stop),
            "previous" => self.with(id, Entity::previous),
            "next" => self.with(id, Entity::next),
            "warmer" => self.with(id, |e| e.warmer(1)),
            "colder" => self.with(id, |e| e.warmer(-1)),
            _ => {}
        }
    }

    fn act_on_page(&mut self, what: &str) {
        if let Page::One(id) = &self.page {
            let id = id.clone();
            self.act_on(&id, what);
        }
    }

    fn act(&mut self, action: &str) {
        match action {
            "first" => {
                let first = self.rows.first().map(|(_, id)| id.clone());
                match first {
                    Some(id) => self.press(&id),
                    None => self.act(ASSIST),
                }
            }
            "press" => self.act_on_page("press"),
            "sure" => {
                if let Page::Sure(call, since, let_go) = &mut self.page {
                    if since.elapsed() <= TWICE || !let_go.load(Ordering::Relaxed) {
                        *since = Instant::now();
                    } else {
                        let call = Call {
                            careful: false,
                            ..call.clone()
                        };
                        self.page = Page::List;
                        self.call(call);
                    }
                }
            }
            "back" => self.page = Page::List,
            ASSIST if !self.text.trim().is_empty() => {
                if let Some(link) = &self.link {
                    self.said = None;
                    link.say(self.text.trim());
                }
            }
            "retry" => {
                if let Some(link) = &self.link {
                    link.retry();
                }
            }
            "typed" => match sign_in::read(&self.address) {
                Ok(address) => self.sign_in.to(address),
                Err(wrong) => self.sign_in.wrong(Some(wrong)),
            },
            "again" => self.sign_in.look(),
            "give-up" => self.sign_in.give_up(),
            "token" => {
                self.sign_in.give_up();
                self.sign_in.wrong(None);
                self.token = Some(token::Page::new(&self.address));
            }
            "browser" => {
                let address = self.account.as_ref().map(|a| a.address.to_string());
                if address.is_some_and(|a| !(self.desktop.ways().browse)(&a)) {
                    self.remote.notify(
                        tr!("没能打开浏览器", "Couldn’t open your browser"),
                        Level::Error,
                    );
                }
            }
            _ => {}
        }
    }

    pub fn draw(&mut self) {
        if self.closed {
            return;
        }
        let tree = self.tree();
        if self.drawn.as_ref() != Some(&tree) {
            self.pictures.show(&self.remote, tree.clone());
            self.drawn = Some(tree);
        }
    }

    /// The number of an icon, which FinalTools is given with the tree.
    fn picture(&mut self, name: &str) -> Picture {
        let (at, icon) = icons::named(name);
        let picture = PictureId(at as u32);
        if self.icons.insert(at) {
            self.pictures.put(&self.remote, picture, icon.png);
        }
        Picture::Sent { picture }
    }

    fn tree(&mut self) -> Tree {
        if self.signed_out() {
            return self.houses();
        }
        let Some(link) = self.link.take() else {
            return self.houses();
        };
        let tree = self.home(&link.view());
        self.link = Some(link);
        tree
    }

    /// To sign in: those there are, or the address of one.
    fn houses(&mut self) -> Tree {
        if !std::mem::replace(&mut self.looks, true) {
            self.sign_in.look();
            if let Some(account) = &self.account {
                self.address = account.address.to_string();
                self.first = self.address.clone();
                let wrong = Trouble::SignedOut.says();
                self.sign_in.wrong(Some(wrong));
            }
        }
        if let Some(page) = &self.token {
            return page.tree(&self.sign_in);
        }
        let icon = self.picture("switch-on");
        let state = self.sign_in.state();
        let mut all = vec![text(
            "title",
            TextStyle::Title,
            tr!("连接你的 Home Assistant", "Connect Your Home Assistant"),
        )];
        if let Some(wrong) = &state.wrong {
            all.push(text("wrong", TextStyle::Body, wrong));
        }
        match &state.waits {
            Waits::Nothing => {}
            waits => {
                let says = match waits {
                    Waits::Person(_) if state.wrong.is_some() => {
                        tr!("在浏览器里打开这个网址登录。登录后这里会自己继续", "Open this address in a browser and sign in. This page continues by itself")
                    }
                    Waits::Person(_) => tr!("请在刚打开的浏览器页面里登录。登录后这里会自己继续", "Sign in on the page that just opened in your browser. This page continues by itself"),
                    _ => tr!("正在连接…", "Connecting…"),
                };
                all.push(text("waits", TextStyle::Body, says));
                // Without a browser the person takes the address from here.
                if let (Waits::Person(page), Some(_)) = (waits, &state.wrong) {
                    let page = Ui::TextField {
                        value: page.clone(),
                        placeholder: String::new(),
                        masked: false,
                    };
                    all.push(node("page", page));
                }
                all.push(node("coming", Ui::Progress { value: None }));
                all.push(actions(vec![action(
                    "give-up",
                    tr!("取消", "Cancel"),
                    "ctrl+u",
                )]));
                return column(all);
            }
        }
        let seen = state.seen.as_deref();
        let says = match seen {
            None => tr!("正在找这个网络里的 Home Assistant…", "Looking for Home Assistant on this network…"),
            Some([]) => tr!("这个网络里没有找到，请填它的地址", "Nothing found on this network. Enter its address"),
            Some(_) => tr!("点它，然后在浏览器里登录。密码只交给你自己的 Home Assistant", "Click yours, then sign in with your browser. Only your own Home Assistant gets your password"),
        };
        all.push(text("hint", TextStyle::Hint, says));
        let rows = seen.unwrap_or_default().iter().enumerate();
        let rows = rows.take(MAX_ROWS).map(|(at, seen)| ListRow {
            id: format!("house-{at}"),
            icon: Some(icon),
            title: cut(&seen.name, MAX_NAME),
            subtitle: cut(&seen.address.place(), MAX_NAME),
            right: tr!("登录", "Sign In").into(),
            buttons: Vec::new(),
        });
        let rows: Vec<_> = rows.collect();
        if !rows.is_empty() {
            all.push(node("houses", Ui::List { rows }));
        }
        let address = Ui::TextField {
            value: self.first.clone(),
            placeholder: sign_in::EXAMPLE.into(),
            masked: false,
        };
        all.push(node("address", address));
        all.push(actions(vec![
            action("typed", tr!("登录这个地址", "Sign In to This Address"), ""),
            action("token", tr!("用长期访问令牌", "Use Access Token"), "ctrl+t"),
            action("again", tr!("重新找", "Search Again"), "ctrl+r"),
        ]));
        column(all)
    }

    fn home(&mut self, view: &View) -> Tree {
        let mut all = Vec::new();
        match view.status {
            Status::Ready => {}
            Status::Connecting if view.known => {}
            Status::Connecting => {
                all.push(text(
                    "status",
                    TextStyle::Hint,
                    tr!("正在连接 Home Assistant…", "Connecting to Home Assistant…"),
                ));
                all.push(node("coming", Ui::Progress { value: None }));
            }
            Status::Not(trouble) => {
                let says = match view.known {
                    true => trf!(
                        "{}。下面是断开前的状态，正在重新连接",
                        "{}. Reconnecting. Below are the last known states",
                        trouble.says()
                    ),
                    false => trf!(
                        "{}。会自动再试",
                        "{}. FinalTools will try again",
                        trouble.says()
                    ),
                };
                let retry = button("retry", tr!("现在再试", "Try Again"));
                all.push(row(
                    "trouble",
                    vec![text("status", TextStyle::Hint, &says), retry],
                ));
            }
        }
        match &self.said {
            Some(said) => {
                let most = if said.is_wrong() { 300 } else { 2000 };
                all.push(text("said", TextStyle::Body, &cut(&said.says(), most)));
            }
            None if view.thinking => all.push(text(
                "said",
                TextStyle::Hint,
                tr!("Assist 正在想…", "Assist is thinking…"),
            )),
            None => {}
        }
        if !view.known {
            all.push(actions(vec![
                action("retry", tr!("现在再试", "Try Again"), ""),
                action("browser", tr!("在浏览器打开", "Open in Browser"), "ctrl+b"),
            ]));
            return column(all);
        }
        match &self.page {
            Page::Sure(call, ..) => {
                let name = view
                    .home
                    .get(&call.entity)
                    .map_or(&*call.entity, |e| e.name());
                let asks = trf!(
                    "要{}「{}」吗？",
                    "{} “{}”?",
                    call.label,
                    cut(name, MAX_NAME)
                );
                let sure = trf!("确认{}", "{}", call.label);
                all.push(text("asks", TextStyle::Title, &asks));
                all.push(text(
                    "hint",
                    TextStyle::Hint,
                    tr!(
                        "会让人进得来，所以再按一次才执行",
                        "This could let someone in. Press again to confirm"
                    ),
                ));
                all.push(actions(vec![
                    action("sure", &sure, ""),
                    action("back", tr!("不要", "Cancel"), ""),
                ]));
                return column(all);
            }
            Page::One(id) => {
                if let Some(entity) = view.home.get(id) {
                    self.one(view, entity, &mut all);
                    return column(all);
                }
                self.page = Page::List;
            }
            Page::List => {}
        }
        self.list(view, &mut all);
        column(all)
    }

    fn list(&mut self, view: &View, all: &mut Vec<Node>) {
        let home = &view.home;
        let words = self.text.trim().to_owned();
        let shown: Vec<&Entity> = if words.is_empty() {
            let (options, chosen) = self.places(home);
            self.areas = home.areas.iter().map(|a| a.id.clone()).collect();
            let shown = self.within(home, &chosen);
            if shown.is_empty() && chosen == FAVORITES {
                let hint = tr!(
                    "还没有收藏。点一个设备的「更多」，就能收藏它",
                    "No favorites yet. Click More on a device to add it"
                );
                all.push(text("none", TextStyle::Hint, hint));
            }
            let from = Ui::Select {
                label: String::new(),
                options,
                chosen,
                placeholder: String::new(),
                enabled: true,
            };
            all.insert(0, node("from", from));
            shown
        } else {
            home.find(&words, &self.chosen.favorites, false)
        };
        let more = shown.len().saturating_sub(MAX_ROWS);
        let mut rows = Vec::new();
        self.rows.clear();
        for entity in shown.into_iter().take(MAX_ROWS) {
            let row = self.row(view, entity);
            self.rows.push((row.id.clone(), entity.id.clone()));
            rows.push(row);
        }
        let first = self.rows.first().and_then(|(_, id)| home.get(id));
        let mut own = Vec::new();
        if !words.is_empty() {
            let label = first.map(|e| match e.press() {
                Some(call) => format!("{} {}", call.label, cut(e.name(), 30)),
                None => trf!("查看 {}", "View {}", cut(e.name(), 30)),
            });
            own.push(match label {
                Some(label) => action("first", &label, ""),
                None => action(ASSIST, tr!("让 Assist 执行", "Ask Assist"), "ctrl+j"),
            });
            if first.is_some() {
                own.push(action(
                    ASSIST,
                    tr!("让 Assist 执行这句话", "Ask Assist Instead"),
                    "ctrl+j",
                ));
            }
            rows.push(ListRow {
                id: ASSIST.into(),
                icon: Some(self.picture(icons::ASSIST)),
                title: trf!(
                    "让 Home Assistant 执行「{}」",
                    "Ask Home Assistant: “{}”",
                    cut(&words, 60)
                ),
                subtitle: tr!(
                    "交给它的语音助理 Assist",
                    "Goes to Assist, its voice assistant"
                )
                .into(),
                right: String::new(),
                buttons: Vec::new(),
            });
        }
        own.push(action(
            "browser",
            tr!("在浏览器打开", "Open in Browser"),
            "ctrl+b",
        ));
        if !rows.is_empty() {
            all.push(node("list", Ui::List { rows }));
        }
        if more > 0 {
            let more = trf!(
                "还有 {more} 个，再打几个字就能找到",
                "{more} more. Keep typing to narrow it down"
            );
            all.push(text("more", TextStyle::Hint, &more));
        }
        all.push(actions(own));
    }

    /// What there is to choose from, and which one it is.
    fn places(&self, home: &Home) -> (Vec<RowButton>, String) {
        let mut all = vec![option(FAVORITES, tr!("收藏", "Favorites"))];
        let overview = std::cell::LazyCell::new(|| home.overview());
        let between = match lang::current() {
            lang::Lang::Zh => "　",
            lang::Lang::En => " · ",
        };
        for (at, area) in home.areas.iter().enumerate().take(MAX_SELECT - 4) {
            let (warm, lights) = overview.glance(home, area);
            let mut name = cut(&area.name, MAX_NAME);
            if let Some(warm) = warm {
                name += &format!("{between}{warm}");
            }
            if lights > 0 {
                name += between;
                name += &lit(lights);
            }
            all.push(option(&format!("{AREA}{at}"), &name));
        }
        all.push(option(NOWHERE, tr!("没有区域", "No Area")));
        all.push(option(
            STARTED,
            tr!("场景、脚本和自动化", "Scenes, Scripts, and Automations"),
        ));
        all.push(option(SENSORS, tr!("传感器", "Sensors")));
        // An area is the same one wherever it is in the list by now.
        let known = self.from.as_ref().and_then(|f| match f.strip_prefix(AREA) {
            Some(id) => {
                let at = home.areas.iter().position(|a| a.id == id)?;
                Some(format!("{AREA}{at}"))
            }
            None => Some(f.clone()),
        });
        let known = known.filter(|f| all.iter().any(|o| o.id == *f));
        let usual = || match self.chosen.favorites.iter().any(|f| home.get(f).is_some()) {
            false if !home.areas.is_empty() => format!("{AREA}0"),
            _ => FAVORITES.into(),
        };
        let chosen = known.unwrap_or_else(usual);
        (all, chosen)
    }

    fn within<'a>(&self, home: &'a Home, from: &str) -> Vec<&'a Entity> {
        match from {
            FAVORITES => {
                let own = self.chosen.favorites.iter();
                own.filter_map(|f| home.get(f)).collect()
            }
            STARTED => home.of_kinds(
                &[Kind::Scene, Kind::Script, Kind::Button, Kind::Automation],
                false,
            ),
            SENSORS => home.of_kinds(&[Kind::Binary, Kind::Sensor], false),
            NOWHERE => {
                let mut all = home.in_area(None);
                all.retain(|e| e.kind().is_device());
                all
            }
            area => {
                let at = area
                    .strip_prefix(AREA)
                    .and_then(|a| a.parse::<usize>().ok());
                let area = at.and_then(|at| home.areas.get(at));
                area.map_or(Vec::new(), |a| home.in_area(Some(&a.id)))
            }
        }
    }

    fn row(&mut self, view: &View, entity: &Entity) -> ListRow {
        let mut buttons = Vec::new();
        let mut add = |id: &str, call: Option<Call>| {
            if let Some(call) = call {
                buttons.push(option(id, &call.label));
            }
        };
        match entity.kind() {
            Kind::Cover => {
                add("open", entity.open());
                add("stop", entity.stop());
                add("close", entity.close());
            }
            Kind::Media => {
                add("previous", entity.previous());
                add("next", entity.next());
            }
            Kind::Climate if entity.target().is_some() => {
                buttons.push(option("colder", "−"));
                buttons.push(option("warmer", tr!("＋", "+")));
            }
            _ => {}
        }
        buttons.push(option("more", tr!("更多", "More")));
        let area = view.home.area_of(entity).to_owned();
        let more = entity.more();
        let about = match (area.is_empty(), more) {
            (true, None) => entity.kind().name().into(),
            (true, Some(more)) => more,
            (false, None) => area,
            (false, Some(more)) => format!("{area} · {more}"),
        };
        ListRow {
            id: row_id(&entity.id),
            icon: Some(self.picture(icons::of(entity))),
            title: cut(view.home.name_in_area(entity), MAX_NAME),
            subtitle: cut(&about, MAX_NAME),
            right: match view.busy.contains(&entity.id) {
                true => "…".into(),
                false => cut(&entity.says(), 40),
            },
            buttons,
        }
    }

    /// The page of an entity.
    fn one(&mut self, view: &View, entity: &Entity, all: &mut Vec<Node>) {
        let icon = Ui::Icon {
            picture: self.picture(icons::of(entity)),
        };
        let title = text("name", TextStyle::Title, &cut(entity.name(), MAX_NAME));
        all.push(row("head", vec![node("icon", icon), title]));
        let area = view.home.area_of(entity).to_owned();
        let about = [area, entity.says(), entity.more().unwrap_or_default()];
        let about: Vec<String> = about.into_iter().filter(|a| !a.is_empty()).collect();
        all.push(text(
            "state",
            TextStyle::Hint,
            &cut(&about.join(" · "), 300),
        ));
        let press = entity.press();
        match entity.kind() {
            Kind::Light | Kind::Switch | Kind::Fan | Kind::Climate => {
                if press.is_some() {
                    all.push(toggle("press", tr!("打开", "On"), entity.is_on()));
                }
            }
            Kind::Cover => {
                let calls = [
                    ("do-open", entity.open()),
                    ("do-stop", entity.stop()),
                    ("do-close", entity.close()),
                ];
                all.extend(buttons("moves", calls));
            }
            Kind::Media => {
                let calls = [
                    ("do-previous", entity.previous()),
                    ("do-press", press.clone()),
                    ("do-next", entity.next()),
                ];
                all.extend(buttons("moves", calls));
            }
            _ => all.extend(buttons("moves", [("do-press", press.clone())])),
        }
        for dial in view.dials(entity) {
            let slider = Ui::Slider {
                value: dial.value,
                min: dial.min,
                max: dial.max,
                step: dial.step,
                shown: true,
                unit: dial.what.unit().into(),
                enabled: true,
                sounds: None,
                muted: false,
            };
            let name = format!("{}-name", dial.what.id());
            let name = text(&name, TextStyle::Body, dial.what.name());
            let slider = node(dial.what.id(), slider);
            all.push(row(&format!("{}-row", dial.what.id()), vec![name, slider]));
        }
        if let Some(target) = entity.target() {
            let target = format!("{}°", crate::home::short(target));
            let children = vec![
                button("do-colder", "−"),
                text("target", TextStyle::Title, &target),
                button("do-warmer", tr!("＋", "+")),
            ];
            all.push(row("warmth-row", children));
        }
        let modes = entity.modes();
        if !modes.is_empty() {
            let on = modes.iter().find(|m| m.2).map(|m| m.0.clone());
            let choice = Ui::Choice {
                label: tr!("模式", "Mode").into(),
                options: modes.iter().map(|m| option(&m.0, m.1)).collect(),
                chosen: on.unwrap_or_default(),
                enabled: true,
                arrows: false,
            };
            all.push(node("mode", choice));
        }
        if entity.enable().is_some() {
            all.push(toggle(
                "enable",
                tr!("自动运行", "Run automatically"),
                entity.is_on(),
            ));
        }
        let favorite = self.chosen.favorites.contains(&entity.id);
        all.push(toggle("favorite", tr!("收藏", "Favorite"), favorite));
        let mut own = Vec::new();
        if let Some(call) = press {
            own.push(action("press", &call.label, ""));
        }
        own.push(action("back", tr!("返回", "Back"), "ctrl+u"));
        own.push(action(
            "browser",
            tr!("在浏览器打开", "Open in Browser"),
            "ctrl+b",
        ));
        all.push(actions(own));
    }
}

/// How many of the lights in an area are on.
pub fn lit(lights: usize) -> String {
    trf!(
        zh: ("{lights} 灯亮"),
        en: ("{} on", lang::count(lights, "light", "lights"))
    )
}

/// A row's id names its entity, whatever is before it in the list by then.
fn row_id(entity: &str) -> String {
    if is_id(entity) {
        return entity.into();
    }
    // FNV-1a: an id of Home Assistant may be longer than one of FinalTools.
    let hash = entity.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("long-{hash:016x}")
}

/// One line of at most so many characters.
fn cut(text: &str, most: usize) -> String {
    let plain = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    let mut out: String = plain.clone().take(most).collect();
    if plain.count() > most {
        out.pop();
        out.push('…');
    }
    out
}

fn action(id: &str, label: &str, shortcut: &str) -> Action {
    Action {
        id: id.into(),
        label: label.into(),
        shortcut: shortcut.into(),
        enabled: true,
        danger: false,
    }
}

fn actions(actions: Vec<Action>) -> Node {
    node("actions", Ui::Actions { actions })
}

fn option(id: &str, label: &str) -> RowButton {
    RowButton {
        id: id.into(),
        label: label.into(),
    }
}

fn button(id: &str, label: &str) -> Node {
    let kind = Ui::Button {
        label: label.into(),
        enabled: true,
        strong: false,
    };
    node(id, kind)
}

/// Those that can be done, side by side.
fn buttons<const N: usize>(id: &str, calls: [(&str, Option<Call>); N]) -> Option<Node> {
    let calls = calls.into_iter();
    let all: Vec<Node> = calls
        .filter_map(|(id, call)| Some(button(id, &call?.label)))
        .collect();
    (!all.is_empty()).then(|| row(id, all))
}

fn toggle(id: &str, label: &str, on: bool) -> Node {
    let kind = Ui::Toggle {
        label: label.into(),
        on,
        check: false,
        enabled: true,
    };
    node(id, kind)
}

fn node(id: &str, kind: Ui) -> Node {
    let id = id.into();
    Node { id, kind }
}

fn text(id: &str, style: TextStyle, text: &str) -> Node {
    let text = text.into();
    node(id, Ui::Text { text, style })
}

fn row(id: &str, children: Vec<Node>) -> Node {
    node(id, Ui::Row { children })
}

fn column(children: Vec<Node>) -> Tree {
    Tree {
        root: node("all", Ui::Column { children }),
    }
}

#[cfg(test)]
mod tests;
