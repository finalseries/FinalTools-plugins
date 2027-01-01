//! What the panel shows. The talks are at the side, and one of them beside it. There, whom to ask and which model stay at
//! the top; under them is one thing at a time: what Enter will do, what is on its way, what went wrong, the answers, the key
//! that is wanted, or the settings. What can be done is in the bar of actions, whose first is always what Enter does.
//!
//! The last component says what of all this is what of a talk ([`Chat`]): FinalTools draws it as one, in the colours of whom
//! is asked.

use ft_plugin_guest::core::ui::{
    Action, Chat, ChatGroup, ChatTurn, Kind, ListRow, Node, RowButton, TextStyle, Tree, MAX_NODES,
    MAX_SELECT, MAX_TEXT,
};
use ft_plugin_guest::core::wire::MAX_JSON;

use super::kept::Way;
use super::{looks, Asking, By, Panel, Past, Talk, AUTO};
use crate::answer;
use crate::api::Turn;
use crate::app::{Step, Why};
use crate::cli::{self, Offer};
use crate::route::Route;
use crate::who::Who;

/// Characters of a question as the name of its talk, more than there is room for.
const MAX_NAME: usize = 40;

#[derive(Clone, PartialEq)]
pub(super) struct Sidebar {
    rows: Vec<ListRow>,
    groups: Vec<ChatGroup>,
    waiting: Vec<String>,
}

impl Panel {
    fn sidebar(&self) -> Sidebar {
        let (rows, groups) = self.rows(self.begun());
        let waiting = self.waiting(&rows);
        Sidebar {
            rows,
            groups,
            waiting,
        }
    }

    fn begun(&self) -> bool {
        let talk = self.talk();
        !self.setting
            && self.sending.is_none()
            && self.failed.is_none()
            && self.here()
            && (!talk.turns.is_empty() || talk.asking.is_some() || talk.failed.is_some())
    }

    pub(super) fn draw(&mut self) {
        self.show();
        self.tell_page();
    }

    /// The panel alone.
    pub(super) fn show(&mut self) {
        if self.seen {
            self.send_tree(self.sidebar());
        }
    }

    pub(super) fn refresh_sidebar(&mut self) {
        let sidebar = self.sidebar();
        if self.seen && self.shown.as_ref() != Some(&sidebar) {
            self.send_tree(sidebar);
        }
    }

    fn send_tree(&mut self, sidebar: Sidebar) {
        // Ordinary edits need no copy when no words or save results are expected.
        let pending = !self.saving.is_empty()
            || !self.parked.is_empty()
            || self.talks.iter().any(|talk| talk.asking.is_some());
        let shown = pending.then(|| sidebar.clone());
        self.remote.ui(self.tree_with(sidebar));
        self.shown = shown;
    }

    #[cfg(test)]
    pub(super) fn tree(&self) -> Tree {
        self.tree_with(self.sidebar())
    }

