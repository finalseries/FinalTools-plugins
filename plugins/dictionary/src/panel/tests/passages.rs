//! What is translated as a whole.

use ai_line::cli::Lost;

use super::*;
use crate::translate::Shape;

const SENTENCE: &str = "It is safe to retry failed requests.";
const OWN: &str = "明天的会改到三点，你有空吗？";

impl Desk {
    /// With these programs on the computer.
    fn having(programs: &[Who], kept: &Kept) -> Desk {
        let mut desk = Desk::away(kept);
        *desk.rig.world.programs.lock().unwrap() = programs.to_vec();
        desk.open();
        desk
    }

    fn started(&self) -> Vec<Started> {
        self.rig.world.started.lock().unwrap().clone()
    }

    /// What all programs were asked so far.
    fn questions(&self) -> Vec<String> {
        let asked = |s: &Started| s.asked.lock().unwrap().clone();
        self.started().iter().flat_map(asked).collect()
    }

    /// The program that was started last tells something.
    fn told(&mut self, told: Told) -> bool {
        let number = self.started().last().expect("one runs").number;
        let wanted = self.rig.panel.told(number, told);
        self.take();
        wanted
    }

    fn says(&mut self, words: &str) {
        assert!(self.told(Told::Words(words.into())));
    }

    /// The row of the result list was chosen: the panel opens, and its text comes with Enter.
    fn chose(&mut self, text: &str) {
        let (data, answer) = (self.data(), Some(1));
        self.tell(ToPlugin::Close);
        self.open_from(data, answer);
        self.text(text);
        self.event(Event::Entered { text: text.into() });
    }

    fn row_for(&mut self, text: &str, from: AskFrom) -> Option<Answer> {
        self.rig.panel.answer(text, from)
    }

    fn ids(&self) -> Vec<&str> {
        self.actions().iter().map(|a| a.id.as_str()).collect()
    }
}

fn claude() -> Desk {
    Desk::having(&[Who::Claude], &Kept::default())
}

/// A sentence on its way out and one that came in, for the store's pictures: made up, and asked of nobody.
pub(super) fn for_the_store(lang: Lang) -> [(&'static str, Desk, &'static str); 2] {
    let texts = match lang {
        Lang::Chinese => [
            (
                "sentence",
                "明天的会改到三点，你有空吗？",
                "Tomorrow’s meeting has been moved to three. Are you free?\n=====\nWe’re moving tomorrow’s meeting to \
                 three. Does that work for you?\n=====\nTomorrow’s meeting has been rescheduled to three o’clock. Would \
                 you be available?",
            ),
            (
                "reading",
                "The deploy was throttled, but it is safe to retry the failed requests.",
                "部署被限流了，不过失败的请求可以放心重试。\n=====\ndeploy | 部署\nthrottle | 限流\nretry | 重试",
            ),
        ],
        Lang::English => [
            (
                "sentence",
                "Tomorrow’s meeting has been moved to three. Are you free?",
                "明天的会议改到三点了，你有空吗？\n=====\n明天的会挪到三点啦，你有空不？\n=====\n明天的会议已改至三点，\
                 请问您方便参加吗？",
            ),
            (
                "reading",
                "部署被限流了，不过失败的请求可以放心重试。",
                "The deployment was throttled, but the failed requests are safe to retry.\n=====\n部署 | deployment\n\
                 请求 | request\n重试 | to try again",
            ),
        ],
    };
    texts.map(|(name, text, said)| {
        let mut desk = Desk::away(&Kept::default());
        *desk.rig.world.programs.lock().unwrap() = vec![Who::Claude];
        desk.rig.panel.set_lang(lang);
        desk.open();
        desk.chose(text);
        desk.says(said);
        assert!(desk.told(Told::Done));
        (name, desk, text)
    })
}

