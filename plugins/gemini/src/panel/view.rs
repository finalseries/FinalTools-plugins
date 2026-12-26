//! What the panel shows. Whom to ask stays at the top; under it is one thing at a time: what Enter will do, what is on its
//! way, what went wrong, the answers, the key that is wanted, or the settings. What can be done is in the bar of actions,
//! whose first is always what Enter does.

use ft_plugin_guest::core::ui::{Action, Kind, Node, RowButton, TextStyle, Tree, MAX_NODES};
use ft_plugin_guest::core::wire::MAX_JSON;

use super::kept::Way;
use super::{Panel, Talk};
use crate::answer;
use crate::app::{Step, Why};
use crate::route::Route;
use crate::who::Who;

/// Characters of a question over its answer.
const MAX_TITLE: usize = 200;

impl Panel {
    pub(super) fn tree(&self) -> Tree {
        let options = Who::ALL.map(|who| option(who.id(), who.name()));
        let mut children = vec![node(
            "who",
            Kind::Choice {
                label: "问谁".into(),
                options: options.into(),
                chosen: self.who().id().into(),
                enabled: self.sending.is_none(),
                // The first question is typed, and then whom it is for is thought of.
                arrows: true,
            },
        )];
        let mut actions = if self.setting {
            self.settings_part(&mut children)
        } else if !self.here() {
            self.app_part(&mut children)
        } else if self.kept.of(self.who()).key.is_empty() && self.talk().asking.is_none() {
            self.no_key_part(&mut children)
        } else {
            self.talk_part(&mut children)
        };
        let at = children.len();
        let answers = !self.setting && self.here() && !self.talk().turns.is_empty();
        if answers {
            actions.push(action("copy", "复制最新的回答", "ctrl+shift+c", true));
            let mut new = action("new", "清空，开始新对话", "ctrl+n", true);
            new.danger = true;
            actions.push(new);
        }
        self.others_part(&mut children);
        // What is always there comes after what is there for now, in the same order.
        let free = self.sending.is_none();
        let next = format!("换成 {}", self.after().name());
        actions.push(action("next", &next, "ctrl+j", free));
        if !self.setting {
            let way = if self.here() {
                format!("改到 {} 里问", self.place(self.who()))
            } else {
                "改在这里回答（API 密钥）".into()
            };
            actions.push(action("way", &way, "ctrl+e", free));
            actions.push(action("settings", "设置", "ctrl+s", free));
        }
        children.push(node("do", Kind::Actions { actions }));
        if answers {
            turns_part(self.talk(), self.who(), &mut children, at);
        }
        Tree {
            root: node("root", Kind::Column { children }),
        }
    }

