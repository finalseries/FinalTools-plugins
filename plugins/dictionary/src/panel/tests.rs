use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use ft_plugin_guest::core::settings::Page as Settings;
use ft_plugin_guest::core::ui::{Action, Kind, ListRow, Node, TextStyle};
use ft_plugin_guest::{deliver, sent, Host, Plugin};

use super::*;
use crate::kinds::{Example, Sense, Word};
use ai_line::shot::Shot;

mod passages;

fn en(word: &str) -> Term {
    Term::new(word, Tongue::English)
}

#[derive(Default)]
struct World {
    millis: AtomicU64,
    copied: Mutex<Vec<String>>,
    browsed: Mutex<Vec<String>>,
    played: Mutex<Vec<Vec<u8>>>,
    offline: AtomicBool,
    jotted: Mutex<Option<Chosen>>,
    programs: Mutex<Vec<Who>>,
    /// Those that run, and those that did.
    started: Mutex<Vec<Started>>,
}

/// A program, and what it was asked.
#[derive(Clone)]
struct Started {
    number: u32,
    who: Who,
    asked: Arc<Mutex<Vec<String>>>,
}

struct Asks(Arc<Mutex<Vec<String>>>);

impl Live for Asks {
    fn ask(&self, question: String, _: Option<Arc<Shot>>) {
        self.0.lock().unwrap().push(question);
    }
}

struct Fake(Arc<World>);

impl Desktop for Fake {
    fn copy(&self, text: &str) -> bool {
        self.0.copied.lock().unwrap().push(text.into());
        true
    }
    fn browse(&self, url: &str) -> bool {
        self.0.browsed.lock().unwrap().push(url.into());
        true
    }
    fn play(&self, mp3: &[u8]) {
        self.0.played.lock().unwrap().push(mp3.into());
    }
    fn hush(&self) {}
    fn now(&self) -> u64 {
        1_798_675_509
    }
    fn east(&self) -> i64 {
        8 * 3600
    }
    fn millis(&self) -> u64 {
        self.0.millis.load(Ordering::Relaxed)
    }
    fn is_offline(&self) -> bool {
        self.0.offline.load(Ordering::Relaxed)
    }
    fn set_offline(&self, off: bool) {
        self.0.offline.store(off, Ordering::Relaxed);
    }
    fn jotted(&self) -> Option<Chosen> {
        self.0.jotted.lock().unwrap().clone()
    }
    fn jot(&self, chosen: &Chosen) {
        *self.0.jotted.lock().unwrap() = Some(chosen.clone());
    }
    fn programs(&self) -> Vec<Who> {
        self.0.programs.lock().unwrap().clone()
    }
    fn start(&self, number: u32, who: Who, _: Duration) -> Box<dyn Live> {
        let asked = Arc::<Mutex<Vec<String>>>::default();
        let started = Started {
            number,
            who,
            asked: asked.clone(),
        };
        self.0.started.lock().unwrap().push(started);
        Box::new(Asks(asked))
    }
}

fn sense(part: &str, text: &str) -> Sense {
    Sense {
        part: part.into(),
        text: text.into(),
    }
}

fn japanese(term: &Term) -> Option<Entry> {
    let (word, kana, tone, text) = match term.text.as_str() {
        "手紙" => ("手紙", "てがみ", "0", "信"),
        "猫" | "ねこ" => ("猫", "ねこ", "1", "猫"),
        "橋" => ("橋", "はし", "2", "桥"),
        "箸" => ("箸", "はし", "1", "筷子"),
        "食べる" | "食べた" => ("食べる", "たべる", "2", "吃"),
        _ => return None,
    };
    let form = (term.text == "食べた").then(|| term.text.clone());
    Some(Entry {
        word: word.into(),
        tongue: Tongue::Japanese,
        form,
        kana: kana.into(),
        tone: tone.into(),
        senses: vec![sense("名", text)],
        ..Entry::default()
    })
}

fn look(term: &Term, _: Lang) -> Option<Entry> {
    match term.tongue {
        Tongue::English => known(&term.text),
        Tongue::Japanese => japanese(term),
        Tongue::Chinese => None,
    }
}

fn known(word: &str) -> Option<Entry> {
    let (word, form, us, senses) = match word {
        "love" => (
            "love",
            None,
            "lʌv",
            vec![sense("n.", "爱"), sense("vt.", "爱")],
        ),
        "lovely" => ("lovely", None, "", vec![sense("a.", "可爱的")]),
        "go" => ("go", None, "ɡoʊ", vec![sense("v.", "去")]),
        "went" => ("go", Some("went".into()), "ɡoʊ", vec![sense("v.", "去")]),
        "idempotent" => ("idempotent", None, "", vec![sense("", "[计] 幂等")]),
        "quota" => ("quota", None, "", vec![sense("n.", "配额")]),
        "everywhere" => ("everywhere", None, "", vec![sense("adv.", "到处")]),
        _ => return None,
    };
    Some(Entry {
        word: word.into(),
        form,
        us: us.into(),
        senses,
        ..Entry::default()
    })
}

fn read(text: &str, _: Lang) -> Asked {
    let entry = |word| known(word).unwrap();
    match text {
        "" => Asked::Nothing,
        "isIdempotent" => Asked::Parts(vec![entry("idempotent")]),
        "quota_love" => Asked::Parts(vec![entry("quota"), entry("love"), entry("quota")]),
        _ if known(text).is_some() => Asked::Known(entry(text)),
        "はし" => {
            let entry = |word| japanese(&Term::new(word, Tongue::Japanese)).unwrap();
            Asked::Parts(vec![entry("橋"), entry("箸")])
        }
        _ if text.contains(crate::japanese::kana) => {
            let entry = japanese(&Term::new(text, Tongue::Japanese));
            entry.map_or(Asked::Unknown(text.into()), Asked::Known)
        }
        _ if !text.is_ascii() => Asked::Chinese(text.into()),
        "deep fake" => Asked::Unknown(text.into()),
        _ if text.contains([' ', '1']) => Asked::Other,
        _ => Asked::Unknown(text.into()),
    }
}

/// The body says for which word it is.
fn found(body: &[u8], tongue: Tongue) -> Option<Found> {
    let entry = |word: &str, us: &str, senses| {
        Some(Entry {
            word: word.into(),
            us: us.into(),
            senses,
            ..Entry::default()
        })
    };
    let examples = |english: &str| {
        vec![Example {
            text: english.into(),
            chinese: "例句".into(),
        }]
    };
    let english = |words: &[&str]| {
        let word = |w: &&str| Word {
            word: (*w).into(),
            ..Word::default()
        };
        words.iter().map(word).collect()
    };
    Some(match body {
        b"love" => Found {
            entry: entry(
                "love",
                "other",
                vec![sense("v.", "热爱"), sense("adj.", "网上的")],
            ),
            examples: examples("I *love* it"),
            ..Found::default()
        },
        b"deepfake" => Found {
            entry: entry("deepfake", "ˈdiːpfeɪk", vec![sense("n.", "深度伪造")]),
            ..Found::default()
        },
        b"zh" => Found {
            words: english(&["ubiquitous", "everywhere", "ubiquitous", "be all over"]),
            ..Found::default()
        },
        b"ja" => Found {
            words: english(&["好き", "猫"]),
            ..Found::default()
        },
        b"neko" => Found {
            entry: Some(Entry {
                word: "猫".into(),
                tongue,
                kana: "ねこ".into(),
                senses: vec![sense("名", "网上的")],
                ..Entry::default()
            }),
            examples: examples("猫がいる。"),
            ..Found::default()
        },
        b"nothing" => Found::default(),
        _ => return None,
    })
}

struct Rig {
    panel: Panel,
    world: Arc<World>,
}

impl Default for Rig {
    fn default() -> Rig {
        let world = Arc::<World>::default();
        let books = Books {
            read,
            look,
            only: |text| text == "手紙",
            url: |term| {
                let q = &term.text;
                match term.tongue {
                    Tongue::Japanese => {
                        format!("https://youdao.test/?ja={}", crate::youdao::encoded(q))
                    }
                    _ if q.is_ascii() => format!("https://youdao.test/?q={}", q.replace(' ', "+")),
                    _ => "https://youdao.test/?q=zh".into(),
                }
            },
            found,
            voice: |word, voice| match voice {
                Voice::English(accent) => format!("https://youdao.test/{accent:?}/{word}"),
                Voice::Japanese => {
                    format!("https://youdao.test/ja/{}", crate::youdao::encoded(word))
                }
                Voice::Chinese => {
                    format!("https://youdao.test/zh/{}", crate::youdao::encoded(word))
                }
            },
        };
        let remote = Host::default().remote();
        let panel = Panel::new(remote, Box::new(Fake(world.clone())), books);
        Rig { panel, world }
    }
}

/// As `lib.rs` hands them on.
impl Plugin for Rig {
    fn handle(&mut self, message: ToPlugin, payload: &[u8], _: &mut Host) {
        self.panel.hear(message, payload);
    }
    fn settings_open(&mut self, record: Option<RecordOutcome>, bytes: &[u8], _: &mut Host) {
        self.panel.settings_open(record, bytes);
    }
    fn settings(&mut self, _: &mut Host) -> Settings {
        self.panel.settings()
    }
    fn changed(&mut self, id: &str, value: Value, _: &mut Host) -> Result<(), String> {
        self.panel.changed(id, &value)
    }
    fn settings_closed(&mut self, _: &mut Host) {
        self.panel.settings_closed();
    }
}

