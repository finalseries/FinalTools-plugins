//! What the panel and the settings look like. Nothing is decided here: [`crate::panel`] says what there is.
//!
//! A word's page has nothing on it that takes the focus, so that Up and Down scroll it and Enter stays with the input box,
//! where it is the first of the actions. The line under the word is always there: what comes later never moves what is read.

mod passage;

use std::hash::{DefaultHasher, Hash, Hasher};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{self, Group};
use ft_plugin_guest::core::ui::{Action, Kind, ListRow, Node, RowButton, TextStyle, Tree};

use lang::Text;

use crate::answer::{base_of, taken_from};
use crate::kept::{self, Kept, Note};
use crate::kinds::{Accent, Entry, Found, Lang, Term, Tongue, Word};
use crate::panel::{brief, Keeps, Page, Shown, Trouble};
use crate::youdao::encoded;
pub(crate) use passage::{chosen_by, Askable};

/// What the settings open the panel with to write the file: a program may only do that with its panel open.
const EXPORT: Text = Text::new("导出收藏", "Export Starred Words");

/// Whether the panel was opened to write the file. The settings that opened it may have been in the other language, and somebody
/// may have it as `Export starred words`, as it was called before.
pub(crate) fn is_export(text: &str) -> bool {
    EXPORT.both().iter().any(|e| e.eq_ignore_ascii_case(text))
}

/// The panel has its language from its caller, and not from the process.
fn said(text: Text, lang: Lang) -> &'static str {
    let [chinese, english] = text.both();
    lang.say(chinese, english)
}

pub(crate) fn export_label(lang: Lang) -> &'static str {
    said(EXPORT, lang)
}

pub(crate) const UK: &str = "uk";
const US: &str = "us";
const ENGLISH: &str = "en";
pub(crate) const JAPANESE: &str = "ja";

/// Characters of a word in a notice or on a button.
pub(crate) const MOST_SAID: usize = 40;
/// Characters of a meaning in a list.
pub(crate) const MOST_GIST: usize = 120;
/// Characters of one meaning or one side of an example, and how many there are at most. With each of them behind a stroke
/// they still fit a document.
const MOST_TEXT: usize = 400;
const MOST_SENSES: usize = 24;
const MOST_EXAMPLES: usize = 8;
const MOST_GIVEN: usize = 30;
/// Those looked up last over the starred ones, and without any of these.
const LATEST: usize = 5;
const LATEST_ALONE: usize = 50;
const MOST_STARRED: usize = 200;

/// A dictionary that is opened in the browser.
pub(crate) struct Site {
    pub id: &'static str,
    label: Text,
    /// What the word is put after.
    before: &'static str,
}

/// They let no program ask them, and take a word they do not have to one that is near.
pub(crate) const SITES: [Site; 3] = [
    Site {
        id: "cambridge",
        label: Text::new("在剑桥词典打开", "Open in Cambridge Dictionary"),
        before: "https://dictionary.cambridge.org/search/direct/?datasetsearch=english-chinese-simplified&q=",
    },
    Site {
        id: "webster",
        label: Text::new("在韦氏词典打开", "Open in Merriam-Webster"),
        before: "https://www.merriam-webster.com/dictionary/",
    },
    Site {
        id: "etymonline",
        label: Text::new("在 Etymonline 看词源", "See Word Origin on Etymonline"),
        before: "https://www.etymonline.com/search?q=",
    },
];

const JAPANESE_SITES: [Site; 2] = [
    Site {
        id: "weblio",
        label: Text::new("在 Weblio 日中词典打开", "Open in Weblio Japanese–Chinese"),
        before: "https://cjjc.weblio.jp/content/",
    },
    Site {
        id: "kokugo",
        label: Text::new("在 Weblio 国语词典打开", "Open in Weblio Japanese"),
        before: "https://www.weblio.jp/content/",
    },
];

/// For one who reads English and no Chinese.
const FROM_ENGLISH: [Site; 2] = [
    Site {
        id: "jisho",
        label: Text::new("在 Jisho 打开", "Open in Jisho"),
        before: "https://jisho.org/search/",
    },
    Site {
        id: "wiktionary",
        label: Text::new("在 Wiktionary 打开", "Open in Wiktionary"),
        before: "https://en.wiktionary.org/wiki/",
    },
];

