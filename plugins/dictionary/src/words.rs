//! The words that come with the plug-in: ECDICT's, cut down and cleaned by `tools/words/build.py`, which has the why of
//! what is kept.
//!
//! `data/words.bin` is `FTW1`, the number of blocks and the length of the index, then the index, then the blocks, each
//! deflated on its own. The index has, of each block, where it begins, how long it is when opened, and its first word. An
//! opened block is a number of records, their words (how much of the word before to keep, how long the rest is, the
//! rest), and then what is said of each, divided by `\x1e`. A look opens the one or two blocks it needs and lets them go:
//! nothing is kept between looks, and the rest of the file stays pages on disk that Windows never has to read.

use std::cell::RefCell;

use crate::kinds::{Entry, Sense};

static DATA: &[u8] = include_bytes!("../data/words.bin");

/// Longer than any word there is; a text that is longer is not looked for.
const LONGEST: usize = 64;
/// `hit the nail on the head`.
const MOST_WORDS: usize = 6;

/// What is known of `word`: a word or a phrase, in any case, or a form of one (`went`, `gave up`).
pub fn look(word: &str) -> Option<Entry> {
    let asked = word
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(['\u{2019}', '\u{2018}'], "'");
    let key = asked.to_lowercase();
    if key.is_empty() || key.chars().count() > LONGEST {
        return None;
    }
    let mut book = Book::default();
    if let Some(key) = std::iter::once(key.clone())
        .chain(spellings(&key))
        .find(|key| book.has(key))
    {
        return book.entry(&key, &asked);
    }
    let words: Vec<&str> = key.split(' ').collect();
    match words.len() {
        1 => book.guess(&key).and_then(|base| book.entry(&base, &asked)),
        2..=MOST_WORDS => book
            .phrase(&words)
            .and_then(|base| book.entry(&base, &asked)),
        _ => None,
    }
}

/// The same word as others write it: `open-source` and `open source`, `code base` and `codebase`.
fn spellings(key: &str) -> Vec<String> {
    let mut all = Vec::new();
    for (from, to) in [("-", " "), (" ", "-"), ("-", ""), (" ", "")] {
        if key.contains(from) {
            all.push(key.replace(from, to));
        }
    }
    all
}

/// The words `word` may be a form of by rule, the likelier first. `guesses` in `build.py` is the same: a form that these
/// get wrong has a record of its own.
fn guesses(word: &str) -> Vec<String> {
    let mut all = Vec::new();
    let mut add = |stem: &str, end: &str| {
        if stem.chars().count() + end.len() > 2 {
            all.push(format!("{stem}{end}"));
        }
    };
    if let Some(stem) = word.strip_suffix("'s") {
        add(stem, "");
    } else if let Some(stem) = word.strip_suffix("ies") {
        add(stem, "y");
        add(stem, "ie");
    } else if let Some(stem) = word
        .strip_suffix('s')
        .filter(|s| !s.ends_with(['s', 'u', 'i']))
    {
        if ["ses", "xes", "zes", "ches", "shes", "oes"]
            .iter()
            .any(|end| word.ends_with(end))
        {
            add(&stem[..stem.len() - 1], "");
        }
        add(stem, "");
    }
    for end in ["ed", "ing"] {
        let Some(stem) = word.strip_suffix(end) else {
            continue;
        };
        if let Some(short) = stem.strip_suffix('i').filter(|_| end == "ed") {
            add(short, "y");
        }
        if let Some(short) = stem.strip_suffix('y').filter(|_| end == "ing") {
            add(short, "ie");
        }
        add(stem, "e");
        add(stem, "");
        let mut back = stem.chars().rev();
        if let (Some(last), Some(before)) = (back.next(), back.next()) {
            if last == before && stem.chars().count() > 2 {
                add(&stem[..stem.len() - last.len_utf8()], "");
            }
        }
    }
    all
}

/// What the file says of a word.
#[derive(Clone)]
struct Record {
    head: String,
    /// The word this one is a form of. Its own senses are then what it means besides: `saw`, a tool.
    of: Option<String>,
    uk: String,
    us: String,
    senses: Vec<Sense>,
}