/// The host's side: what it was sent, as far as a test asks for it.
struct Desk {
    rig: Rig,
    tree: Option<Tree>,
    trees: usize,
    asked: Vec<(RequestId, String)>,
    /// How many of `asked` were looked at.
    seen: usize,
    record: Vec<u8>,
    saves: Vec<RequestId>,
    files: Vec<(RequestId, String, Vec<u8>)>,
    said: Vec<String>,
    page: Option<Settings>,
    reveals: usize,
    closes: usize,
    pasted: Vec<String>,
}

impl Desk {
    /// Nothing is open yet.
    fn away(kept: &Kept) -> Desk {
        sent();
        Desk {
            rig: Rig::default(),
            tree: None,
            trees: 0,
            asked: vec![],
            seen: 0,
            record: kept.record(),
            saves: vec![],
            files: vec![],
            said: vec![],
            page: None,
            reveals: 0,
            closes: 0,
            pasted: vec![],
        }
    }

    fn with(kept: &Kept) -> Desk {
        let mut desk = Desk::away(kept);
        desk.open();
        desk
    }

    fn new() -> Desk {
        Desk::with(&Kept::default())
    }

    fn data(&self) -> Option<RecordOutcome> {
        let size = self.record.len() as u64;
        Some(RecordOutcome::Data { size })
    }

    fn open(&mut self) {
        self.open_as(self.data());
    }

    fn open_as(&mut self, record: Option<RecordOutcome>) {
        self.open_from(record, None);
    }

    /// `answer`: Enter was pressed on its row of the result list.
    fn open_from(&mut self, record: Option<RecordOutcome>, answer: Option<u32>) {
        let message = ToPlugin::Open {
            api: 2,
            record,
            app: None,
            account: None,
            answer,
        };
        let payload = self.record.clone();
        self.tell_with(message, &payload);
    }

    fn tell(&mut self, message: ToPlugin) {
        self.tell_with(message, &[]);
    }

    fn tell_with(&mut self, message: ToPlugin, payload: &[u8]) {
        deliver(&mut self.rig, message, payload);
        self.take();
    }

    fn take(&mut self) {
        for (message, payload) in sent() {
            message.check(payload.len()).expect("the host takes it");
            match message {
                FromPlugin::Ui { tree } => {
                    tree.check().unwrap();
                    self.tree = Some(tree);
                    self.trees += 1;
                }
                FromPlugin::Http { request, url, .. } => self.asked.push((request, url)),
                FromPlugin::Save { request } => {
                    self.record = payload;
                    self.saves.push(request);
                }
                FromPlugin::Write { request, name, .. } => {
                    self.files.push((request, name, payload));
                }
                FromPlugin::Notify { text, .. } => self.said.push(text),
                FromPlugin::Settings { page, .. } => {
                    page.check(0).unwrap();
                    self.page = Some(*page);
                }
                FromPlugin::Reveal { .. } => self.reveals += 1,
                FromPlugin::Close => self.closes += 1,
                FromPlugin::Paste => self.pasted.push(String::from_utf8(payload).unwrap()),
                other => panic!("{other:?}"),
            }
        }
    }

    fn text(&mut self, text: &str) {
        self.tell(ToPlugin::Input { text: text.into() });
    }

    fn event(&mut self, event: Event) {
        self.tell(ToPlugin::Event { event });
    }

    /// Enter in the input box, or an action of the menu. The host lets no other through.
    fn act(&mut self, action: &str) {
        let id = "actions".to_string();
        let action = action.to_string();
        let tree = self.tree.as_ref().unwrap();
        assert!(tree.acts(&id, &action), "{action}: {:?}", self.actions());
        self.event(Event::Acted { id, action });
    }

    fn enter(&mut self) {
        let first = self.actions()[0].id.clone();
        self.act(&first);
    }

    fn click(&mut self, list: &str, word: &str) {
        let row = self.row(list, word);
        self.event(Event::RowClicked {
            list: list.into(),
            row,
        });
    }

    fn row(&self, list: &str, word: &str) -> String {
        let rows = self.rows(list);
        let row = rows.iter().find(|r| r.title == word);
        row.unwrap_or_else(|| panic!("{word}: {rows:?}")).id.clone()
    }

    /// Time passes, as [`Timed`] tells it.
    fn wait(&mut self, ms: u64) {
        let millis = &self.rig.world.millis;
        let end = millis.load(Ordering::Relaxed) + ms;
        while let Some(next) = self.rig.panel.wait() {
            let at = millis.load(Ordering::Relaxed) + next;
            if at > end {
                break;
            }
            millis.store(at, Ordering::Relaxed);
            self.rig.panel.tick();
        }
        millis.store(end, Ordering::Relaxed);
        self.take();
    }

    /// The addresses asked for since the last time.
    fn urls(&mut self) -> Vec<String> {
        let new = self.asked[self.seen..].iter().map(|(_, url)| url.clone());
        let new = new.collect();
        self.seen = self.asked.len();
        new
    }

    /// The answer to the request for this address that was sent last.
    fn answer(&mut self, end: &str, body: &str) {
        let request = self.request(end);
        let outcome = HttpOutcome::Response {
            status: 200,
            headers: vec![],
        };
        self.tell_with(ToPlugin::Http { request, outcome }, body.as_bytes());
    }

    fn fail(&mut self, end: &str) {
        let request = self.request(end);
        let outcome = HttpOutcome::Unreachable;
        self.tell(ToPlugin::Http { request, outcome });
    }

    fn request(&self, end: &str) -> RequestId {
        let mut asked = self.asked.iter().rev();
        asked.find(|(_, url)| url.ends_with(end)).expect(end).0
    }

    fn find(&self, id: &str) -> Option<&Kind> {
        let tree = self.tree.as_ref().expect("a tree");
        tree.find(id).map(|node: &Node| &node.kind)
    }

    /// The text of this component, or nothing.
    fn reads(&self, id: &str) -> &str {
        match self.find(id) {
            Some(Kind::Text { text, .. } | Kind::Document { text }) => text,
            _ => "",
        }
    }

    fn rows(&self, id: &str) -> &[ListRow] {
        match self.find(id) {
            Some(Kind::List { rows }) => rows,
            _ => &[],
        }
    }

    fn titles(&self, id: &str) -> Vec<&str> {
        self.rows(id).iter().map(|r| r.title.as_str()).collect()
    }

    fn actions(&self) -> &[Action] {
        let actions = self.tree.as_ref().and_then(Tree::actions);
        actions.map_or(&[], |(_, actions)| actions)
    }

    fn label(&self, id: &str) -> &str {
        let action = self.actions().iter().find(|a| a.id == id);
        action.map_or("", |a| &a.label)
    }

    fn kept(&self) -> Kept {
        Kept::read(&self.record).unwrap()
    }

    fn seen_words(&self) -> Vec<String> {
        self.kept().seen().iter().map(|n| n.word.clone()).collect()
    }

    fn played(&self) -> Vec<Vec<u8>> {
        self.rig.world.played.lock().unwrap().clone()
    }

    fn copied(&self) -> Vec<String> {
        self.rig.world.copied.lock().unwrap().clone()
    }

    fn set(&mut self, id: &str, value: Value) {
        let id = id.to_string();
        let page = self.page.as_ref().unwrap();
        assert!(page.takes(&id, &value), "{id}: {page:?}");
        self.tell(ToPlugin::Set {
            session: 1,
            id,
            value,
        });
    }

    fn settings(&mut self) {
        let message = ToPlugin::SettingsOpen {
            session: 1,
            record: self.data(),
        };
        let payload = self.record.clone();
        self.tell_with(message, &payload);
    }
}

#[test]
fn what_is_here_is_read_at_once_and_youdao_comes_under_it() {
    let mut desk = Desk::new();
    desk.text("love");
    assert_eq!(desk.reads("word"), "love");
    assert_eq!(desk.reads("under"), "美 /lʌv/");
    let own = desk.reads("senses").to_string();
    assert_eq!(own, "*n.*  爱\n\n*vt.*  爱");
    assert!(desk.find("examples").is_none());
    assert!(desk.urls().is_empty(), "nobody waited yet");
    desk.wait(299);
    assert!(desk.urls().is_empty());
    desk.wait(1);
    assert_eq!(desk.urls(), ["https://youdao.test/?q=love"]);
    desk.answer("love", "love");
    // What was there is where it was. Only the part of speech that was not there is new.
    assert_eq!(desk.reads("under"), "美 /lʌv/");
    assert_eq!(desk.reads("senses"), format!("{own}\n\n*adj.*  网上的"));
    assert_eq!(desk.reads("examples"), "I \\*love\\* it\n例句");
    // It is known from now on.
    desk.text("");
    desk.text("love ");
    assert!(desk.find("examples").is_some());
    desk.wait(5000);
    assert!(desk.urls().is_empty());
}