const CHINESE_SITES: [Site; 2] = [
    Site {
        id: "mdbg",
        label: Text::new("在 MDBG 打开", "Open in MDBG"),
        before: "https://www.mdbg.net/chinese/dictionary?page=worddict&wdqb=",
    },
    Site {
        id: "wiktionary",
        label: Text::new("在 Wiktionary 打开", "Open in Wiktionary"),
        before: "https://en.wiktionary.org/wiki/",
    },
];

pub(crate) fn sites(tongue: Tongue, lang: Lang) -> &'static [Site] {
    match tongue {
        Tongue::Chinese => &CHINESE_SITES,
        Tongue::Japanese if lang == Lang::English => &FROM_ENGLISH,
        Tongue::English => &SITES,
        Tongue::Japanese => &JAPANESE_SITES,
    }
}

impl Site {
    pub fn url(&self, word: &str) -> String {
        format!("{}{}", self.before, encoded(word))
    }
}

pub(crate) struct Scene<'a> {
    pub page: &'a Page,
    /// What is known of the word, from here and from Youdao.
    pub entry: Option<Entry>,
    pub found: Option<&'a Found>,
    /// Youdao is asked, or about to be.
    pub waits: bool,
    /// Youdao is asked only when the person says so.
    pub held: bool,
    pub trouble: Option<Trouble>,
    pub kept: &'a Kept,
    /// What Chinese is looked up in.
    pub to: Tongue,
    pub lang: Lang,
    pub keeps: Keeps,
    /// The Japanese word that the Chinese on show is as well.
    pub also: Option<&'a Entry>,
    /// What is known of the passage, where it is one.
    pub shown: Option<Shown>,
    /// Passages are not to be translated. Where they are and this is no page of one, there is nobody to do it.
    pub off: bool,
    /// What is under it, where it was opened from another page.
    pub back: Option<&'static str>,
    /// There is a file to be shown.
    pub wrote: bool,
    /// This FinalTools has no page for the settings.
    pub all: bool,
    /// This FinalTools puts a text where the person writes, and has [`TextStyle::Display`]: both came with one version.
    pub pastes: bool,
}

pub(crate) fn tree(scene: &Scene) -> Tree {
    let lang = scene.lang;
    let (mut children, mut actions) = match scene.page {
        Page::Empty => empty(scene),
        Page::Export => export(scene),
        Page::Word {
            term,
            inside,
            other,
            ..
        } => word_page(scene, term, inside.as_deref(), other.as_deref()),
        Page::Given { entry, words } => given_page(scene, entry, words),
        Page::Parts(entries) => parts(entries, lang),
        Page::Chinese { text, .. } => chinese(scene, text),
        Page::Passage { word, .. } => match &scene.shown {
            Some(shown) => passage::page(scene, shown, word.is_some()),
            None => (Vec::new(), Vec::new()),
        },
        Page::Other(text) => other(text, scene.off, lang),
    };
    if let Some(back) = scene.back {
        actions.push(action("back", back, "ctrl+b"));
    }
    if !matches!(scene.page, Page::Export) && !scene.kept.starred().is_empty() {
        actions.push(action("export", export_label(lang), ""));
    }
    if scene.wrote {
        let label = lang.say("打开导出文件的文件夹", "Show Exported File");
        actions.push(action("folder", label, ""));
    }
    if !actions.is_empty() {
        children.push(node("actions", Kind::Actions { actions }));
    }
    Tree {
        root: node("all", Kind::Column { children }),
    }
}

type Part = (Vec<Node>, Vec<Action>);