#[test]
fn the_row_says_into_what_and_by_whom_and_enter_on_it_translates() {
    let mut desk = claude();
    let row = desk.row_for(OWN, AskFrom::Attached).unwrap();
    assert_eq!(
        (&*row.title, &*row.text, &*row.enter, row.offer),
        ("翻译成英文", "按 Enter 交给 Claude 翻译", "翻译", true)
    );
    let row = desk.row_for(SENTENCE, AskFrom::Keyword).unwrap();
    assert_eq!(row.title, "翻译成中文");
    assert!(desk.row_for(SENTENCE, AskFrom::Typed).is_none());
    assert!(desk.questions().is_empty(), "a row asks nobody");

    desk.chose(OWN);
    let questions = desk.questions();
    assert!(
        questions.len() == 1 && questions[0].contains(OWN),
        "{questions:?}"
    );
    assert_eq!(desk.reads("under"), "Claude 正在翻译成英文…");
    assert!(!desk.actions()[0].enabled);
    desk.says("The meeting is at three.\n==");
    assert_eq!(desk.reads("said0"), "The meeting is at three.");
    assert!(!desk.actions()[0].enabled, "it may still go on");
    // The first can be used while the others are written.
    desk.says("===\nWe’re on at three");
    assert_eq!(desk.label("give"), "贴回原处");
    desk.says("!\n=====\nPlease note the meeting is at three.");
    assert!(desk.told(Told::Done));
    assert_eq!(desk.reads("said2"), "Please note the meeting is at three.");
    desk.enter();
    desk.event(Event::Chosen {
        id: "tone".into(),
        option: "1".into(),
    });
    desk.enter();
    assert_eq!(
        desk.pasted,
        ["The meeting is at three.", "We’re on at three!"]
    );
    desk.act("take");
    assert_eq!(desk.copied(), ["We’re on at three!"]);
    assert!(desk.asked.is_empty(), "Youdao hears nothing of it");
    assert!(desk.seen_words().is_empty());
}

#[test]
fn nothing_is_sent_before_enter_in_the_panel() {
    let mut desk = claude();
    desk.text(SENTENCE);
    // It came by the keyword, where no row said what Enter does.
    desk.event(Event::Entered {
        text: SENTENCE.into(),
    });
    desk.wait(5000);
    assert_eq!(desk.started().len(), 1, "it is made ready");
    assert!(desk.questions().is_empty());
    assert!(desk
        .reads("under")
        .contains("按 Enter 把这段文字发给 Claude"));
    desk.enter();
    assert_eq!(desk.questions().len(), 1);
    // Enter again, and the same text again, ask for nothing more.
    desk.text(&format!("{SENTENCE} "));
    assert_eq!(desk.questions().len(), 1);
    desk.says("失败的请求可以放心重试。\n=====\nretry | 重试\nlove | 爱\n");
    assert!(desk.told(Told::Done));
    assert_eq!(desk.actions()[0].label, "复制译文");
    assert_eq!(desk.titles("words"), ["retry", "love"]);
    // A word of it opens in the dictionary, and the way back is to the translation.
    desk.click("words", "love");
    assert_eq!(desk.reads("word"), "love");
    desk.act("back");
    assert_eq!(desk.reads("said0"), "失败的请求可以放心重试。");
    // Going back to a text that was translated costs nothing.
    desk.text("love");
    desk.text(SENTENCE);
    assert_eq!(desk.reads("said0"), "失败的请求可以放心重试。");
    assert_eq!(desk.questions().len(), 1);
    desk.act("anew");
    assert_eq!(desk.questions().len(), 2);
}

#[test]
fn another_text_ends_what_is_being_written() {
    let mut desk = claude();
    desk.chose(SENTENCE);
    desk.says("失败");
    let first = desk.started()[0].number;
    desk.text("It is not safe to retry them.");
    assert!(!desk.rig.panel.told(first, Told::Words("的".into())));
    assert_eq!(desk.reads("said0"), "");
    assert_eq!(desk.questions().len(), 1, "that one waits for Enter");
    desk.enter();
    let started = desk.started();
    assert_eq!(started.len(), 2);
    desk.says("重试它们不安全。");
    desk.tell(ToPlugin::Close);
    assert!(!desk.rig.panel.told(started[1].number, Told::Done));
}

