//! The plug-in's page in FinalTools: what happens when the panel opens, where each of them answers, and whether talks are kept.
//! Whom to ask and which model stays in the panel: that is decided from one question to the next.

use ft_plugin_guest::core::settings::{
    Confirm, Group, Kind, Page, Trouble, Value, MAX_LABEL, MAX_NOTE, MAX_OPTIONS,
};

use lang::{tr, trf};

use super::view::{cut, some_of};
use super::*;

const APP: &str = "app";
const HERE: &str = "here";
const PROGRAM: &str = "program";
const LAST: &str = "last";

impl Panel {
    pub fn page(&self) -> Page {
        let each = Who::ALL.iter().fold(
            Group::titled(tr!("在哪里回答", "Where answers appear")),
            |group, who| {
                let value = match self.way(*who) {
                    Way::Program => {
                        trf!("在面板里，用 {}", "In the panel, with {}", cli::name(*who))
                    }
                    Way::Here if self.kept.of(*who).key.is_empty() => {
                        tr!("还没有 API 密钥", "No API key yet").into()
                    }
                    Way::Here => {
                        tr!("在面板里，用 API 密钥", "In the panel, with an API key").into()
                    }
                    Way::App => self.place(*who),
                };
                group.link(who.id(), who.name(), who.id(), &value)
            },
        );
        let mut page = Page::new()
            .group(self.first_group())
            .group(each)
            .group(self.talks_group());
        for who in Who::ALL {
            page = page.page(who.id(), who.name(), self.one(who));
        }
        page.trouble = (!self.keeps).then(|| Trouble {
            row: "first".into(),
            text: UNKEPT.into(),
        });
        page
    }

    /// Whom the panel opens with, and what is known of the plans that decide it.
    fn first_group(&self) -> Group {
        let label = |text: &str| cut(text, MAX_LABEL - 1);
        let suits = trf!("自动（{}）", "Automatic ({})", self.suits().name());
        let mut options = vec![
            (AUTO, suits),
            (LAST, tr!("上次用的那一家", "Last used").into()),
        ];
        options.extend(Who::ALL.map(|who| (who.id(), who.name().to_string())));
        let chosen = match self.kept.first {
            _ if self.kept.last => LAST,
            Some(who) => who.id(),
            None => AUTO,
        };
        let mut group = Group::titled(tr!("打开时", "When the panel opens")).choice(
            "first",
            tr!("先问", "Ask first"),
            &options,
            chosen,
        );
        let who = self.first();
        let offers = self.offers(who);
        if !self.kept.last && offers.len() > 1 {
            let suits = self.label(who, &self.model_that_suits(who));
            let mut options = vec![(
                AUTO.to_string(),
                label(&trf!("自动（{suits}）", "Automatic ({suits})")),
            )];
            let set = self.first_model(who);
            let chosen = set.unwrap_or_else(|| AUTO.into());
            let models = some_of(offers, &chosen, MAX_OPTIONS - 1);
            options.extend(models.into_iter().map(|m| {
                let name = label(&self.label(who, &m.id));
                (m.id, name)
            }));
            let title = trf!("{} 的模型", "{} model", who.name());
            group = group.choice("first_model", &title, &options, chosen);
        }
        group
            .toggle(
                "at_once",
                tr!(
                    "带着问题打开时马上提问",
                    "Send a question as soon as the panel opens with it"
                ),
                self.kept.at_once,
            )
            .detail(tr!("不等再按一次 Enter", "No need to press Enter again"))
            .note(&cut(&self.plans(), MAX_NOTE - 1))
    }

    fn talks_group(&self) -> Group {
        let (title, count) = (
            tr!("记住最近的对话", "Remember recent chats"),
            self.kept.talks.len(),
        );
        if count == 0 {
            return Group::new()
                .toggle("history", title, !self.kept.forgets)
                .detail(tr!(
                    "加密存在这台电脑，列在面板左边",
                    "Encrypted on this PC and listed on the left side of the panel"
                ));
        }
        // To switch it off takes them away, which a slip of the hand is not to do.
        let confirm = Confirm {
            text: trf!(
                zh: ("已记住的 {count} 段对话会从这台电脑删除，不能恢复。"),
                en: ("{} will be deleted from this PC. You can’t undo this.", lang::count(count, "saved chat", "saved chats"))
            ),
            action: tr!("关闭并删除", "Turn Off and Delete").into(),
        };
        let kind = Kind::Button {
            label: tr!("关闭…", "Turn Off…").into(),
            danger: true,
            busy: false,
            confirm: Some(confirm),
        };
        let detail = trf!(
            zh: ("加密存在这台电脑，现在有 {count} 段"),
            en: ("{}, encrypted on this PC", lang::count(count, "chat", "chats"))
        );
        Group::new().row("forget", title, kind).detail(&detail)
    }

