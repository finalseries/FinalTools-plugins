//! What the panel shows. The talks are at the side, and one of them beside it. There, whom to ask and which model stay at
//! the top; under them is one thing at a time: what Enter will do, what is on its way, what went wrong, the answers, the key
//! that is wanted, or the settings. What can be done is in the bar of actions, whose first is always what Enter does.
//!
//! The last component says what of all this is what of a talk ([`Chat`]): FinalTools draws it as one, in the colours of whom
//! is asked.

use ft_plugin_guest::core::protocol::FromPlugin;
use ft_plugin_guest::core::ui::{
    Action, Chat, ChatGroup, ChatTurn, Kind, ListRow, Node, Picture, RowButton, TextStyle, Tree,
    MAX_NODES, MAX_SELECT, MAX_TEXT,
};
use ft_plugin_guest::core::wire::MAX_JSON;

use lang::{tr, trf, Lang};

use super::kept::Way;
use super::{looks, Asked, Asking, By, Panel, Past, Talk, AUTO, STOPPED, WHAT};
use crate::answer;
use crate::app::{Step, Why};
use crate::route::Route;
use ai_line::api::Turn;
use ai_line::cli::{self, Offer};
use ai_line::shot::Shot;
use ai_line::who::Who;

/// Characters of a question as the name of its talk, more than there is room for.
const MAX_NAME: usize = 40;
/// And of what was read on the screen, as long as the person does not want all of it.
const READ: usize = 160;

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
        let tree = self.tree_with(sidebar);
        self.send_pictures(&tree);
        self.remote.ui(tree);
        self.shown = shown;
    }

    /// Those that the last tree did not show: the host has let them go, or never had them.
    fn send_pictures(&mut self, tree: &Tree) {
        let talks = self.talks.iter().flat_map(|talk| {
            let asked = [
                talk.asking.as_ref().map(|a| &a.question),
                talk.failed.as_ref(),
            ];
            let asked = asked.into_iter().flatten().map(|a| &a.shot);
            asked.chain(talk.turns.iter().map(|t| &t.shot))
        });
        let all = talks.chain([&self.shot]).flatten();
        let id = |shot: &Shot| shot.picture();
        let mut shown = Vec::new();
        for shot in all {
            let is = |n: &Node| matches!(&n.kind, Kind::Picture { picture: Picture::Sent { picture }, .. } if *picture == id(shot));
            if !shown.contains(&id(shot)) && any(&tree.root, &is) {
                shown.push(id(shot));
                if !self.pictures.contains(&id(shot)) {
                    let picture = FromPlugin::Picture { picture: id(shot) };
                    self.remote.send(&picture, shot.small());
                }
            }
        }
        self.pictures = shown;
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
        if !self.setting {
            self.shot_part(&mut children);
        }
        let at = children.len();
        let talk = self.talk();
        let begun = self.begun();
        let answers = begun && !talk.turns.is_empty();
        if answers {
            actions.push(action(
                "copy",
                tr!("复制最新的回答", "Copy Latest Answer"),
                "ctrl+shift+c",
                true,
            ));
        }
        if begun {
            // Where none is kept this one is gone.
            let (label, danger) = if self.kept.forgets {
                (tr!("清空，开始新对话", "Clear and Start New Chat"), true)
            } else {
                (tr!("开始新对话", "New Chat"), false)
            };
            let mut new = action("new", label, "ctrl+n", true);
            new.danger = danger;
            actions.push(new);
            if talk.id.is_some() {
                let mut forget = action(
                    "forget",
                    tr!("删除这段对话", "Delete Chat"),
                    "ctrl+shift+d",
                    true,
                );
                forget.danger = true;
                actions.push(forget);
            }
        }
        self.others_part(&mut children);
        // What is always there comes after what is there for now, in the same order.
        if !self.setting && !app {
            let some = self.outward(&self.text).is_some();
            let out = trf!("拿到 {} 里问", "Ask in the {}", self.place(self.who()));
            actions.push(action("out", &out, "ctrl+e", some));
        }
        if !self.setting && !busy {
            let (label, gone) = match &self.shot {
                Some(_) => (tr!("重新指一处", "Point at Something Else"), true),
                None => (tr!("指着屏幕问", "Point at the Screen"), false),
            };
            let free = self.pointing.is_none();
            actions.push(action("point", label, "ctrl+g", free));
            if gone {
                let label = tr!("拿掉选中的画面", "Remove Picture");
                actions.push(action("unpoint", label, "ctrl+shift+g", true));
            }
        }
        if models.len() > 1 {
            actions.push(action(
                "next",
                tr!("换下一个模型", "Next Model"),
                "ctrl+j",
                free,
            ));
        }
        for (i, who) in Who::ALL.into_iter().enumerate() {
            let (id, keys) = (format!("who.{}", who.id()), format!("ctrl+{}", i + 1));
            let label = trf!("问 {}", "Ask {}", who.name());
            actions.push(action(&id, &label, &keys, !busy && who != self.who()));
        }
        if !self.setting {
            actions.push(action("settings", tr!("设置", "Settings"), "ctrl+s", !busy));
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
            // What was pointed at is to be seen without scrolling, with all that would be told of it.
            begins: !begun && !self.setting && self.shot.is_none(),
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

    /// What was pointed at for the next question, with all that would be told of it.
    fn shot_part(&self, children: &mut Vec<Node>) {
        let Some(shot) = &self.shot else { return };
        if !self.here() {
            let who = self.who().name();
            let why = trf!(
                "{who} 在它自己的应用或网页里回答，收不到选中的画面：按 ← → 换成在这里回答的，或按 Ctrl+Shift+G 拿掉画面。",
                "{who} answers in its own app or website, which can’t get the picture. Press ← → to choose an AI that answers here, or Ctrl+Shift+G to remove the picture."
            );
            children.push(text("blind", &why, TextStyle::Body));
        }
        children.push(picture("shot", shot));
        let words = shot.words();
        let long = words.chars().count();
        let mut buttons = vec![button("unpoint", tr!("拿掉", "Remove"))];
        if long > 0 {
            let label = trf!(
                "把读到的文字一起发（{long} 字）",
                "Send the text found there too ({long} characters)"
            );
            children.push(toggle("words", &label, shot.with_words));
            if shot.with_words {
                let shown = if self.reads_all {
                    words
                } else {
                    cut(&words, READ)
                };
                children.push(text("read", &plain(&shown), TextStyle::Hint));
                if long > READ {
                    let label = if self.reads_all {
                        tr!("收起文字", "Show Less")
                    } else {
                        tr!("看全部文字", "Show All Text")
                    };
                    buttons.push(button("read_all", label));
                }
            }
        }
        children.push(node("shot_row", Kind::Row { children: buttons }));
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
        let mut rows = vec![row(
            "new".into(),
            tr!("新对话", "New Chat"),
            String::new(),
            keys,
        )];
        let ([yesterday, today], mut groups) = (self.desktop.days(), Vec::<ChatGroup>::new());
        let mut add = |mut row: ListRow, who: Who, at: u64| {
            row.icon = Some(looks::picture(who));
            let label = match at {
                _ if at >= today => tr!("今天", "Today"),
                _ if at >= yesterday => tr!("昨天", "Yesterday"),
                _ => tr!("更早", "Earlier"),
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
                let first = talk
                    .turns
                    .first()
                    .map_or(&asking.question.text, |t| &t.question);
                let row = row(
                    id.to_string(),
                    first,
                    who.name().into(),
                    tr!("正在回答", "Answering…"),
                );
                add(row, *who, now.max(today));
            }
        }
        let open = self.talk().id.filter(|_| self.sees(self.who()));
        let shown = |past: &&Past| self.way(past.who) != Way::App;
        for past in self.kept.talks.iter().filter(shown) {
            let busy = |(_, talk): &(Who, &Talk)| talk.id == Some(past.id) && talk.asking.is_some();
            let right = if live.iter().any(busy) {
                tr!("正在回答", "Answering…")
            } else if open == Some(past.id) {
                tr!("当前", "Current")
            } else if past.open.is_some() {
                tr!("没有回答", "No answer")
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
        if self.apps[who as usize] {
            trf!("{} 桌面版", "{} app", who.name())
        } else {
            trf!("{} 网页", "{} website", who.name())
        }
    }

    fn app_part(&self, children: &mut Vec<Node>) -> Vec<Action> {
        if let Some((_, step)) = self.sending {
            let at = match step {
                Step::Opening => tr!("正在打开 Gemini…", "Opening Gemini…"),
                Step::Starting => tr!("正在开新对话…", "Starting a new chat…"),
                Step::Choosing => tr!("正在换模型…", "Switching the model…"),
                Step::Writing => tr!("正在写进问题…", "Entering your question…"),
                Step::Sent => tr!("已按下发送…", "Clicked Send…"),
            };
            children.push(text("state", at, TextStyle::Body));
            children.push(node("busy", Kind::Progress { value: None }));
            if step != Step::Sent {
                children.push(text(
                    "how",
                    tr!("停止按 Ctrl+D。", "Press Ctrl+D to stop"),
                    TextStyle::Hint,
                ));
            }
            // Enter pressed once too often is not to stop it.
            return vec![
                action("ask", tr!("正在发送…", "Sending…"), "", false),
                action("stop", tr!("停止", "Stop"), "ctrl+d", step != Step::Sent),
            ];
        }
        let some = !self.text.trim().is_empty();
        let who = self.who().name();
        let place = self.place(self.who());
        message(children, "trouble", &self.talk().trouble);
        if let Some(why) = self.failed {
            children.push(text("failed", reason(why), TextStyle::Body));
            children.push(text(
                "how",
                tr!(
                    "改用网页按 Ctrl+B。",
                    "Press Ctrl+B to use the website instead"
                ),
                TextStyle::Hint,
            ));
            let again = if why == Why::Unsure {
                tr!("再发一次", "Send Again")
            } else {
                tr!("再试一次", "Try Again")
            };
            let here = self.here();
            let mut actions = vec![
                action("ask", again, "", some || here),
                action(
                    "web",
                    tr!("复制问题并打开网页", "Copy Question and Open Website"),
                    "ctrl+b",
                    some,
                ),
            ];
            if here {
                actions.push(action(
                    "back",
                    tr!("回到面板里的对话", "Back to Chat in Panel"),
                    "ctrl+d",
                    true,
                ));
            }
            return actions;
        }
        let (label, does) = match self.route() {
            Route::Drive => (
                trf!("发送到 {who}", "Send to {who}"),
                trf!(
                    "按 Enter 在 {place}开新对话并发送，用你在那里登录的账号。",
                    "Press Enter to send this in a new chat in the {place}, with the account you’re signed in to there"
                ),
            ),
            Route::Link(_) if self.apps[self.who() as usize] => (
                trf!("在 {who} 打开", "Open in {who}"),
                trf!(
                    "按 Enter 在 {place}开新对话并填好问题，到那里再按一次 Enter 才会发送。",
                    "Press Enter to start a new chat in the {place} with your question filled in. Press Enter again there to send it."
                ),
            ),
            Route::Link(_) => (
                trf!("在 {who} 打开", "Open in {who}"),
                trf!(
                    "按 Enter 打开 {place}并填好问题；没有自动发送的话，在那里再按一次 Enter。",
                    "Press Enter to open the {place} with your question filled in. If it isn’t sent automatically, press Enter again there."
                ),
            ),
            Route::Paste(_) => {
                let why = if self.who() == Who::Gemini {
                    tr!(
                        "没找到 Gemini 桌面版，网页又不能预先填好问题。",
                        "The Gemini app isn’t on this PC, and the website can’t have your question filled in."
                    )
                } else {
                    tr!("问题太长，不能预先填好。", "Your question is too long to be filled in for you.")
                };
                (
                    trf!("复制并打开 {who}", "Copy and Open {who}"),
                    trf!(
                        "{why}按 Enter 会复制问题并打开 {place}，在那里按 Ctrl+V 再按 Enter。",
                        "{why} Press Enter to copy it and open the {place}, then press Ctrl+V and Enter there."
                    ),
                )
            }
        };
        children.push(text("does", &does, TextStyle::Hint));
        // Where the answer could come here, for who has not chosen this.
        if self.kept.of(self.who()).way.is_none() {
            if let Some(command) = cli::command(self.who()) {
                let name = cli::name(self.who());
                let other = trf!(
                    "装好 {name}（命令 {command}）并登录，就能直接在这里看回答。",
                    "To see answers here, install {name} (the {command} command) and sign in"
                );
                children.push(text("other", &other, TextStyle::Hint));
            }
        }
        vec![action("ask", &label, "", some && self.shot.is_none())]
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
        let price = trf!("{}：{}。", "{}: {}.", model.label(), model.price);
        children.push(text("price", &price, TextStyle::Hint));
        children.push(text("data", who.data_use(), TextStyle::Hint));
        let typed = self
            .talk()
            .draft
            .as_ref()
            .is_some_and(|d| !d.trim().is_empty());
        vec![action("save_key", tr!("保存密钥", "Save Key"), "", typed)]
    }

    fn key_part(&self, children: &mut Vec<Node>) {
        let who = self.who();
        let (mut key, mut below) = (Vec::new(), "");
        if let Some(draft) = &self.talk().draft {
            let none = self.kept.of(who).key.is_empty();
            let name = who.key_name();
            // In English the field has no room for more than the name, and the rest is said below it.
            let (placeholder, rest) = match (none, self.keeps) {
                (true, true) => (
                    trf!("点这里填 {name}，再按 Enter；加密存在这台电脑", "{name}"),
                    "Press Enter to save your key, encrypted on this PC.",
                ),
                (true, false) => (
                    trf!("点这里填 {name}，再按 Enter；这次不会保存", "{name}"),
                    "Press Enter to use your key. It won’t be saved this time.",
                ),
                (false, _) => (
                    trf!(
                        "点这里填新的 {name}，再按 Enter；填好之前原来的还在",
                        "New {name}"
                    ),
                    "Press Enter to replace your key. The current one stays until then.",
                ),
            };
            if lang::current() == Lang::En {
                below = rest;
            }
            key.push(node(
                "key",
                Kind::TextField {
                    value: draft.chars().filter(|c| !c.is_control()).collect(),
                    placeholder,
                    masked: true,
                },
            ));
            if none {
                key.push(button("get_key", tr!("去建立密钥", "Get a Key")));
            } else {
                key.push(button("keep_key", tr!("不换了", "Keep Current Key")));
                key.push(button(
                    "forget_key",
                    tr!("删掉原来的", "Delete Current Key"),
                ));
            }
        } else {
            // Only what the host said it has.
            let there = if self.stored.of(who).key == self.kept.of(who).key {
                tr!("已保存", "Saved")
            } else if self.keeps {
                tr!("已填入", "Entered")
            } else {
                tr!("已填入，但没有保存", "Entered, but not saved")
            };
            let there = trf!("{}：{there}", "{}: {there}", who.key_name());
            key.push(text("key_there", &there, TextStyle::Body));
            key.push(button("change_key", tr!("更换", "Change")));
        }
        children.push(node("key_row", Kind::Row { children: key }));
        if !below.is_empty() {
            children.push(text("key_kept", below, TextStyle::Hint));
        }
    }

    /// Those of the one that is chosen above, and then those of all.
    fn settings_part(&self, children: &mut Vec<Node>) -> Vec<Action> {
        if self.apart {
            let at = tr!(
                "先问哪一家、回答在哪里、API 密钥和对话记录，都在「管理中心 › 我的扩展 › 问 AI」里设置。",
                "Choose which AI to ask first, where answers appear, your API keys, and chat history in Management Center › My Extensions › Ask AI."
            );
            children.push(text("apart", at, TextStyle::Body));
            return vec![action("back", tr!("返回提问", "Back to Asking"), "", true)];
        }
        let who = self.who();
        let own = self.kept.of(who);
        let way = self.way(who);
        let mut ways = Vec::new();
        if self.programs[who as usize] {
            ways.push(option(
                "program",
                &trf!("这里（{}）", "Here ({})", cli::name(who)),
            ));
        }
        ways.push(option("here", tr!("这里（API 密钥）", "Here (API key)")));
        ways.push(option("app", &self.place(who)));
        let chosen = match way {
            Way::App => "app",
            Way::Program => "program",
            Way::Here => "here",
        };
        children.push(node(
            "way",
            Kind::Choice {
                label: tr!("回答在", "Answer").into(),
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
            let price = trf!("{}：{}。", "{}: {}.", model.label(), model.price);
            children.push(text("price", &price, TextStyle::Hint));
            children.push(text("data", who.data_use(), TextStyle::Hint));
        }
        if way == Way::Program {
            children.push(toggle(
                "deep",
                tr!(
                    "多想一会儿再回答（更慢，更费额度）",
                    "Think longer before answering (slower, and uses more of your plan)"
                ),
                own.deep,
            ));
        }
        children.push(node("line", Kind::Divider));
        self.first_part(children);
        let at_once = tr!(
            "带着问题打开时马上提问，不等再按一次 Enter",
            "Send a question as soon as the panel opens with it, without pressing Enter again"
        );
        children.push(toggle("at_once", at_once, self.kept.at_once));
        let history = tr!(
            "记住最近的对话（加密存在这台电脑；关掉就全部删除）",
            "Remember recent chats (encrypted on this PC; turning this off deletes them all)"
        );
        children.push(toggle("history", history, !self.kept.forgets));
        vec![action("back", tr!("返回提问", "Back to Asking"), "", true)]
    }

    /// Whom the panel opens with, and what is known of the plans that decide it.
    fn first_part(&self, children: &mut Vec<Node>) {
        let suits = trf!("自动（{}）", "Automatic ({})", self.suits().name());
        let mut options = vec![
            option(AUTO, &suits),
            option("last", tr!("上次用的那一家", "Last used")),
        ];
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
        children.push(node(
            "first",
            select(tr!("打开时先问", "Ask first"), options, chosen),
        ));
        let who = self.first();
        let offers = self.offers(who);
        if !self.kept.last && offers.len() > 1 {
            let suits = self.label(who, &self.model_that_suits(who));
            let mut options = vec![option(
                AUTO,
                &trf!("自动（{suits}）", "Automatic ({suits})"),
            )];
            let set = self.first_model(who);
            let chosen = set.as_deref().unwrap_or(AUTO);
            let models = some_of(offers, chosen, MAX_SELECT - 1);
            options.extend(
                models
                    .iter()
                    .map(|m| option(&m.id, &self.label(who, &m.id))),
            );
            let label = trf!("{} 的模型", "{} model", who.name());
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
                Some("") => plans.push(trf!("{} 没有", "{}: none", who.name())),
                Some(plan) if plan.contains(who.name()) => plans.push(plan.into()),
                Some(plan) => plans.push(trf!("{} {plan}", "{}: {plan}", who.name())),
                None if who == Who::Gemini && self.apps[who as usize] => {
                    plans.push(
                        tr!(
                            "Gemini 要开着桌面版才看得到",
                            "Gemini: shown only while its app is open"
                        )
                        .into(),
                    );
                }
                None => {}
            }
        }
        match plans.is_empty() {
            true => String::new(),
            false => trf!(
                "自动会先问有订阅的。你的订阅：{}。",
                "Automatic asks one you subscribe to first. Your subscriptions: {}.",
                plans.join(tr!("，", "; "))
            ),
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
                action("ask", tr!("正在回答…", "Answering…"), "", false),
                action("stop", tr!("停止", "Stop"), "ctrl+d", true),
            ];
        }
        let again = self.again().is_some();
        let empty = self.text.trim().is_empty();
        let some = again || !empty || self.shot.is_some();
        let new = talk.turns.is_empty() && talk.failed.is_none();
        let name = who.name();
        let ask = match (again, talk.turns.is_empty()) {
            _ if empty && self.shot.is_some() => trf!("问 {name}：{WHAT}", "Ask {name}: {WHAT}"),
            (true, _) => trf!("重新问 {name}", "Ask {name} Again"),
            (_, true) => trf!("问 {name}", "Ask {name}"),
            _ => trf!("追问 {name}", "Follow Up with {name}"),
        };
        if new {
            let does = match self.way(who) {
                Way::Program => trf!(
                    "按 Enter 提问。用 {} 登录的账号回答，需要时会上网搜索。",
                    "Press Enter to ask. The answer comes from the account signed in to {}, with a web search when needed.",
                    cli::name(who)
                ),
                _ => tr!(
                    "按 Enter 提问。用你的 API 密钥回答，不会上网搜索。",
                    "Press Enter to ask. The answer comes through your API key, without a web search."
                ).into(),
            };
            children.push(text("does", &does, TextStyle::Hint));
            if self.shot.is_none() {
                let point = tr!(
                    "按 Ctrl+G 指着屏幕上的东西问。",
                    "Press Ctrl+G to ask about something on your screen."
                );
                children.push(text("points", point, TextStyle::Hint));
            }
        }
        vec![action("ask", &ask, "", some)]
    }

    /// What goes on with those the person does not see: closing the panel would lose it.
    fn others_part(&self, children: &mut Vec<Node>) {
        let names = |has: &dyn Fn(&Talk) -> bool| -> String {
            let all = Who::ALL.into_iter().zip(&self.talks);
            let names: Vec<_> = all
                .filter(|(who, talk)| !self.sees(*who) && has(talk))
                .map(|(who, _)| who.name())
                .collect();
            names.join(lang::comma())
        };
        let mut waiting = names(&|t| t.asking.is_some());
        for (who, _) in &self.parked {
            if !waiting.contains(who.name()) {
                let and = if waiting.is_empty() {
                    ""
                } else {
                    lang::comma()
                };
                waiting = format!("{waiting}{and}{}", who.name());
            }
        }
        if !waiting.is_empty() {
            let line = trf!(
                "{waiting} 还在回答；关掉面板就收不到了。",
                "Still answering: {waiting}. If you close the panel, you won’t get the answer."
            );
            children.push(text("others", &line, TextStyle::Hint));
        }
        let news = names(&|t| t.news && t.asking.is_none());
        if !news.is_empty() {
            let line = trf!("{news} 有结果了，换过去看。", "Ready to read: {news}");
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
        let turn = |(q, a, m): (&Asked, &String, &String)| {
            Turn::plain(q.text.clone(), a.clone(), m.clone()).about(q)
        };
        let part = part.map(turn);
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
            if let Some(shot) = &turn.shot {
                children.push(picture(&id("pic"), shot));
            } else if turn.pictured {
                let gone = tr!(
                    "问的是当时屏幕上的一处；画面不会保存。",
                    "Asked about something on the screen. Its picture isn’t kept."
                );
                children.push(text(&id("pic"), gone, TextStyle::Hint));
            }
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
                // Typed once more, one about a picture is another question.
                let typed = !turn.pictured && turn.question == self.text.trim();
                let again = self.again().is_some() || typed;
                let note = if turn.cut && i == last && again {
                    tr!(
                        "没有写完就停了；再按一次 Enter 重新问。",
                        "This answer was cut short. Press Enter again to ask once more."
                    )
                } else if turn.cut {
                    tr!("没有写完就停了。", "This answer was cut short")
                } else {
                    tr!(
                        "太长了，只显示前面这些；「复制最新的回答」里是全部。",
                        "This answer is too long to show in full. Copy Latest Answer copies all of it."
                    )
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
                let more = trf!(
                    zh: ("更早的 {} 条不显示了，但追问时仍然算在内。", i + 1),
                    en: ("{} not shown, but still part of this chat when you follow up", lang::count(i + 1, "earlier question", "earlier questions"))
                );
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
            _ if asking.looking => tr!("正在上网搜索…", "Searching the web…"),
            By::Key { .. } => tr!(
                "正在回答，写完一次显示…",
                "Answering. The whole answer appears when it’s done."
            ),
            By::Program if asking.text.is_empty() => tr!("正在想…", "Thinking…"),
            By::Program => tr!("正在写…", "Writing…"),
        };
        let state = trf!("{does} 停止按 Ctrl+D。", "{does} Press Ctrl+D to stop.");
        children.push(text("waiting", &state, TextStyle::Hint));
    }
}

fn reason(why: Why) -> &'static str {
    match why {
        Why::Stopped => STOPPED.s(),
        Why::NotInstalled => tr!("没找到 Gemini 桌面版。", "The Gemini app isn’t on this PC."),
        Why::NoPage => tr!(
            "Gemini 没有显示对话页面：看一下它是不是还没登录、没联网，或停在别的窗口。",
            "Gemini isn’t showing its chat page. Check that you’re signed in and online, and that no other window is open in it."
        ),
        Why::Draft => tr!(
            "Gemini 的输入框里有你没发出去的字，所以没有动它：发掉或删掉后再试。",
            "Gemini has an unsent draft in its text box, so nothing was changed. Send or delete it, then try again."
        ),
        Why::NoNewChat => tr!(
            "没能在 Gemini 里开新对话。没有发送。",
            "Couldn’t start a new chat in Gemini. Your question wasn’t sent."
        ),
        Why::NoModel => tr!(
            "没能在 Gemini 里换成你选的模型，没有发送：选「沿用上次的」再试。",
            "Couldn’t switch to your chosen model in Gemini, so your question wasn’t sent. Choose “Same as last time”, then try again."
        ),
        Why::NotWritten => tr!(
            "没能把问题写进 Gemini 的输入框。没有发送。",
            "Couldn’t enter your question in Gemini. It wasn’t sent."
        ),
        Why::NoButton => {
            tr!(
                "问题已经写进 Gemini 的输入框，但没认出发送按钮：到 Gemini 里按 Enter 就会发送。",
                "Your question is in Gemini, but the Send button couldn’t be found. Press Enter in Gemini to send it."
            )
        }
        Why::Unsure => tr!(
            "按了发送，但看不出有没有发出去：先看一下 Gemini，免得发两次。",
            "Send was clicked, but it isn’t clear whether your question went through. Check Gemini first so you don’t send it twice."
        ),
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
        0..60 => tr!("刚刚", "Just now").into(),
        60..3_600 => trf!("{} 分钟前", "{} min ago", seconds / 60),
        3_600..86_400 => trf!("{} 小时前", "{} hr ago", seconds / 3_600),
        _ => trf!(
            zh: ("{} 天前", seconds / 86_400),
            en: ("{} ago", lang::count(seconds / 86_400, "day", "days"))
        ),
    }
}

fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

/// Whether one of them, or anything in one, is so.
fn any(node: &Node, is: &impl Fn(&Node) -> bool) -> bool {
    let inner = match &node.kind {
        Kind::Row { children } | Kind::Column { children } => children.as_slice(),
        _ => &[],
    };
    is(node) || inner.iter().any(|n| any(n, is))
}

fn picture(id: &str, shot: &Shot) -> Node {
    node(
        id,
        Kind::Picture {
            picture: Picture::Sent {
                picture: shot.picture(),
            },
            caption: shot.caption(),
            large: false,
            spots: Vec::new(),
        },
    )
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