#[test]
fn one_key_changes_the_language_and_it_is_remembered() {
    let mut desk = claude();
    desk.chose(OWN);
    desk.says("The meeting is at three.");
    desk.told(Told::Done);
    assert_eq!(desk.label("next"), "换成日语");
    desk.act("next");
    assert_eq!(desk.questions().len(), 2);
    assert!(desk.questions()[1].contains("into Japanese."));
    desk.says("会議は三時です。");
    desk.told(Told::Done);
    desk.act("next");
    assert_eq!(desk.reads("said0"), "The meeting is at three.");
    assert_eq!(desk.questions().len(), 2);
    desk.act("next");
    // The next time it is Japanese from the start, also before the record is told.
    desk.tell(ToPlugin::Close);
    let row = desk.row_for(OWN, AskFrom::Attached).unwrap();
    assert_eq!(row.title, "翻译成日语");
    let clock = Box::new(Fake(desk.rig.world.clone()));
    let mut fresh = Panel::new(Host::default().remote(), clock, desk.rig.panel.books);
    let row = fresh.answer(OWN, AskFrom::Attached).unwrap();
    assert_eq!(row.title, "翻译成日语");
}

#[test]
fn a_text_in_two_languages_can_go_the_other_way() {
    let mut desk = claude();
    desk.text("请把 pull request 的标题改一下");
    assert_eq!(desk.actions()[0].label, "翻译成英文");
    desk.act("turn");
    assert_eq!(desk.actions()[0].label, "翻译成中文");
    assert!(desk.questions().is_empty());
    desk.enter();
    assert!(desk.questions()[0].contains("into Simplified Chinese"));
    desk.text(OWN);
    assert!(!desk.ids().contains(&"turn"));
}

#[test]
fn why_it_failed_is_said_and_another_is_asked_only_when_the_person_says_so() {
    let mut desk = Desk::having(&[Who::Claude, Who::ChatGpt], &Kept::default());
    desk.chose(SENTENCE);
    assert!(!desk.told(Told::Lost(Lost::SignedOut)));
    assert!(desk.reads("under").contains("在终端运行 claude 登录一次"));
    assert_eq!(desk.actions()[0].label, "再试一次");
    desk.wait(5000);
    assert_eq!(desk.questions().len(), 1);
    desk.act("by.program.chatgpt");
    assert_eq!(desk.started().last().unwrap().who, Who::ChatGpt);
    assert_eq!(desk.questions().len(), 2);
    desk.says("失败的请求可以放心重试。");
    desk.told(Told::Done);
    // The one nobody is signed in to is not the first any more, until the person says so.
    desk.tell(ToPlugin::Close);
    let row = desk.row_for(SENTENCE, AskFrom::Attached).unwrap();
    assert!(row.text.contains("ChatGPT"), "{}", row.text);
    desk.settings();
    desk.set("by", Value::Chosen("program.claude".into()));
    let row = desk.row_for(SENTENCE, AskFrom::Attached).unwrap();
    assert!(row.text.contains("Claude"), "{}", row.text);

    for (why, says) in [
        (Lost::Spent, "额度暂时用完"),
        (Lost::Ended, "更新到最新版"),
        (Lost::Silent, "检查网络"),
        (Lost::Tools, "已经停止"),
        (Lost::Said("Bad day".into()), "Claude Code：Bad day"),
    ] {
        let mut desk = claude();
        desk.chose(SENTENCE);
        desk.told(Told::Lost(why));
        assert!(
            desk.reads("under").contains(says),
            "{}",
            desk.reads("under")
        );
        desk.enter();
        assert_eq!(desk.questions().len(), 2);
    }
    // An answer with nothing in it is none.
    let mut desk = claude();
    desk.chose(SENTENCE);
    desk.told(Told::Done);
    assert!(desk.reads("under").contains("没有给出译文"));
}