fn word_page(scene: &Scene, term: &Term, inside: Option<&str>, other: Option<&Entry>) -> Part {
    let lang = scene.lang;
    let entry = scene.entry.as_ref();
    let term = entry.map_or_else(|| term.clone(), Entry::term);
    let word = &term.text;
    let starred = scene.kept.is_starred(&term);
    let accent = scene.kept.accent;
    let largest = if scene.pastes {
        TextStyle::Display
    } else {
        TextStyle::Title
    };
    let mut lines = vec![text("word", largest, &line(word, MOST_GIST))];
    let mut under = Vec::new();
    match entry {
        Some(entry) => {
            under.push(known_sound(entry, accent, lang));
            under.extend(Some(entry.also.clone()).filter(|also| !also.is_empty()));
            let form = entry.form.as_deref().filter(|form| *form != entry.word);
            under.extend(form.map(|form| base_of(&line(form, MOST_SAID), lang)));
        }
        None if scene.waits => under.push(lang.say("正在联网查…", "Looking it up online…").into()),
        None if scene.held => {
            under.push(
                lang.say(
                    "本机没有这个短语。按 Enter 联网查，会把它发给有道词典",
                    "This phrase isn’t in the dictionary on this PC. Press Enter to look it up online, which sends it to Youdao Dictionary",
                )
                .into(),
            );
        }
        None => under.push(missing(scene).into()),
    }
    under.extend(inside.map(|name| taken_from(&line(name, MOST_SAID), lang)));
    under.extend(starred.then(|| lang.say("★ 已收藏", "★ Starred").into()));
    lines.push(hint("under", &under.join("  ·  ")));
    if let Some(entry) = entry.filter(|e| !e.senses.is_empty()) {
        lines.push(node("senses", senses(entry)));
    }
    if entry.is_some() {
        let trouble = scene.trouble.map(|trouble| match trouble {
            Trouble::Net => lang.say(
                "没连上网，这里只有本机的释义",
                "No internet connection. Showing only what’s on this PC",
            ),
            Trouble::Service => lang.say(
                "有道这次没有给出结果，这里只有本机的释义",
                "Youdao didn’t return a result this time. Showing only what’s on this PC",
            ),
        });
        lines.extend(trouble.map(|trouble| hint("trouble", trouble)));
    }
    if let Some(found) = scene.found.filter(|f| !f.examples.is_empty()) {
        lines.push(node("line", Kind::Divider));
        lines.push(node("examples", examples(found, term.tongue)));
    }

    let again = again(scene, lang.say("联网查", "Look Up Online"));
    let mut actions = Vec::new();
    // With nothing to read this is what Enter is for.
    if (scene.trouble.is_some() || scene.held) && entry.is_none() {
        actions.push(again.clone());
    }
    actions.push(action("say", lang.say("发音", "Play Pronunciation"), ""));
    actions.extend(other.map(|other| {
        let (to, word) = (other.tongue, line(&other.word, MOST_SAID));
        let label = if to == Tongue::Chinese {
            format!("{word} in Chinese")
        } else {
            format!("{word} in Japanese")
        };
        action("other", &label, "ctrl+j")
    }));
    actions.push(Action {
        enabled: entry.is_some(),
        ..star(starred, lang)
    });
    actions.push(action("copy", lang.say("复制单词", "Copy Word"), ""));
    let kana = entry.is_some_and(|e| !e.kana.is_empty() && e.kana != e.word);
    actions.extend(kana.then(|| action("kana", lang.say("复制假名", "Copy Kana"), "")));
    let turn = match accent {
        Accent::Us => lang.say("换成英音", "Use British Pronunciation"),
        Accent::Uk => lang.say("换成美音", "Use American Pronunciation"),
    };
    let english = term.tongue == Tongue::English;
    actions.extend(english.then(|| action("accent", turn, "")));
    if (scene.trouble.is_some() || scene.held) && entry.is_some() {
        actions.push(again);
    }
    actions.extend(
        sites(term.tongue, lang)
            .iter()
            .map(|site| action(site.id, said(site.label, lang), "")),
    );
    (lines, actions)
}

fn star(starred: bool, lang: Lang) -> Action {
    let label = if starred {
        lang.say("取消收藏", "Unstar")
    } else {
        lang.say("收藏", "Star")
    };
    action("star", label, "ctrl+s")
}

