//! What the panel and the settings look like. Nothing is decided here: [`crate::panel`] says what there is.
//!
//! A word's page has nothing on it that takes the focus, so that Up and Down scroll it and Enter stays with the input box,
//! where it is the first of the actions. The line under the word is always there: what comes later never moves what is read.

use std::hash::{DefaultHasher, Hash, Hasher};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{self, Group};
use ft_plugin_guest::core::ui::{Action, Kind, ListRow, Node, RowButton, TextStyle, Tree};

use crate::kept::{self, Kept, Note};
use crate::kinds::{Accent, Entry, Found, Term, Tongue, Word};
use crate::panel::{brief, Keeps, Page, Trouble};
use crate::youdao::encoded;

/// What the settings open the panel with to write the file: a program may only do that with its panel open.
pub(crate) const EXPORT: &str = "导出收藏";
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
    label: &'static str,
    /// What the word is put after.
    before: &'static str,
}

/// They let no program ask them, and take a word they do not have to one that is near.
pub(crate) const SITES: [Site; 3] = [
    Site {
        id: "cambridge",
        label: "在剑桥词典打开",
        before: "https://dictionary.cambridge.org/search/direct/?datasetsearch=english-chinese-simplified&q=",
    },
    Site {
        id: "webster",
        label: "在韦氏词典打开",
        before: "https://www.merriam-webster.com/dictionary/",
    },
    Site {
        id: "etymonline",
        label: "在 Etymonline 看词源",
        before: "https://www.etymonline.com/search?q=",
    },
];

const JAPANESE_SITES: [Site; 2] = [
    Site {
        id: "weblio",
        label: "在 Weblio 日中词典打开",
        before: "https://cjjc.weblio.jp/content/",
    },
    Site {
        id: "kokugo",
        label: "在 Weblio 国语词典打开",
        before: "https://www.weblio.jp/content/",
    },
];

pub(crate) fn sites(tongue: Tongue) -> &'static [Site] {
    match tongue {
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
    pub keeps: Keeps,
    /// The Japanese word that the Chinese on show is as well.
    pub also: Option<&'a Entry>,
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
    let (mut children, mut actions) = match scene.page {
        Page::Empty => empty(scene),
        Page::Export => export(scene),
        Page::Word { term, inside, .. } => word_page(scene, term, inside.as_deref()),
        Page::Parts(entries) => parts(entries),
        Page::Chinese { text, .. } => chinese(scene, text),
        Page::Other(text) => other(text),
    };
    if let Some(back) = scene.back {
        actions.push(action("back", back, "ctrl+b"));
    }
    if !matches!(scene.page, Page::Export) && !scene.kept.starred().is_empty() {
        actions.push(action("export", "导出收藏", ""));
    }
    if scene.wrote {
        actions.push(action("folder", "打开导出文件的文件夹", ""));
    }
    if !actions.is_empty() {
        children.push(node("actions", Kind::Actions { actions }));
    }
    Tree {
        root: node("all", Kind::Column { children }),
    }
}

type Part = (Vec<Node>, Vec<Action>);