#[test]
fn an_answer_for_another_word_is_never_drawn() {
    let mut desk = Desk::new();
    desk.text("love");
    desk.wait(300);
    desk.text("deepfake");
    assert_eq!(desk.reads("under"), "正在联网查…");
    let trees = desk.trees;
    desk.answer("love", "love");
    assert_eq!(desk.trees, trees);
    assert_eq!(desk.reads("word"), "deepfake");
    desk.wait(300);
    assert_eq!(desk.asked.len(), 2);
    // Back and forth while it is asked: it is asked once.
    desk.text("lovely");
    desk.text("deepfake");
    desk.wait(1000);
    assert_eq!(desk.asked.len(), 2);
    desk.answer("deepfake", "deepfake");
    assert_eq!(desk.reads("under"), "美 /ˈdiːpfeɪk/");
    assert_eq!(desk.reads("senses"), "*n.*  深度伪造");
    // A second answer to the same request is none.
    desk.answer("deepfake", "nothing");
    assert_eq!(desk.reads("senses"), "*n.*  深度伪造");
    // And a failure of another word is not this one's.
    desk.text("rizz");
    desk.wait(300);
    desk.text("love");
    desk.fail("rizz");
    assert_eq!(desk.reads("trouble"), "");
}

#[test]
fn only_the_word_a_person_stops_at_is_asked_for() {
    let mut desk = Desk::new();
    for text in ["d", "de", "dee", "deep"] {
        desk.text(text);
        desk.wait(200);
    }
    desk.wait(100);
    assert_eq!(desk.urls(), ["https://youdao.test/?q=deep"]);
    // Opened with a text, nobody types: it is asked for at once.
    desk.tell(ToPlugin::Close);
    desk.open();
    desk.text("rizz");
    desk.event(Event::Entered {
        text: "rizz".into(),
    });
    assert_eq!(desk.urls(), ["https://youdao.test/?q=rizz"]);
}

/// A blank after the word is typing too.
#[test]
fn whoever_types_on_is_waited_for_though_the_word_is_the_same() {
    let mut desk = Desk::new();
    desk.text("love");
    desk.wait(200);
    desk.text("love ");
    desk.wait(299);
    assert!(desk.urls().is_empty());
    desk.wait(1);
    assert_eq!(desk.urls(), ["https://youdao.test/?q=love"]);
}

#[test]
fn long_chinese_among_those_looked_up_is_asked_for_only_when_the_person_says_so() {
    let mut kept = Kept::default();
    kept.saw(&en("供应链管理系统"), "supply chain", 1);
    kept.saw(&en("rizz"), "魅力", 2);
    let mut desk = Desk::with(&kept);
    desk.text("");
    desk.click("words", "供应链管理系统");
    desk.wait(5000);
    assert!(desk.asked.is_empty());
    assert!(desk.reads("under").contains("按 Enter 联网"));
    desk.enter();
    assert_eq!(desk.urls(), ["https://youdao.test/?q=zh"]);
    // A word is no sentence.
    desk.act("back");
    desk.click("words", "rizz");
    assert_eq!(desk.urls(), ["https://youdao.test/?q=rizz"]);
}

#[test]
fn the_way_back_goes_through_every_list() {
    let mut kept = Kept::default();
    kept.saw(&en("无处不在"), "ubiquitous", 1);
    let mut desk = Desk::with(&kept);
    desk.text("");
    desk.click("words", "无处不在");
    desk.answer("zh", "zh");
    let row = desk.row("english", "everywhere");
    let (list, button) = ("english".into(), "details".into());
    desk.event(Event::RowButton { list, row, button });
    assert_eq!(desk.reads("word"), "everywhere");
    desk.act("back");
    assert_eq!(desk.titles("english").len(), 3);
    desk.act("back");
    assert_eq!(desk.titles("words")[0], "无处不在");
    assert_eq!(desk.label("back"), "");
}

#[test]
fn what_is_on_show_is_not_forgotten_for_what_comes_for_another() {
    let mut desk = Desk::new();
    desk.text("无处不在");
    desk.wait(300);
    desk.answer("zh", "zh");
    let word = |n: usize| {
        let letter = |n: usize| char::from(b'a' + n as u8);
        format!("w{}{}", letter(n / 26), letter(n % 26))
    };
    for n in 0..MOST_FOUND {
        desk.text(&word(n));
        desk.wait(300);
        if n + 1 < MOST_FOUND {
            desk.answer(&word(n), "nothing");
        }
    }
    desk.text("无处不在");
    desk.answer(&word(MOST_FOUND - 1), "nothing");
    desk.click("english", "everywhere");
    assert_eq!(desk.pasted, ["everywhere"]);
}

fn nobody() -> view::Askable {
    view::Askable {
        ways: vec![],
        first: None,
    }
}

/// As long as there is nobody to translate it.
#[test]
fn a_sentence_goes_nowhere() {
    let mut desk = Desk::new();
    let sentence = "It is safe to retry failed requests.";
    desk.text(sentence);
    desk.event(Event::Entered {
        text: sentence.into(),
    });
    desk.wait(5000);
    assert!(desk.reads("said").contains("要有一家 AI"));
    assert!(desk
        .reads("ask")
        .contains("登录 Claude Code、Codex 或 Grok CLI"));
    assert_eq!(desk.actions()[0].label, "复制");
    desk.enter();
    assert_eq!(desk.copied(), [sentence]);
    // A key that was copied is no sentence, and stays here too.
    desk.text("sk-1 ");
    assert!(desk.reads("said").starts_with("这不是词典里的词"));
    desk.wait(5000);
    assert!(desk.asked.is_empty() && desk.seen_words().is_empty());
}

#[test]
fn what_may_be_a_sentence_is_asked_for_only_when_the_person_says_so() {
    for (text, url, body) in [
        ("供应链管理系统", "zh", "zh"),
        ("deep fake", "deep+fake", "deepfake"),
    ] {
        let mut desk = Desk::new();
        desk.text(text);
        // The Enter that opened the panel: the person has not seen what the next one does.
        desk.event(Event::Entered { text: text.into() });
        desk.wait(5000);
        assert!(desk.asked.is_empty(), "{text}");
        assert!(desk.reads("under").contains("按 Enter 联网"), "{text}");
        assert!(desk.label("again").starts_with("联网"));
        // Turning it off and on is no word on this text either.
        desk.settings();
        desk.set("online", Value::On(false));
        assert!(desk.reads("under").contains("现在关着"));
        desk.set("online", Value::On(true));
        desk.wait(5000);
        assert!(desk.asked.is_empty(), "{text}");
        desk.enter();
        assert_eq!(desk.urls(), [format!("https://youdao.test/?q={url}")]);
        assert!(desk.reads("under").starts_with("正在"));
        desk.fail(url);
        assert_eq!(desk.label("again"), "再查一次");
        desk.enter();
        desk.answer(url, body);
        assert_eq!(desk.label("again"), "");
        assert!(desk.find("english").or(desk.find("senses")).is_some());
    }
}

#[test]
fn a_starred_word_that_only_youdao_has_can_be_read_and_let_go_of_without_the_net() {
    let mut kept = Kept::default();
    assert!(kept.star(&en("deepfake"), "n. 深度伪造", 1));
    kept.saw(&en("rizz"), "n. 魅力", 2);
    kept.online = false;
    let mut desk = Desk::with(&kept);
    desk.text("");
    desk.click("words", "deepfake");
    assert_eq!(desk.reads("senses"), "n. 深度伪造");
    assert_eq!(desk.reads("under"), "美音  ·  ★ 已收藏");
    desk.act("star");
    assert!(desk.kept().starred().is_empty());
    // It is among those looked up now, as is one that never was starred.
    assert_eq!(desk.reads("senses"), "n. 深度伪造");
    desk.text("rizz");
    assert_eq!(desk.reads("senses"), "n. 魅力");
    assert!(desk.asked.is_empty());

    // The net fails, and then it does not: what Youdao says takes the place of what was kept.
    kept.online = true;
    let mut desk = Desk::with(&kept);
    desk.text("deepfake");
    desk.wait(300);
    desk.fail("deepfake");
    assert_eq!(desk.reads("senses"), "n. 深度伪造");
    assert!(desk.reads("trouble").starts_with("没连上网"));
    desk.act("again");
    desk.answer("deepfake", "deepfake");
    assert_eq!(desk.reads("senses"), "*n.*  深度伪造");
    desk.act("star");
    assert!(desk.kept().starred().is_empty());
}

#[test]
fn without_the_net_what_is_here_stays() {
    let mut desk = Desk::new();
    desk.text("love");
    desk.wait(300);
    let own = desk.reads("senses").to_string();
    desk.fail("love");
    assert_eq!(desk.reads("senses"), own);
    assert_eq!(desk.reads("trouble"), "没连上网，这里只有本机的释义");
    assert_eq!(desk.actions()[0].id, "say");
    desk.act("again");
    assert_eq!(desk.reads("trouble"), "");
    desk.answer("love", "odd");
    assert!(desk.reads("trouble").starts_with("有道这次没有"));

    desk.text("deepfake");
    desk.wait(300);
    desk.fail("deepfake");
    assert_eq!(desk.reads("under"), "本机没有这个词，也没连上网");
    desk.enter();
    assert_eq!(desk.reads("under"), "正在联网查…");
    desk.answer("deepfake", "nothing");
    assert_eq!(desk.reads("under"), "没有查到这个词");
    assert!(!desk.tree.as_ref().unwrap().acts("actions", "star"));

    desk.text("无处不在");
    desk.wait(300);
    desk.fail("zh");
    assert_eq!(desk.reads("under"), "没连上网，找不了英文说法");
    desk.enter();
    desk.answer("zh", "zh");
    assert_eq!(desk.rows("english").len(), 3);
}