/// The block that was opened last. Looking for the forms of a word mostly stays inside one.
#[derive(Default)]
struct Book {
    open: Option<(usize, Vec<u8>)>,
}

impl Book {
    fn has(&mut self, key: &str) -> bool {
        self.find(key).is_some()
    }

    fn find(&mut self, key: &str) -> Option<Record> {
        let block = block(DATA, key.as_bytes())?;
        if self.open.as_ref().is_none_or(|(at, _)| *at != block.at) {
            self.open = Some((block.at, block.opened()?));
        }
        let (_, body) = self.open.as_ref()?;
        record(key, read(body, key)?)
    }

    /// The entry for a key that is in the file, with what was asked for where that is a form of the word.
    fn entry(&mut self, key: &str, asked: &str) -> Option<Entry> {
        let found = self.find(key)?;
        let (mut found, own) = match &found.of {
            Some(base) => {
                let base = self.find(base)?;
                (base, Some(found))
            }
            None => (found, None),
        };
        // One language: what the words mean is in Chinese in the data.
        for sense in own.iter().flat_map(|own| &own.senses) {
            let own = own.as_ref().map_or("", |own| own.head.as_str());
            found.senses.push(Sense {
                part: sense.part.clone(),
                text: format!("{own}：{}", sense.text),
            });
        }
        let bare = |s: &str| s.to_lowercase().replace([' ', '-'], "");
        let form = (bare(&found.head) != bare(asked)).then(|| asked.to_owned());
        Some(Entry {
            word: found.head,
            form,
            uk: found.uk,
            us: found.us,
            senses: found.senses,
            ..Entry::default()
        })
    }

    /// The word that `word`, which is not in the file, is a form of. One that is a form itself comes last: `children's`.
    fn guess(&mut self, word: &str) -> Option<String> {
        let mut form = None;
        for guess in guesses(word) {
            match self.find(&guess) {
                Some(found) if found.of.is_none() => return Some(guess),
                Some(_) if form.is_none() => form = Some(guess),
                _ => {}
            }
        }
        form
    }

    /// The word `word` is a form of, in the file or not: `gave`, and `left`, which is also a word of its own.
    fn base(&mut self, word: &str) -> Option<String> {
        let Some(found) = self.find(word) else {
            return self.guess(word);
        };
        // One language: as the data says which word it is a form of.
        found.of.or_else(|| {
            found
                .senses
                .iter()
                .filter(|s| s.part.is_empty())
                .find_map(|s| {
                    let (base, _) = s.text.split_once(" 的")?;
                    base.is_ascii().then(|| base.to_lowercase())
                })
        })
    }

    /// The phrase that `words` are a form of: `gave up`, `made up his mind`, `the supply chain`.
    fn phrase(&mut self, words: &[&str]) -> Option<String> {
        let whole = |words: &[&str]| words.join(" ");
        let owner = |word: &str| {
            matches!(
                word,
                "my" | "your" | "his" | "her" | "its" | "our" | "their"
            )
        };
        let general: Vec<&str> = words
            .iter()
            .map(|w| if owner(w) { "one's" } else { w })
            .collect();
        let tries: &[&[&str]] = if general == words {
            &[words]
        } else {
            &[words, &general]
        };
        if let Some(found) = tries[1..]
            .iter()
            .map(|t| whole(t))
            .find(|key| self.has(key))
        {
            return Some(found);
        }
        // The first word is the verb of most phrases, and the last the noun of the rest.
        let last = words.len() - 1;
        for at in [0, last].into_iter().chain(1..last) {
            let Some(base) = self.base(words[at]) else {
                continue;
            };
            for words in tries {
                let mut words = words.to_vec();
                words[at] = &base;
                if let Some(key) = Some(whole(&words)).filter(|key| self.has(key)) {
                    return Some(key);
                }
            }
        }
        let rest = matches!(words[0], "a" | "an" | "the" | "to").then(|| whole(&words[1..]))?;
        self.has(&rest).then_some(rest)
    }
}

pub(crate) struct Block<'a> {
    pub at: usize,
    /// How long it is when opened.
    long: usize,
    packed: &'a [u8],
}