    fn tree_with(&self, sidebar: Sidebar) -> Tree {
        let busy = self.sending.is_some();
        let options = Who::ALL.map(|who| option(who.id(), who.name()));
        let mut children = vec![node(
            "who",
            Kind::Choice {
                label: String::new(),
                options: options.into(),
                chosen: self.who().id().into(),
                enabled: !busy,
                // The first question is typed, and then whom it is for is thought of.
                arrows: true,
            },
        )];
        let models = some_of(self.offers(self.who()), &self.model(self.who()), MAX_SELECT);
        let free = !busy && self.talk().asking.is_none();
        if models.len() > 1 {
            let named = |id: &str| option(id, &self.label(self.who(), id));
            children.push(node(
                "model",
                Kind::Select {
                    label: String::new(),
                    options: models.iter().map(|m| named(&m.id)).collect(),
                    chosen: self.model(self.who()),
                    placeholder: String::new(),
                    enabled: free,
                },
            ));
        }
        let no_key = self.way(self.who()) == Way::Here
            && self.kept.of(self.who()).key.is_empty()
            && self.talk().asking.is_none();
        let app = busy || self.failed.is_some() || !self.here();
        let mut actions = if self.setting {
            self.settings_part(&mut children)
        } else if app {
            self.app_part(&mut children)
        } else if no_key {
            self.no_key_part(&mut children)
        } else {
            self.talk_part(&mut children)
        };
        let at = children.len();
        let talk = self.talk();
        let begun = self.begun();
        let answers = begun && !talk.turns.is_empty();
        let asked = talk.asking.is_some() || talk.failed.is_some();
        if answers {
            actions.push(action("copy", "复制最新的回答", "ctrl+shift+c", true));
        }
        if begun {
            // Where none is kept this one is gone.
            let (label, danger) = if self.kept.forgets {
                ("清空，开始新对话", true)
            } else {
                ("开始新对话", false)
            };
            let mut new = action("new", label, "ctrl+n", true);
            new.danger = danger;
            actions.push(new);
            if talk.id.is_some() {
                let mut forget = action("forget", "删除这段对话", "ctrl+shift+d", true);
                forget.danger = true;
                actions.push(forget);
            }
        }
        self.others_part(&mut children);
        // What is always there comes after what is there for now, in the same order.
        if !self.setting && !app {
            let some = !self.text.trim().is_empty() || asked || answers;
            let out = format!("拿到 {} 里问", self.place(self.who()));
            actions.push(action("out", &out, "ctrl+e", some));
        }
        if models.len() > 1 {
            actions.push(action("next", "换下一个模型", "ctrl+j", free));
        }
        for (i, who) in Who::ALL.into_iter().enumerate() {
            let (id, keys) = (format!("who.{}", who.id()), format!("ctrl+{}", i + 1));
            let label = format!("问 {}", who.name());
            actions.push(action(&id, &label, &keys, !busy && who != self.who()));
        }
        if !self.setting {
            actions.push(action("settings", "设置", "ctrl+s", !busy));
        }
        children.push(node("do", Kind::Actions { actions }));
        let Sidebar {
            rows,
            groups,
            waiting,
        } = sidebar;
        let mut chat = Chat {
            who: "who".into(),
            faces: Who::ALL.map(looks::face).into(),
            model: String::new(),
            groups,
            waiting,
            begins: !begun && !self.setting,
            busy: busy || begun && talk.asking.is_some(),
            taken: self.taken,
            ..Chat::default()
        };
        if models.len() > 1 {
            chat.model = "model".into();
        }
        if !self.setting {
            let id = talk.id.map(|id| id.to_string()).unwrap_or_default();
            let there = |id: &str| rows.iter().any(|r| r.id == id);
            if there(&id) {
                chat.open = id;
            } else if there("new") && !begun {
                chat.open = "new".into();
            }
        }
        if begun {
            let beside = serde_json::to_vec(&(&rows, &chat)).unwrap().len();
            chat.turns = self.turns_part(&mut children, at, beside);
        }
        children.push(node("talk", Kind::Chat(Box::new(chat))));
        // Another id for what is to be seen from its top.
        let part = if self.setting { "set" } else { "talk" };
        let id = format!("{part}.{}.{}", self.who().id(), talk.view);
        let main = node(&id, Kind::Column { children });
        if rows.is_empty() {
            return Tree { root: main };
        }
        // The host has the list of such a row stand at the side of a large panel.
        let children = vec![node("talks", Kind::List { rows }), main];
        Tree {
            root: node("root", Kind::Row { children }),
        }
    }

    /// Those of the rows whose talks are being answered.
    fn waiting(&self, rows: &[ListRow]) -> Vec<String> {
        let parked = self.parked.iter().map(|(_, talk)| talk);
        let live = parked.chain(&self.talks).filter(|t| t.asking.is_some());
        let ids = live.filter_map(|t| t.id).map(|id| id.to_string());
        ids.filter(|id| rows.iter().any(|r| r.id == *id)).collect()
    }

