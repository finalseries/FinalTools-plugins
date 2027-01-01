//! The plug-in's page in FinalTools: how a reset card reminds, which accounts there are, and adding and removing them. What it
//! says is what is kept; [`crate::hub`] does what is set.

use ft_plugin_guest::core::protocol::{Gauge, Level, Ring};
use ft_plugin_guest::core::settings::{
    Group, Kind, Page, Place, Preview, Style, Trouble, MAX_LABEL, MAX_NOTE,
};

use lang::{tr, trf, Lang, Text};

use crate::draw::{self, Clock, LOOKS, ROWS};
use crate::hub::{State, MOST};
use crate::kept::{Remind, DAYS};
use crate::service::{Account, Card, Failure, Service, ALL};

/// What the panel is opened with to sign in to Google in it. It comes back in the language the page was in.
pub const GEMINI: Text = Text::new("添加 Gemini 账号", "Add Gemini Account");

/// Accounts that have a switch on the first page. More have a page of their own.
const MANY: usize = 8;
const HOUR: u64 = 60 * 60;

/// Whether the person signs in outside FinalTools: a press begins it.
pub fn by_press(service: Service) -> bool {
    !service.asked_here()
}

pub fn page(state: &State, now: u64, dark: bool, clock: Clock) -> Page {
    if state.unread {
        return Page::new().group(unread());
    }
    let mut page = Page::new();
    let logo = page.picture(Service::ChatGpt.logo(dark));
    let accounts = Accounts::of(state);
    let mut page = page
        .group(remind(state, logo, now, clock))
        .group(accounts.first(state));
    if accounts.many() {
        page = page.page(
            "shown",
            tr!("显示的账号", "Shown Accounts"),
            accounts.by_service(state),
        );
    }
    page = page.page("add", tr!("添加账号", "Add Account"), add(state));
    if !state.kept.added.is_empty() {
        page = page.page("remove", tr!("移除账号", "Remove Account"), remove(state));
    }
    // A row that is not there would be a fault of the page.
    let signed = state.signed.as_ref().filter(|s| s.failed);
    let trouble = signed.map(|s| Trouble {
        row: row(s.service),
        text: cut(&s.note.words(), MAX_NOTE),
    });
    page.trouble = trouble.filter(|t| page.row(&t.row).is_some());
    page
}

fn unread() -> Group {
    let text = tr!(
        "读不出来的文件会改名留在旁边，显示哪些账号和到期提醒从头设置。已添加的账号还在。",
        "The file that can’t be read is renamed and kept. You’ll set which accounts to show and expiration reminders again. Accounts you added stay."
    );
    Group::new()
        .row(
            "unread",
            tr!("读不了保存的设置", "Couldn’t read your saved settings"),
            Kind::Info {
                value: String::new(),
                level: Level::Error,
            },
        )
        .detail(tr!(
            "现在改了也保存不了",
            "Changes can’t be saved right now"
        ))
        .danger(
            "restart",
            tr!("重新设置…", "Reset Settings…"),
            text,
            tr!("重新设置", "Reset"),
        )
}