#[test]
fn a_program_that_does_not_start_is_not_started_over_and_over() {
    let mut desk = claude();
    desk.text(SENTENCE);
    assert!(!desk.told(Told::Lost(Lost::Ended)));
    desk.text(OWN);
    desk.text(SENTENCE);
    assert_eq!(desk.started().len(), 1);
    desk.enter();
    assert_eq!((desk.started().len(), desk.questions().len()), (2, 1));
}

#[test]
fn a_program_is_asked_only_so_often() {
    let mut desk = claude();
    for n in 0..8 {
        desk.text(&format!("It is safe to retry {n} requests."));
        desk.enter();
        desk.says("可以。");
        desk.told(Told::Done);
    }
    assert_eq!(desk.questions().len(), 8);
    assert_eq!(desk.started().len(), 2);
}

#[test]
fn with_a_key_it_is_asked_over_the_net() {
    let mut kept = Kept::default();
    kept.translate.set_key(Who::Claude, "sk-ant-api03-secret");
    let mut desk = Desk::with(&kept);
    desk.chose(SENTENCE);
    assert_eq!(desk.urls(), ["https://api.anthropic.com/v1/messages"]);
    let body = r#"{"content":[{"type":"text","text":"可以放心重试。\n=====\nretry | 重试"}],"stop_reason":"end_turn"}"#;
    desk.answer("messages", body);
    assert_eq!(desk.reads("said0"), "可以放心重试。");
    assert_eq!(desk.titles("words"), ["retry"]);
    assert!(desk.started().is_empty());

    desk.text("It is not safe to retry them.");
    desk.enter();
    desk.fail("messages");
    assert!(desk.reads("under").contains("连不上 Claude"));
    desk.enter();
    let request = desk.request("messages");
    let outcome = HttpOutcome::Response {
        status: 401,
        headers: vec![],
    };
    desk.tell_with(ToPlugin::Http { request, outcome }, b"{}");
    assert!(
        desk.reads("under").contains("密钥无效"),
        "{}",
        desk.reads("under")
    );
}

#[test]
fn without_anybody_to_ask_a_copied_text_has_no_row() {
    let mut desk = Desk::new();
    assert!(desk.row_for(SENTENCE, AskFrom::Attached).is_none());
    assert!(desk.row_for(OWN, AskFrom::Attached).is_none());
    let row = desk.row_for(OWN, AskFrom::Keyword).unwrap();
    assert_eq!((&*row.title, &*row.enter), ("翻译成英文", "怎么设置"));
}

#[test]
fn what_is_switched_off_is_off_at_once() {
    let mut desk = claude();
    desk.text(SENTENCE);
    desk.settings();
    desk.set("translate", Value::On(false));
    assert!(desk.reads("said").contains("「翻译句子」现在关着"));
    for from in [AskFrom::Attached, AskFrom::Keyword] {
        assert!(desk.row_for(SENTENCE, from).is_none());
    }
    desk.set("translate", Value::On(true));
    assert_eq!(desk.actions()[0].label, "翻译成中文");
    desk.set("own", Value::On(false));
    assert!(desk.row_for(OWN, AskFrom::Attached).is_none());
    assert!(desk.row_for(OWN, AskFrom::Keyword).is_some());
    assert!(desk.row_for(SENTENCE, AskFrom::Attached).is_some());

    // Who had nothing sent before has nothing sent by this either, before the record is told and after.
    let mut kept = Kept::default();
    kept.online = false;
    let mut desk = Desk::away(&kept);
    *desk.rig.world.programs.lock().unwrap() = vec![Who::Claude];
    desk.rig.world.offline.store(true, Ordering::Relaxed);
    assert!(desk.row_for(SENTENCE, AskFrom::Attached).is_none());
    desk.open();
    desk.text(SENTENCE);
    assert!(desk.started().is_empty());
    assert!(desk.row_for(SENTENCE, AskFrom::Attached).is_none());
}

