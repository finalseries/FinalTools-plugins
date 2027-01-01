//! The plug-in's page in FinalTools: the ChatGPT sign-in and the keys that pay for the pictures. How a picture is drawn, and by
//! which of them, stays with the picture in the window.
//!
//! It is seen with the window open or without, and both change the same [`crate::wallet::Safe`]: what one does the other hears.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use ft_plugin_guest::core::settings::{Group, Kind, Page, Trouble, Value};
use ft_plugin_guest::Remote;
use lang::{tr, trf, Text};

use super::app::Ask;
use super::sign_in::SignIn;
use super::work::{News, Ways};
use crate::api::Lane;
use crate::chatgpt;
use crate::wallet::{wrong_key, Wallet};

/// Where it is, for the window.
pub const AT: Text = Text::new(
    "管理中心 › 我的扩展 › AI 生图",
    "Management Center › My Extensions › AI Images",
);

pub const UNKEPT: Text = Text::new(
    "没存下来：看看磁盘是不是满了",
    "Couldn’t save this. Check whether your disk is full.",
);
const CODEX: &str = "codex";
const OWN: &str = "own";

#[derive(Default)]
struct State {
    /// To whom it is sent, while somebody looks at it.
    remote: Option<Remote>,
    /// The last one that was sent.
    said: Option<Page>,
    sign_in: SignIn,
    /// Sign-ins that were begun so far.
    numbers: u64,
}

pub struct Settings {
    ways: Ways,
    state: Mutex<State>,
    /// To the thread with the window.
    tell: Box<dyn Fn(Ask) + Send + Sync>,
    me: Weak<Settings>,
}

impl Settings {
    pub fn new(ways: Ways, tell: impl Fn(Ask) + Send + Sync + 'static) -> Arc<Settings> {
        Arc::new_cyclic(|me: &Weak<Settings>| {
            let hears = me.clone();
            let told = move || {
                if let Some(own) = hears.upgrade() {
                    (own.tell)(Ask::Wallet);
                    own.show();
                }
            };
            Settings {
                ways: Ways {
                    safe: ways.safe.telling(told),
                    ..ways
                },
                state: Mutex::default(),
                tell: Box::new(tell),
                me: me.clone(),
            }
        })
    }

    /// With what the window works, too.
    pub fn ways(&self) -> &Ways {
        &self.ways
    }

    /// Nothing is behind the lock that a panic could leave half done.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The person looks at it from now on, or no more. A sign-in goes on as long as the program does.
    pub fn looked_at(&self, by: Option<Remote>) {
        let mut state = self.state();
        (state.remote, state.said) = (by, None);
        if matches!(state.sign_in, SignIn::Failed(_)) {
            state.sign_in = SignIn::Idle;
        }
    }

    pub fn page(&self) -> Page {
        let mut state = self.state();
        let page = page(&self.ways.safe.load(), &state.sign_in);
        state.said = Some(page.clone());
        page
    }

    /// Sends it where something else changed it, or the language.
    pub fn show(&self) {
        let mut state = self.state();
        let Some(remote) = state.remote.clone() else {
            return;
        };
        let page = page(&self.ways.safe.load(), &state.sign_in);
        if state.said.as_ref() != Some(&page) {
            remote.settings(page.clone());
            state.said = Some(page);
        }
    }