    /// Where `who` is asked when it is not here.
    fn place(&self, who: Who) -> String {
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
            let how = "改用网页按 Ctrl+B；换一家按 ← → 或 Ctrl+J。";
            children.push(text("how", how, TextStyle::Hint));
            let again = if why == Why::Unsure {
                "再发一次"
            } else {
                "再试一次"
            };
            return vec![
                action("ask", again, "", some),
                action("web", "复制问题并打开网页", "ctrl+b", some),
            ];
        }
        let (label, does) = match self.route() {
            Route::Drive => (
                format!("发送到 {who}"),
                format!("Enter：在 {place}开新对话并发送。"),
            ),
            Route::Link(_) if self.apps[self.who() as usize] => (
                format!("在 {who} 打开"),
                format!("Enter：在 {place}开新对话并填好问题，到那里再按一次 Enter 才会发送。"),
            ),
            Route::Link(_) => (
                format!("在 {who} 打开"),
                format!("Enter：打开 {place}并填好问题；没有自动发送的话，在那里再按一次 Enter。"),
            ),
            Route::Paste(_) => {
                let why = if self.who() == Who::Gemini {
                    "没找到 Gemini 桌面版，网页又不能预先填好问题。"
                } else {
                    "问题太长，不能预先填好。"
                };
                (
                    format!("复制并打开 {who}"),
                    format!("{why}Enter：复制问题并打开 {place}，在那里按 Ctrl+V 再按 Enter。"),
                )
            }
        };
        children.push(text("does", &does, TextStyle::Hint));
        let other = "换一家按 ← → 或 Ctrl+J；想在这里选模型、直接看回答按 Ctrl+E。";
        children.push(text("other", other, TextStyle::Hint));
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
        self.model_part(children);
        let model = who.model(&self.kept.of(who).model);
        let price = format!("{}：{}。", model.name, model.price);
        children.push(text("price", &price, TextStyle::Hint));
        children.push(text("data", who.data_use(), TextStyle::Hint));
        let typed = self
            .talk()
            .draft
            .as_ref()
            .is_some_and(|d| !d.trim().is_empty());
        vec![action("save_key", "保存密钥", "", typed)]
    }

    /// Which model answers here, from now on.
    fn model_part(&self, children: &mut Vec<Node>) {
        let who = self.who();
        let options = who.models().iter();
        let select = Kind::Select {
            label: "模型".into(),
            options: options.map(|m| option(m.id, &m.label())).collect(),
            chosen: who.model(&self.kept.of(who).model).id.into(),
            placeholder: String::new(),
            enabled: true,
        };
        children.push(node("model", select));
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

    /// Those of the one that is chosen above.
    fn settings_part(&self, children: &mut Vec<Node>) -> Vec<Action> {
        let who = self.who();
        let own = self.kept.of(who);
        let here = own.way == Way::Here;
        let ways = vec![
            option("app", &self.place(who)),
            option("here", "这里（API 密钥）"),
        ];
        children.push(node(
            "way",
            Kind::Choice {
                label: "回答在".into(),
                options: ways,
                chosen: if here { "here" } else { "app" }.into(),
                enabled: true,
                arrows: false,
            },
        ));
        // A key that is there can be taken away whatever is chosen.
        if here || !own.key.is_empty() {
            let model = who.model(&own.model);
            self.model_part(children);
            self.key_part(children);
            message(children, "trouble", &self.talk().trouble);
            let price = format!("{}：{}。", model.name, model.price);
            children.push(text("price", &price, TextStyle::Hint));
            children.push(text("data", who.data_use(), TextStyle::Hint));
        }
        children.push(node(
            "first",
            Kind::Toggle {
                label: format!("每次打开都先问 {}（都不开就是上次用的那一家）", who.name()),
                on: self.kept.first == Some(who),
                check: false,
                enabled: true,
            },
        ));
        vec![action("back", "返回提问", "", true)]
    }

    fn talk_part(&self, children: &mut Vec<Node>) -> Vec<Action> {
        let who = self.who();
        let talk = self.talk();
        let model = who.model(&self.kept.of(who).model).name;
        message(children, "trouble", &talk.trouble);
        message(children, "lost", &talk.lost);
        let mut actions = Vec::new();
        if let Some(asking) = &talk.asking {
            let title = short(&asking.question);
            children.push(text("asked", &title, TextStyle::Title));
            children.push(node("busy", Kind::Progress { value: None }));
            let waits = format!(
                "{} 正在回答，写完一次显示；不等了按 Ctrl+D。",
                who.model(asking.model).name
            );
            children.push(text("waiting", &waits, TextStyle::Hint));
            // Enter pressed once too often is not to throw away what is paid for.
            actions.push(action("ask", "正在回答…", "", false));
            actions.push(action("stop", "不等了", "ctrl+d", true));
        } else {
            self.model_part(children);
            let some = !self.text.trim().is_empty();
            let verb = if talk.turns.is_empty() {
                "提问"
            } else {
                "追问"
            };
            actions.push(action("ask", &format!("{verb} · {model}"), "", some));
            if talk.turns.is_empty() {
                let does = format!("Enter：{model} 在这里回答，接着可以追问。它不会联网搜索；关掉面板，对话就没了。");
                children.push(text("does", &does, TextStyle::Hint));
                let other = format!(
                    "换一家按 ← → 或 Ctrl+J；改到 {} 里问按 Ctrl+E。",
                    self.place(who)
                );
                children.push(text("other", &other, TextStyle::Hint));
            }
        }
        actions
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
        let waiting = names(&|t| t.asking.is_some());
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
}

/// The answers, the newest first, since the panel is seen from its top.
fn turns_part(talk: &Talk, who: Who, children: &mut Vec<Node>, at: usize) {
    // Reserve the root and the hint for omitted answers. Only the key row has children.
    let mut nodes = 2 + children.len();
    for child in children.iter() {
        if let Kind::Row { children } = &child.kind {
            nodes += children.len();
        }
    }
    // The Ui envelope, root and hint together take less than 256 bytes, even with a 20-digit count.
    let mut bytes = 256 + serde_json::to_vec(&children).unwrap().len();
    let tail = children.split_off(at);
    for (i, turn) in talk.turns.iter().enumerate().rev() {
        let shown = answer::shown(&turn.answer);
        let start = children.len();
        let id = |what: &str| format!("{what}.{i}");
        // Between two of them, and under the model or what is on its way.
        children.push(node(&id("line"), Kind::Divider));
        children.push(text(&id("q"), &short(&turn.question), TextStyle::Title));
        children.push(node(&id("a"), Kind::Document { text: shown.text }));
        if turn.cut || shown.cut {
            let note = if turn.cut {
                format!("{} 没写完就停了。", who.name())
            } else {
                "太长了，只显示前面这些；「复制最新的回答」里是全部。".into()
            };
            children.push(text(&id("cut"), &note, TextStyle::Hint));
        }
        // Each line can make one document block. A group in the column needs a comma instead of two brackets.
        nodes += children.len() - start + shown.lines;
        bytes += serde_json::to_vec(&children[start..]).unwrap().len() - 1;
        if nodes > MAX_NODES || bytes > MAX_JSON {
            children.truncate(start);
            let more = format!("更早的 {} 条不显示了，但追问时仍然算在内。", i + 1);
            children.push(text("older", &more, TextStyle::Hint));
            break;
        }
    }
    children.extend(tail);
}

fn reason(why: Why) -> &'static str {
    match why {
        Why::Stopped => "已停止。",
        Why::NotInstalled => "没找到 Gemini 桌面版。",
        Why::NoPage => "Gemini 没有显示对话页面：看一下它是不是还没登录、没联网，或停在别的窗口。",
        Why::Draft => "Gemini 的输入框里有你没发出去的字，所以没有动它：发掉或删掉后再试。",
        Why::NoNewChat => "没能在 Gemini 里开新对话。没有发送。",
        Why::NotWritten => "没能把问题写进 Gemini 的输入框。没有发送。",
        Why::NoButton => {
            "问题已经写进 Gemini 的输入框，但没认出发送按钮：到 Gemini 里按 Enter 就会发送。"
        }
        Why::Unsure => "按了发送，但看不出有没有发出去：先看一下 Gemini，免得发两次。",
    }
}

/// A question as one line over its answer.
fn short(question: &str) -> String {
    let line = |c: char| if c.is_control() { ' ' } else { c };
    let mut out: String = question.chars().take(MAX_TITLE).map(line).collect();
    if question.chars().nth(MAX_TITLE).is_some() {
        out.push('…');
    }
    out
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
