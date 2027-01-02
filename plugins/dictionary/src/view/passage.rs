//! The page of a passage that is translated, and what is set for it.

use ai_line::cli::{self, Lost};
use ai_line::who::Who;
use ft_plugin_guest::core::settings::{self, Group, Value};
use ft_plugin_guest::core::ui::{Action, Kind, ListRow, Node, RowButton, TextStyle};

use super::{action, hint, line, node, row, text, Part, Scene, MOST_GIST};
use crate::chosen::Chosen;
use crate::kept::Kept;
use crate::kinds::Lang;
use crate::panel::{Fault, Shown};
use crate::passage::Way;
use crate::translate::{self, By, Shape, To, TONES};

/// What is longer is read as a text, and not as a line in large letters.
const LARGE: usize = 200;
/// Characters of one text component.
const PIECE: usize = 4_000;
/// What [`settings_rows`] has for whoever there is.
const AUTO: &str = "auto";

fn tone(at: usize, lang: Lang) -> &'static str {
    match at {
        0 => lang.say("一般", "Neutral"),
        1 => lang.say("随意一点", "Casual"),
        _ => lang.say("正式一点", "Formal"),
    }
}

pub(super) fn page(scene: &Scene, shown: &Shown, looks: bool) -> Part {
    let lang = scene.lang;
    let (to, who) = (shown.ask.to.name(lang), shown.by.who().name());
    let (texts, whole) = (&shown.said.texts, shown.said.whole);
    let state = if let Some(fault) = &shown.fault {
        why(fault, shown.by, lang)
    } else if shown.cut {
        lang.say(
            format!("{who} 没有写完，后面的没有了"),
            format!("{who} stopped before the end. The rest is missing"),
        )
    } else if shown.runs && texts.is_empty() {
        lang.say(
            format!("{who} 正在翻译成{to}…"),
            format!("{who} is translating into {to}…"),
        )
    } else if shown.runs || shown.done {
        lang.say(
            format!("{to}，由 {who} 翻译"),
            format!("{to}, translated by {who}"),
        )
    } else {
        lang.say(
            format!("按 Enter 把这段文字发给 {who}，翻译成{to}"),
            format!("Press Enter to send this text to {who} and translate it into {to}"),
        )
    };
    let mut lines = vec![hint("under", &state)];
    let tones =
        shown.ask.shape() == Shape::Tones && (texts.len() > 1 || shown.runs && !texts.is_empty());
    if tones {
        let options = (0..TONES)
            .filter(|at| shown.runs || *at < texts.len())
            .map(|at| RowButton {
                id: at.to_string(),
                label: tone(at, lang).into(),
            });
        lines.push(node(
            "tone",
            Kind::Choice {
                label: String::new(),
                options: options.collect(),
                chosen: shown.tone.to_string(),
                enabled: true,
                // Nothing is typed any more, and the caret is at the end.
                arrows: true,
            },
        ));
    }
    for (at, said) in texts.iter().enumerate() {
        if tones {
            lines.push(hint(&format!("name{at}"), tone(at, lang)));
        }
        let large = at == shown.tone && said.chars().count() <= LARGE;
        let style = if large {
            TextStyle::Title
        } else {
            TextStyle::Body
        };
        lines.extend(pieces(&format!("said{at}"), style, said));
    }
    if !shown.said.words.is_empty() {
        lines.push(node("line", Kind::Divider));
        lines.push(hint(
            "about",
            lang.say(
                "文中的词，点一下看词典",
                "Words in the text. Click one to look it up",
            ),
        ));
        let words = shown.said.words.iter();
        let rows: Vec<ListRow> = words
            .map(|w| row(&w.term, &line(&w.meaning, MOST_GIST), "", None))
            .collect();
        lines.push(node("words", Kind::List { rows }));
    }
    (lines, actions(scene, shown, shown.tone < whole, looks))
}