#[test]
fn keys_and_languages_are_set_in_the_settings() {
    let mut desk = Desk::new();
    desk.settings();
    let wrong = Value::Text("sk-proj-abcdefgh".into());
    desk.set("key.claude", wrong);
    let trouble = desk.page.as_ref().unwrap().trouble.clone().unwrap();
    assert!(trouble.text.contains("OpenAI API 密钥"), "{trouble:?}");
    desk.set("key.claude", Value::Text(" sk-ant-api03-abc ".into()));
    assert_eq!(
        desk.kept().translate.key(Who::Claude),
        Some("sk-ant-api03-abc")
    );
    let row = desk.row_for(SENTENCE, AskFrom::Attached).unwrap();
    assert!(row.text.contains("Claude"));
    desk.set("key.claude", Value::Text(String::new()));
    assert!(desk.row_for(SENTENCE, AskFrom::Attached).is_none());

    desk.set("usual.fr", Value::On(true));
    desk.set("usual.en", Value::On(false));
    desk.set("usual.ja", Value::On(false));
    assert_eq!(desk.kept().translate.usual, ["fr"]);
    desk.set("usual.fr", Value::On(false));
    assert!(desk.page.as_ref().unwrap().trouble.is_some());
    assert_eq!(desk.kept().translate.usual, ["fr"]);
    desk.set("key.gemini", Value::Text("AIzaSy0123456789".into()));
    let row = desk.row_for(OWN, AskFrom::Attached).unwrap();
    assert_eq!(row.title, "翻译成法语");
}

#[test]
fn what_may_be_an_expression_can_go_to_the_dictionary_instead() {
    let mut desk = claude();
    desk.text("deep fake");
    assert_eq!(desk.actions()[0].label, "翻译成中文");
    desk.wait(5000);
    assert!(desk.urls().is_empty());
    desk.act("youdao");
    assert_eq!(desk.urls(), ["https://youdao.test/?q=deep+fake"]);
    desk.act("back");
    assert_eq!(desk.actions()[0].label, "翻译成中文");
    // A word is a word, and so is short Chinese.
    for word in ["love", "deepfake", "猫"] {
        desk.text(word);
        assert!(!desk.ids().contains(&"translate"), "{word}");
    }
}

#[test]
fn a_long_text_is_shown_whole() {
    let mut desk = claude();
    let text = SENTENCE.repeat(200);
    desk.chose(&text);
    let said = "译".repeat(9_000);
    desk.says(&said);
    desk.told(Told::Done);
    let shown = ["said0", "said0.1", "said0.2"]
        .map(|id| desk.reads(id))
        .concat();
    assert_eq!(shown, said);
    let ask = crate::translate::Ask {
        text,
        way: Way::Home,
        to: crate::translate::To::own(Lang::Chinese),
        lang: Lang::Chinese,
    };
    assert_eq!(ask.shape(), Shape::Plain);
    // More than FinalTools pastes is copied.
    desk.act("give");
    assert!(desk.pasted.is_empty() && desk.copied() == [said]);
}

#[test]
fn all_of_it_is_in_english_too() {
    let mut desk = Desk::having(&[Who::Claude, Who::Grok], &Kept::default());
    desk.rig.panel.set_lang(Lang::English);
    desk.take();
    let row = desk.row_for(OWN, AskFrom::Attached).unwrap();
    assert_eq!(
        (&*row.title, &*row.text, &*row.enter),
        (
            "Translate into English",
            "Press Enter to translate with Claude",
            "Translate"
        )
    );
    let row = desk.row_for(SENTENCE, AskFrom::Attached).unwrap();
    assert_eq!(row.title, "Translate into Chinese");
    desk.text(SENTENCE);
    all_english(&desk, &[]);
    desk.enter();
    assert!(desk.questions()[0].contains("into Simplified Chinese"));
    all_english(&desk, &[]);
    desk.says("失败的请求可以放心重试。\n=====\n重试没事\n=====\n请放心重试");
    desk.told(Told::Done);
    all_english(
        &desk,
        &["失败的请求可以放心重试。", "重试没事", "请放心重试"],
    );
    for why in [
        Lost::SignedOut,
        Lost::Spent,
        Lost::Ended,
        Lost::Silent,
        Lost::Tools,
        Lost::Said(String::new()),
    ] {
        desk.text("It is not safe to retry them.");
        desk.enter();
        desk.told(Told::Lost(why));
        all_english(&desk, &[]);
        desk.text("");
    }
    desk.settings();
    desk.set("key.gemini", Value::Text("AIzaSy0123456789".into()));
    let page = desk.rig.panel.settings();
    page.check(0).unwrap();
    let all = serde_json::to_string(&page).unwrap();
    assert!(!all.contains(crate::terms::han), "{all}");
}