/// The Chinese for an English word, as [`chinese`] has the English for a Chinese one.
fn given_page(scene: &Scene, entry: &Entry, words: &[Entry]) -> Part {
    let lang = scene.lang;
    let word = line(&entry.word, MOST_SAID);
    let starred = scene.kept.is_starred(&entry.term());
    let mut under = vec![format!("{word} in Chinese")];
    let form = entry.form.as_deref().filter(|form| *form != entry.word);
    under.extend(form.map(|form| base_of(&line(form, MOST_SAID), lang)));
    under.extend(starred.then(|| "★ Starred".into()));
    let details = || RowButton {
        id: "details".into(),
        label: "Details".into(),
    };
    let row = |e: &Entry| row(&e.term(), &brief(e, lang), "", Some(details()));
    let rows = words.iter().map(row).collect();
    let lines = vec![
        hint("under", &under.join("  ·  ")),
        node("chinese", Kind::List { rows }),
    ];
    let mut actions = Vec::new();
    if let Some(first) = words.first() {
        actions.push(action("first", &give(scene, &first.word), ""));
        let details = format!("Show Details for {}", line(&first.word, MOST_SAID));
        actions.push(action("details", &details, ""));
    }
    actions.push(star(starred, lang));
    actions.push(action("whole", &format!("Show Full Entry for {word}"), ""));
    (lines, actions)
}

fn give(scene: &Scene, word: &str) -> String {
    let give = if scene.pastes {
        scene.lang.say("贴回", "Paste")
    } else {
        scene.lang.say("复制", "Copy")
    };
    format!("{give} {}", line(word, MOST_SAID))
}

/// Asks Youdao, for the first time or once more.
fn again(scene: &Scene, first: &str) -> Action {
    let again = scene.lang.say("再查一次", "Try Again");
    let label = if scene.held { first } else { again };
    action("again", label, "")
}

/// Why there is nothing on a word.
fn missing(scene: &Scene) -> &'static str {
    let lang = scene.lang;
    match scene.trouble {
        Some(Trouble::Net) => lang.say(
            "本机没有这个词，也没连上网",
            "Not in the dictionary on this PC, and there’s no internet connection",
        ),
        Some(Trouble::Service) => lang.say(
            "本机没有这个词，有道这次也没有给出结果",
            "Not in the dictionary on this PC, and Youdao didn’t return a result this time",
        ),
        None if !scene.kept.online => lang.say(
            "本机没有这个词，「联网查词」现在关着",
            "Not in the dictionary on this PC, and looking up words online is turned off",
        ),
        None => lang.say("没有查到这个词", "No results for this word"),
    }
}

/// The same with something there where it is not known.
fn known_sound(entry: &Entry, accent: Accent, lang: Lang) -> String {
    let voice = match (entry.tongue, accent) {
        (Tongue::Japanese, _) => lang.say("日语", "Japanese"),
        (Tongue::Chinese, _) => lang.say("中文", "Chinese"),
        (_, Accent::Uk) => lang.say("英音", "British"),
        (_, Accent::Us) => lang.say("美音", "American"),
    };
    sound(entry, accent, lang).unwrap_or_else(|| voice.into())
}

/// How the word is said, where that is known: an English one in the accent the person chose if it can be, and a Japanese one
/// as `ねこ ①`.
pub(crate) fn sound(entry: &Entry, accent: Accent, lang: Lang) -> Option<String> {
    match entry.tongue {
        Tongue::English => return ipa(entry, accent, lang),
        Tongue::Chinese => {
            return Some(line(&entry.pinyin, MOST_SAID)).filter(|p| !p.is_empty());
        }
        Tongue::Japanese => {}
    }
    let tone = match entry.tone.parse::<u32>() {
        Ok(0) => Some('⓪'),
        Ok(n @ 1..=20) => char::from_u32('①' as u32 + n - 1),
        _ => None,
    };
    let kana = line(&entry.kana, MOST_SAID);
    match tone {
        _ if kana.is_empty() => None,
        Some(tone) => Some(format!("{kana} {tone}")),
        None => (entry.kana != entry.word).then_some(kana),
    }
}