/// `text` whole, whatever its length.
fn pieces(id: &str, style: TextStyle, said: &str) -> Vec<Node> {
    let chars: Vec<char> = said.chars().collect();
    let many = chars.chunks(PIECE).enumerate();
    many.map(|(at, piece)| {
        let id = if at == 0 {
            id.to_string()
        } else {
            format!("{id}.{at}")
        };
        text(&id, style, &piece.iter().collect::<String>())
    })
    .collect()
}

/// `ready`: the way that is chosen is there as a whole.
fn actions(scene: &Scene, shown: &Shown, ready: bool, looks: bool) -> Vec<Action> {
    let lang = scene.lang;
    let to = |name: &str| lang.say(format!("翻译成{name}"), format!("Translate into {name}"));
    let mut actions = Vec::new();
    let take = || {
        let label = lang.say("复制译文", "Copy Translation");
        action("take", label, "ctrl+shift+c")
    };
    let give = || {
        let label = lang.say("贴回原处", "Paste Translation");
        action("give", label, "")
    };
    if ready {
        // What is for somebody else goes to where the person writes, and what is for them to read does not.
        match (shown.ask.way, scene.pastes) {
            (Way::Away, true) => actions.extend([give(), take()]),
            (Way::Home, true) => actions.extend([take(), give()]),
            _ => actions.push(take()),
        }
    } else if shown.runs {
        actions.push(Action {
            enabled: false,
            ..action("wait", lang.say("正在翻译…", "Translating…"), "")
        });
    } else if shown.fault.is_some() {
        actions.push(action("translate", lang.say("再试一次", "Try Again"), ""));
    } else {
        actions.push(action("translate", &to(shown.ask.to.name(lang)), ""));
    }
    actions.extend(shown.next.map(|next| {
        let name = next.name(lang);
        let label = lang.say(format!("换成{name}"), format!("Change to {name}"));
        action("next", &label, "ctrl+j")
    }));
    if shown.turns {
        let other = match shown.ask.way {
            Way::Home => Chosen::of(scene.kept).to(lang),
            Way::Away => To::own(lang),
        };
        actions.push(action("turn", &to(other.name(lang)), ""));
    }
    if shown.done {
        actions.push(action("anew", lang.say("重新翻译", "Translate Again"), ""));
    }
    if looks && scene.kept.online {
        let label = lang.say("联网查有道词典", "Look Up in Youdao Dictionary");
        actions.push(action("youdao", label, ""));
    }
    actions.extend(shown.others.iter().map(|by| {
        let label = lang.say(
            format!("改用{}翻译", named(*by, lang)),
            format!("Translate with {}", named(*by, lang)),
        );
        action(&format!("by.{}", by.id()), &label, "")
    }));
    actions
}

/// A maker, and how it is asked. In Chinese with the space that goes before a name in Latin letters.
fn named(by: By, lang: Lang) -> String {
    let who = by.who().name();
    match by {
        By::Program(_) => lang.say(format!(" {who} "), who.into()),
        By::Key(_) => lang.say(format!(" {who}（API 密钥）"), format!("{who} (API key)")),
    }
}