/// The switch and what it governs, under the ring as it will be.
fn remind(state: &State, logo: usize, now: u64, clock: Clock) -> Group {
    let remind = state.kept.remind;
    // The day before the last. With one day's notice there is only the last.
    let left = if remind.last == 1 { 19 } else { 36 };
    let card = Card {
        id: None,
        expires: Some(now + left * HOUR),
    };
    // The same ring over the rows and in each look, so that what is chosen is what is seen.
    let seen = |place, remind| {
        let ring = Ring {
            value: 64,
            level: Level::Info,
            mark: None,
        };
        let gauge = Gauge {
            rings: vec![ring],
            glow: draw::glow(&card, remind, now, clock).0,
            ..Gauge::default()
        };
        Preview {
            place,
            ..Preview::gauge(gauge, Some(logo))
        }
    };
    let days: Vec<_> = DAYS
        .into_iter()
        .filter(|d| *d > 0)
        .map(|d| (d, d))
        .collect();
    let looks = LOOKS.map(|(look, id, title)| Style {
        id: id.into(),
        title: title.into(),
        preview: seen(
            Place::Plain,
            Remind {
                look,
                ..remind.turned(true)
            },
        ),
    });
    let look = LOOKS.iter().find(|l| l.0 == remind.look);
    Group::new()
        .preview(seen(Place::InputRow, remind))
        .toggle(
            "remind",
            tr!("重置卡快到期时提醒", "Remind me before a reset credit expires"),
            remind.on(),
        )
        .segments(
            "days",
            tr!("提前几天", "Days before"),
            &days,
            remind.last,
        )
        .enabled(remind.on())
        .styles(
            "look",
            tr!("样子", "Style"),
            looks.into(),
            look.map_or("", |l| l.1),
        )
        .enabled(remind.on())
        .note(tr!(
            "ChatGPT 和 Claude 有时会送重置卡，用一张，额度就恢复到 100%。越接近到期，提醒越明显。",
            "ChatGPT and Claude sometimes give you a reset credit. Using one brings your limit back to 100%. The reminder stands out more as the expiration date gets closer."
        ))
}

/// Those that can be seen, and the programs that would bring more.
struct Accounts {
    there: Vec<Account>,
    missing: Vec<&'static str>,
}

impl Accounts {
    fn of(state: &State) -> Accounts {
        let all = state.accounts().into_iter().take(ROWS);
        let (missing, there): (Vec<_>, Vec<_>) = all.partition(|a| state.now(*a).missing);
        let programs = missing.iter().filter(|a| !a.added());
        Accounts {
            missing: programs.map(|a| a.service.program()).collect(),
            there,
        }
    }

    fn many(&self) -> bool {
        self.there.len() > MANY
    }

    fn first(&self, state: &State) -> Group {
        let mut group = Group::titled(tr!("账号", "Accounts"));
        if self.many() {
            let on = self.there.iter().filter(|a| is_on(state, **a)).count();
            let value = match self.there.len() {
                all if all == on => trf!("全部 {all} 个", "All {all}"),
                all => trf!("{all} 个里显示 {on} 个", "{on} of {all}"),
            };
            group = group.link(
                "shown",
                tr!("显示的账号", "Shown accounts"),
                "shown",
                &value,
            );
        } else {
            for account in &self.there {
                let detail = said(state, *account).unwrap_or_else(|| draw::about(state, *account));
                group = group
                    .toggle(
                        &account.to_string(),
                        account.service.name(),
                        is_on(state, *account),
                    )
                    .detail(&cut(&detail, MAX_NOTE));
            }
        }
        let added = state.kept.added.len();
        let value = match &state.signing {
            Some(signing) => trf!(
                "正在添加 {}……",
                "Adding {}…",
                signing.account.service.name()
            ),
            None if added >= MOST => trf!("最多 {MOST} 个", "{MOST} at most"),
            None => String::new(),
        };
        let more = added < MOST || state.signing.is_some();
        group = group
            .link("add", tr!("添加账号", "Add account"), "add", &value)
            .enabled(more);
        if added > 0 {
            group = group.link("remove", tr!("移除账号", "Remove account"), "remove", "");
        }
        let missing = one_of(&self.missing);
        group.note(&match (self.there.is_empty(), missing.is_empty()) {
            (true, _) => trf!(
                "装好并登录 {missing}，有哪个就显示哪个。",
                "Install and sign in to {missing}, and it appears here."
            ),
            (_, true) => tr!(
                "关掉的账号不查询，输入栏和面板里也不显示。",
                "Accounts you turn off aren’t checked, and don’t appear in the launcher or the panel."
            )
            .into(),
            _ => trf!(
                "关掉的账号不查询，输入栏和面板里也不显示。{missing} 装好并登录后，也会出现在这里。",
                "Accounts you turn off aren’t checked, and don’t appear in the launcher or the panel. Install and sign in to {missing}, and it appears here too."
            ),
        })
    }