fn ipa(entry: &Entry, accent: Accent, lang: Lang) -> Option<String> {
    let (uk, us) = (
        (lang.say("英", "UK"), &entry.uk),
        (lang.say("美", "US"), &entry.us),
    );
    let (own, other) = match accent {
        Accent::Uk => (uk, us),
        Accent::Us => (us, uk),
    };
    let known = [own, other].into_iter().find(|(_, ipa)| !ipa.is_empty());
    known.map(|(name, ipa)| format!("{name} /{}/", line(ipa, MOST_SAID)))
}

fn senses(entry: &Entry) -> Kind {
    let sense = |s: &crate::kinds::Sense| {
        let (part, text) = (line(&s.part, MOST_SAID), plain(&line(&s.text, MOST_TEXT)));
        match part.is_empty() {
            true => text,
            false => format!("*{}*  {text}", plain(&part)),
        }
    };
    let senses: Vec<String> = entry.senses.iter().take(MOST_SENSES).map(sense).collect();
    Kind::Document {
        text: senses.join("\n\n"),
    }
}

/// With what the word is in first.
fn examples(found: &Found, tongue: Tongue) -> Kind {
    let side = |text: &str| plain(&line(text, MOST_TEXT));
    let first = found.examples.iter().take(MOST_EXAMPLES);
    let both = first.map(|e| match tongue {
        Tongue::Chinese => format!("{}\n{}", side(&e.chinese), side(&e.text)),
        _ => format!("{}\n{}", side(&e.text), side(&e.chinese)),
    });
    Kind::Document {
        text: both.collect::<Vec<_>>().join("\n\n"),
    }
}

/// `text` of one line with no mark of a document in it.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '*' | '`' | '[' | ']' | '#' | '>' | '-') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn parts(entries: &[Entry], lang: Lang) -> Part {
    let row = |e: &Entry| row(&e.term(), &brief(e, lang), "", None);
    let rows = entries.iter().map(row).collect();
    let alike = entries.iter().all(|e| e.tongue == Tongue::Japanese);
    let lines = vec![
        hint(
            "under",
            if alike {
                lang.say("读作这个音的几个词", "Words with this pronunciation")
            } else {
                lang.say("名字里的这几个词", "Words in this name")
            },
        ),
        node("parts", Kind::List { rows }),
    ];
    let first = entries.first().map(|e| look_at(&e.word, lang));
    (lines, first.into_iter().collect())
}

/// The words for a Chinese expression, as far as there is room.
pub(crate) fn given(found: &Found) -> impl Iterator<Item = &Word> {
    found.words.iter().take(MOST_GIVEN)
}