#[test]
fn what_an_earlier_program_still_tells_is_not_taken_for_the_next_ones() {
    let mut desk = claude();
    desk.chose(SENTENCE);
    let first = desk.started()[0].number;
    // Closed in the middle of it, and opened again at once.
    desk.chose(SENTENCE);
    let started = desk.started();
    assert_eq!(started.len(), 2);
    assert_ne!(started[1].number, first);
    assert!(!desk.rig.panel.told(first, Told::Words("旧的".into())));
    assert!(!desk.rig.panel.told(first, Told::Lost(Lost::SignedOut)));
    desk.says("失败的请求可以放心重试。");
    assert_eq!(desk.reads("said0"), "失败的请求可以放心重试。");
}

#[test]
fn another_chosen_in_the_settings_meanwhile_leaves_nothing_hanging() {
    let mut desk = Desk::having(&[Who::Claude, Who::ChatGpt], &Kept::default());
    desk.settings();
    desk.chose(SENTENCE);
    desk.says("失败");
    desk.set("by", Value::Chosen("program.chatgpt".into()));
    desk.set("by", Value::Chosen("program.claude".into()));
    // Nobody is at it any more, and Enter asks again.
    assert!(desk.actions()[0].enabled);
    assert_eq!(desk.questions().len(), 1);
    desk.enter();
    assert_eq!(desk.questions().len(), 2);
    desk.says("失败的请求可以放心重试。");
    desk.told(Told::Done);
    assert_eq!(desk.reads("said0"), "失败的请求可以放心重试。");
}

#[test]
fn a_program_that_waits_has_no_say_in_what_an_api_was_asked() {
    let mut desk = claude();
    desk.settings();
    desk.set("key.gemini", Value::Text("AIzaSy0123456789".into()));
    desk.text(SENTENCE);
    let waits = desk.started().last().unwrap().number;
    desk.act("by.key.gemini");
    assert!(desk.questions().is_empty());
    assert!(!desk.rig.panel.told(waits, Told::Lost(Lost::SignedOut)));
    desk.take();
    assert!(!desk.actions()[0].enabled, "the API is still at it");

    // Without its key it is nobody to ask.
    desk.set("key.gemini", Value::Text(String::new()));
    assert!(desk.reads("under").contains("Claude"));
    desk.enter();
    assert_eq!(desk.questions().len(), 1);
}

#[test]
fn a_program_made_ready_while_an_api_is_at_it_does_not_answer_for_it() {
    let mut desk = claude();
    desk.settings();
    desk.set("key.gemini", Value::Text("AIzaSy0123456789".into()));
    desk.set("by", Value::Chosen("key.gemini".into()));
    desk.text(SENTENCE);
    desk.enter();
    assert!(!desk.actions()[0].enabled);
    // The program is started for the next time, and has nothing to say of this one.
    desk.set("by", Value::Chosen("program.claude".into()));
    assert!(desk.told(Told::Done));
    assert!(!desk.told(Told::Lost(Lost::Ended)));
    desk.set("by", Value::Chosen("key.gemini".into()));
    assert!(!desk.actions()[0].enabled, "the API is still at it");
}