#[test]
fn enter_says_the_word_again_and_again() {
    let mut desk = Desk::new();
    desk.text("went");
    assert_eq!(desk.reads("under"), "美 /ɡoʊ/  ·  went 的原形");
    desk.enter();
    desk.enter();
    desk.enter();
    assert_eq!(desk.urls(), ["https://youdao.test/Us/go"]);
    desk.answer("Us/go", "mp3");
    assert_eq!(desk.played().len(), 1, "once for all three");
    desk.enter();
    desk.enter();
    assert_eq!(desk.played(), vec![b"mp3".to_vec(); 3]);
    assert!(desk.urls().is_empty(), "it is here");

    desk.act("accent");
    assert_eq!(desk.kept().accent, Accent::Uk);
    assert_eq!(desk.label("accent"), "换成美音");
    desk.enter();
    desk.fail("Uk/go");
    assert_eq!(desk.said, ["没连上网，放不了发音"]);
    // Whoever has gone on to another word does not hear this one.
    desk.enter();
    desk.text("love");
    desk.answer("Uk/go", "late");
    assert_eq!(desk.played().len(), 3);
    desk.text("go");
    desk.enter();
    assert_eq!(desk.played().last().unwrap(), b"late");
}

#[test]
fn a_sound_in_the_other_accent_is_not_played_once_that_is_changed() {
    let mut desk = Desk::new();
    desk.text("go");
    desk.enter();
    desk.settings();
    desk.set("accent", Value::Chosen("uk".into()));
    desk.answer("Us/go", "mp3");
    assert!(desk.played().is_empty());
}

#[test]
fn a_save_that_fails_is_told_where_it_was_asked_for() {
    let mut desk = Desk::new();
    desk.text("love");
    desk.act("star");
    desk.settings();
    desk.set("accent", Value::Chosen("uk".into()));
    desk.set("remember", Value::On(false));
    // The first is of the word that was looked at.
    let [_, star, accent, _] = desk.saves[..] else {
        panic!("{:?}", desk.saves)
    };
    let outcome = SaveOutcome::Failed;
    desk.tell(ToPlugin::Saved {
        request: accent,
        outcome: outcome.clone(),
    });
    let page = desk.page.as_ref().unwrap();
    assert_eq!(page.trouble.as_ref().unwrap().row, "accent");
    assert!(desk.said.is_empty());
    desk.tell(ToPlugin::Saved {
        request: star,
        outcome,
    });
    assert_eq!(desk.said, ["没能保存，请再试一次"]);
}

#[test]
fn english_for_chinese_is_chosen_and_put_where_the_person_writes() {
    let mut desk = Desk::new();
    desk.text("无处不在");
    assert_eq!(desk.reads("under"), "正在找「无处不在」的英文…");
    desk.wait(300);
    desk.answer("zh", "zh");
    let words = ["ubiquitous", "everywhere", "be all over"];
    assert_eq!(desk.titles("english"), words, "each once");
    assert_eq!(desk.rows("english")[1].subtitle, "adv. 到处");
    assert_eq!(desk.actions()[0].label, "贴回 ubiquitous");
    desk.enter();
    desk.click("english", "everywhere");
    assert_eq!(desk.pasted, ["ubiquitous", "everywhere"]);
    assert!(
        desk.copied().is_empty() && desk.said.is_empty(),
        "FinalTools does both"
    );
    assert_eq!(desk.seen_words(), ["无处不在"]);
    assert_eq!(
        desk.kept().seen()[0].meaning,
        "ubiquitous；everywhere；be all over"
    );

    // What it means before it is taken, and back.
    let row = desk.row("english", "be all over");
    let (list, button) = ("english".into(), "details".into());
    desk.event(Event::RowButton { list, row, button });
    assert_eq!(desk.reads("word"), "be all over");
    assert!(desk.asked.last().unwrap().1.ends_with("be+all+over"));
    desk.act("back");
    assert_eq!(desk.titles("english"), words);
}

#[test]
fn a_japanese_word_has_its_kana_and_is_looked_up_in_japanese() {
    let mut desk = Desk::new();
    desk.text("ねこ");
    assert_eq!((desk.reads("word"), desk.reads("under")), ("猫", "ねこ ①"));
    assert_eq!(desk.reads("senses"), "*名*  猫");
    desk.wait(300);
    assert_eq!(desk.urls(), ["https://youdao.test/?ja=%E7%8C%AB"]);
    desk.answer("ja=%E7%8C%AB", "neko");
    assert_eq!(desk.reads("senses"), "*名*  猫", "what is here is enough");
    assert!(desk.reads("examples").starts_with("猫がいる。"));
    desk.act("say");
    assert_eq!(desk.urls(), ["https://youdao.test/ja/%E3%81%AD%E3%81%93"]);
    desk.act("kana");
    desk.act("copy");
    assert_eq!(desk.copied(), ["ねこ", "猫"]);
    assert_eq!(desk.label("accent"), "");
    desk.act("star");
    let kept = desk.kept();
    assert_eq!(kept.starred()[0].term(), Term::new("猫", Tongue::Japanese));
    assert_eq!(kept.starred()[0].meaning, "ねこ · 名 猫");
    desk.act("weblio");
    assert!(desk.rig.world.browsed.lock().unwrap()[0]
        .starts_with("https://cjjc.weblio.jp/content/%E7%8C%AB"));

    // It is opened from the list as what it was.
    desk.text("");
    assert_eq!(desk.rows("words")[0].subtitle, "ねこ · 名 猫");
    desk.click("words", "猫");
    assert_eq!(desk.reads("under"), "ねこ ①  ·  ★ 已收藏");

    desk.text("食べた");
    assert_eq!(desk.reads("under"), "たべる ②  ·  食べた 的原形");
    desk.text("はし");
    assert_eq!(desk.reads("under"), "读作这个音的几个词");
    assert_eq!(desk.titles("parts"), ["橋", "箸"]);
    desk.click("parts", "箸");
    assert_eq!(desk.reads("under"), "はし ①");
}

#[test]
fn chinese_may_be_a_japanese_word_as_well() {
    let mut desk = Desk::new();
    desk.text("手紙");
    // The word is there at once, and Enter is not for it while English is on its way.
    assert_eq!(desk.titles("english"), ["手紙"]);
    assert_eq!(desk.rows("english")[0].subtitle, "日语 · てがみ · 名 信");
    assert!(!desk.actions()[0].enabled);
    desk.wait(300);
    desk.answer("q=zh", "zh");
    assert_eq!(
        desk.titles("english"),
        ["ubiquitous", "everywhere", "be all over", "手紙"]
    );
    desk.click("english", "手紙");
    assert_eq!(
        (desk.reads("word"), desk.reads("under")),
        ("手紙", "てがみ ⓪")
    );
    assert!(desk.pasted.is_empty());
    assert_eq!(desk.label("back"), "返回");
    desk.act("back");
    assert_eq!(desk.titles("english").len(), 4);

    // With nothing found in English there is still the word.
    let mut desk = Desk::new();
    desk.text("猫");
    desk.wait(300);
    desk.answer("q=zh", "nothing");
    desk.enter();
    assert_eq!(desk.reads("under"), "ねこ ①");
}

#[test]
fn from_the_result_list_the_word_it_told_of_is_opened() {
    let mut desk = Desk::away(&Kept::default());
    desk.open_from(desk.data(), Some(1));
    desk.text("手紙");
    assert_eq!(
        (desk.reads("word"), desk.reads("under")),
        ("手紙", "てがみ ⓪")
    );
    desk.text("手紙");
    assert_eq!(desk.reads("word"), "手紙", "told twice");
    assert_eq!(desk.label("back"), "当中文查");
    desk.act("back");
    desk.wait(300);
    desk.answer("q=zh", "zh");
    assert_eq!(desk.titles("english")[0], "ubiquitous");

    // 猫 is Chinese as well, and what is typed later was told of by nobody.
    for (first, then) in [("猫", "猫"), ("love", "手紙")] {
        let mut desk = Desk::away(&Kept::default());
        desk.open_from(desk.data(), Some(1));
        desk.text(first);
        desk.text(then);
        assert_eq!(desk.titles("english"), [then]);
    }
}

#[test]
fn chinese_is_looked_up_in_japanese_once_the_person_wants_that() {
    let mut desk = Desk::new();
    desk.text("喜欢");
    desk.wait(300);
    desk.answer("q=zh", "zh");
    assert_eq!(desk.label("to"), "换成日语说法");
    desk.urls();
    desk.act("to");
    assert_eq!(desk.urls(), ["https://youdao.test/?ja=%E5%96%9C%E6%AC%A2"]);
    assert!(
        desk.reads("under").contains("日语"),
        "{}",
        desk.reads("under")
    );
    desk.answer("ja=%E5%96%9C%E6%AC%A2", "ja");
    assert_eq!(desk.titles("english"), ["好き", "猫"]);
    assert_eq!(desk.rows("english")[1].subtitle, "ねこ · 名 猫");
    let (list, row) = ("english".into(), desk.row("english", "猫"));
    let button = "details".into();
    desk.event(Event::RowButton { list, row, button });
    assert_eq!(desk.reads("under"), "ねこ ①");
    desk.act("back");

    // Both answers are there, and the choice holds.
    desk.urls();
    desk.act("to");
    assert_eq!(desk.titles("english")[0], "ubiquitous");
    desk.act("to");
    assert_eq!(desk.urls(), [""; 0]);
    assert_eq!(desk.kept().to, Tongue::Japanese);
    // A word that is among those found is not told of twice.
    desk.text("猫");
    desk.wait(300);
    desk.answer("ja=%E7%8C%AB", "ja");
    assert_eq!(desk.titles("english"), ["好き", "猫"]);

    // Of what may be a sentence nothing is sent for it.
    desk.text("请把文件发给王经理");
    desk.urls();
    desk.act("to");
    desk.wait(5000);
    assert_eq!(desk.urls(), [""; 0]);
    assert!(desk.reads("under").contains("英文"));

    desk.settings();
    desk.set("to", Value::Chosen("ja".into()));
    assert_eq!(desk.kept().to, Tongue::Japanese);
}