fn chinese(scene: &Scene, text: &str) -> Part {
    let words: Vec<&Word> = scene.found.into_iter().flat_map(given).collect();
    let (to, lang) = (scene.to, scene.lang);
    // One language: in English neither is named, for Chinese is explained there.
    let (name, other) = match to {
        Tongue::Japanese => ("日语", "英文"),
        _ => ("英文", "日语"),
    };
    // One language: it is offered only to one who reads Chinese. Off the net there is neither.
    let turn = action("to", &format!("换成{other}说法"), "ctrl+j");
    let turn = (scene.kept.online && lang == Lang::Chinese).then_some(turn);
    let also = scene.also.map(|e| {
        let about = brief(e, lang);
        let about = match lang {
            Lang::Chinese => format!("日语 · {about}"),
            Lang::English => about,
        };
        row(&e.term(), &about, "", None)
    });
    let Some(first) = words.first() else {
        let said = line(text, MOST_SAID);
        let state = match scene.trouble {
            _ if scene.waits => lang.say(
                format!("正在找「{said}」的{name}…"),
                format!("Looking up “{said}” online…"),
            ),
            _ if scene.held => lang.say(
                format!("按 Enter 联网找「{said}」的{name}，会把它发给有道词典"),
                format!(
                    "Press Enter to look up “{said}” online, which sends it to Youdao Dictionary"
                ),
            ),
            Some(Trouble::Net) => lang.say(
                format!("没连上网，找不了{name}说法"),
                "Not in the dictionary on this PC, and there’s no internet connection".into(),
            ),
            Some(Trouble::Service) => lang
                .say(
                    "有道这次没有给出结果",
                    "Youdao didn’t return a result this time",
                )
                .into(),
            None if !scene.kept.online => lang.say(
                format!("找{name}说法要联网，「联网查词」现在关着"),
                "Not in the dictionary on this PC, and looking up words online is turned off"
                    .into(),
            ),
            None => lang.say(
                format!("没有找到「{said}」的{name}说法"),
                format!("No results for “{said}”"),
            ),
        };
        let asks = scene.trouble.is_some() || scene.held;
        let mut actions: Vec<Action> = Vec::new();
        if scene.waits {
            // Enter is for what comes, and not for what stands first until then.
            let enabled = false;
            let wait = action("wait", lang.say("正在找…", "Looking Up…"), "");
            actions.push(Action { enabled, ..wait });
        }
        actions.extend(asks.then(|| {
            let label = lang.say(format!("联网找{name}"), "Look Up Online".into());
            again(scene, &label)
        }));
        actions.extend(scene.also.map(|e| Action {
            id: "also".into(),
            ..look_at(&e.word, lang)
        }));
        actions.extend(turn);
        let mut lines = vec![hint("under", &state)];
        let rows: Vec<ListRow> = also.into_iter().collect();
        if !rows.is_empty() {
            lines.push(node("english", Kind::List { rows }));
        }
        return (lines, actions);
    };
    let details = || RowButton {
        id: "details".into(),
        label: lang.say("看释义", "Details").into(),
    };
    let row = |w: &&Word| row(&Term::new(&w.word, to), &w.meaning, "", Some(details()));
    let rows = words.iter().map(row).chain(also).collect();
    let give = give(scene, &first.word);
    let details = line(&first.word, MOST_SAID);
    let details = lang.say(
        format!("看 {details} 的释义"),
        format!("Show Details for {details}"),
    );
    (
        vec![node("english", Kind::List { rows })],
        [action("first", &give, ""), action("details", &details, "")]
            .into_iter()
            .chain(turn)
            .collect(),
    )
}

fn other(text: &str, off: bool, lang: Lang) -> Part {
    // A number, an address or a key is no sentence.
    let lines = if crate::passage::meant(text, lang).is_none() {
        vec![text_line(lang.say(
            "这不是词典里的词，也不会发送出去",
            "This isn’t a word for a dictionary. It isn’t sent anywhere",
        ))]
    } else {
        passage::nobody(off, lang)
    };
    (lines, vec![action("copy", lang.say("复制", "Copy"), "")])
}

fn text_line(line: &str) -> Node {
    text("said", TextStyle::Body, line)
}

fn export(scene: &Scene) -> Part {
    let lang = scene.lang;
    let (count, actions) = match scene.kept.starred().len() {
        0 => (
            lang.say(
                "还没有收藏。查到一个词，按 Ctrl+S 就收藏了",
                "No starred words yet. Look up a word, then press Ctrl+S to star it",
            )
            .into(),
            Vec::new(),
        ),
        count => (
            lang.say(
                format!("收藏了 {count} 个词，可以存成 CSV 文件，用 Excel 或 Anki 打开"),
                format!(
                    "{}. Export to a CSV file to open in Excel or Anki",
                    lang::count(count, "starred word", "starred words")
                ),
            ),
            vec![action("export", lang.say("导出", "Export"), "")],
        ),
    };
    (vec![text_line(&count)], actions)
}

/// What stands in the list of the empty panel: one list, so that the arrows go through all of it.
pub(crate) fn notes(kept: &Kept) -> impl Iterator<Item = &Note> {
    let latest = if kept.starred().is_empty() {
        LATEST_ALONE
    } else {
        LATEST
    };
    let latest = &kept.seen()[..kept.seen().len().min(latest)];
    let starred = kept.starred().iter().take(MOST_STARRED);
    let others = starred.filter(|s| latest.iter().all(|l| l.term() != s.term()));
    latest.iter().chain(others)
}