    fn by_service(&self, state: &State) -> Vec<Group> {
        let one = |same: &[Account]| {
            let title = Group::titled(same[0].service.name());
            same.iter().fold(title, |group, account| {
                group
                    .toggle(
                        &account.to_string(),
                        &name(state, *account),
                        is_on(state, *account),
                    )
                    .detail(&said(state, *account).unwrap_or_default())
            })
        };
        self.there
            .chunk_by(|a, b| a.service == b.service)
            .map(one)
            .collect()
    }
}

/// `Codex、Grok CLI`; `Claude Code, Codex, or Grok CLI`.
fn one_of(programs: &[&str]) -> String {
    match (lang::current(), programs) {
        (Lang::En, [one, other]) => format!("{one} or {other}"),
        (Lang::En, [all @ .., last]) if !all.is_empty() => {
            format!("{}, or {last}", all.join(", "))
        }
        _ => programs.join(tr!("、", ", ")),
    }
}

fn is_on(state: &State, account: Account) -> bool {
    !state.kept.off.contains(&account)
}

/// Whose an account is, as a title.
fn name(state: &State, account: Account) -> String {
    let whose = draw::whose(state, account).map(|w| cut(&w, MAX_LABEL));
    let whose = whose.filter(|w| !w.trim().is_empty());
    whose.unwrap_or_else(|| match account.added() {
        true => draw::nth(account),
        false => trf!(
            "{} 登录的账号",
            "Account signed in to {}",
            account.service.program()
        ),
    })
}

/// What an account that was signed out needs.
fn said(state: &State, account: Account) -> Option<String> {
    let failure = state.now(account).failure?;
    let words = (failure == Failure::SignedOut).then(|| failure.words(account.service))?;
    Some(if account.added() {
        trf!(
            "{words}，请打开面板处理",
            "{words}. Open the panel to fix it"
        )
    } else {
        words
    })
}

/// The row that adds an account with `service`.
fn row(service: Service) -> String {
    if service.by_key() {
        "key".into()
    } else {
        format!("new.{}", service.command())
    }
}

fn add(state: &State) -> Vec<Group> {
    let signing = state.signing.as_ref();
    let goes_on = |s: Service| signing.filter(|of| of.account.service == s);
    // What came of the last one has the place of what there is to know anyway.
    let note = |by_key: bool, note: &str| {
        let signed = state.signed.as_ref();
        let done = signed.filter(|s| !s.failed && s.service.by_key() == by_key);
        cut(
            &done.map_or(note.into(), |s| trf!("{}。", "{}.", s.note.words())),
            MAX_NOTE,
        )
    };
    let mut first = Group::new();
    let others = ALL.into_iter().filter(|s| !s.by_key());
    for service in others.filter(|s| state.takes_more(*s)) {
        let going = goes_on(service);
        let how = match service {
            Service::Gemini => tr!(
                "在面板里登录 Google 账号",
                "Sign in to your Google account in the panel"
            ),
            Service::Antigravity => tr!(
                "会打开一个窗口，在浏览器里登录",
                "Opens a window, and you sign in using your browser"
            ),
            _ => tr!("在浏览器里登录", "Sign in using your browser"),
        };
        first = if by_press(service) {
            let label = tr!("登录", "Sign In").into();
            let (busy, danger, confirm) = (going.is_some(), false, None);
            let kind = Kind::Button {
                label,
                danger,
                busy,
                confirm,
            };
            first.row(&row(service), service.name(), kind)
        } else {
            first.panel(&row(service), service.name(), GEMINI.s())
        };
        first = first
            .detail(going.map_or(how, draw::progress))
            .enabled(signing.is_none() || going.is_some());
    }
    if let Some(signing) = signing.filter(|s| !s.account.service.by_key()) {
        first = first
            .button("stop", tr!("取消登录", "Cancel Sign-In"))
            .enabled(!signing.stopping());
    }
    let first = first.note(&note(
        false,
        tr!(
            "命令行程序原来登录的账号不受影响。Claude 和 Grok 只能显示程序现在登录的那个。",
            "Accounts your command-line programs are signed in to aren’t affected. For Claude and Grok, only the account the program is signed in to now can be shown."
        ),
    ));
    let key = goes_on(Service::OpenCode);
    let second = Group::titled("OpenCode Go")
        .row(
            "keys",
            tr!("获取 API 密钥", "Get an API key"),
            Kind::Button {
                label: tr!("打开网页", "Open Website").into(),
                danger: false,
                busy: false,
                confirm: None,
            },
        )
        .secret(
            "key",
            tr!("API 密钥", "API key"),
            false,
            tr!("贴上后按 Enter", "Paste it and press Enter"),
        )
        .detail(key.map_or("", draw::progress))
        .enabled(signing.is_none())
        .note(&note(
            true,
            tr!(
                "要有 OpenCode Go 订阅。密钥加密保存在这台电脑上，只用来查额度。",
                "Requires an OpenCode Go subscription. Your key is stored encrypted on this PC and used only to check your usage."
            ),
        ));
    vec![first, second]
}