fn word_page(scene: &Scene, term: &Term, inside: Option<&str>) -> Part {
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
            under.push(known_sound(entry, accent));
            let form = entry.form.as_deref().filter(|form| *form != entry.word);
            under.extend(form.map(|form| format!("{} 的原形", line(form, MOST_SAID))));
        }
        None if scene.waits => under.push("正在联网查…".into()),
        None if scene.held => {
            under.push("本机没有这个短语。按 Enter 联网查，会把它发给有道词典".into());
        }
        None => under.push(missing(scene).into()),
    }
    under.extend(inside.map(|name| format!("取自 {}", line(name, MOST_SAID))));
    under.extend(starred.then(|| "★ 已收藏".into()));
    lines.push(hint("under", &under.join("  ·  ")));
    if let Some(entry) = entry.filter(|e| !e.senses.is_empty()) {
        lines.push(node("senses", senses(entry)));
    }
    if entry.is_some() {
        let trouble = scene.trouble.map(|trouble| match trouble {
            Trouble::Net => "没连上网，这里只有本机的释义",
            Trouble::Service => "有道这次没有给出结果，这里只有本机的释义",
        });
        lines.extend(trouble.map(|trouble| hint("trouble", trouble)));
    }
    if let Some(found) = scene.found.filter(|f| !f.examples.is_empty()) {
        lines.push(node("line", Kind::Divider));
        lines.push(node("examples", examples(found)));
    }

    let again = again(scene, "联网查");
    let mut actions = Vec::new();
    // With nothing to read this is what Enter is for.
    if (scene.trouble.is_some() || scene.held) && entry.is_none() {
        actions.push(again.clone());
    }
    actions.push(action("say", "发音", ""));
    let star = if starred { "取消收藏" } else { "收藏" };
    actions.push(Action {
        enabled: entry.is_some(),
        ..action("star", star, "ctrl+s")
    });
    actions.push(action("copy", "复制单词", ""));
    let kana = entry.is_some_and(|e| !e.kana.is_empty() && e.kana != e.word);
    actions.extend(kana.then(|| action("kana", "复制假名", "")));
    let other = match accent {
        Accent::Us => "换成英音",
        Accent::Uk => "换成美音",
    };
    let english = term.tongue == Tongue::English;
    actions.extend(english.then(|| action("accent", other, "")));
    if (scene.trouble.is_some() || scene.held) && entry.is_some() {
        actions.push(again);
    }
    actions.extend(
        sites(term.tongue)
            .iter()
            .map(|site| action(site.id, site.label, "")),
    );
    (lines, actions)
}

/// Asks Youdao, for the first time or once more.
fn again(scene: &Scene, first: &str) -> Action {
    let label = if scene.held { first } else { "再查一次" };
    action("again", label, "")
}

/// Why there is nothing on a word.
fn missing(scene: &Scene) -> &'static str {
    match scene.trouble {
        Some(Trouble::Net) => "本机没有这个词，也没连上网",
        Some(Trouble::Service) => "本机没有这个词，有道这次也没有给出结果",
        None if !scene.kept.online => "本机没有这个词，「联网查词」现在关着",
        None => "没有查到这个词",
    }
}

/// The same with something there where it is not known.
fn known_sound(entry: &Entry, accent: Accent) -> String {
    let voice = match (entry.tongue, accent) {
        (Tongue::Japanese, _) => "日语",
        (_, Accent::Uk) => "英音",
        (_, Accent::Us) => "美音",
    };
    sound(entry, accent).unwrap_or_else(|| voice.into())
}