fn empty(scene: &Scene) -> Part {
    let (kept, lang) = (scene.kept, scene.lang);
    let (mut lines, mut actions) = (Vec::new(), Vec::new());
    let rows: Vec<ListRow> = notes(kept)
        .map(|n| {
            let starred = kept.is_starred(&n.term());
            row(&n.term(), &n.meaning, if starred { "★" } else { "" }, None)
        })
        .collect();
    if let Some(first) = notes(kept).next() {
        lines.push(hint(
            "under",
            lang.say("最近查过的和收藏的", "Recent and starred words"),
        ));
        lines.push(node("words", Kind::List { rows }));
        actions.push(look_at(&first.word, lang));
        let more = kept.starred().len().saturating_sub(MOST_STARRED);
        if more > 0 {
            let more = lang.say(
                format!("还有 {more} 个收藏，导出后可以看到全部"),
                format!(
                    "{}. Export to see them all",
                    lang::count(more, "more starred word", "more starred words")
                ),
            );
            lines.push(hint("more", &more));
        }
    } else {
        lines.push(text_line(lang.say(
            "打一个词看意思，打一句话翻译",
            "Type a word to look it up, or a sentence to translate it",
        )));
    }
    let danger = |id, label| Action {
        danger: true,
        ..action(id, label, "")
    };
    if !kept.seen().is_empty() {
        actions.push(danger(
            "forget",
            lang.say("清除最近查过的", "Clear Recent Words"),
        ));
    }
    if let Keeps::Odd(_) = scene.keeps {
        actions.push(danger(
            "restart",
            lang.say(
                "重新设置，收藏、最近查过的和 API 密钥会清空",
                "Start Over and Delete Starred and Recent Words and API Keys",
            ),
        ));
    }
    if scene.all {
        let online = if kept.online {
            lang.say("关掉联网查词", "Stop Looking Up Words Online")
        } else {
            lang.say("打开联网查词", "Look Up Words Online")
        };
        let remember = if kept.remember {
            lang.say("不再记住最近查过的", "Stop Remembering Recent Words")
        } else {
            lang.say("记住最近查过的", "Remember Recent Words")
        };
        actions.push(action("online", online, ""));
        let passages = if scene.off {
            lang.say("打开翻译句子", "Translate Sentences")
        } else {
            lang.say("关掉翻译句子", "Stop Translating Sentences")
        };
        actions.push(action("passages", passages, ""));
        actions.push(action("remember", remember, ""));
    }
    (lines, actions)
}

pub(crate) fn settings_page(
    kept: &Kept,
    keeps: Keeps,
    askable: &Askable,
    lang: Lang,
) -> settings::Page {
    if keeps != Keeps::Yes {
        return settings::Page::new().group(unread(keeps, lang));
    }
    let (uk, us) = (
        (UK, lang.say("英音", "British")),
        (US, lang.say("美音", "American")),
    );
    let accent = match kept.accent {
        Accent::Uk => UK,
        Accent::Us => US,
    };
    let to = match kept.to {
        Tongue::Japanese => JAPANESE,
        _ => ENGLISH,
    };
    let mut look = Group::titled(lang.say("查词", "Words")).toggle(
        "online",
        lang.say("联网查词", "Look up words online"),
        kept.online,
    );
    if lang == Lang::Chinese {
        look = look.segments(
            "to",
            // One language: only one who reads Chinese is asked.
            "中文查成",
            &[(ENGLISH, "英文"), (JAPANESE, "日语")],
            to,
        );
    }
    let look = look
        .segments(
            "accent",
            lang.say("英语发音", "English pronunciation"),
            &[uk, us],
            accent,
        )
        .note(lang.say(
            "例句、新词、中文找外文和发音来自有道词典，会发送你查的那个词。句子不会发给有道；词库没有的短语和超过四个字的中文、日语，按 Enter 才发送。关掉后只查本机的词库，发音也不能用。",
            "Examples, new words, and pronunciations come from Youdao Dictionary, which receives the word you look up. Sentences aren’t sent to Youdao. If the dictionary on this PC doesn’t have a phrase, or Chinese or Japanese text longer than four characters, it’s sent only when you press Enter. When this is off, only the dictionary on this PC is used, and pronunciations aren’t available.",
        ));
    let (seen, starred) = (kept.seen().len(), kept.starred().len());
    let many = |count: usize| match count {
        0 => lang.say("还没有", "None yet").to_string(),
        count => lang.say(format!("{count} 个词"), lang::count(count, "word", "words")),
    };
    let gone = lang.say(
        "最近查过的词会从这台电脑上删除，收藏的词还在。",
        "Recent words are deleted from this PC. Starred words are kept.",
    );
    let list = Group::titled(lang.say("记录", "History"))
        .toggle(
            "remember",
            lang.say("记住最近查过的", "Remember recent words"),
            kept.remember,
        )
        .danger(
            "forget",
            lang.say("清除最近查过的…", "Clear Recent Words…"),
            gone,
            lang.say("清除", "Clear"),
        )
        .detail(&many(seen))
        .enabled(seen > 0)
        .panel("export", export_label(lang), export_label(lang))
        .detail(&many(starred))
        .enabled(starred > 0)
        .note(lang.say(
            "记录加密保存在这台电脑上。导出的是 CSV 文件，可以用 Excel 或 Anki 打开。",
            "Your history is encrypted and stays on this PC. Starred words are exported as a CSV file that opens in Excel or Anki.",
        ));
    let page = settings::Page::new()
        .group(passage::settings_group(kept, askable, lang))
        .group(look)
        .group(list);
    passage::settings_pages(page, kept, lang)
}