#[test]
fn a_name_in_code_comes_apart() {
    let mut desk = Desk::new();
    desk.text("isIdempotent");
    assert_eq!(desk.reads("word"), "idempotent");
    assert_eq!(desk.reads("under"), "美音  ·  取自 isIdempotent");
    desk.text("quota_love");
    assert_eq!(desk.titles("parts"), ["quota", "love"]);
    desk.wait(5000);
    assert!(desk.asked.is_empty(), "a name is not sent whole");
    desk.click("parts", "love");
    assert_eq!(desk.reads("word"), "love");
    assert_eq!(desk.urls(), ["https://youdao.test/?q=love"]);
    desk.act("back");
    desk.enter();
    assert_eq!(desk.reads("word"), "quota");
    // Another text is another page.
    desk.text("quota_lov");
    assert_eq!(desk.reads("word"), "quota_lov");
}

#[test]
fn a_word_is_starred_and_not() {
    let mut desk = Desk::new();
    desk.text("love");
    assert_eq!(desk.actions()[1].shortcut, "ctrl+s");
    desk.act("star");
    assert_eq!(desk.reads("under"), "美 /lʌv/  ·  ★ 已收藏");
    assert_eq!(desk.label("star"), "取消收藏");
    let kept = desk.kept();
    let note = &kept.starred()[0];
    assert_eq!(
        (note.word.as_str(), note.meaning.as_str()),
        ("love", "n. 爱；vt. 爱")
    );
    desk.act("export");
    let (request, name, csv) = desk.files[0].clone();
    assert_eq!(name, "查词收藏.csv");
    assert_eq!(csv, kept::csv(kept.starred(), 8 * 3600, Lang::Chinese));
    assert_eq!(desk.label("folder"), "");
    let outcome = WriteOutcome::Written {
        file: FileId(7),
        name: "查词收藏 (2).csv".into(),
    };
    desk.tell(ToPlugin::Written { request, outcome });
    assert_eq!(desk.said, ["已导出 查词收藏 (2).csv"]);
    desk.act("folder");
    assert_eq!(desk.reveals, 1);
    desk.act("star");
    assert!(desk.kept().starred().is_empty());
    let request = *desk.saves.last().unwrap();
    let outcome = SaveOutcome::Failed;
    desk.tell(ToPlugin::Saved { request, outcome });
    assert_eq!(desk.said[1], "没能保存，请再试一次");
}

#[test]
fn the_empty_panel_has_what_was_looked_up_and_starred() {
    let mut desk = Desk::new();
    assert_eq!(desk.trees, 0, "a text may come yet");
    desk.wait(40);
    assert_eq!(desk.reads("said"), "打一个词看意思，打一句话翻译");
    assert!(desk.actions().is_empty());

    let mut kept = Kept::default();
    assert!(kept.star(&en("quota"), "n. 配额", 1) && kept.star(&en("love"), "n. 爱", 2));
    for word in ["a", "b", "c", "无处不在", "love", "went"] {
        kept.saw(&en(word), "", 3);
    }
    let mut desk = Desk::with(&kept);
    desk.text("");
    let words = ["went", "love", "无处不在", "c", "b", "quota"];
    assert_eq!(desk.titles("words"), words);
    let stars: Vec<bool> = desk.rows("words").iter().map(|r| r.right == "★").collect();
    assert_eq!(stars, [false, true, false, false, false, true]);
    desk.click("words", "无处不在");
    assert_eq!(desk.urls().len(), 1, "nobody types");
    desk.answer("zh", "zh");
    desk.act("back");
    desk.enter();
    assert_eq!(desk.reads("word"), "go");
    desk.act("back");
    desk.act("forget");
    assert_eq!(desk.titles("words"), ["love", "quota"]);
}

#[test]
fn what_was_looked_at_is_remembered_and_what_was_passed_is_not() {
    let mut desk = Desk::new();
    desk.text("love");
    desk.wait(999);
    desk.text("lovely");
    desk.wait(999);
    assert!(desk.seen_words().is_empty());
    desk.wait(1);
    assert_eq!(desk.seen_words(), ["lovely"]);
    let saves = desk.saves.len();
    desk.wait(5000);
    desk.act("copy");
    assert_eq!(desk.saves.len(), saves, "once");
    // Who does something with it has seen it.
    desk.text("quota");
    desk.act("copy");
    assert_eq!(desk.seen_words(), ["quota", "lovely"]);
    // Of one that is not here there is something to see when Youdao has answered.
    desk.text("deepfake");
    desk.wait(2000);
    desk.answer("deepfake", "deepfake");
    desk.wait(999);
    assert_eq!(desk.seen_words().len(), 2);
    desk.wait(1);
    assert_eq!(desk.seen_words()[0], "deepfake");
    let mut forgets = Kept::default();
    forgets.remember = false;
    let mut desk = Desk::with(&forgets);
    desk.text("love");
    desk.wait(5000);
    assert!(desk.seen_words().is_empty() && desk.saves.is_empty());
}

#[test]
fn nothing_is_sent_while_it_is_turned_off() {
    let mut offline = Kept::default();
    offline.online = false;
    let mut desk = Desk::with(&offline);
    for text in ["love", "deepfake", "无处不在"] {
        desk.text(text);
        desk.event(Event::Entered { text: text.into() });
        desk.wait(5000);
    }
    assert!(desk.reads("under").contains("现在关着"));
    desk.text("deepfake");
    assert!(desk.reads("under").contains("现在关着"));
    desk.enter();
    assert!(desk.said[0].starts_with("发音要联网"));
    assert!(desk.asked.is_empty());
    // It is asked for when that is turned on with the panel open, and not while there is none.
    desk.settings();
    desk.set("online", Value::On(true));
    assert_eq!(desk.urls(), ["https://youdao.test/?q=deepfake"]);
    desk.set("online", Value::On(false));
    desk.text("rizz");
    desk.tell(ToPlugin::Close);
    desk.set("online", Value::On(true));
    desk.wait(5000);
    assert!(desk.urls().is_empty() && desk.kept().online);
}

#[test]
fn turned_off_in_the_pause_it_is_not_sent() {
    let mut desk = Desk::new();
    desk.settings();
    desk.text("deepfake");
    desk.set("online", Value::On(false));
    desk.wait(5000);
    assert!(desk.asked.is_empty());
}

#[test]
fn the_settings_are_what_is_kept() {
    let mut desk = Desk::away(&Kept::default());
    desk.settings();
    let off = |desk: &Desk, id| desk.page.as_ref().unwrap().row(id).unwrap().off;
    assert!(off(&desk, "forget") && off(&desk, "export"));
    desk.set("accent", Value::Chosen("uk".into()));
    desk.set("remember", Value::On(false));
    assert_eq!(
        (desk.kept().accent, desk.kept().remember),
        (Accent::Uk, false)
    );
    let request = *desk.saves.last().unwrap();
    let outcome = SaveOutcome::Failed;
    desk.tell(ToPlugin::Saved { request, outcome });
    let trouble = desk.page.as_ref().unwrap().trouble.clone().unwrap();
    assert_eq!(trouble.row, "remember");
    desk.tell(ToPlugin::SettingsClose { session: 1 });

    let mut kept = Kept::default();
    kept.saw(&en("love"), "", 1);
    assert!(kept.star(&en("love"), "", 1));
    let mut desk = Desk::away(&kept);
    desk.settings();
    desk.set("forget", Value::Pressed);
    assert!(desk.seen_words().is_empty() && off(&desk, "forget"));
    // The host opens the panel with this.
    let row = desk.page.as_ref().unwrap().row("export").unwrap();
    let settings::Kind::Panel { input } = row.kind.clone() else {
        panic!("{row:?}");
    };
    desk.open();
    desk.text(&input);
    desk.wait(5000);
    assert!(desk.reads("said").contains("1 个词") && desk.asked.is_empty());
    desk.enter();
    assert_eq!(desk.files.len(), 1);
}

