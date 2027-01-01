//! The page to paste a token in. It is one of FinalTools' own components wherever the rest is drawn: only its field hides what
//! is in it.

use ft_plugin_guest::core::ui::{Action, Event, Kind, Node, TextStyle, Tree};

use lang::{tr, Text};

use crate::sign_in::{SignIn, EXAMPLE};

const ADDRESS: &str = "address";
const TOKEN: &str = "token";
const HINT: Text = Text::new(
    "在 Home Assistant 的「个人资料 › 安全」最下面建一个长期访问令牌，复制后贴在这里。它会加密保存，只存在这台电脑上。",
    "In Home Assistant, open your profile, select Security, and create a long-lived access token at the bottom. Then paste it here. It’s encrypted and stays on this PC.",
);

/// What is in the two fields. Neither is told to FinalTools again, which keeps what is typed.
pub struct Page {
    /// As the address was when the page opened.
    first: String,
    address: String,
    token: String,
}

/// What there is to do for who has the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// Draw it again.
    Draw,
    Back,
}

impl Page {
    pub fn new(address: &str) -> Page {
        Page {
            first: address.into(),
            address: address.into(),
            token: String::new(),
        }
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn event(&mut self, event: &Event, sign_in: &SignIn) -> Do {
        match event {
            Event::Changed { id, value } | Event::Submitted { id, value } => match id.as_str() {
                ADDRESS => self.address = value.clone(),
                TOKEN => self.token = value.clone(),
                _ => return Do::Draw,
            },
            _ => {}
        }
        let action = match event {
            Event::Submitted { .. } => "sign-in",
            Event::Acted { action, .. } => action,
            Event::Clicked { id } => id,
            _ => return Do::Draw,
        };
        match action {
            "sign-in" if !sign_in.is_waiting() => sign_in.with_token(&self.address, &self.token),
            "back" => {
                sign_in.give_up();
                return Do::Back;
            }
            _ => {}
        }
        Do::Draw
    }

    pub fn tree(&self, sign_in: &SignIn) -> Tree {
        let state = sign_in.state();
        let waits = state.waits != Default::default();
        let mut children = vec![
            text(
                "title",
                TextStyle::Title,
                tr!("用长期访问令牌登录", "Sign In with an Access Token"),
            ),
            text("hint", TextStyle::Hint, &HINT),
            text(
                "address-name",
                TextStyle::Body,
                tr!("Home Assistant 的地址", "Home Assistant address"),
            ),
            field(ADDRESS, &self.first, &EXAMPLE, false),
            text(
                "token-name",
                TextStyle::Body,
                tr!("长期访问令牌", "Long-lived access token"),
            ),
            field(
                TOKEN,
                "",
                tr!("贴在这里，不会显示出来", "Paste it here. It won’t be shown"),
                true,
            ),
        ];
        if let Some(wrong) = &state.wrong {
            children.push(text("wrong", TextStyle::Body, wrong));
        }
        if waits {
            children.push(node("coming", Kind::Progress { value: None }));
        }
        let action = |id: &str, label: &str, shortcut: &str, enabled| Action {
            id: id.into(),
            label: label.into(),
            shortcut: shortcut.into(),
            enabled,
            danger: false,
        };
        let sign_in = if waits {
            tr!("正在连接…", "Connecting…")
        } else {
            tr!("登录", "Sign In")
        };
        let actions = vec![
            action("sign-in", sign_in, "", !waits),
            action("back", tr!("返回", "Back"), "ctrl+u", true),
        ];
        children.push(node("actions", Kind::Actions { actions }));
        Tree {
            root: node("all", Kind::Column { children }),
        }
    }
}

fn node(id: &str, kind: Kind) -> Node {
    let id = id.into();
    Node { id, kind }
}

fn text(id: &str, style: TextStyle, text: &str) -> Node {
    let text = text.into();
    node(id, Kind::Text { text, style })
}

fn field(id: &str, value: &str, placeholder: &str, masked: bool) -> Node {
    let kind = Kind::TextField {
        value: value.into(),
        placeholder: placeholder.into(),
        masked,
    };
    node(id, kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::house::{House, MADE};
    use crate::sign_in::tests::{until, ways};

    #[test]
    fn the_token_is_hidden_and_never_told_again() {
        let house = House::new();
        let made = MADE.replace(' ', "-");
        house.state().made = Some(made.clone());
        let sign_in = SignIn::new(ways(Vec::new(), None).0, || ());
        let mut page = Page::new("192.168.1.5");
        let change = |id: &str, value: &str| Event::Changed {
            id: id.into(),
            value: value.into(),
        };
        page.event(&change(ADDRESS, &house.address.to_string()), &sign_in);
        page.event(&change(TOKEN, "wrong-token-that-is-long-enough"), &sign_in);
        let act = |action: &str| Event::Acted {
            id: "actions".into(),
            action: action.into(),
        };
        page.event(&act("sign-in"), &sign_in);
        until(&sign_in, |s| s.waits == Default::default());
        let seen = |page: &Page| {
            let tree = page.tree(&sign_in);
            tree.check().unwrap();
            let Some(Kind::TextField { value, masked, .. }) = tree.find(TOKEN).map(|n| &n.kind)
            else {
                panic!("no field")
            };
            assert!(value.is_empty() && *masked);
            serde_json::to_string(&tree).unwrap()
        };
        let shown = seen(&page);
        assert!(shown.contains("没有接受") && !shown.contains("wrong-token"));
        let submitted = Event::Submitted {
            id: TOKEN.into(),
            value: made.clone(),
        };
        assert_eq!(page.event(&submitted, &sign_in), Do::Draw);
        until(&sign_in, |s| s.waits == Default::default());
        assert!(!seen(&page).contains(&made));
        assert!(sign_in.take().is_some());
        assert_eq!(page.event(&act("back"), &sign_in), Do::Back);
    }
}