fn remove(state: &State) -> Vec<Group> {
    let added: Vec<_> = state.kept.added.iter().copied().take(ROWS).collect();
    let one = |same: &[Account]| {
        let service = same[0].service;
        let text = if service.by_key() {
            tr!(
                "这台电脑上保存的密钥会删除。密钥本身还能用，要作废请到 opencode.ai。",
                "The key stored on this PC will be deleted. The key itself still works. To revoke it, go to opencode.ai."
            )
        } else {
            tr!(
                "这台电脑上为它保存的登录会删除，账号本身不受影响。",
                "The sign-in stored for it on this PC will be deleted. The account itself isn’t affected."
            )
        };
        same.iter()
            .fold(Group::titled(service.name()), |group, account| {
                // Whole, but for so much of the address as there is no room for.
                let title = trf!("移除 {}", "Remove {}", name(state, *account));
                let title = cut(&title, MAX_LABEL - 1);
                group.danger(
                    &format!("remove.{account}"),
                    &format!("{}…", title.trim_end_matches('…')),
                    text,
                    tr!("移除", "Remove"),
                )
            })
    };
    added
        .chunk_by(|a, b| a.service == b.service)
        .map(one)
        .collect()
}

/// As much of `text` as there is room for, on one line.
fn cut(text: &str, most: usize) -> String {
    let mut all = text.chars().filter(|c| !c.is_control());
    let mut cut: String = all.by_ref().take(most).collect();
    if all.next().is_some() {
        cut.pop();
        cut.push('…');
    }
    cut
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::Said;
    use crate::hub::Hub;
    use crate::kept::{Kept, Store};
    use crate::service::{Limit, WEEK};
    use crate::testing::{lock, Folder, World};
    use crate::Quota;
    use ft_plugin_guest::core::protocol::{FromPlugin, GlowLook, ToPlugin};
    use ft_plugin_guest::core::settings::{Look, Value};
    use ft_plugin_guest::core::ui::{Event, Tree};
    use ft_plugin_guest::{deliver, sent, Remote};
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    const NOW: u64 = 1_798_200_000;
    const SECOND: Account = Account {
        service: Service::Antigravity,
        number: 2,
    };
    const KEYED: Account = Account {
        service: Service::OpenCode,
        number: 2,
    };

    fn said(mail: &str) -> Result<Said, Failure> {
        Ok(Said {
            limits: vec![Limit::new(WEEK, 60.0, None)],
            mail: (!mail.is_empty()).then(|| mail.into()),
            ..Said::default()
        })
    }

    /// The plug-in under a FinalTools that has a page for its settings, and what that has of it.
    struct Desk {
        folder: Folder,
        world: Arc<World>,
        plugin: Quota,
        page: Page,
        tree: Option<Tree>,
        notes: Vec<String>,
        rings: usize,
    }

    impl Desk {
        fn new(kept: &str, says: &[(Account, Result<Said, Failure>)]) -> Desk {
            let (folder, world) = (Folder::new(), Arc::new(World::default()));
            world.now.store(NOW, Ordering::Relaxed);
            lock(&world.says).extend(says.iter().cloned());
            if !kept.is_empty() {
                std::fs::write(folder.0.join("kept.json"), kept).unwrap();
            }
            let store = Store::new(folder.0.clone());
            let hub = Hub::new(store, Box::new(world.clone()), Remote::default());
            let mut desk = Desk {
                folder,
                world,
                plugin: Quota(Some(hub)),
                page: Page::new(),
                tree: None,
                notes: Vec::new(),
                rings: 0,
            };
            desk.tell(ToPlugin::SettingsOpen {
                session: 7,
                record: None,
            });
            desk
        }

        /// What was sent, held to what FinalTools holds it to; how many pages.
        fn take(&mut self) -> usize {
            let mut pages = 0;
            for (message, payload) in sent() {
                assert_eq!(message.check(payload.len()), Ok(()));
                match message {
                    FromPlugin::Settings { session: 7, page } => {
                        self.page = *page;
                        pages += 1;
                    }
                    FromPlugin::Ui { tree } => self.tree = Some(tree),
                    FromPlugin::Notify { text, .. } => self.notes.push(text),
                    FromPlugin::Gauges { gauges } => self.rings = gauges.len(),
                    FromPlugin::Picture { .. } | FromPlugin::Front => {}
                    other => panic!("{other:?}"),
                }
            }
            pages
        }

        fn tell(&mut self, message: ToPlugin) -> usize {
            deliver(&mut self.plugin, message, &[]);
            self.take()
        }

        /// As the person sets it: only what the page offers.
        fn set(&mut self, id: &str, value: Value) {
            assert!(self.page.takes(id, &value), "{id} {value:?}");
            let id = id.into();
            let set = ToPlugin::Set {
                session: 7,
                id,
                value,
            };
            assert!(self.tell(set) > 0);
        }

        fn choose(&mut self, id: &str, option: &str) {
            self.set(id, Value::Chosen(option.into()));
        }

        fn press(&mut self, id: &str) {
            self.set(id, Value::Pressed);
        }

        fn open(&mut self) {
            self.tell(ToPlugin::Open {
                api: 2,
                record: None,
                app: None,
                account: None,
                answer: None,
            });
        }

        fn click(&mut self, id: &str) {
            let id = id.into();
            let event = Event::Clicked { id };
            self.tell(ToPlugin::Event { event });
        }

        /// A page that comes unasked and is so.
        fn wait(&mut self, so: impl Fn(&Page) -> bool) {
            let by = Instant::now() + Duration::from_secs(20);
            while !so(&self.page) {
                assert!(Instant::now() < by, "{:?}", self.page);
                std::thread::sleep(Duration::from_millis(2));
                self.take();
            }
        }

        fn kept(&self) -> Kept {
            Store::new(self.folder.0.clone()).read().unwrap()
        }

        fn off(&self, id: &str) -> bool {
            self.page.row(id).unwrap().off
        }

        fn trouble(&self) -> [&str; 2] {
            let trouble = self.page.trouble.as_ref();
            trouble.map_or(["", ""], |t| [&*t.row, &*t.text])
        }

        fn glow(&self) -> Option<(GlowLook, u8, u16)> {
            let preview = self.page.groups[0].preview.as_ref().unwrap();
            let Look::Gauge { gauge, .. } = &preview.look else {
                panic!("{preview:?}");
            };
            gauge.glow.map(|g| (g.look, g.step, g.of))
        }

        fn seen(&self, id: &str) -> bool {
            self.tree.as_ref().is_some_and(|t| t.find(id).is_some())
        }

        fn asked(&self) -> usize {
            lock(&self.world.asked).len()
        }
    }

    fn first(service: Service) -> Account {
        Account::first(service)
    }

    #[test]
    fn looking_at_them_asks_no_service() {
        let mut desk = Desk::new("", &[(first(Service::Claude), said("a@example.com"))]);
        assert_eq!(desk.asked(), 0);
        let row = desk.page.row("claude").unwrap();
        assert_eq!(
            (&*row.title, &row.kind),
            ("Claude", &Kind::Switch { on: true })
        );
        assert_eq!(
            row.detail, "账号由 Claude Code 登录",
            "nobody was asked yet"
        );
        assert!(desk.page.row("codex").is_none());
        let note = &desk.page.groups[1].note;
        assert!(note.contains("Codex、Grok CLI、Antigravity CLI"), "{note}");
        // The panel asks, and what it hears is on the page at once.
        desk.open();
        desk.wait(|p| p.row("claude").unwrap().detail == "a@example.com");
        assert_eq!(desk.asked(), 1);
        // The same page is not sent again, and none to nobody.
        assert_eq!(desk.tell(ToPlugin::Close), 0);
        desk.tell(ToPlugin::SettingsClose { session: 7 });
        let claude = first(Service::Claude);
        lock(&desk.world.says).insert(claude, said("b@example.com"));
        desk.plugin.0.as_ref().unwrap().look(true);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!((desk.take(), desk.asked()), (0, 2));
    }

    #[test]
    fn the_reminder_is_shown_as_it_is_set() {
        // As 0.6.0 kept it, turned off.
        let kept = r#"{"remind":{"days":0,"look":"fuse"}}"#;
        let mut desk = Desk::new(kept, &[]);
        let on = |desk: &Desk| match desk.page.row("remind").unwrap().kind {
            Kind::Switch { on } => on,
            _ => panic!(),
        };
        let days = |desk: &Desk| match &desk.page.row("days").unwrap().kind {
            Kind::Segments { options, chosen } => (options.len(), chosen.clone()),
            _ => panic!(),
        };
        assert_eq!((on(&desk), desk.glow()), (false, None));
        assert!(desk.off("days") && desk.off("look"));
        assert_eq!(days(&desk), (5, "3".into()));
        desk.set("remind", Value::On(true));
        assert!(on(&desk) && !desk.off("days") && !desk.off("look"));
        assert_eq!(desk.glow(), Some((GlowLook::Fuse, 2, 72)));
        desk.choose("days", "7");
        assert_eq!(desk.glow(), Some((GlowLook::Fuse, 2, 168)));
        let Kind::Styles { options, .. } = &desk.page.row("look").unwrap().kind else {
            panic!();
        };
        let fuse = &options
            .iter()
            .find(|o| o.id == "fuse")
            .unwrap()
            .preview
            .look;
        let shown = &desk.page.groups[0].preview.as_ref().unwrap().look;
        assert_eq!(fuse, shown, "a look is what will be there");
        desk.choose("look", "dust");
        desk.choose("days", "1");
        assert_eq!(desk.glow(), Some((GlowLook::Dust, 3, 24)));
        desk.choose("days", "5");
        // Off and on again, it is as it was; also with the next process, and for a version from before there was a switch.
        desk.set("remind", Value::On(false));
        assert_eq!((desk.kept().remind.days, days(&desk).1), (0, "5".into()));
        let kept = std::fs::read_to_string(desk.folder.0.join("kept.json")).unwrap();
        let mut again = Desk::new(&kept, &[]);
        again.set("remind", Value::On(true));
        let remind = again.kept().remind;
        assert_eq!((remind.days, remind.look), (5, GlowLook::Dust));
    }

    #[test]
    fn an_account_is_turned_off_and_on() {
        let claude = first(Service::Claude);
        let mut desk = Desk::new("", &[(claude, said("")), (first(Service::Grok), said(""))]);
        desk.set("claude", Value::On(false));
        assert_eq!((desk.rings, desk.kept().off), (1, [claude].into()));
        desk.set("claude", Value::On(true));
        assert_eq!((desk.rings, desk.asked()), (2, 0));
        // What cannot be kept is not so, and is said where it was pressed.
        std::fs::create_dir(desk.folder.0.join("kept.json.new")).unwrap();
        desk.set("claude", Value::On(false));
        assert_eq!(
            desk.trouble(),
            ["claude", "设置保存不了，显示的账号没有改变"]
        );
        let kind = &desk.page.row("claude").unwrap().kind;
        assert_eq!((kind, desk.rings), (&Kind::Switch { on: true }, 2));
        desk.set("remind", Value::On(false));
        assert_eq!(desk.trouble(), ["remind", "设置保存不了，提醒没有改变"]);
    }

    #[test]
    fn the_panel_has_none_of_them() {
        let mut desk = Desk::new("", &[(first(Service::Claude), said(""))]);
        desk.open();
        assert!(desk.seen("again") && desk.seen("edit"));
        desk.click("edit");
        for id in ["claude", "row.claude", "add", "remind"] {
            assert!(!desk.seen(id), "{id}");
        }
        let words = format!("{:?}", desk.tree);
        assert!(words.contains("管理中心 › 我的扩展 › AI 额度"), "{words}");
        desk.click("done");
        assert!(desk.seen("dials"));
    }

    #[test]
    fn an_account_is_added_by_a_press() {
        let says = [
            (first(Service::ChatGpt), said("a@example.com")),
            (first(Service::Antigravity), said("one@example.com")),
            (SECOND, said("two@example.com")),
        ];
        let mut desk = Desk::new("", &says);
        let store = Store::new(desk.folder.0.clone());
        let begin = |desk: &mut Desk| {
            desk.press("new.agy");
            std::fs::create_dir_all(store.of(SECOND)).unwrap();
            let kind = &desk.page.row("new.agy").unwrap().kind;
            assert!(matches!(kind, Kind::Button { busy: true, .. }));
            assert!(desk.off("new.codex") && desk.off("new.gemini") && desk.off("key"));
        };
        let over = |p: &Page| p.row("stop").is_none();
        begin(&mut desk);
        desk.press("stop");
        desk.wait(over);
        assert!(desk.page.pages[0].groups[0]
            .note
            .starts_with("已取消登录。"));
        begin(&mut desk);
        *lock(&desk.world.signs) = Some(Err(Failure::Unknown));
        desk.wait(over);
        assert_eq!(desk.trouble(), ["new.agy", "Antigravity 没有登录成功"]);
        begin(&mut desk);
        assert_eq!(desk.trouble(), ["", ""]);
        *lock(&desk.world.signs) = Some(Ok(()));
        desk.wait(over);
        let note = &desk.page.pages[0].groups[0].note;
        assert!(note.starts_with("已添加 two@example.com。"), "{note}");
        assert_eq!(desk.page.row("agy-2").unwrap().detail, "two@example.com");
        // The person is in the browser.
        assert_eq!(desk.notes.last().unwrap(), "已添加 two@example.com");

        // It is taken away once FinalTools had it confirmed, and with the last one its page is.
        let row = desk.page.row("remove.agy-2").unwrap();
        assert_eq!(row.title, "移除 two@example.com…");
        let Kind::Button {
            confirm, danger, ..
        } = &row.kind
        else {
            panic!();
        };
        assert!(confirm.is_some() && *danger);
        desk.press("remove.agy-2");
        assert!(desk.page.row("agy-2").is_none() && desk.page.row("remove").is_none());
        assert!(!store.of(SECOND).exists() && desk.kept().added.is_empty());
        // The panel opens with what it is for.
        desk.open();
        assert!(desk.seen("dials"));
    }

    #[test]
    fn a_key_is_typed_there() {
        let mut desk = Desk::new("", &[(KEYED, Err(Failure::SignedOut))]);
        desk.press("keys");
        assert_eq!(*lock(&desk.world.browsed), ["https://opencode.ai/auth"]);
        desk.set("key", Value::Text("两 个".into()));
        assert_eq!(desk.trouble()[0], "key");
        assert!(lock(&desk.world.keys).is_empty());
        desk.set("key", Value::Text(" sk-1 ".into()));
        let words = "OpenCode 的密钥不能用，或没有 Go 订阅";
        desk.wait(|p| p.trouble.as_ref().is_some_and(|t| t.text == words));
        assert!(!desk.off("key") && desk.kept().added.is_empty());
        lock(&desk.world.says).insert(KEYED, said(""));
        desk.set("key", Value::Text("sk-2".into()));
        desk.wait(|p| p.row("opencode-2").is_some());
        assert!(desk.page.pages[0].groups[1]
            .note
            .starts_with("已添加 OpenCode。"));
        let kind = &desk.page.row("key").unwrap().kind;
        assert!(
            matches!(kind, Kind::Secret { filled: false, .. }),
            "for another"
        );
        assert_eq!(lock(&desk.world.keys)[1], (KEYED, "sk-2".into()));
        let page = format!("{:?}", desk.page);
        assert!(!page.contains("sk-2"));
    }

    #[test]
    fn google_is_signed_in_to_in_the_panel_the_row_opens() {
        let gemini = Account {
            service: Service::Gemini,
            number: 2,
        };
        let mut desk = Desk::new("", &[(gemini, said("g@example.com"))]);
        let kind = &desk.page.row("new.gemini").unwrap().kind;
        let Kind::Panel { input } = kind.clone() else {
            panic!("{kind:?}");
        };
        desk.open();
        desk.tell(ToPlugin::Input {
            text: "添加".into(),
        });
        assert!(!desk.seen("stop"));
        desk.tell(ToPlugin::Input {
            text: input.clone(),
        });
        assert!(desk.seen("stop") && desk.page.row("stop").is_some());
        // Pressed again it is the same one.
        desk.tell(ToPlugin::Input { text: input });
        *lock(&desk.world.signs) = Some(Ok(()));
        desk.wait(|p| p.row("gemini-2").is_some());
        assert_eq!(desk.kept().added, [gemini].into());
    }

    /// As many as can be added and as many as a file can hold, all with an address longer than any row.
    #[test]
    fn any_number_of_accounts_and_any_address_fit() {
        let long = format!("{}\n@example.com", "很长".repeat(300));
        for added in [4_u8, MOST as u8, u8::MAX - 1] {
            let mut says: Vec<_> = ALL
                .map(first)
                .into_iter()
                .filter(|a| !a.service.asked_here())
                .map(|a| (a, said(&long)))
                .collect();
            let services = [
                Service::ChatGpt,
                Service::Gemini,
                Service::Antigravity,
                Service::OpenCode,
            ];
            let of = |k: u8| Account {
                service: services[usize::from(k % 4)],
                number: 2 + k,
            };
            says.extend((0..added).map(|k| {
                (
                    of(k),
                    if k % 5 == 0 {
                        Err(Failure::SignedOut)
                    } else {
                        said(&long)
                    },
                )
            }));
            let kept = Kept {
                added: (0..added).map(of).collect(),
                ..Kept::default()
            };
            let kept = serde_json::to_string(&kept).unwrap();
            let mut desk = Desk::new(&kept, &says);
            desk.open();
            // Every page on the way is checked.
            let last = says.iter().rev().find(|s| s.1.is_ok()).unwrap().0;
            let busy = |desk: &Desk| {
                let kept = desk.kept();
                added <= MOST as u8 && !kept.said.contains_key(&last)
            };
            let by = Instant::now() + Duration::from_secs(20);
            while busy(&desk) || desk.asked() < usize::from(added.min(20)) {
                assert!(Instant::now() < by);
                std::thread::sleep(Duration::from_millis(5));
                desk.take();
            }
            std::thread::sleep(Duration::from_millis(100));
            desk.take();
            let rows: usize = desk.page.all_groups().map(|g| g.rows.len()).sum();
            assert!(rows < 220, "{rows}");
            let mut titles = desk.page.all_groups().flat_map(|g| &g.rows);
            assert!(titles.all(|r| !r.title.ends_with("……")));
            let shown = desk.page.pages.iter().any(|p| p.id == "shown");
            assert_eq!(shown, usize::from(added) + 4 > MANY);
            assert_eq!(desk.off("add"), usize::from(added) >= MOST);
            assert!(desk.page.row(&format!("remove.{}", of(1))).is_some());
        }
    }

    #[test]
    fn what_cannot_be_read_is_begun_anew_only_when_that_is_pressed() {
        let mut desk = Desk::new("{", &[(first(Service::Claude), said(""))]);
        assert_eq!(desk.page.all_groups().flat_map(|g| &g.rows).count(), 2);
        // One of a page from before.
        let id = "remind".into();
        let value = Value::On(false);
        desk.tell(ToPlugin::Set {
            session: 7,
            id,
            value,
        });
        let file = desk.folder.0.join("kept.json");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{");
        desk.press("restart");
        assert!(desk.page.row("claude").is_some());
        assert_eq!(desk.kept(), Kept::default());
    }
}