#[test]
fn what_the_closed_panel_could_not_save_is_saved_by_the_next() {
    let fail = |desk: &mut Desk| {
        let request = desk.saves.pop().unwrap();
        let outcome = SaveOutcome::Failed;
        desk.tell(ToPlugin::Saved { request, outcome });
    };
    let starred = || {
        let mut desk = Desk::new();
        desk.text("love");
        desk.act("star");
        desk.tell(ToPlugin::Close);
        // As the host says it of every save that is on its way then, whether it is kept or not.
        fail(&mut desk);
        assert!(desk.said.is_empty(), "nobody looks");
        desk
    };
    // It was kept.
    let mut desk = starred();
    let after = desk.record.clone();
    let saves = desk.saves.len();
    desk.open();
    assert_eq!((desk.saves.len(), &desk.record), (saves, &after));
    // It was not.
    let mut desk = starred();
    desk.record = Kept::default().record();
    desk.open();
    assert_eq!(desk.record, after);
    desk.tell(ToPlugin::Close);
    // The record became another: that is the one that holds.
    let mut other = Kept::default();
    assert!(other.star(&en("quota"), "n. 配额", 1));
    desk.record = other.record();
    desk.open();
    desk.text("");
    assert_eq!(desk.kept(), other);
    assert_eq!(desk.titles("words"), ["quota"]);
}

#[test]
fn a_record_that_is_not_understood_is_written_over_only_when_that_is_pressed() {
    let mut desk = Desk::away(&Kept::default());
    desk.record = b"?".to_vec();
    desk.open();
    assert!(desk.said[0].contains("已损坏"));
    desk.text("love");
    desk.wait(5000);
    desk.act("star");
    assert!(desk.asked.is_empty(), "the person may have turned it off");
    assert_eq!(desk.record, b"?");
    desk.settings();
    let page = desk.page.clone().unwrap();
    assert!(page.row("online").is_none() && page.row("restart").is_some());
    // One of a page from before.
    let (id, value) = ("online".into(), Value::On(true));
    desk.tell(ToPlugin::Set {
        session: 1,
        id,
        value,
    });
    assert_eq!(desk.record, b"?");
    desk.set("restart", Value::Pressed);
    assert_eq!(desk.kept(), Kept::default());
    assert!(desk.page.as_ref().unwrap().row("online").is_some());

    // Pressed after the panel is gone, it does not bring back what was on show there.
    let mut desk = Desk::away(&Kept::default());
    desk.record = b"?".to_vec();
    desk.open();
    desk.text("love");
    desk.tell(ToPlugin::Close);
    desk.settings();
    desk.set("restart", Value::Pressed);
    desk.wait(5000);
    assert_eq!(desk.kept(), Kept::default());

    // It could not be read just now: it is left alone.
    let mut desk = Desk::away(&Kept::default());
    desk.open_as(Some(RecordOutcome::Failed));
    desk.text("love");
    desk.wait(5000);
    assert!(desk.asked.is_empty() && desk.saves.is_empty());
}

#[test]
fn a_page_in_the_browser_takes_the_place_of_the_panel() {
    let mut desk = Desk::new();
    desk.text("went");
    for site in ["cambridge", "webster", "etymonline"] {
        desk.act(site);
    }
    let pages = desk.rig.world.browsed.lock().unwrap().clone();
    assert!(pages[0].ends_with("&q=go") && pages[1].ends_with("/dictionary/go"));
    assert_eq!(pages[2], "https://www.etymonline.com/search?q=go");
    assert_eq!(desk.closes, 3);
    assert_eq!(view::SITES[1].url("a b&c")[43..], *"a%20b%26c");
}

#[test]
fn texts_of_any_length_with_any_mark_fit() {
    let long = "**[a](https://b.example)** `c` \u{7}\n# ".repeat(200);
    let senses = vec![sense(&long, &long); 200];
    let entry = Entry {
        word: long.clone(),
        form: Some("x".repeat(9000)),
        uk: long.clone(),
        us: long.clone(),
        kana: long.clone(),
        senses,
        ..Entry::default()
    };
    let example = Example {
        text: long.clone(),
        chinese: long.clone(),
    };
    let word = |n| Word {
        word: format!("{n}{long}"),
        meaning: long.clone(),
    };
    let found = Found {
        entry: Some(entry.clone()),
        words: (0..500).map(word).collect(),
        examples: vec![example; 200],
    };
    let mut kept = Kept::default();
    let some: String = long.chars().take(300).collect();
    for n in 0..300 {
        assert!(kept.star(&en(&format!("{n}{some}")), &some, n));
    }
    for n in 0..9 {
        kept.saw(&en(&format!("s{n}{some}")), &some, n);
    }
    let pages = [
        Page::Empty,
        Page::Export,
        Page::Parts(
            (0..9)
                .map(|n| Entry {
                    word: format!("{n}{long}"),
                    ..entry.clone()
                })
                .collect(),
        ),
        Page::Chinese {
            text: long.clone(),
            japanese: Some(entry.clone()),
        },
        Page::Other(long.clone()),
        Page::Word {
            term: en(&long),
            offline: Some(entry.clone()),
            inside: Some(long.clone()),
            other: Some(Box::new(entry.clone())),
        },
        Page::Given {
            entry: entry.clone(),
            words: (0..20)
                .map(|n| Entry {
                    word: format!("{n}{long}"),
                    tongue: Tongue::Chinese,
                    ..entry.clone()
                })
                .collect(),
        },
    ];
    // One from before it pastes says what the button does there, and is not sent a style it does not know.
    for (page, pastes, lang) in pages.iter().flat_map(|page| {
        [(page, true), (page, false)]
            .into_iter()
            .flat_map(|(page, pastes)| {
                [Lang::Chinese, Lang::English].map(|lang| (page, pastes, lang))
            })
    }) {
        let tree = view::tree(&view::Scene {
            page,
            entry: Some(entry.clone()),
            found: Some(&found),
            waits: false,
            held: true,
            trouble: Some(Trouble::Net),
            kept: &kept,
            to: Tongue::English,
            lang,
            keeps: Keeps::Odd(kept::Odd::Newer),
            also: Some(&entry),
            shown: None,
            off: false,
            back: Some("返回"),
            wrote: true,
            all: true,
            pastes,
        });
        tree.check().unwrap();
        if let Some(Kind::Text { style, .. }) = tree.find("word").map(|n| &n.kind) {
            assert_eq!(*style == TextStyle::Display, pastes);
        }
        if let (Page::Chinese { .. }, Some(Kind::Actions { actions })) =
            (page, tree.find("actions").map(|n| &n.kind))
        {
            let says = match (pastes, lang) {
                (true, Lang::Chinese) => "贴回 ",
                (false, Lang::Chinese) => "复制 ",
                (true, Lang::English) => "Paste ",
                (false, Lang::English) => "Copy ",
            };
            assert!(actions[0].label.starts_with(says));
        }
        if let Some(Kind::Document { text }) = tree.find("senses").map(|n| &n.kind) {
            // Every mark of the text itself is a plain character.
            let blocks = ft_plugin_guest::core::document::parse(text);
            let spans = blocks.iter().flat_map(|b| b.spans());
            assert!(spans
                .clone()
                .all(|s| s.link.is_none() && !s.bold && !s.code));
            assert!(blocks.len() < 40);
        }
    }
}