    /// The person set a row. Why it did not come about, if it did not.
    pub fn set(&self, id: &str, value: &Value) -> Result<(), String> {
        let change = |how: &mut dyn FnMut(&mut Wallet)| {
            let kept = self.ways.safe.change(how);
            kept.map_err(|_| UNKEPT.to_string())
        };
        match (id, value) {
            ("sign-in", _) => self.begin(),
            ("stop", _) => self.state().sign_in.stop(),
            ("browser", _) => {
                if let SignIn::Goes {
                    code: Some(code), ..
                } = &self.state().sign_in
                {
                    (self.tell)(Ask::Browse(chatgpt::PAGE, Some(code.clone())));
                }
            }
            ("use", Value::Chosen(whose)) => change(&mut |w| w.own = whose == OWN)?,
            ("sign-out", _) => change(&mut |w| (w.session, w.own) = (None, false))?,
            _ => {}
        }
        for lane in [Lane::Key, Lane::Gemini] {
            let [row, get] = rows(lane);
            match value {
                Value::Pressed if id == get => (self.tell)(Ask::Browse(lane.keys(), None)),
                Value::Text(key) if id == row => {
                    let key = key.trim();
                    if let Some(why) = wrong_key(lane, key).filter(|_| !key.is_empty()) {
                        return Err(why.into());
                    }
                    change(&mut |w| {
                        if let Some(own) = w.key_mut(lane) {
                            *own = key.into();
                        }
                    })?;
                    if !key.is_empty() {
                        (self.tell)(Ask::Pays(self.ways.clone(), lane));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn begin(&self) {
        let mut state = self.state();
        state.numbers += 1;
        let (number, me) = (state.numbers, self.me.clone());
        state.sign_in.begin(number, &self.ways, move |news| {
            if let Some(own) = me.upgrade() {
                own.hear(news);
            }
        });
    }

    fn hear(&self, news: News) {
        match news {
            News::Code(number, code) => self.state().sign_in.code_came(number, code),
            News::Signed(number, done) => {
                let is = self.state().sign_in.over(number, done);
                if is && done.is_ok() {
                    (self.tell)(Ask::Pays(self.ways.clone(), Lane::Account));
                }
            }
            _ => {}
        }
        self.show();
    }
}

/// The rows of a key, and of where one is had.
fn rows(lane: Lane) -> [&'static str; 2] {
    match lane {
        Lane::Gemini => ["gemini-key", "gemini-get"],
        Lane::Account | Lane::Key => ["key", "get"],
    }
}

fn button(label: &str, busy: bool) -> Kind {
    Kind::Button {
        label: label.into(),
        danger: false,
        busy,
        confirm: None,
    }
}

fn page(wallet: &Wallet, sign_in: &SignIn) -> Page {
    let mut page = Page::new()
        .group(account(wallet, sign_in))
        .group(keys(wallet));
    if let SignIn::Failed(why) = sign_in {
        page.trouble = page.row("sign-in").is_some().then(|| Trouble {
            row: "sign-in".into(),
            text: (*why).into(),
        });
    }
    page
}

fn account(wallet: &Wallet, sign_in: &SignIn) -> Group {
    let mut group = Group::titled(super::graph::SUBSCRIPTION.s());
    if let Some(session) = wallet.account() {
        let whose = if wallet.by_codex() {
            tr!("Codex 的登录", "With Codex")
        } else {
            tr!("登录码登录", "With a code")
        };
        let plan = session.plan_name().map(|p| format!(" · {p}"));
        let value = format!("{whose}{}", plan.unwrap_or_default());
        group = group
            .info("account", tr!("已登录", "Signed in"), &value)
            .detail(tr!(
                "画图用订阅额度，不另收费",
                "Images count toward your plan’s usage, at no extra cost"
            ));
    }
    if let SignIn::Goes { code, .. } = sign_in {
        return match code {
            None => group
                .row(
                    "sign-in",
                    tr!("登录 ChatGPT", "Sign in to ChatGPT"),
                    button(tr!("登录", "Sign In"), true),
                )
                .detail(tr!(
                    "正在向 OpenAI 要登录码…",
                    "Getting a sign-in code from OpenAI…"
                ))
                .button("stop", tr!("取消登录", "Cancel Sign-In")),
            Some(code) => group
                .info("code", tr!("登录码", "Sign-in code"), code)
                .detail(tr!(
                    "15 分钟内有效，别给别人",
                    "Good for 15 minutes. Don’t share it with anyone."
                ))
                .row(
                    "browser",
                    tr!(
                        "在网页里登录，贴上这个码",
                        "Sign in on the website, then paste this code"
                    ),
                    button(tr!("复制并打开网页", "Copy and Open Website"), false),
                )
                .detail(tr!(
                    "登好了这里会自动接上；在那之前别离开这一页",
                    "This page updates once you’re signed in. Don’t leave it until then."
                ))
                .button("stop", tr!("取消登录", "Cancel Sign-In")),
        };
    }
    let codex = wallet.codex.is_some();
    match (&wallet.session, codex) {
        (None, false) => group
            .row("sign-in", tr!("登录 ChatGPT", "Sign in to ChatGPT"), button(tr!("登录", "Sign In"), false))
            .detail(tr!("用订阅额度画，不另收费", "Uses your plan, at no extra cost"))
            .note(tr!(
                "这台电脑上的 Codex 用 ChatGPT 登录过，就会直接用它的登录，不用在这里再登一次。",
                "If you’re signed in to Codex on this PC with ChatGPT, that sign-in is used and you don’t need to sign in again here."
            )),
        (None, true) => group
            .row("sign-in", tr!(
                "换一个 ChatGPT 账号",
                "Use another ChatGPT account"
            ), button(tr!("登录", "Sign In"), false))
            .detail(tr!(
                "只在这个扩展里用，不动 Codex 的登录",
                "Used only in this extension. Your Codex sign-in isn’t changed."
            )),
        (Some(_), _) => {
            if codex {
                let whose = [(CODEX, tr!("Codex 的", "Codex")), (OWN, tr!("登录码登录的", "Sign-in code"))];
                let now = if wallet.by_codex() { CODEX } else { OWN };
                group = group.segments("use", tr!("用哪个登录", "Sign-in to use"), &whose, now);
            }
            let then = if codex {
                tr!(
                    "会删掉用登录码登录的那个账号，之后用 Codex 的登录。画布和图片都留着。",
                    "The account you signed in to with a code will be removed, and the Codex sign-in will be used. Your canvases and images are kept."
                )
            } else {
                tr!(
                    "会删掉这台电脑上的登录。画布和图片都留着。",
                    "The sign-in will be removed from this PC. Your canvases and images are kept."
                )
            };
            group.danger("sign-out", tr!("退出登录…", "Sign Out…"), then, tr!("退出登录", "Sign Out"))
        }
    }
}

fn keys(wallet: &Wallet) -> Group {
    let all = [
        (
            Lane::Key,
            tr!("OpenAI 密钥", "OpenAI API key"),
            &wallet.key,
            tr!("按张收费，从这个密钥扣", "Each image is charged to this key"),
        ),
        (
            Lane::Gemini,
            tr!("Gemini 密钥", "Gemini API key"),
            &wallet.gemini_key,
            tr!(
                "用 Nano Banana 画，按张收费；密钥所在的项目要先开通付费",
                "Creates with Nano Banana and charges for each image. Your key’s project needs billing set up first."
            ),
        ),
    ];
    let group = Group::titled(tr!("API 密钥", "API keys"));
    let group = all
        .into_iter()
        .fold(group, |group, (lane, name, key, about)| {
            let [row, get] = rows(lane);
            let filled = !key.is_empty();
            // One from an older version may be none.
            let about = wrong_key(lane, key)
                .filter(|_| filled)
                .map_or(about, Text::s);
            let group = group
                .secret(
                    row,
                    name,
                    filled,
                    tr!("贴上后按 Enter", "Paste it, then press Enter"),
                )
                .detail(about);
            match filled {
                true => group,
                false => group.row(
                    get,
                    &trf!("还没有 {name}？", "No {name} yet?"),
                    button(tr!("打开网页", "Open Website"), false),
                ),
            }
        });
    group.note(
        tr!(
            "加密存在这台电脑里，只发给它自己那一家。订阅和密钥有一个就能画，用哪个画在窗口的输入框里选。",
            "Encrypted on this PC and sent only to the company each belongs to. A subscription or one key is enough to create images. Choose which to use in the text box of the window."
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver};
    use std::time::{Duration, Instant};

    use ft_plugin_guest::core::protocol::{FromPlugin, ToPlugin};
    use ft_plugin_guest::{deliver, sent, Host, Plugin};

    use crate::canvas::net::Lost;
    use crate::canvas::sign_in::tests::openai;
    use crate::canvas::work::tests::ways;
    use crate::chatgpt::Session;
    use crate::codex::{self, Codex};
    use crate::wallet::tests::{session, Folder};

    /// The page as FinalTools has it.
    #[derive(Default)]
    struct Seen(Option<Arc<Settings>>);

    impl Plugin for Seen {
        fn handle(&mut self, _: ToPlugin, _: &[u8], _: &mut Host) {}

        fn settings(&mut self, _: &mut Host) -> Page {
            self.own().page()
        }

        fn changed(&mut self, id: &str, value: Value, _: &mut Host) -> Result<(), String> {
            self.own().set(id, &value)
        }
    }

    impl Seen {
        fn own(&self) -> &Arc<Settings> {
            self.0.as_ref().unwrap()
        }

        fn new(folder: &Folder, codex: Codex, after: usize) -> (Seen, Receiver<Ask>) {
            let service = openai(after);
            let ways = ways(folder, move |url, _, _| service(url).ok_or(Lost::Unsent));
            ways.safe.change(|w| *w = Wallet::default()).unwrap();
            let safe = ways.safe.clone().with(codex);
            let (tell, asked) = channel();
            let tell = Mutex::new(tell);
            let own = Settings::new(Ways { safe, ..ways }, move |ask| {
                let _ = tell.lock().unwrap().send(ask);
            });
            let mut seen = Seen(Some(own));
            seen.own().looked_at(Some(Remote::default()));
            let open = ToPlugin::SettingsOpen {
                session: 1,
                record: None,
            };
            deliver(&mut seen, open, &[]);
            (seen, asked)
        }

        fn set(&mut self, id: &str, value: Value) -> Page {
            let id = id.into();
            let set = ToPlugin::Set {
                session: 1,
                id,
                value,
            };
            deliver(self, set, &[]);
            last().unwrap()
        }

        fn wallet(&self) -> Wallet {
            self.own().ways.safe.load()
        }
    }

    /// The page that was sent last since this was asked.
    fn last() -> Option<Page> {
        let mut pages = sent().into_iter().filter_map(|(m, _)| match m {
            FromPlugin::Settings { page, .. } => Some(*page),
            _ => None,
        });
        pages.next_back()
    }

    fn until(what: impl Fn(&Page) -> bool) -> Page {
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(page) = last().filter(|p| what(p)) {
                return page;
            }
            assert!(Instant::now() < limit, "no such page");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn filled(page: &Page, id: &str) -> bool {
        matches!(
            page.row(id).unwrap().kind,
            Kind::Secret { filled: true, .. }
        )
    }

    #[test]
    fn every_page_is_one_finaltools_takes_and_none_tells_a_secret() {
        let mut own = session(1);
        (own.plan, own.account) = (Some("plus".into()), "whose-9".into());
        let codex = Session {
            access: "codex-1".into(),
            ..session(2)
        };
        let goes = |code: Option<&str>| SignIn::Goes {
            number: 1,
            stop: Arc::default(),
            code: code.map(String::from),
        };
        for session in [None, Some(own)] {
            for codex in [None, Some(codex.clone())] {
                for by_own in [false, true] {
                    for key in ["", "sk-12345678", "AIza12345678"] {
                        let wallet = Wallet {
                            session: session.clone(),
                            codex: codex.clone(),
                            own: by_own,
                            key: key.into(),
                            gemini_key: key.into(),
                        };
                        let ins = [
                            SignIn::Idle,
                            goes(None),
                            goes(Some("ABCD-1234")),
                            SignIn::Failed(Text::new("不行", "No")),
                        ];
                        for sign_in in ins {
                            let page = page(&wallet, &sign_in);
                            assert_eq!(page.check(0), Ok(()));
                            let all = format!("{page:?}");
                            for secret in ["access-", "refresh-", "codex-1", "12345678", "whose-9"]
                            {
                                assert!(!all.contains(secret), "{secret}");
                            }
                            lang::with(lang::Lang::En, || {
                                let page = super::page(&wallet, &sign_in);
                                assert_eq!(page.check(0), Ok(()));
                                let all = format!("{page:?}");
                                assert!(!lang::has_chinese(&all), "{all}");
                            });
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_key_is_kept_and_taken_away_and_the_window_hears_of_it() {
        let folder = Folder::new();
        let (mut seen, asked) = Seen::new(&folder, Codex::default(), 0);
        let text = |t: &str| Value::Text(t.into());
        let page = seen.set("gemini-key", text("sk-12345678"));
        assert!(page.trouble.unwrap().text.contains("OpenAI"));
        assert!(asked.try_recv().is_err() && seen.wallet() == Wallet::default());
        let page = seen.set("gemini-key", text(" AIza12345678 "));
        assert!(page.trouble.is_none() && filled(&page, "gemini-key"));
        assert!(!filled(&page, "key") && page.row("gemini-get").is_none());
        assert!(matches!(asked.try_recv(), Ok(Ask::Wallet)));
        assert!(matches!(asked.try_recv(), Ok(Ask::Pays(_, Lane::Gemini))));
        assert_eq!(seen.wallet().gemini_key, "AIza12345678");
        seen.set("get", Value::Pressed);
        assert!(
            matches!(asked.try_recv(), Ok(Ask::Browse(page, None)) if page == Lane::Key.keys())
        );
        let page = seen.set("gemini-key", text(""));
        assert!(!filled(&page, "gemini-key") && seen.wallet().gemini_key.is_empty());
        assert!(matches!(asked.try_recv(), Ok(Ask::Wallet)));
        assert!(asked.try_recv().is_err(), "nobody can pay by that");

        // What the window does is seen here.
        let own = seen.own().ways().safe.clone();
        own.change(|w| w.key = "sk-12345678".into()).unwrap();
        assert!(filled(&last().unwrap(), "key"));
        // What cannot be kept is said, and not that it is.
        drop(folder);
        let page = seen.set("key", text("sk-87654321"));
        assert_eq!(page.trouble.unwrap().text, UNKEPT);
    }

    #[test]
    fn one_signs_in_and_out_on_the_page() {
        let folder = Folder::new();
        let (mut seen, asked) = Seen::new(&folder, Codex::default(), 0);
        let page = seen.set("sign-in", Value::Pressed);
        let has = |page: &Page, id: &str| page.row(id).is_some();
        // The service is quick here: it may be over by now.
        assert!(has(&page, "stop") || has(&page, "sign-out"));
        let page = if has(&page, "sign-out") {
            page
        } else {
            until(|p| has(p, "sign-out"))
        };
        assert!(!has(&page, "sign-in") && !has(&page, "use"));
        let told = |asked: &Receiver<Ask>| asked.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(matches!(told(&asked), Ask::Wallet));
        assert!(matches!(told(&asked), Ask::Pays(_, Lane::Account)));
        assert_eq!(seen.wallet().session.unwrap().refresh, "refresh-9");
        let page = seen.set("sign-out", Value::Pressed);
        assert!(has(&page, "sign-in") && seen.wallet().session.is_none());
    }

    #[test]
    fn the_code_waits_for_the_browser_and_can_be_given_up() {
        let folder = Folder::new();
        let (mut seen, asked) = Seen::new(&folder, Codex::default(), usize::MAX);
        // As long as a second is nothing, the code is over in no time.
        let ways = Ways {
            second: Duration::from_millis(40),
            ..seen.own().ways().clone()
        };
        let (tell, heard) = channel();
        let tell = Mutex::new(tell);
        seen = Seen(Some(Settings::new(ways, move |ask| {
            let _ = tell.lock().unwrap().send(ask);
        })));
        seen.own().looked_at(Some(Remote::default()));
        let page = seen.set("sign-in", Value::Pressed);
        let page = match page.row("code") {
            Some(_) => page,
            None => until(|p| p.row("code").is_some()),
        };
        let Kind::Info { value, .. } = &page.row("code").unwrap().kind else {
            panic!()
        };
        assert_eq!(value, "ABCD-1234");
        seen.set("browser", Value::Pressed);
        let browse = heard.try_recv();
        assert!(
            matches!(browse, Ok(Ask::Browse(chatgpt::PAGE, Some(code))) if code == "ABCD-1234")
        );
        let page = seen.set("stop", Value::Pressed);
        assert!(page.row("code").is_none() && page.row("sign-in").is_some());
        drop(asked);
    }

    #[test]
    fn codex_and_an_own_sign_in_are_chosen_between() {
        let (folder, home) = (Folder::new(), Folder::new());
        codex::tests::sign_in(&home.0, "codex-1", "acc");
        let codex = Codex::of(Some(home.0.clone()), || ());
        let (mut seen, _asked) = Seen::new(&folder, codex, 0);
        let page = seen.own().page();
        assert!(page.row("sign-out").is_none(), "Codex's is not ours to end");
        assert!(page.row("sign-in").is_some() && page.row("use").is_none());
        let own = seen.own().ways().safe.clone();
        own.change(|w| w.session = Some(session(1))).unwrap();
        let chosen = |page: &Page| match &page.row("use").unwrap().kind {
            Kind::Segments { chosen, .. } => chosen.clone(),
            _ => panic!(),
        };
        assert_eq!(chosen(&last().unwrap()), CODEX);
        let page = seen.set("use", Value::Chosen(OWN.into()));
        assert!(chosen(&page) == OWN && !seen.wallet().by_codex());
        let page = seen.set("sign-out", Value::Pressed);
        assert!(page.row("use").is_none() && seen.wallet().by_codex());
        assert!(home.0.join("auth.json").is_file());
    }
}