    /// All talks, after what begins a new one; and the days they are of. Those come first that are being answered and had to
    /// make room for others where they are kept.
    fn rows(&self, begun: bool) -> (Vec<ListRow>, Vec<ChatGroup>) {
        let now = self.desktop.now();
        let row = |id: String, title: &str, subtitle: String, right: &str| ListRow {
            id,
            icon: None,
            title: cut(title.trim().lines().next().unwrap_or(""), MAX_NAME),
            subtitle,
            right: right.into(),
            buttons: Vec::new(),
        };
        let keys = if begun { "Ctrl+N" } else { "" };
        let mut rows = vec![row("new".into(), "新对话", String::new(), keys)];
        let ([yesterday, today], mut groups) = (self.desktop.days(), Vec::<ChatGroup>::new());
        let mut add = |mut row: ListRow, who: Who, at: u64| {
            row.icon = Some(looks::picture(who));
            let label = match at {
                _ if at >= today => "今天",
                _ if at >= yesterday => "昨天",
                _ => "更早",
            };
            // They come the latest first, unless the clock was set back.
            if groups.iter().all(|g| g.label != label) {
                groups.push(ChatGroup {
                    from: row.id.clone(),
                    label: label.into(),
                });
            }
            rows.push(row);
        };
        let live = self.parked.iter().map(|(who, talk)| (*who, talk));
        let live: Vec<_> = live.chain(Who::ALL.into_iter().zip(&self.talks)).collect();
        for (who, talk) in &live {
            let (Some(id), Some(asking)) = (talk.id, &talk.asking) else {
                continue;
            };
            if !self.kept.talks.iter().any(|t| t.id == id) {
                let first = talk.turns.first().map_or(&asking.question, |t| &t.question);
                let row = row(id.to_string(), first, who.name().into(), "正在回答");
                add(row, *who, now.max(today));
            }
        }
        let open = self.talk().id.filter(|_| self.sees(self.who()));
        let shown = |past: &&Past| self.way(past.who) != Way::App;
        for past in self.kept.talks.iter().filter(shown) {
            let busy = |(_, talk): &(Who, &Talk)| talk.id == Some(past.id) && talk.asking.is_some();
            let right = if live.iter().any(busy) {
                "正在回答"
            } else if open == Some(past.id) {
                "当前"
            } else if past.open.is_some() {
                "没有回答"
            } else {
                ""
            };
            let age = ago(now.saturating_sub(past.at));
            let about = format!("{} · {age}", past.who.name());
            let row = row(past.id.to_string(), past.first(), about, right);
            add(row, past.who, past.at);
        }
        // Where nobody answers here there is nothing to choose from.
        if rows.len() == 1 && !self.here() {
            rows.clear();
        }
        (rows, groups)
    }

    /// Where `who` is asked when it is not here.
    pub(super) fn place(&self, who: Who) -> String {
        let kind = if self.apps[who as usize] {
            "桌面版"
        } else {
            "网页"
        };
        format!("{} {kind}", who.name())
    }

    fn app_part(&self, children: &mut Vec<Node>) -> Vec<Action> {
        if let Some((_, step)) = self.sending {
            let at = match step {
                Step::Opening => "正在打开 Gemini…",
                Step::Starting => "正在开新对话…",
                Step::Choosing => "正在换模型…",
                Step::Writing => "正在写进问题…",
                Step::Sent => "已按下发送…",
            };
            children.push(text("state", at, TextStyle::Body));
            children.push(node("busy", Kind::Progress { value: None }));
            if step != Step::Sent {
                children.push(text("how", "停止按 Ctrl+D。", TextStyle::Hint));
            }
            // Enter pressed once too often is not to stop it.
            return vec![
                action("ask", "正在发送…", "", false),
                action("stop", "停止", "ctrl+d", step != Step::Sent),
            ];
        }
        let some = !self.text.trim().is_empty();
        let who = self.who().name();
        let place = self.place(self.who());
        message(children, "trouble", &self.talk().trouble);
        if let Some(why) = self.failed {
            children.push(text("failed", reason(why), TextStyle::Body));
            children.push(text("how", "改用网页按 Ctrl+B。", TextStyle::Hint));
            let again = if why == Why::Unsure {
                "再发一次"
            } else {
                "再试一次"
            };
            let here = self.here();
            let mut actions = vec![
                action("ask", again, "", some || here),
                action("web", "复制问题并打开网页", "ctrl+b", some),
            ];
            if here {
                actions.push(action("back", "回到面板里的对话", "ctrl+d", true));
            }
            return actions;
        }
        let (label, does) = match self.route() {
            Route::Drive => (
                format!("发送到 {who}"),
                format!("按 Enter 在 {place}开新对话并发送，用你在那里登录的账号。"),
            ),
            Route::Link(_) if self.apps[self.who() as usize] => (
                format!("在 {who} 打开"),
                format!("按 Enter 在 {place}开新对话并填好问题，到那里再按一次 Enter 才会发送。"),
            ),
            Route::Link(_) => (
                format!("在 {who} 打开"),
                format!(
                    "按 Enter 打开 {place}并填好问题；没有自动发送的话，在那里再按一次 Enter。"
                ),
            ),
            Route::Paste(_) => {
                let why = if self.who() == Who::Gemini {
                    "没找到 Gemini 桌面版，网页又不能预先填好问题。"
                } else {
                    "问题太长，不能预先填好。"
                };
                (
                    format!("复制并打开 {who}"),
                    format!("{why}按 Enter 会复制问题并打开 {place}，在那里按 Ctrl+V 再按 Enter。"),
                )
            }
        };
        children.push(text("does", &does, TextStyle::Hint));
        // Where the answer could come here, for who has not chosen this.
        if self.kept.of(self.who()).way.is_none() {
            if let Some(command) = cli::command(self.who()) {
                let name = cli::name(self.who());
                let other = format!("装好 {name}（命令 {command}）并登录，就能直接在这里看回答。");
                children.push(text("other", &other, TextStyle::Hint));
            }
        }
        vec![action("ask", &label, "", some)]
    }