    /// The page of `who`.
    fn one(&self, who: Who) -> Vec<Group> {
        let own = self.kept.of(who);
        let row = |what: &str| format!("{what}.{}", who.id());
        let mut ways = Vec::new();
        if self.programs[who as usize] {
            let name = trf!(
                "在面板里，用 {} 登录的账号",
                "In the panel, with the account signed in to {}",
                cli::name(who)
            );
            ways.push((PROGRAM, name));
        }
        ways.push((
            HERE,
            tr!("在面板里，用 API 密钥", "In the panel, with an API key").into(),
        ));
        ways.push((APP, trf!("到 {}里问", "In the {}", self.place(who))));
        let chosen = match self.way(who) {
            Way::App => APP,
            Way::Program => PROGRAM,
            Way::Here => HERE,
        };
        let mut first = Group::new().list(&row("way"), tr!("回答在", "Answer"), &ways, chosen);
        if self.programs[who as usize] {
            first = first
                .toggle(
                    &row("deep"),
                    tr!("多想一会儿再回答", "Think longer before answering"),
                    own.deep,
                )
                .detail(tr!("更慢，更费额度", "Slower, and uses more of your plan"))
                .enabled(chosen == PROGRAM);
        } else if let Some(command) = cli::command(who) {
            let name = cli::name(who);
            let other =
                trf!(
                    "装好 {name}（命令 {command}）并登录，就能用你的订阅在面板里回答。",
                    "Install {name} (the {command} command) and sign in to get answers in the panel with your subscription."
                );
            first = first.note(&other);
        }
        let model = who.model(&own.model);
        let note = trf!(
            "{}：{}。{}",
            "{}: {}. {}",
            model.label(),
            model.price,
            who.data_use()
        );
        let key = Group::titled(tr!("API 密钥", "API key"))
            .secret(
                &row("key"),
                who.key_name(),
                !own.key.is_empty(),
                tr!("贴上后按 Enter", "Paste it, then press Enter"),
            )
            .detail(tr!("加密存在这台电脑", "Encrypted on this PC"))
            .row(
                &row("get"),
                tr!("还没有密钥？", "Don’t have a key?"),
                Kind::Button {
                    label: tr!("打开网页", "Open Website").into(),
                    danger: false,
                    busy: false,
                    confirm: None,
                },
            )
            .note(&cut(&note, MAX_NOTE - 1));
        vec![first, key]
    }

    /// The person set a row. Why it did not come about, if it did not.
    pub fn set(&mut self, id: &str, value: &Value) -> Result<(), String> {
        let (what, whose) = id.split_once('.').unwrap_or((id, ""));
        let who = Who::of(whose);
        if let ("get", Some(who)) = (what, who) {
            let opened = self.desktop.browse(who.keys());
            return opened.then_some(()).ok_or_else(|| {
                tr!(
                    "没能打开网页，请再试一次",
                    "Couldn’t open the website. Try again."
                )
                .into()
            });
        }
        if !self.keeps {
            return Err(UNKEPT.into());
        }
        match (what, who, value) {
            ("first", _, Value::Chosen(first)) => self.set_first(first),
            ("first_model", _, Value::Chosen(model)) => self.set_first_model(model.clone()),
            ("at_once", _, Value::On(on)) => self.kept.at_once = *on,
            ("history", _, Value::On(on)) => self.keep_talks(*on),
            ("forget", ..) => self.keep_talks(false),
            ("way", Some(who), Value::Chosen(way)) => {
                if !self.go(who, way_of(way)) {
                    return Err(tr!(
                        "正在把问题发到 Gemini，等它发完再改",
                        "Your question is being sent to Gemini. Change this when that’s done."
                    )
                    .into());
                }
            }
            ("deep", Some(who), Value::On(on)) => self.kept.of_mut(who).deep = *on,
            ("key", Some(who), Value::Text(key)) => {
                let key = key.trim();
                if !key.is_empty() {
                    api::key_fault(who, key).map_or(Ok(()), |fault| Err(fault.to_string()))?;
                }
                self.set_key(who, key.into());
                let talk = &mut self.talks[who as usize];
                talk.draft = key.is_empty().then(String::new);
                talk.go_on();
            }
            _ => {}
        }
        self.tend(STAY);
        self.save();
        self.show();
        Ok(())
    }

    /// The person looks at the page from now on, or no more.
    pub fn looked_at(&mut self, is: bool) {
        self.page_open = is;
        self.page_said = None;
    }

    /// Tells the page anew where something else changed it.
    pub(super) fn tell_page(&mut self) {
        if !self.page_open {
            return;
        }
        let page = self.page();
        if self.page_said.as_ref() != Some(&page) {
            self.remote.settings(page.clone());
            self.page_said = Some(page);
        }
    }
}