fn unread(keeps: Keeps, lang: Lang) -> Group {
    let detail = match keeps {
        Keeps::Odd(kept::Odd::Newer) => lang.say(
            "它来自更新版的翻译。更新插件后就能用",
            "They’re from a newer version of Translate. Update the extension to use them",
        ),
        Keeps::Odd(kept::Odd::Broken) => lang.say(
            "它已经损坏。现在只查本机的词库",
            "They’re damaged. For now, only the dictionary on this PC is used",
        ),
        _ => lang.say(
            "现在只查本机的词库。请重新打开 FinalTools 再试",
            "For now, only the dictionary on this PC is used. Quit FinalTools, open it again, and try again",
        ),
    };
    let value = String::new();
    let level = Level::Error;
    let info = settings::Kind::Info { value, level };
    let group = Group::new()
        .row(
            "unread",
            lang.say("读不了保存的设置", "Couldn’t read your saved settings"),
            info,
        )
        .detail(detail);
    if let Keeps::Odd(_) = keeps {
        let gone = lang.say(
            "收藏、最近查过的词和 API 密钥会清空，不能恢复。",
            "Your starred and recent words and API keys are deleted. This can’t be undone.",
        );
        return group.danger(
            "restart",
            lang.say("重新设置…", "Start Over…"),
            gone,
            lang.say("重新设置", "Start Over"),
        );
    }
    group
}

/// The id of a word's row, so that the row stays the same one while others come and go.
pub(crate) fn row_id(term: &Term) -> String {
    let mut hasher = DefaultHasher::new();
    term.hash(&mut hasher);
    format!("w{:x}", hasher.finish())
}

fn row(term: &Term, meaning: &str, right: &str, button: Option<RowButton>) -> ListRow {
    ListRow {
        id: row_id(term),
        icon: None,
        title: line(&term.text, MOST_GIST),
        subtitle: line(meaning, MOST_GIST),
        right: right.into(),
        buttons: button.into_iter().collect(),
    }
}

fn look_at(word: &str, lang: Lang) -> Action {
    let look = lang.say("看", "Look Up");
    action("first", &format!("{look} {}", line(word, MOST_SAID)), "")
}

fn action(id: &str, label: &str, shortcut: &str) -> Action {
    Action {
        id: id.into(),
        label: label.into(),
        shortcut: shortcut.into(),
        enabled: true,
        danger: false,
    }
}

fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

fn text(id: &str, style: TextStyle, text: &str) -> Node {
    let text = text.into();
    node(id, Kind::Text { text, style })
}

fn hint(id: &str, line: &str) -> Node {
    text(id, TextStyle::Hint, line)
}

/// `text` in one line of at most `most` characters.
pub(crate) fn line(text: &str, most: usize) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect();
    let whole = words.join(" ");
    if whole.chars().count() <= most {
        return whole;
    }
    let mut cut: String = whole.chars().take(most - 1).collect();
    cut.push('…');
    cut
}