#[test]
fn the_thread_does_what_is_due() {
    /// The computer's own clock.
    struct Real(std::time::Instant);
    impl Desktop for Real {
        fn copy(&self, _: &str) -> bool {
            true
        }
        fn browse(&self, _: &str) -> bool {
            true
        }
        fn play(&self, _: &[u8]) {}
        fn hush(&self) {}
        fn now(&self) -> u64 {
            0
        }
        fn east(&self) -> i64 {
            0
        }
        fn millis(&self) -> u64 {
            self.0.elapsed().as_millis() as u64
        }
        fn is_offline(&self) -> bool {
            false
        }
        fn set_offline(&self, _: bool) {}
        fn jotted(&self) -> Option<Chosen> {
            None
        }
        fn jot(&self, _: &Chosen) {}
        fn programs(&self) -> Vec<Who> {
            vec![]
        }
        fn start(&self, _: u32, _: Who, _: Duration) -> Box<dyn Live> {
            unreachable!("there is no program")
        }
    }
    sent();
    let rig = Rig::default();
    let clock = Box::new(Real(std::time::Instant::now()));
    let mut back = None;
    let timed = Timed::new(|way| {
        back = Some(way());
        Panel::new(Host::default().remote(), clock, rig.panel.books)
    });
    let open = ToPlugin::Open {
        api: 2,
        record: Some(RecordOutcome::Empty),
        app: None,
        account: None,
        answer: None,
    };
    timed.with(|p| p.hear(open, &[]));
    let text = "deepfake".into();
    timed.with(|p| p.hear(ToPlugin::Input { text }, &[]));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let asks = |sent: Vec<(FromPlugin, Vec<u8>)>| {
        let mut sent = sent.into_iter();
        sent.any(|(m, _)| matches!(m, FromPlugin::Http { .. }))
    };
    while !asks(sent()) {
        assert!(std::time::Instant::now() < end, "it was not asked for");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let shared = Arc::downgrade(&timed.0);
    drop(timed);
    while shared.strong_count() > 0 {
        assert!(std::time::Instant::now() < end, "the thread goes on");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // A program that still has something to say is told that nobody listens.
    assert!(!back.unwrap().tell(1, Told::Done));
}

#[test]
fn the_result_list_knows_that_the_net_is_off_before_the_record_is_told() {
    /// What a panel that was only just started says of `word`, on the computer of `desk`.
    fn fresh(desk: &Desk, word: &str) -> Option<Answer> {
        let books = desk.rig.panel.books;
        let clock = Box::new(Fake(desk.rig.world.clone()));
        Panel::new(Host::default().remote(), clock, books).answer(word, AskFrom::Attached)
    }
    let mut desk = Desk::new();
    assert!(fresh(&desk, "deepfake").unwrap().offer);
    desk.settings();
    desk.set("online", Value::On(false));
    assert!(fresh(&desk, "deepfake").is_none());
    assert!(fresh(&desk, "love").is_some(), "that one is in here");
    desk.set("online", Value::On(true));
    assert!(fresh(&desk, "deepfake").is_some());

    // A record of another computer, or of a run whose own mark was lost.
    let mut kept = Kept::default();
    kept.online = false;
    let desk = Desk::with(&kept);
    assert!(fresh(&desk, "deepfake").is_none());
    // One that could not be read this time says nothing of it.
    let mut desk = Desk::away(&Kept::default());
    desk.open_as(Some(RecordOutcome::Failed));
    assert!(fresh(&desk, "deepfake").is_some());
}

/// Made up, and what the words that come with the plug-in do not have.
fn shown(body: &[u8], _: Tongue) -> Option<Found> {
    let example = |(english, chinese): &(&str, &str)| Example {
        text: (*english).into(),
        chinese: (*chinese).into(),
    };
    let word = |(word, meaning): &(&str, &str)| Word {
        word: (*word).into(),
        meaning: (*meaning).into(),
    };
    Some(match body {
        b"ubiquitous" => Found {
            examples: [
                (
                    "Phones are now so ubiquitous that we hardly notice them.",
                    "手机如今无处不在，我们几乎不再留意。",
                ),
                (
                    "The ubiquitous smell of coffee filled the old town.",
                    "老城里到处都是咖啡的香味。",
                ),
            ]
            .iter()
            .map(example)
            .collect(),
            ..Found::default()
        },
        b"ja" => Found {
            examples: [
                ("朝ごはんはもう食べましたか。", "早饭已经吃了吗？"),
                (
                    "駅の前で温かいそばを食べた。",
                    "在车站前吃了热乎乎的荞麦面。",
                ),
            ]
            .iter()
            .map(example)
            .collect(),
            ..Found::default()
        },
        b"zh" => Found {
            words: [
                ("ubiquitous", "adj. 无处不在的，十分普遍的"),
                ("omnipresent", "adj. 无所不在的"),
                ("everywhere", "adv. 到处，处处"),
                ("all over the place", "到处都是"),
            ]
            .iter()
            .map(word)
            .collect(),
            ..Found::default()
        },
        _ => return None,
    })
}

#[test]
#[ignore = "writes the panels of the store's pictures: tools/shots.ps1"]
fn store_shots() {
    let Some(mut shots) = ft_plugin_run::shots::Shots::of("dictionary") else {
        return;
    };
    let mut shoot = |desk: &Desk, name: &str, typed: &str| {
        let tree = desk.tree.clone().unwrap();
        shots.take([(FromPlugin::Ui { tree }, vec![])]);
        shots.save(name, typed);
    };
    // Its own words, and nothing asked of the net.
    let lang = Lang::of(lang::tag());
    let words = |kept: &Kept| {
        let mut desk = Desk::away(kept);
        desk.rig.panel.set_lang(lang);
        desk.rig.panel.books = Books {
            found: shown,
            url: |term| {
                let name = match term.tongue {
                    Tongue::Japanese => "ja",
                    Tongue::English if term.text.is_ascii() => &term.text,
                    _ => "zh",
                };
                format!("https://youdao.test/{name}")
            },
            ..Books::default()
        };
        desk.open();
        desk
    };
    for (name, desk, typed) in passages::for_the_store(lang) {
        shoot(&desk, name, typed);
    }
    let mut desk = words(&Kept::default());
    for (name, typed, asked) in [
        ("word", "ubiquitous", "ubiquitous"),
        ("chinese", "无处不在", "zh"),
        ("japanese", "食べました", "ja"),
    ] {
        desk.text(typed);
        desk.wait(300);
        // In English the Chinese for a word is here.
        if !desk.urls().is_empty() {
            desk.answer(asked, asked);
        }
        shoot(&desk, name, typed);
    }
    desk.text("user_quota_exceeded");
    shoot(&desk, "code", "user_quota_exceeded");

    let mut kept = Kept::default();
    let now = Fake(Arc::default()).now();
    for (at, word) in ["serendipity", "resilient", "nuance"].iter().enumerate() {
        let meaning = words_own(word, lang);
        assert!(kept.star(&en(word), &meaning, now - 86_400 * (3 - at as u64)));
    }
    for (at, word) in ["throttle", "idempotent", "ubiquitous"].iter().enumerate() {
        kept.saw(
            &en(word),
            &words_own(word, lang),
            now - 600 * (3 - at as u64),
        );
    }
    let mut desk = words(&kept);
    desk.text("");
    shoot(&desk, "saved", "");

    // As it is with FinalTools in English.
    let mut desk = in_english();
    for (name, typed) in [("english", "love"), ("pinyin", "学校")] {
        desk.text(typed);
        shoot(&desk, name, typed);
    }
}

fn words_own(word: &str, lang: Lang) -> String {
    let entry = (Books::default().look)(&en(word), lang).expect(word);
    match &chinese::given(&entry)[..] {
        [first, ..] if lang == Lang::English => format!("{} {}", first.word, first.pinyin),
        _ => entry.senses[0].text.clone(),
    }
}

/// With the words that come with the plug-in, for one who has FinalTools in English.
fn in_english() -> Desk {
    let mut desk = Desk::away(&Kept::default());
    desk.rig.panel.books = Books {
        found,
        url: |term| {
            format!(
                "https://youdao.test/{:?}/{}",
                term.tongue,
                crate::youdao::encoded(&term.text)
            )
        },
        voice: |word, voice| {
            format!(
                "https://youdao.test/{voice:?}/{}",
                crate::youdao::encoded(word)
            )
        },
        ..Books::default()
    };
    desk.rig.panel.set_lang(Lang::English);
    desk.open();
    desk
}

/// No Chinese is left in what is said, but for the words themselves.
fn all_english(desk: &Desk, but: &[&str]) {
    let Some(tree) = &desk.tree else {
        panic!("no tree")
    };
    let mut texts = vec![
        desk.reads("under").to_owned(),
        desk.reads("said").to_owned(),
    ];
    if let Some(Kind::Actions { actions }) = tree.find("actions").map(|n| &n.kind) {
        texts.extend(actions.iter().map(|a| a.label.clone()));
    }
    for mut text in texts {
        for word in but {
            text = text.replace(word, "");
        }
        assert!(!text.contains(crate::terms::han), "{text}");
    }
}

#[test]
fn a_chinese_word_is_explained_to_one_who_reads_english() {
    let mut desk = in_english();
    desk.text("爱");
    assert_eq!(desk.reads("word"), "爱");
    assert_eq!(desk.reads("under"), "ài  ·  Traditional 愛");
    assert!(desk.reads("senses").starts_with("to love"));
    all_english(&desk, &["愛"]);
    // It is asked for examples, as an English word is for one who reads Chinese.
    desk.wait(300);
    assert_eq!(desk.urls(), ["https://youdao.test/Chinese/%E7%88%B1"]);
    desk.act("say");
    assert_eq!(desk.urls(), ["https://youdao.test/Chinese/%E7%88%B1"]);
    // It is starred, and found again from the list.
    desk.act("star");
    assert!(desk.reads("under").ends_with("★ Starred"));
    desk.text("");
    all_english(&desk, &["爱"]);
    desk.click("words", "爱");
    assert_eq!(desk.reads("under"), "ài  ·  Traditional 愛  ·  ★ Starred");
}

#[test]
fn an_english_word_gives_the_chinese_and_asks_nobody() {
    let mut desk = in_english();
    desk.text("love");
    assert!(
        desk.titles("chinese").contains(&"爱"),
        "{:?}",
        desk.titles("chinese")
    );
    let row = desk
        .rows("chinese")
        .iter()
        .find(|r| r.title == "爱")
        .unwrap();
    assert!(row.subtitle.starts_with("ài · to love"), "{}", row.subtitle);
    assert_eq!(desk.reads("under"), "love in Chinese");
    let first = desk.titles("chinese")[0].to_owned();
    assert_eq!(desk.label("first"), format!("Paste {first}"));
    desk.wait(5000);
    assert!(desk.urls().is_empty());
    desk.act("first");
    assert_eq!(desk.pasted, std::slice::from_ref(&first));
    desk.act("details");
    assert_eq!(desk.reads("word"), first);
    desk.act("back");
    desk.act("whole");
    assert_eq!(desk.reads("word"), "love");
    assert!(desk.reads("under").contains(" /") && !desk.reads("senses").is_empty());
    desk.text("went");
    assert_eq!(desk.reads("under"), "go in Chinese  ·  base form of went");
}

#[test]
fn a_word_of_both_languages_is_turned_over() {
    let mut desk = in_english();
    desk.text("学校");
    assert_eq!(desk.reads("under"), "xuéxiào  ·  Traditional 學校");
    assert_eq!(desk.label("other"), "学校 in Japanese");
    desk.act("other");
    assert!(
        desk.reads("under").starts_with("がっこう"),
        "{}",
        desk.reads("under")
    );
    assert!(desk.reads("senses").contains("school"));
    assert_eq!(desk.label("other"), "学校 in Chinese");
    desk.act("other");
    assert!(desk.reads("under").starts_with("xuéxiào"));
    // No Chinese is mostly written so.
    desk.text("手紙");
    assert!(desk.reads("under").starts_with("てがみ"));
    all_english(&desk, &["手紙"]);
}

#[test]
fn what_is_open_goes_over_to_another_language() {
    let mut desk = in_english();
    desk.text("爱");
    desk.rig.panel.set_lang(Lang::Chinese);
    desk.take();
    assert!(desk.find("word").is_none() && desk.reads("under").contains("英文"));
    desk.rig.panel.set_lang(Lang::English);
    desk.take();
    assert_eq!(desk.reads("word"), "爱");
    // What is not here is looked for in English alone, whatever was chosen in Chinese.
    desk.rig.panel.kept.to = Tongue::Japanese;
    desk.text("苹果苹果");
    all_english(&desk, &["苹果苹果"]);
    desk.wait(300);
    assert!(desk.urls().contains(&format!(
        "https://youdao.test/English/{}",
        crate::youdao::encoded("苹果苹果")
    )));
    assert!(desk.actions().iter().all(|a| a.id != "to"));
    desk.text("明天下午三点开会");
    all_english(&desk, &[]);
    let page = view::settings_page(&Kept::default(), Keeps::Yes, &nobody(), Lang::English);
    page.check(0).unwrap();
    let all = serde_json::to_string(&page).unwrap();
    assert!(!all.contains(crate::terms::han), "{all}");
    for keeps in [
        Keeps::No,
        Keeps::Odd(kept::Odd::Newer),
        Keeps::Odd(kept::Odd::Broken),
    ] {
        let page = view::settings_page(&Kept::default(), keeps, &nobody(), Lang::English);
        let all = serde_json::to_string(&page).unwrap();
        assert!(!all.contains(crate::terms::han), "{all}");
    }
}

/// The page that was opened from another one, what Youdao said and why it said nothing are still there.
#[test]
fn another_language_takes_nothing_away() {
    let turn = |desk: &mut Desk, lang| {
        desk.rig.panel.set_lang(lang);
        desk.take();
    };
    let mut desk = in_english();
    desk.text("love");
    let first = desk.titles("chinese")[0].to_owned();
    desk.act("whole");
    turn(&mut desk, Lang::Chinese);
    assert_eq!(desk.reads("word"), "love");
    assert_eq!(desk.label("back"), "", "it is what was typed");
    desk.text("");
    turn(&mut desk, Lang::English);
    desk.text("love");
    desk.act("details");
    turn(&mut desk, Lang::Chinese);
    assert!(desk.reads("under").contains(&format!("「{first}」")));
    turn(&mut desk, Lang::English);
    assert_eq!(desk.reads("word"), first);
    desk.act("back");
    assert_eq!(desk.reads("under"), "love in Chinese");

    // A word out of a list, and all that is said of it, are one page in Chinese: the list is under it.
    desk.text("quota_love");
    desk.click("parts", "love");
    desk.act("whole");
    turn(&mut desk, Lang::Chinese);
    assert_eq!(desk.reads("word"), "love");
    desk.act("back");
    assert_eq!(desk.titles("parts"), ["quota", "love"]);
    turn(&mut desk, Lang::English);

    // The Japanese word of the two, and what it means in the other language.
    desk.text("学校");
    desk.act("other");
    assert!(desk.reads("senses").contains("school"));
    turn(&mut desk, Lang::Chinese);
    assert!(desk.reads("under").starts_with("がっこう"));
    assert!(!desk.reads("senses").contains("school"));
    desk.act("back");
    assert!(desk.reads("under").contains("「学校」的英文"));

    // A phrase is sent once, when the person says so.
    let mut desk = Desk::new();
    desk.text("deep fake");
    desk.act("again");
    desk.fail("?q=deep+fake");
    let asked = desk.urls().len();
    turn(&mut desk, Lang::English);
    let says = "Not in the dictionary on this PC, and there’s no internet connection";
    assert_eq!(desk.reads("under"), says);
    desk.act("again");
    desk.answer("?q=deep+fake", "deepfake");
    turn(&mut desk, Lang::Chinese);
    assert!(desk.reads("senses").contains("深度伪造"));
    desk.wait(5000);
    assert_eq!((asked, desk.urls().len()), (1, 1));
}

/// The Japanese word that came by itself is what is there in English. It is not waited for in the next panel.
#[test]
fn a_word_that_came_by_itself_is_gone_with_its_panel() {
    for again in [false, true] {
        let mut desk = Desk::away(&Kept::default());
        desk.rig.panel.books = in_english().rig.panel.books;
        desk.open_from(desk.data(), Some(1));
        desk.text("手紙");
        assert_eq!(desk.label("back"), "当中文查");
        if again {
            desk.tell(ToPlugin::Close);
            desk.open();
        }
        desk.rig.panel.set_lang(Lang::English);
        desk.take();
        desk.text("手紙");
        assert!(desk.reads("under").starts_with("てがみ"));
        assert_eq!(desk.label("back"), "");
    }
}

/// What a Japanese word for a Chinese one means is said in the language in use, whenever Youdao gave the word.
#[test]
fn what_was_heard_is_explained_in_the_language_in_use() {
    let mut panel = Rig::default().panel;
    panel.books = Books::default();
    let query = Term::new("猫", Tongue::Japanese);
    let word = Word {
        word: "猫".into(),
        ..Word::default()
    };
    let mut found = Found {
        words: vec![word],
        ..Found::default()
    };
    panel.explain(&query, &mut found);
    panel.found.push_back((query, found));
    let means = |panel: &Panel| panel.found[0].1.words[0].meaning.clone();
    let chinese = means(&panel);
    panel.set_lang(Lang::English);
    assert!(means(&panel).contains("cat"), "{}", means(&panel));
    panel.set_lang(Lang::Chinese);
    assert!(means(&panel) == chinese && !chinese.is_empty());
}

/// What the store and the panel of extensions say of it in English is what it does there.
#[test]
fn what_is_told_of_it_in_english_is_so() {
    let mut desk = in_english();
    desk.text("无处不在");
    assert_eq!(
        desk.reads("under"),
        "wú chù bù zài  ·  Traditional 無處不在"
    );
    assert!(!desk.reads("senses").contains(crate::terms::han));
    let first = |desk: &Desk| desk.actions()[0].id.clone();
    assert_eq!(first(&desk), "say");
    desk.text("食べました");
    assert!(desk.reads("under").starts_with("たべる ②"));
    assert_eq!(first(&desk), "say");
    desk.text("ubiquitous");
    assert!(!desk.rows("chinese").is_empty());
    assert!(desk.label("first").starts_with("Paste "));
    assert_eq!(first(&desk), "first");
    // Words go one way there, and have no language to change. Sentences do.
    assert!(!desk.actions().iter().any(|a| a.id == "to"));
    let [(_, sentence, _), _] = passages::for_the_store(Lang::English);
    let next = sentence.actions().iter().find(|a| a.id == "next").unwrap();
    assert_eq!(
        (&*next.label, &*next.shortcut),
        ("Change to Japanese", "ctrl+j")
    );
}

/// What is said of a word that is not here, in each way it may end.
#[test]
fn what_is_not_here_is_said_in_english() {
    let mut desk = in_english();
    desk.text("苹果苹果");
    desk.wait(300);
    let says = "Looking up “苹果苹果” online…";
    assert_eq!(desk.reads("under"), says);
    all_english(&desk, &["苹果苹果"]);
    desk.text("");
    let says = "Type a word to look it up, or a sentence to translate it";
    assert_eq!(desk.reads("said"), says);
    desk.text("爱");
    desk.act("star");
    // As it was called in 0.3.0.
    assert!(view::is_export("Export starred words"));
    desk.text(view::export_label(Lang::English));
    let says = "1 starred word. Export to a CSV file to open in Excel or Anki";
    assert_eq!(desk.reads("said"), says);
    all_english(&desk, &[]);
}

#[test]
fn what_is_put_together_out_of_words_keeps_what_was_put_together() {
    let mut desk = in_english();
    desk.text("thank you");
    assert_eq!(desk.titles("chinese"), ["谢谢你"]);
    desk.act("details");
    let made = |desk: &Desk| {
        assert_eq!(desk.reads("word"), "谢谢你");
        assert!(desk.reads("under").starts_with("xièxie nǐ"));
        assert!(!desk.reads("senses").is_empty());
    };
    made(&desk);
    // And so it does from the list.
    desk.act("star");
    desk.text("");
    desk.click("words", "谢谢你");
    made(&desk);
}

#[test]
fn what_was_starred_as_chinese_opens_as_chinese() {
    let mut desk = in_english();
    desk.text("手紙");
    desk.act("other");
    let chinese = desk.reads("under").to_owned();
    assert!(chinese.contains("Simplified 手纸"), "{chinese}");
    desk.act("star");
    desk.text("");
    desk.click("words", "手紙");
    assert_eq!(desk.reads("under"), format!("{chinese}  ·  ★ Starred"));
    desk.act("other");
    assert!(desk.reads("under").starts_with("てがみ"));
    // The Japanese one is starred for itself.
    desk.act("star");
    desk.act("back");
    assert_eq!(desk.titles("words"), ["手紙", "手紙"]);
    let japanese = desk.rows("words")[0].id.clone();
    let (list, row) = ("words".into(), japanese);
    desk.event(Event::RowClicked { list, row });
    assert!(desk.reads("under").starts_with("てがみ"));
}