    /// What must be there before anything is answered here. The key can be taken away in the middle of a talk, whose
    /// answers stay.
    fn no_key_part(&self, children: &mut Vec<Node>) -> Vec<Action> {
        let who = self.who();
        self.key_part(children);
        message(children, "trouble", &self.talk().trouble);
        // Why the last question has no answer, shown only where the answer would be.
        message(children, "lost", &self.talk().lost);
        let model = who.model(&self.kept.of(who).model);
        let price = format!("{}：{}。", model.label(), model.price);
        children.push(text("price", &price, TextStyle::Hint));
        children.push(text("data", who.data_use(), TextStyle::Hint));
        let typed = self
            .talk()
            .draft
            .as_ref()
            .is_some_and(|d| !d.trim().is_empty());
        vec![action("save_key", "保存密钥", "", typed)]
    }

    fn key_part(&self, children: &mut Vec<Node>) {
        let who = self.who();
        let mut key = Vec::new();
        if let Some(draft) = &self.talk().draft {
            let none = self.kept.of(who).key.is_empty();
            let name = who.key_name();
            let placeholder = if none {
                let where_to = if self.keeps {
                    "加密存在这台电脑"
                } else {
                    "这次不会保存"
                };
                format!("点这里填 {name}，再按 Enter；{where_to}")
            } else {
                format!("点这里填新的 {name}，再按 Enter；填好之前原来的还在")
            };
            key.push(node(
                "key",
                Kind::TextField {
                    value: draft.chars().filter(|c| !c.is_control()).collect(),
                    placeholder,
                    masked: true,
                },
            ));
            if none {
                key.push(button("get_key", "去建立密钥"));
            } else {
                key.push(button("keep_key", "不换了"));
                key.push(button("forget_key", "删掉原来的"));
            }
        } else {
            // Only what the host said it has.
            let there = if self.stored.of(who).key == self.kept.of(who).key {
                "已保存"
            } else if self.keeps {
                "已填入"
            } else {
                "已填入，但没有保存"
            };
            let there = format!("{}：{there}", who.key_name());
            key.push(text("key_there", &there, TextStyle::Body));
            key.push(button("change_key", "更换"));
        }
        children.push(node("key_row", Kind::Row { children: key }));
    }

    /// Those of the one that is chosen above, and then those of all.
    fn settings_part(&self, children: &mut Vec<Node>) -> Vec<Action> {
        if self.apart {
            let at = "先问哪一家、回答在哪里、API 密钥和对话记录，都在「管理中心 › 我的扩展 › 问 AI」里设置。";
            children.push(text("apart", at, TextStyle::Body));
            return vec![action("back", "返回提问", "", true)];
        }
        let who = self.who();
        let own = self.kept.of(who);
        let way = self.way(who);
        let mut ways = Vec::new();
        if self.programs[who as usize] {
            ways.push(option("program", &format!("这里（{}）", cli::name(who))));
        }
        ways.push(option("here", "这里（API 密钥）"));
        ways.push(option("app", &self.place(who)));
        let chosen = match way {
            Way::App => "app",
            Way::Program => "program",
            Way::Here => "here",
        };
        children.push(node(
            "way",
            Kind::Choice {
                label: "回答在".into(),
                options: ways,
                chosen: chosen.into(),
                enabled: true,
                arrows: false,
            },
        ));
        // A key that is there can be taken away whatever is chosen.
        if way == Way::Here || !own.key.is_empty() {
            let model = who.model(&own.model);
            self.key_part(children);
            message(children, "trouble", &self.talk().trouble);
            let price = format!("{}：{}。", model.label(), model.price);
            children.push(text("price", &price, TextStyle::Hint));
            children.push(text("data", who.data_use(), TextStyle::Hint));
        }
        if way == Way::Program {
            children.push(toggle(
                "deep",
                "多想一会儿再回答（更慢，更费额度）",
                own.deep,
            ));
        }
        children.push(node("line", Kind::Divider));
        self.first_part(children);
        let at_once = "带着问题打开时马上提问，不等再按一次 Enter";
        children.push(toggle("at_once", at_once, self.kept.at_once));
        let history = "记住最近的对话（加密存在这台电脑；关掉就全部删除）";
        children.push(toggle("history", history, !self.kept.forgets));
        vec![action("back", "返回提问", "", true)]
    }