fn why(fault: &Fault, by: By, lang: Lang) -> String {
    let who = by.who();
    let (program, name) = (cli::name(who), who.name());
    let lost = match fault {
        Fault::Api(why) => return lang.say(&why.zh, &why.en).clone(),
        Fault::Lost(lost) => lost,
    };
    match lost {
        Lost::SignedOut => {
            let command = cli::command(who).unwrap_or_default();
            lang.say(
                format!("{program} 还没有登录：在终端运行 {command} 登录一次，再回来试"),
                format!("You’re not signed in to {program}. Run {command} in Terminal to sign in, then try again."),
            )
        }
        Lost::Spent => lang.say(
            format!("{name} 的额度暂时用完了：等它恢复，或按 Ctrl+K 换一家"),
            format!("You’ve reached your {name} usage limit for now. Wait until it resets, or press Ctrl+K to choose another AI."),
        ),
        Lost::Ended => lang.say(
            format!("{program} 没能启动，或中途退出了：把它更新到最新版再试"),
            format!("{program} couldn’t start or quit unexpectedly. Update it to the latest version, then try again."),
        ),
        Lost::Silent => lang.say(
            format!("等了很久，{program} 都没有反应：检查网络后再试"),
            format!("{program} isn’t responding. Check your internet connection, then try again."),
        ),
        Lost::Tools => lang.say(
            format!("{program} 想动用别的工具，已经停止：再试一次"),
            format!("{program} tried to use another tool, so it was stopped. Try again."),
        ),
        Lost::Said(words) if words.is_empty() => lang.say(
            format!("{program} 没有给出译文，也没有说明原因：再试一次"),
            format!("{program} didn’t return a translation and didn’t say why. Try again."),
        ),
        // In its own words.
        Lost::Said(words) => lang.say(
            format!("{program}：{words}"),
            format!("{program}: {words}"),
        ),
    }
}

/// Why a passage is not translated here, and what to do about it.
pub(super) fn nobody(off: bool, lang: Lang) -> Vec<Node> {
    let (first, then) = if off {
        (
            lang.say(
                "「翻译句子」现在关着，这段文字不会发送出去",
                "Translating sentences is turned off. This text isn’t sent anywhere",
            ),
            lang.say(
                "在「我的扩展」的「翻译」设置里可以打开",
                "Turn it on in the settings of Translate, in My Extensions",
            ),
        )
    } else {
        (
            lang.say(
                "翻译句子要有一家 AI，这台电脑上还没有找到",
                "Translating sentences needs an AI, and none was found on this PC",
            ),
            lang.say(
                "装好并登录 Claude Code、Codex 或 Grok CLI 中的一个，或者在「我的扩展」的「翻译」设置里填一个 API 密钥，再打开这里",
                "Install and sign in to Claude Code, Codex, or Grok CLI, or enter an API key in the settings of Translate, in My Extensions. Then open this again",
            ),
        )
    };
    vec![super::text_line(first), hint("ask", then)]
}

/// Who can be asked, for the page of the settings.
pub(crate) struct Askable {
    pub ways: Vec<By>,
    /// Whom it would be without a choice.
    pub first: Option<By>,
}

pub(super) fn settings_group(kept: &Kept, askable: &Askable, lang: Lang) -> Group {
    let chosen = Chosen::of(kept);
    let plain = |by: By| named(by, lang).trim().to_string();
    let auto = askable.first.map_or_else(
        || {
            lang.say("自动（还没有找到）", "Automatic (none found)")
                .into()
        },
        |by| {
            let name = plain(by);
            lang.say(format!("自动（{name}）"), format!("Automatic ({name})"))
        },
    );
    let mut options = vec![(AUTO.to_string(), auto)];
    options.extend(askable.ways.iter().map(|by| {
        let name = match by {
            By::Program(who) => {
                let program = cli::name(*who);
                lang.say(
                    format!("{}（{program} 登录的账号）", who.name()),
                    format!("{} (account signed in to {program})", who.name()),
                )
            }
            By::Key(_) => plain(*by),
        };
        (by.id(), name)
    }));
    let by = chosen
        .by
        .filter(|id| options.iter().any(|(one, _)| one == id));
    let keys: Vec<&str> = Who::ALL
        .into_iter()
        .filter(|who| kept.translate.key(*who).is_some())
        .map(Who::name)
        .collect();
    let keys = if keys.is_empty() {
        lang.say("没有", "None").to_string()
    } else {
        keys.join(lang.say("、", ", "))
    };
    let usual: Vec<&str> = Chosen::of(kept)
        .usual(lang)
        .iter()
        .map(|to| to.name(lang))
        .collect();
    let usual = super::line(&usual.join(lang.say("、", ", ")), 60);
    Group::titled(lang.say("翻译句子", "Sentences"))
        .toggle(
            "translate",
            lang.say("翻译句子", "Translate sentences"),
            chosen.on,
        )
        .list(
            "by",
            lang.say("谁来翻译", "Translate with"),
            &options,
            by.as_deref().unwrap_or(AUTO),
        )
        .enabled(chosen.on)
        .link("keys", lang.say("API 密钥", "API keys"), "keys", &keys)
        .link(
            "usual",
            lang.say("常用语言", "Usual languages"),
            "usual",
            &usual,
        )
        .toggle(
            "own",
            lang.say(
                "复制整句中文时，也在第一行提议翻译",
                "Offer to translate English sentences you copy",
            ),
            chosen.own,
        )
        .enabled(chosen.on)
        .note(lang.say(
            "按 Enter 才会把文字发给你选的那一家，译文不会保存。用程序里登录的账号翻译，算在你的订阅额度里。",
            "Your text is sent to the AI you choose only when you press Enter, and translations aren’t saved. With an account signed in to one of the programs, translating counts toward your plan.",
        ))
}