/// How the word is said, where that is known: an English one in the accent the person chose if it can be, and a Japanese one
/// as `ねこ ①`.
pub(crate) fn sound(entry: &Entry, accent: Accent) -> Option<String> {
    if entry.tongue == Tongue::English {
        return ipa(entry, accent);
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

fn ipa(entry: &Entry, accent: Accent) -> Option<String> {
    let (uk, us) = (("英", &entry.uk), ("美", &entry.us));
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

fn examples(found: &Found) -> Kind {
    let side = |text: &str| plain(&line(text, MOST_TEXT));
    let first = found.examples.iter().take(MOST_EXAMPLES);
    let both = first.map(|e| format!("{}\n{}", side(&e.text), side(&e.chinese)));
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

fn parts(entries: &[Entry]) -> Part {
    let row = |e: &Entry| row(&e.term(), &brief(e), "", None);
    let rows = entries.iter().map(row).collect();
    let alike = entries.iter().all(|e| e.tongue == Tongue::Japanese);
    let lines = vec![
        hint(
            "under",
            if alike {
                "读作这个音的几个词"
            } else {
                "名字里的这几个词"
            },
        ),
        node("parts", Kind::List { rows }),
    ];
    let first = entries.first().map(|e| look_at(&e.word));
    (lines, first.into_iter().collect())
}

/// The words for a Chinese expression, as far as there is room.
pub(crate) fn given(found: &Found) -> impl Iterator<Item = &Word> {
    found.words.iter().take(MOST_GIVEN)
}

fn chinese(scene: &Scene, text: &str) -> Part {
    let words: Vec<&Word> = scene.found.into_iter().flat_map(given).collect();
    let to = scene.kept.to;
    let (name, other) = match to {
        Tongue::English => ("英文", "日语"),
        Tongue::Japanese => ("日语", "英文"),
    };
    // Off the net there is neither.
    let turn = action("to", &format!("换成{other}说法"), "ctrl+j");
    let turn = scene.kept.online.then_some(turn);
    let also = scene.also.map(|e| {
        let about = format!("日语 · {}", brief(e));
        row(&e.term(), &about, "", None)
    });
    let Some(first) = words.first() else {
        let said = line(text, MOST_SAID);
        let state = match scene.trouble {
            _ if scene.waits => format!("正在找「{said}」的{name}…"),
            _ if scene.held => format!("按 Enter 联网找「{said}」的{name}，会把它发给有道词典"),
            Some(Trouble::Net) => format!("没连上网，找不了{name}说法"),
            Some(Trouble::Service) => "有道这次没有给出结果".into(),
            None if !scene.kept.online => format!("找{name}说法要联网，「联网查词」现在关着"),
            None => format!("没有找到「{said}」的{name}说法"),
        };
        let asks = scene.trouble.is_some() || scene.held;
        let mut actions: Vec<Action> = Vec::new();
        if scene.waits {
            // Enter is for what comes, and not for what stands first until then.
            let enabled = false;
            let wait = action("wait", "正在找…", "");
            actions.push(Action { enabled, ..wait });
        }
        actions.extend(asks.then(|| again(scene, &format!("联网找{name}"))));
        actions.extend(scene.also.map(|e| Action {
            id: "also".into(),
            ..look_at(&e.word)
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
        label: "看释义".into(),
    };
    let row = |w: &&Word| row(&Term::new(&w.word, to), &w.meaning, "", Some(details()));
    let rows = words.iter().map(row).chain(also).collect();
    let give = if scene.pastes { "贴回" } else { "复制" };
    let give = format!("{give} {}", line(&first.word, MOST_SAID));
    let details = format!("看 {} 的释义", line(&first.word, MOST_SAID));
    (
        vec![node("english", Kind::List { rows })],
        [action("first", &give, ""), action("details", &details, "")]
            .into_iter()
            .chain(turn)
            .collect(),
    )
}

fn other(text: &str) -> Part {
    // A number, an address or a key is no sentence.
    let one = text.is_ascii() && !text.contains(char::is_whitespace);
    let lines = if one {
        vec![text_line("这不是词典里的词，也不会发送出去")]
    } else {
        // FinalTools empties the input box when the panel goes.
        vec![
            text_line("词典帮不上这段文字，也不会发送出去"),
            hint(
                "ask",
                "想翻译：按 Enter 复制，按 Esc 退出查词，贴到输入框，再按 Ctrl+Enter 交给「问 AI」插件",
            ),
        ]
    };
    (lines, vec![action("copy", "复制", "")])
}

fn text_line(line: &str) -> Node {
    text("said", TextStyle::Body, line)
}

fn export(scene: &Scene) -> Part {
    let (count, actions) = match scene.kept.starred().len() {
        0 => (NOTHING_STARRED.into(), Vec::new()),
        count => (
            format!("收藏了 {count} 个词，可以存成 CSV 文件，用 Excel 或 Anki 打开"),
            vec![action("export", "导出", "")],
        ),
    };
    (vec![text_line(&count)], actions)
}

const NOTHING_STARRED: &str = "还没有收藏。查到一个词，按 Ctrl+S 就收藏了";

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
    let kept = scene.kept;
    let (mut lines, mut actions) = (Vec::new(), Vec::new());
    let rows: Vec<ListRow> = notes(kept)
        .map(|n| {
            let starred = kept.is_starred(&n.term());
            row(&n.term(), &n.meaning, if starred { "★" } else { "" }, None)
        })
        .collect();
    if let Some(first) = notes(kept).next() {
        lines.push(hint("under", "最近查过的和收藏的"));
        lines.push(node("words", Kind::List { rows }));
        actions.push(look_at(&first.word));
        let more = kept.starred().len().saturating_sub(MOST_STARRED);
        if more > 0 {
            let more = format!("还有 {more} 个收藏，导出后可以看到全部");
            lines.push(hint("more", &more));
        }
    } else {
        lines.push(text_line("打英文或日语看意思，打中文找英文或日语说法"));
    }
    let danger = |id, label| Action {
        danger: true,
        ..action(id, label, "")
    };
    if !kept.seen().is_empty() {
        actions.push(danger("forget", "清除最近查过的"));
    }
    if let Keeps::Odd(_) = scene.keeps {
        actions.push(danger("restart", "重新设置，收藏和最近查过的会清空"));
    }
    if scene.all {
        let online = if kept.online {
            "关掉联网查词"
        } else {
            "打开联网查词"
        };
        let remember = if kept.remember {
            "不再记住最近查过的"
        } else {
            "记住最近查过的"
        };
        actions.push(action("online", online, ""));
        actions.push(action("remember", remember, ""));
    }
    (lines, actions)
}

pub(crate) fn settings_page(kept: &Kept, keeps: Keeps) -> settings::Page {
    if keeps != Keeps::Yes {
        return settings::Page::new().group(unread(keeps));
    }
    let (uk, us) = ((UK, "英音"), (US, "美音"));
    let accent = match kept.accent {
        Accent::Uk => UK,
        Accent::Us => US,
    };
    let to = match kept.to {
        Tongue::English => ENGLISH,
        Tongue::Japanese => JAPANESE,
    };
    let look = Group::new()
        .toggle("online", "联网查词", kept.online)
        .segments("to", "中文查成", &[(ENGLISH, "英文"), (JAPANESE, "日语")], to)
        .segments("accent", "英语发音", &[uk, us], accent)
        .note("例句、新词、中文找外文和发音来自有道词典，会发送你查的那个词。看起来像整句的不发送；词库没有的短语和超过四个字的中文、日语，按 Enter 才发送。关掉后只查本机的词库，发音也不能用。");
    let (seen, starred) = (kept.seen().len(), kept.starred().len());
    let many = |count: usize| match count {
        0 => "还没有".to_string(),
        count => format!("{count} 个词"),
    };
    let gone = "最近查过的词会从这台电脑上删除，收藏的词还在。";
    let list = Group::titled("记录")
        .toggle("remember", "记住最近查过的", kept.remember)
        .danger("forget", "清除最近查过的…", gone, "清除")
        .detail(&many(seen))
        .enabled(seen > 0)
        .panel("export", EXPORT, EXPORT)
        .detail(&many(starred))
        .enabled(starred > 0)
        .note("记录加密保存在这台电脑上。导出的是 CSV 文件，可以用 Excel 或 Anki 打开。");
    settings::Page::new().group(look).group(list)
}

fn unread(keeps: Keeps) -> Group {
    let detail = match keeps {
        Keeps::Odd(kept::Odd::Newer) => "它来自更新版的查词。更新插件后就能用",
        Keeps::Odd(kept::Odd::Broken) => "它已经损坏。现在只查本机的词库",
        _ => "现在只查本机的词库。请重新打开 FinalTools 再试",
    };
    let value = String::new();
    let level = Level::Error;
    let info = settings::Kind::Info { value, level };
    let group = Group::new()
        .row("unread", "读不了保存的设置", info)
        .detail(detail);
    if let Keeps::Odd(_) = keeps {
        let gone = "收藏和最近查过的词会清空，不能恢复。";
        return group.danger("restart", "重新设置…", gone, "重新设置");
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

fn look_at(word: &str) -> Action {
    action("first", &format!("看 {}", line(word, MOST_SAID)), "")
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