impl Block<'_> {
    pub fn opened(&self) -> Option<Vec<u8>> {
        let mut body = vec![0; self.long];
        let packed = std::iter::once(self.packed);
        let got =
            miniz_oxide::inflate::decompress_slice_iter_to_slice(&mut body, packed, false, true)
                .ok()?;
        (got == self.long).then_some(body)
    }
}

/// One of the files, with those of its blocks open that were looked in: to find what a form is made of takes some hundred looks.
pub(crate) struct Pages {
    data: &'static [u8],
    open: RefCell<Vec<(usize, Vec<u8>)>>,
}

impl Pages {
    pub fn of(data: &'static [u8]) -> Pages {
        Pages {
            data,
            open: RefCell::default(),
        }
    }

    /// What the file says of a word.
    pub fn said(&self, word: &str) -> Option<String> {
        let mut open = self.open.borrow_mut();
        let block = block(self.data, word.as_bytes())?;
        let at = match open.iter().position(|(at, _)| *at == block.at) {
            Some(at) => at,
            None => {
                open.push((block.at, block.opened()?));
                open.len() - 1
            }
        };
        let said = read(&open[at].1, word)?;
        String::from_utf8(said.to_vec()).ok()
    }
}

/// The block `key` is in if it is in any.
pub(crate) fn block<'a>(data: &'a [u8], key: &[u8]) -> Option<Block<'a>> {
    let number =
        |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize);
    let (count, index) = (number(4)?, number(8)?);
    let (mut at, mut found) = (12, None);
    for _ in 0..count {
        let first = data.get(at + 9..at + 9 + usize::from(*data.get(at + 8)?))?;
        if first > key {
            break;
        }
        found = Some((number(at)?, number(at + 4)?));
        at += 9 + first.len();
    }
    let (from, long) = found?;
    Some(Block {
        at: from,
        long,
        packed: data.get(12 + index + from..)?,
    })
}

/// What the block of a file like this one says of a word.
pub(crate) fn read<'a>(body: &'a [u8], key: &str) -> Option<&'a [u8]> {
    let count = usize::from(u16::from_le_bytes(body.get(..2)?.try_into().ok()?));
    let (mut at, mut word, mut found) = (2, Vec::new(), None);
    for i in 0..count {
        let (kept, long) = (usize::from(*body.get(at)?), usize::from(*body.get(at + 1)?));
        word.truncate(kept);
        word.extend_from_slice(body.get(at + 2..at + 2 + long)?);
        at += 2 + long;
        if word == key.as_bytes() {
            found = Some(i);
        }
    }
    body.get(at..)?.split(|b| *b == 0x1e).nth(found?)
}

/// Every word of a file with what is said of it.
#[cfg(test)]
pub(crate) fn all(data: &[u8]) -> Vec<(String, String)> {
    let mut all = Vec::new();
    for body in blocks(data) {
        let (mut at, mut word, mut words) = (2, Vec::new(), Vec::new());
        for _ in 0..u16::from_le_bytes([body[0], body[1]]) {
            word.truncate(usize::from(body[at]));
            word.extend_from_slice(&body[at + 2..at + 2 + usize::from(body[at + 1])]);
            at += 2 + usize::from(body[at + 1]);
            words.push(String::from_utf8(word.clone()).unwrap());
        }
        let said: Vec<_> = body[at..].split(|b| *b == 0x1e).collect();
        assert_eq!(said.len(), words.len());
        let text = |said: &[u8]| String::from_utf8(said.to_vec()).unwrap();
        all.extend(words.into_iter().zip(said.into_iter().map(text)));
    }
    all
}

#[cfg(test)]
fn blocks(data: &[u8]) -> Vec<Vec<u8>> {
    let number = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
    let mut at = 12;
    let firsts = (0..number(4)).map(|_| {
        let first = &data[at + 9..at + 9 + usize::from(data[at + 8])];
        at += 9 + first.len();
        first
    });
    firsts
        .collect::<Vec<_>>()
        .iter()
        .map(|first| block(data, first).unwrap().opened().unwrap())
        .collect()
}