    /// Whom the panel opens with, and what is known of the plans that decide it.
    fn first_part(&self, children: &mut Vec<Node>) {
        let suits = format!("自动（{}）", self.suits().name());
        let mut options = vec![option(AUTO, &suits), option("last", "上次用的那一家")];
        options.extend(Who::ALL.map(|who| option(who.id(), who.name())));
        let chosen = match self.kept.first {
            _ if self.kept.last => "last",
            Some(who) => who.id(),
            None => AUTO,
        };
        let select = |label: &str, options, chosen: &str| Kind::Select {
            label: label.into(),
            options,
            chosen: chosen.into(),
            placeholder: String::new(),
            enabled: true,
        };
        children.push(node("first", select("打开时先问", options, chosen)));
        let who = self.first();
        let offers = self.offers(who);
        if !self.kept.last && offers.len() > 1 {
            let suits = self.label(who, &self.model_that_suits(who));
            let mut options = vec![option(AUTO, &format!("自动（{suits}）"))];
            let set = self.first_model(who);
            let chosen = set.as_deref().unwrap_or(AUTO);
            let models = some_of(offers, chosen, MAX_SELECT - 1);
            options.extend(
                models
                    .iter()
                    .map(|m| option(&m.id, &self.label(who, &m.id))),
            );
            let label = format!("{} 的模型", who.name());
            children.push(node("first_model", select(&label, options, chosen)));
        }
        let plans = self.plans();
        if !plans.is_empty() {
            children.push(text("plans", &plans, TextStyle::Hint));
        }
    }

    /// Which plans the person has, as far as that is known.
    pub(super) fn plans(&self) -> String {
        let mut plans = Vec::new();
        for who in Who::ALL {
            match self.kept.of(who).plan.as_deref() {
                Some("") => plans.push(format!("{} 没有", who.name())),
                Some(plan) if plan.contains(who.name()) => plans.push(plan.into()),
                Some(plan) => plans.push(format!("{} {plan}", who.name())),
                None if who == Who::Gemini && self.apps[who as usize] => {
                    plans.push("Gemini 要开着桌面版才看得到".into());
                }
                None => {}
            }
        }
        match plans.is_empty() {
            true => String::new(),
            false => format!("自动会先问有订阅的。你的订阅：{}。", plans.join("，")),
        }
    }

    fn talk_part(&self, children: &mut Vec<Node>) -> Vec<Action> {
        let who = self.who();
        let talk = self.talk();
        message(children, "trouble", &talk.trouble);
        // Otherwise it is what came of the last question.
        if talk.failed.is_none() && talk.turns.is_empty() {
            message(children, "lost", &talk.lost);
        }
        if talk.asking.is_some() {
            // Enter pressed once too often is not to throw away what is paid for.
            return vec![
                action("ask", "正在回答…", "", false),
                action("stop", "停止", "ctrl+d", true),
            ];
        }
        let again = self.again().is_some();
        let some = again || !self.text.trim().is_empty();
        let new = talk.turns.is_empty() && talk.failed.is_none();
        let verb = match (again, talk.turns.is_empty()) {
            (true, _) => "重新问",
            (_, true) => "问",
            _ => "追问",
        };
        if new {
            let does = match self.way(who) {
                Way::Program => format!(
                    "按 Enter 提问。用 {} 登录的账号回答，需要时会上网搜索。",
                    cli::name(who)
                ),
                _ => "按 Enter 提问。用你的 API 密钥回答，不会上网搜索。".into(),
            };
            children.push(text("does", &does, TextStyle::Hint));
        }
        vec![action("ask", &format!("{verb} {}", who.name()), "", some)]
    }