pub(super) fn settings_pages(page: settings::Page, kept: &Kept, lang: Lang) -> settings::Page {
    let keys = Who::ALL.into_iter().map(|who| key(kept, who, lang));
    let usual = Chosen::of(kept).usual(lang);
    let group = Group::new().note(lang.say(
        "翻译时按 Ctrl+J 在这几种语言之间换。外文翻译成中文不用选，会自己认出来。",
        "While translating, press Ctrl+J to go through these languages. Text in another language is recognized and translated into English.",
    ));
    let group = To::others(lang).fold(group, |group, to| {
        let id = format!("usual.{}", to.id);
        group.toggle(&id, to.name(lang), usual.contains(&to))
    });
    page.page("keys", lang.say("API 密钥", "API keys"), keys.collect())
        .page(
            "usual",
            lang.say("常用语言", "Usual languages"),
            vec![group],
        )
}

fn key(kept: &Kept, who: Who, lang: Lang) -> Group {
    let maker = match who {
        Who::Gemini => "Google",
        Who::Claude => "Anthropic",
        Who::ChatGpt => "OpenAI",
        Who::Grok => "xAI",
    };
    let model = who.model(translate::model(who));
    let (name, [zh, en]) = (model.name, model.price.both());
    let note = match who {
        Who::Gemini => lang.say(
            format!("文字会发给 {maker}，用 {name} 翻译。{zh}。用免费额度时，{maker} 会用这些文字改进它的产品。"),
            format!("Your text is sent to {maker} and translated by {name}. {en}. On the free tier, {maker} uses it to improve its products."),
        ),
        _ => lang.say(
            format!("文字会发给 {maker}，用 {name} 翻译。{zh}，和订阅分开计费。"),
            format!("Your text is sent to {maker} and translated by {name}. {en}, billed separately from a subscription."),
        ),
    };
    let named = match who {
        Who::ChatGpt => "OpenAI",
        Who::Grok => "xAI",
        who => who.name(),
    };
    Group::titled(named)
        .secret(
            &format!("key.{}", who.id()),
            lang.say("API 密钥", "API key"),
            kept.translate.key(who).is_some(),
            lang.say("贴上后按 Enter", "Paste it, then press Enter"),
        )
        .detail(lang.say("加密存在这台电脑", "Encrypted on this PC"))
        .row(
            &format!("get.{}", who.id()),
            lang.say("还没有密钥？", "Don’t have a key?"),
            settings::Kind::Button {
                label: lang.say("打开网页", "Open Website").into(),
                danger: false,
                busy: false,
                confirm: None,
            },
        )
        .note(&note)
}

/// Who the option of the settings names.
pub(crate) fn chosen_by(value: &Value) -> Option<Option<By>> {
    let Value::Chosen(id) = value else {
        return None;
    };
    Some(By::of(id))
}