fn record(key: &str, said: &[u8]) -> Option<Record> {
    let mut parts = std::str::from_utf8(said).ok()?.split('\x1f');
    let mut next = || parts.next().unwrap_or_default().to_owned();
    let (head, of, uk, us) = (next(), next(), next(), next());
    let senses = parts.filter_map(|s| s.split_once('\t'));
    Some(Record {
        head: if head.is_empty() {
            key.to_owned()
        } else {
            head
        },
        of: (!of.is_empty()).then_some(of),
        uk,
        us,
        senses: senses
            .map(|(part, text)| Sense {
                part: part.to_owned(),
                text: text.to_owned(),
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::Lang;

    fn entry(word: &str) -> Entry {
        look(word).unwrap_or_else(|| panic!("{word} is not found"))
    }

    fn said(entry: &Entry) -> String {
        entry
            .senses
            .iter()
            .map(|s| format!("{} {}", s.part, s.text))
            .collect::<Vec<_>>()
            .join(" | ")
    }

    fn records() -> Vec<(String, Record)> {
        let read = |(key, said): (String, String)| {
            let found = record(&key, said.as_bytes()).unwrap();
            (key, found)
        };
        all(DATA).into_iter().map(read).collect()
    }

    /// In letters and not in bytes, as `build.py` counts.
    #[test]
    fn a_form_is_as_long_as_its_letters() {
        assert!(guesses("rés").is_empty());
        assert_eq!(guesses("cafés"), ["café"]);
    }

    #[test]
    fn a_word_has_its_sound_and_its_senses() {
        let e = entry("ubiquitous");
        assert_eq!(
            (e.word.as_str(), e.form.as_deref(), e.uk.as_str()),
            ("ubiquitous", None, "juːˈbɪkwɪtəs")
        );
        assert_eq!(
            e.senses,
            [Sense {
                part: "adj.".into(),
                text: "无所不在的，到处存在的，普遍存在的".into()
            }]
        );
        assert_eq!(entry("bird").uk, "bɜːd");
        assert_eq!(entry("agree").uk, "əˈɡriː");
        // What only a field's list has is said, without the name of the field.
        assert_eq!(said(&entry("idempotent")), " 幂等");
        assert!(entry("run").senses.iter().any(|s| s.part == "vi."));
        assert_eq!(entry("API").us, "", "no sound is made up");
    }

    #[test]
    fn capitals_and_spaces_do_not_matter() {
        for asked in ["China", "china", "CHINA", "  china "] {
            assert_eq!(entry(asked).word, "China");
            assert_eq!(entry(asked).form, None);
        }
        assert_eq!(entry("polish").word, "polish");
        assert_eq!(entry("Give   Up").word, "give up");
        assert_eq!(entry("don\u{2019}t").word, "don't");
        assert_eq!(entry("json").word, "JSON");
    }

    #[test]
    fn a_form_gives_its_word() {
        for (form, word) in [
            ("went", "go"),
            ("children", "child"),
            ("running", "run"),
            ("ran", "run"),
            ("mice", "mouse"),
            ("studied", "study"),
            ("hoped", "hope"),
            ("hopped", "hop"),
            ("lying", "lie"),
            ("happier", "happy"),
            ("was", "be"),
            ("queries", "query"),
            ("cached", "cache"),
            ("retries", "retry"),
            ("indices", "index"),
            ("children's", "child"),
            ("gave up", "give up"),
            ("looking forward to", "look forward to"),
            ("wrapping up", "wrap up"),
            ("neural networks", "neural network"),
            ("made up his mind", "make up one's mind"),
        ] {
            let e = entry(form);
            assert_eq!((e.word.as_str(), e.form.as_deref()), (word, Some(form)));
            assert!(!e.senses.is_empty(), "{form}");
        }
    }

    #[test]
    fn a_form_that_is_also_a_word_says_both() {
        // Seen far more often as the form: the word it comes from first, then its own.
        assert!(said(&entry("saw")).contains("n. saw：锯子"));
        assert!(said(&entry("running")).contains("n. running：赛跑"));
        // More a word of its own: that first, then the one it comes from.
        for (word, own, base) in [
            ("left", "左边的", "leave 的过去式、过去分词：离开"),
            ("better", "较好的", "good 的比较级：好的"),
            ("building", "建筑物", "build 的现在分词：建造"),
            ("interested", "感兴趣的", "interest 的过去式"),
        ] {
            let e = entry(word);
            assert_eq!((e.word.as_str(), e.form.as_deref()), (word, None));
            assert!(e.senses[0].text.contains(own), "{}", said(&e));
            assert!(
                e.senses
                    .iter()
                    .any(|s| s.part.is_empty() && s.text.starts_with(base)),
                "{}",
                said(&e)
            );
        }
    }

    /// What `tools/words/build.py` has to put right in ECDICT's table.
    #[test]
    fn what_the_source_has_wrong_is_put_right() {
        for (word, uk) in [
            ("particularly", "pəˈtɪkjʊləli"),
            ("unfortunately", "ʌnˈfɔːtjʊnətli"),
            ("sexual", "ˈsekʃʊəl"),
            ("shortlist", "ˈʃɔːtlɪst"),
        ] {
            assert_eq!(entry(word).uk, uk);
        }
        // The end of what a command of DOS does.
        for word in [
            "country", "find", "copy", "sort", "choice", "exit", "share", "append", "dos", "debug",
        ] {
            let said = said(&entry(word));
            for left in [
                "DOS",
                "货币格式",
                "字符串",
                "外设",
                "排序，然后",
                "批处理",
                "处理器",
                "分区",
                "磁盘路径",
                "驱动程序",
                "命令文件",
            ] {
                assert!(!said.contains(left), "{word}: {said}");
            }
        }
        // Words that only look like a form of another.
        for word in [
            "sled",
            "ingest",
            "boeing",
            "scrolling",
            "Xmas",
            "James",
            "Wales",
            "banter",
        ] {
            let e = entry(word);
            assert_eq!(e.form, None, "{word}");
            assert!(!said(&e).contains(" 的"), "{word}: {}", said(&e));
        }
        assert_eq!(
            said(&entry("higher critic")),
            " higher criticism 的派生词：高等考证"
        );
        assert!(said(&entry("shortlisted")).contains("shortlist 的过去式、过去分词：供最后挑选"));
        assert_eq!(said(&entry("member")), "n. 成员，会员 |  肢，肢体");
    }

    #[test]
    fn other_spellings_are_found() {
        for (asked, word) in [
            ("well known", "well-known"),
            ("state of the art", "state-of-the-art"),
            ("the supply chain", "supply chain"),
        ] {
            assert!(
                look(asked).is_some_and(|e| e.word == word || e.word == asked),
                "{asked}: {:?}",
                look(asked)
            );
        }
        assert_eq!(entry("well known").form, None);
    }

    #[test]
    fn what_is_no_word_is_not_found() {
        let long = "a ".repeat(4000);
        for asked in [
            "",
            "  ",
            "qzxv",
            "isIdempotent",
            "中文",
            "我们",
            "\u{0}",
            "'s",
            "s",
            "\u{10ffff}",
            "'",
            "-",
            " - ",
            &long,
            "ing",
            "éd",
            "ééing",
            "the quick brown fox",
        ] {
            let found = look(asked);
            assert!(
                found.is_none() || asked == "s" || asked == "ing",
                "{asked}: {found:?}"
            );
        }
    }

    #[test]
    fn everything_in_the_file_reads_well() {
        let mut before = String::new();
        let (mut count, mut forms) = (0, 0);
        let sound = |s: &str| {
            s.chars()
                .all(|c| "abdefhijklmnoprstuvwxyzæðŋəɚɛɜɝɑɒɔɡɪʃʊʌʒθˈˌː(), ".contains(c))
        };
        for (key, found) in records() {
            assert!(before < key, "{before} before {key}");
            assert!(
                sound(&found.uk) && sound(&found.us) && !found.uk.contains("ʊʊ"),
                "{key}: {} {}",
                found.uk,
                found.us
            );
            assert!(found.of.is_some() || !found.senses.is_empty(), "{key}");
            assert!(found.senses.len() <= 7, "{key}");
            for s in &found.senses {
                let text = &s.text;
                assert!(
                    !text.trim().is_empty() && text.chars().count() <= 70,
                    "{key}: {text}"
                );
                assert!(
                    s.part.is_empty() || s.part.ends_with('.') && s.part.is_ascii(),
                    "{key}: {}",
                    s.part
                );
                let lost = |c| matches!(c, '■' | '\u{2500}'..='\u{257f}' | '\u{e000}'..='\u{f8ff}' | '\u{feff}');
                assert!(
                    !text.contains(['[', '【', '\\', '\n', '\t'])
                        && !text.contains(lost)
                        && !text.ends_with('：'),
                    "{key}: {text}"
                );
                // The word it is a form of is found by what is before this (`base`).
                // As `from_word` of `build.py` writes it.
                let kinds = [
                    "过去式",
                    "过去分词",
                    "现在分词",
                    "第三人称单数",
                    "比较级",
                    "最高级",
                    "复数",
                ];
                let ours = |how: &str| how.split('、').all(|kind| kinds.contains(&kind));
                let form = text.split_once(" 的").filter(|(_, how)| {
                    s.part.is_empty() && how.split_once('：').is_some_and(|(how, _)| ours(how))
                });
                forms += usize::from(form.is_some());
                assert!(form.is_none_or(|(of, _)| of.is_ascii()), "{key}: {text}");
            }
            before = key;
            count += 1;
        }
        assert!(count > 170_000 && forms > 100, "{count} {forms}");
        assert!(DATA.len() <= 4_000_000);
    }

    #[test]
    fn every_form_has_its_word() {
        let forms = records()
            .into_iter()
            .filter(|(_, found)| found.of.is_some());
        for (key, found) in forms.step_by(5) {
            let base = found.of.unwrap();
            let e = look(&key).unwrap_or_else(|| panic!("{key} of {base}"));
            assert!(
                e.word.eq_ignore_ascii_case(&base) || e.word.to_lowercase() == base,
                "{key} of {base}: {}",
                e.word
            );
        }
    }

    /// The first list was written before the words were chosen, the second after. What is missing is printed.
    #[test]
    fn most_of_what_people_look_up_is_there() {
        for sample in [
            include_str!("../../../tools/words/sample.txt"),
            include_str!("../../../tools/words/sample-2.txt"),
        ] {
            let asked: Vec<_> = sample
                .lines()
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .collect();
            let missing: Vec<_> = asked.iter().filter(|w| look(w).is_none()).collect();
            println!(
                "{} of {}; not found: {missing:?}",
                asked.len() - missing.len(),
                asked.len()
            );
            assert!(
                asked.len() >= 100 && missing.len() * 20 <= asked.len(),
                "not found: {missing:?}"
            );
        }
    }

    /// `cargo test --release -p dictionary --lib words::tests::how_long -- --ignored --exact --nocapture`, alone, so that
    /// the first look is the first in its process.
    #[test]
    #[ignore = "a time, for a release build"]
    fn how_long() {
        let time = |word: &str| {
            let began = std::time::Instant::now();
            let found = look(word).is_some();
            (began.elapsed(), found)
        };
        let first = time("ubiquitous");
        println!("the first look: {:?}", first.0);
        for word in [
            "ubiquitous",
            "went",
            "gave up",
            "looking forward to",
            "permission denied",
            "hit the nail on the head",
            "the quick brown fox jumps",
            "qzxvs",
        ] {
            println!("{word}: {:?}", time(word));
        }
        for word in [
            "食べる",
            "食べさせられたくなかった",
            "ねこ",
            "ぽんぽこりんじゃないかしらねえ",
            "ばばばばばばばばばばばば",
        ] {
            let began = std::time::Instant::now();
            let count = crate::japanese::look(word, Lang::Chinese).len();
            println!("{word}: {:?}, {count}", began.elapsed());
        }
        let words: Vec<_> = all(DATA).into_iter().step_by(97).collect();
        let mut times: Vec<_> = words.iter().map(|(word, _)| time(word).0).collect();
        times.sort();
        println!(
            "{} words: median {:?}, slowest {:?}",
            times.len(),
            times[times.len() / 2],
            times[times.len() - 1]
        );
        assert!(first.1 && first.0.as_millis() < 5, "{first:?}");
    }
}