    /// What goes on with those the person does not see: closing the panel would lose it.
    fn others_part(&self, children: &mut Vec<Node>) {
        let names = |has: &dyn Fn(&Talk) -> bool| -> String {
            let all = Who::ALL.into_iter().zip(&self.talks);
            let names: Vec<_> = all
                .filter(|(who, talk)| !self.sees(*who) && has(talk))
                .map(|(who, _)| who.name())
                .collect();
            names.join("、")
        };
        let mut waiting = names(&|t| t.asking.is_some());
        for (who, _) in &self.parked {
            if !waiting.contains(who.name()) {
                let and = if waiting.is_empty() { "" } else { "、" };
                waiting = format!("{waiting}{and}{}", who.name());
            }
        }
        if !waiting.is_empty() {
            let line = format!("{waiting} 还在回答；关掉面板就收不到了。");
            children.push(text("others", &line, TextStyle::Hint));
        }
        let news = names(&|t| t.news && t.asking.is_none());
        if !news.is_empty() {
            let line = format!("{news} 有结果了，换过去看。");
            children.push(text("news", &line, TextStyle::Hint));
        }
    }

    /// What was asked and answered, the newest first, since a FinalTools that knows no talks shows the panel from its top;
    /// one that does is told what is what, the oldest first. The list beside them and the talk take `beside` bytes.
    fn turns_part(&self, children: &mut Vec<Node>, at: usize, beside: usize) -> Vec<ChatTurn> {
        let (who, talk) = (self.who(), self.talk());
        // Reserve the root, the list, the column, the talk and the hint for omitted answers. Rows have children, and lists
        // have none that count.
        let mut nodes = 5 + children.len();
        for child in children.iter() {
            if let Kind::Row { children } = &child.kind {
                nodes += children.len();
            }
        }
        // The Ui envelope, root, list, column and hint together take less than 512 bytes, even with a 20-digit count.
        let mut bytes = 512 + beside + serde_json::to_vec(&children).unwrap().len();
        let tail = children.split_off(at);
        let mixed = talk.turns.windows(2).any(|t| t[0].model != t[1].model);
        let part = match (&talk.asking, &talk.failed) {
            (Some(a), _) => Some((&a.question, &a.text, &a.model)),
            (_, Some(question)) => Some((question, &String::new(), &String::new())),
            _ => None,
        };
        let part = part.map(|(q, a, m)| Turn::plain(q.clone(), a.clone(), m.clone()));
        let all: Vec<_> = talk.turns.iter().chain(&part).collect();
        let last = all.len() - 1;
        let mut turns = Vec::new();
        for (i, turn) in all.into_iter().enumerate().rev() {
            let asking = talk.asking.as_ref().filter(|_| i == talk.turns.len());
            let shown = answer::shown(&turn.answer);
            let start = children.len();
            let failed = i == talk.turns.len() && asking.is_none();
            let id = |what: &str| format!("{what}.{i}");
            let question = plain(&turn.question);
            children.push(text(&id("q"), &question, TextStyle::Title));
            if mixed && !failed && asking.is_none() {
                let model = self.label(who, &turn.model);
                children.push(text(&id("by"), &model, TextStyle::Hint));
            }
            if !shown.text.is_empty() {
                children.push(node(&id("a"), Kind::Document { text: shown.text }));
            }
            if let Some(asking) = asking {
                self.asking_part(asking, children);
            }
            if turn.cut || shown.cut {
                let again = self.again().is_some() || turn.question == self.text.trim();
                let note = if turn.cut && i == last && again {
                    "没有写完就停了；再按一次 Enter 重新问。"
                } else if turn.cut {
                    "没有写完就停了。"
                } else {
                    "太长了，只显示前面这些；「复制最新的回答」里是全部。"
                };
                children.push(text(&id("cut"), note, TextStyle::Hint));
            }
            if i == last && asking.is_none() {
                message(children, "lost", &talk.lost);
            }
            let answer = children[start + 1..].iter().map(|n| n.id.clone());
            turns.push(ChatTurn {
                question: id("q"),
                answer: answer.collect(),
            });
            // Each line can make one document block. A group in the column needs a comma instead of two brackets.
            nodes += children.len() - start + shown.lines;
            bytes += serde_json::to_vec(&children[start..]).unwrap().len() - 1;
            bytes += serde_json::to_vec(turns.last().unwrap()).unwrap().len() + 1;
            if nodes > MAX_NODES || bytes > MAX_JSON {
                children.truncate(start);
                let more = format!("更早的 {} 条不显示了，但追问时仍然算在内。", i + 1);
                children.push(text("older", &more, TextStyle::Hint));
                turns.pop();
                turns.push(ChatTurn {
                    question: String::new(),
                    answer: vec!["older".into()],
                });
                break;
            }
        }
        turns.reverse();
        children.extend(tail);
        turns
    }

    fn asking_part(&self, asking: &Asking, children: &mut Vec<Node>) {
        if asking.text.is_empty() || asking.looking {
            children.push(node("busy", Kind::Progress { value: None }));
        }
        let does = match &asking.by {
            _ if asking.looking => "正在上网搜索…",
            By::Key { .. } => "正在回答，写完一次显示…",
            By::Program if asking.text.is_empty() => "正在想…",
            By::Program => "正在写…",
        };
        let state = format!("{does} 停止按 Ctrl+D。");
        children.push(text("waiting", &state, TextStyle::Hint));
    }
}

fn reason(why: Why) -> &'static str {
    match why {
        Why::Stopped => "已停止。",
        Why::NotInstalled => "没找到 Gemini 桌面版。",
        Why::NoPage => "Gemini 没有显示对话页面：看一下它是不是还没登录、没联网，或停在别的窗口。",
        Why::Draft => "Gemini 的输入框里有你没发出去的字，所以没有动它：发掉或删掉后再试。",
        Why::NoNewChat => "没能在 Gemini 里开新对话。没有发送。",
        Why::NoModel => "没能在 Gemini 里换成你选的模型，没有发送：选「沿用上次的」再试。",
        Why::NotWritten => "没能把问题写进 Gemini 的输入框。没有发送。",
        Why::NoButton => {
            "问题已经写进 Gemini 的输入框，但没认出发送按钮：到 Gemini 里按 Enter 就会发送。"
        }
        Why::Unsure => "按了发送，但看不出有没有发出去：先看一下 Gemini，免得发两次。",
    }
}

/// A question as a text of the panel, with its lines.
fn plain(question: &str) -> String {
    let fits = |c: char| if c.is_control() && c != '\n' { ' ' } else { c };
    let mut out: String = question.chars().take(MAX_TEXT - 1).map(fits).collect();
    if question.chars().nth(MAX_TEXT - 1).is_some() {
        out.push('…');
    }
    out
}

/// The first `most` characters of a question, in one line.
pub(super) fn cut(question: &str, most: usize) -> String {
    let line = |c: char| if c.is_control() { ' ' } else { c };
    let mut out: String = question.chars().take(most).map(line).collect();
    if question.chars().nth(most).is_some() {
        out.push('…');
    }
    out
}

/// How long ago something was, in a word or two.
fn ago(seconds: u64) -> String {
    match seconds {
        0..60 => "刚刚".into(),
        60..3_600 => format!("{} 分钟前", seconds / 60),
        3_600..86_400 => format!("{} 小时前", seconds / 3_600),
        _ => format!("{} 天前", seconds / 86_400),
    }
}

fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

fn message(children: &mut Vec<Node>, id: &str, body: &str) {
    if !body.is_empty() {
        children.push(text(id, body, TextStyle::Body));
    }
}

fn text(id: &str, text: &str, style: TextStyle) -> Node {
    node(
        id,
        Kind::Text {
            text: text.into(),
            style,
        },
    )
}

fn button(id: &str, label: &str) -> Node {
    node(
        id,
        Kind::Button {
            label: label.into(),
            enabled: true,
            strong: false,
        },
    )
}

fn toggle(id: &str, label: &str, on: bool) -> Node {
    node(
        id,
        Kind::Toggle {
            label: label.into(),
            on,
            check: false,
            enabled: true,
        },
    )
}

/// No more than `most` of the models, and `chosen` with them.
pub(super) fn some_of(mut models: Vec<Offer>, chosen: &str, most: usize) -> Vec<Offer> {
    if let Some(at) = models.iter().position(|m| m.id == chosen) {
        if at >= most {
            models.swap(at, most - 1);
        }
    }
    models.truncate(most);
    models
}

fn option(id: &str, label: &str) -> RowButton {
    RowButton {
        id: id.into(),
        label: label.into(),
    }
}

fn action(id: &str, label: &str, shortcut: &str, enabled: bool) -> Action {
    Action {
        id: id.into(),
        label: label.into(),
        shortcut: shortcut.into(),
        enabled,
        danger: false,
    }
}
