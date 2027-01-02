//! What the host keeps between two openings: what the person chose, their keys, the words they starred and those they looked up
//! last. It encrypts it for their Windows account. What was translated is not among it.

use std::collections::BTreeMap;

use ai_line::who::Who;
use serde::{Deserialize, Serialize};

use crate::kinds::{Accent, Lang, Term, Tongue};

const VERSION: u64 = 1;
pub const MAX_STARRED: usize = 5000;
pub const MAX_SEEN: usize = 200;
/// Characters. With these, even full lists stay under the 8 MiB the host takes.
const MAX_WORD: usize = 100;
const MAX_MEANING: usize = 200;

/// Why a record was not read. Saving over it would lose what it holds, so nothing is saved until the person agrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Odd {
    Broken,
    /// A later version of the plug-in kept it.
    Newer,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub word: String,
    /// In one line; empty where it was not known.
    pub meaning: String,
    /// In Unix seconds.
    pub at: u64,
    /// The word is Japanese.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ja: bool,
}

impl Note {
    fn new(word: &Term, meaning: &str, at: u64) -> Option<Note> {
        let ja = word.tongue == Tongue::Japanese;
        let word = line(&word.text, MAX_WORD);
        let meaning = line(meaning, MAX_MEANING);
        (!word.is_empty()).then_some(Note {
            word,
            meaning,
            at,
            ja,
        })
    }

    /// Of a Chinese word this has no more than that it is not Japanese: what it is in is seen from its characters.
    pub fn term(&self) -> Term {
        let tongue = if self.ja {
            Tongue::Japanese
        } else {
            Tongue::English
        };
        Term::new(&self.word, tongue)
    }

    fn is(&self, word: &Term) -> bool {
        self.ja == (word.tongue == Tongue::Japanese) && self.word == line(&word.text, MAX_WORD)
    }
}

/// `kinds` knows nothing of how things are kept.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Accent", rename_all = "snake_case")]
enum KeptAccent {
    Uk,
    Us,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Tongue", rename_all = "snake_case")]
enum KeptTongue {
    English,
    Japanese,
    /// Never: it is here since `Tongue` has it.
    Chinese,
}

/// What is set for passages.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Translate {
    /// None as long as the person has not said.
    pub on: Option<bool>,
    /// A copied sentence in the person's own language is left alone.
    pub only_others: bool,
    /// Who is asked ([`crate::translate::By::id`]), or none for whoever there is.
    pub by: Option<String>,
    keys: BTreeMap<String, String>,
    /// The ids of languages ([`crate::translate::To`]): the one chosen last, and the usual ones.
    pub to: String,
    pub usual: Vec<String>,
    /// Those nobody was signed in to the last time.
    pub out: Vec<Who>,
}

impl Translate {
    pub fn key(&self, who: Who) -> Option<&str> {
        self.keys.get(who.id()).map(String::as_str)
    }

    /// An empty one takes away what there was.
    pub fn set_key(&mut self, who: Who, key: &str) {
        if key.is_empty() {
            self.keys.remove(who.id());
        } else {
            self.keys.insert(who.id().into(), key.into());
        }
    }
}

/// Without the keys.
impl std::fmt::Debug for Translate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let keys: Vec<&String> = self.keys.keys().collect();
        write!(
            f,
            "{:?} {:?} {:?} {keys:?} {:?} {:?} {:?}",
            self.on, self.only_others, self.by, self.to, self.usual, self.out
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    v: u64,
    /// Youdao may be asked.
    pub online: bool,
    #[serde(with = "KeptAccent")]
    pub accent: Accent,
    /// What Chinese is looked up in.
    #[serde(with = "KeptTongue")]
    pub to: Tongue,
    /// What is looked up is put among those seen.
    pub remember: bool,
    pub translate: Translate,
    starred: Vec<Note>,
    seen: Vec<Note>,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept {
            v: VERSION,
            online: true,
            accent: Accent::Us,
            to: Tongue::English,
            remember: true,
            translate: Translate::default(),
            starred: Vec::new(),
            seen: Vec::new(),
        }
    }
}

impl Kept {
    /// An empty record is that of one who has kept nothing yet.
    pub fn read(record: &[u8]) -> Result<Kept, Odd> {
        #[derive(Deserialize)]
        struct Version {
            v: u64,
        }
        if record.is_empty() {
            return Ok(Kept::default());
        }
        let version: Version = serde_json::from_slice(record).map_err(|_| Odd::Broken)?;
        match version.v {
            VERSION => serde_json::from_slice(record).map_err(|_| Odd::Broken),
            0 => Err(Odd::Broken),
            _ => Err(Odd::Newer),
        }
    }

    pub fn record(&self) -> Vec<u8> {
        // Not an empty one in its place: the host takes that for forgetting everything.
        serde_json::to_vec(self).expect("texts, numbers and lists are always JSON")
    }

    /// The latest first.
    pub fn starred(&self) -> &[Note] {
        &self.starred
    }

    /// The latest first.
    pub fn seen(&self) -> &[Note] {
        &self.seen
    }

    /// Whether the word is starred now: there is no room for more than [`MAX_STARRED`], and none is dropped for it.
    /// One that was starred before stays as it is.
    #[must_use]
    pub fn star(&mut self, word: &Term, meaning: &str, at: u64) -> bool {
        if self.is_starred(word) {
            return true;
        }
        let note = Note::new(word, meaning, at).filter(|_| self.starred.len() < MAX_STARRED);
        let fits = note.is_some();
        self.starred.splice(..0, note);
        fits
    }

    pub fn unstar(&mut self, word: &Term) {
        self.starred.retain(|n| !n.is(word));
    }

    pub fn is_starred(&self, word: &Term) -> bool {
        self.starred.iter().any(|n| n.is(word))
    }

    /// What was kept of a word: of the starred first, which are kept until the person lets go of them.
    pub fn note(&self, word: &Term) -> Option<&Note> {
        let ja = word.tongue == Tongue::Japanese;
        let word = line(&word.text, MAX_WORD);
        let seen = self.seen.iter().filter(|n| !n.meaning.is_empty());
        let mut all = self.starred.iter().chain(seen);
        all.find(|n| n.ja == ja && n.word.eq_ignore_ascii_case(&word))
    }

    /// Does nothing unless they are to be remembered.
    pub fn saw(&mut self, word: &Term, meaning: &str, at: u64) {
        let Some(note) = Note::new(word, meaning, at).filter(|_| self.remember) else {
            return;
        };
        self.seen
            .retain(|n| (&n.word, n.ja) != (&note.word, note.ja));
        self.seen.insert(0, note);
        self.seen.truncate(MAX_SEEN);
    }

    pub fn forget_seen(&mut self) {
        self.seen.clear();
    }
}

/// `text` in one line of at most `most` characters.
fn line(text: &str, most: usize) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect();
    let line: String = words.join(" ").chars().take(most).collect();
    line.trim_end().into()
}

/// The notes as a file for Excel and Anki. `east` is how many seconds the person's clock is ahead of UTC.
pub fn csv(notes: &[Note], east: i64, lang: Lang) -> Vec<u8> {
    // Without the mark at its start Excel takes the file for one in the computer's old code page.
    let head = lang.say(
        "\"单词\",\"释义\",\"时间\"",
        "\"Word\",\"Meaning\",\"Time\"",
    );
    let mut out = format!("\u{feff}{head}\r\n");
    for note in notes {
        let cells = [&note.word, &note.meaning, &time(note.at, east)].map(|text| cell(text));
        out += &cells.join(",");
        out += "\r\n";
    }
    out.into_bytes()
}

/// Always in quotes: Anki takes a line that begins with a bare `#` for a remark.
fn cell(text: &str) -> String {
    // One language: signs, whatever the words are in.
    // Excel would work out what looks like a formula, quoted or not, and in East Asia also with the wide signs.
    let formula = text
        .trim_start()
        .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠']);
    let mark = if formula { "'" } else { "" };
    format!("\"{mark}{}\"", text.replace('"', "\"\""))
}

/// As `2026-12-31 08:05:09`, which Excel reads as a time.
fn time(at: u64, east: i64) -> String {
    const DAY: i64 = 86_400;
    /// The last second of the year 9999.
    const LAST: i64 = 253_402_300_799;
    let at = i64::try_from(at).unwrap_or(LAST);
    let at = at.saturating_add(east).clamp(0, LAST);
    // Howard Hinnant's `civil_from_days`: years begin in March, so that the leap day is a year's last.
    let days = at / DAY + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    let (hour, minute, second) = (at % DAY / 3600, at % 3600 / 60, at % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn en(word: &str) -> Term {
        Term::new(word, Tongue::English)
    }

    fn words(notes: &[Note]) -> Vec<&str> {
        notes.iter().map(|n| n.word.as_str()).collect()
    }

    #[test]
    fn what_was_kept_is_there_again() {
        let mut kept = Kept::read(b"").unwrap();
        assert_eq!(kept, Kept::default());
        assert!(kept.online && kept.remember && kept.accent == Accent::Us);
        (kept.online, kept.accent) = (false, Accent::Uk);
        assert!(kept.star(&en("love"), "n. 爱", 5));
        kept.saw(&en("quota"), "n. 配额", 6);
        kept.translate.set_key(Who::Grok, "xai-secret");
        kept.translate.to = "ja".into();
        assert_eq!(kept.translate.key(Who::Grok), Some("xai-secret"));
        assert!(!format!("{kept:?}").contains("secret"));
        assert_eq!(Kept::read(&kept.record()), Ok(kept));
        assert_eq!(Kept::read(br#"{"v":1}"#), Ok(Kept::default()));
    }

    #[test]
    fn a_word_of_two_languages_is_two_words() {
        let ja = |word: &str| Term::new(word, Tongue::Japanese);
        let mut kept = Kept {
            to: Tongue::Japanese,
            ..Kept::default()
        };
        kept.saw(&en("手紙"), "toilet paper", 1);
        kept.saw(&ja("手紙"), "てがみ · 名 信", 2);
        assert!(kept.star(&ja("手紙"), "てがみ · 名 信", 3));
        assert_eq!(words(kept.seen()), ["手紙", "手紙"]);
        assert!(kept.is_starred(&ja("手紙")) && !kept.is_starred(&en("手紙")));
        assert_eq!(kept.note(&en("手紙")).unwrap().meaning, "toilet paper");
        assert_eq!(kept.starred()[0].term(), ja("手紙"));
        assert_eq!(Kept::read(&kept.record()), Ok(kept.clone()));
        kept.unstar(&en("手紙"));
        assert_eq!(kept.starred().len(), 1);
        // From before there was Japanese.
        let old = br#"{"v":1,"starred":[{"word":"love","meaning":"","at":5}]}"#;
        assert_eq!(Kept::read(old).unwrap().starred()[0].term(), en("love"));
    }

    #[test]
    fn a_record_that_is_not_read_is_told_from_an_empty_one() {
        let broken = [
            "?",
            "[]",
            "{}",
            r#"{"v":0}"#,
            r#"{"v":1,"accent":"au"}"#,
            r#"{"v":1,"starred":[{"word":"a"}]}"#,
        ];
        for record in broken {
            assert_eq!(Kept::read(record.as_bytes()), Err(Odd::Broken), "{record}");
        }
        assert_eq!(Kept::read(br#"{"v":2,"starred":7}"#), Err(Odd::Newer));
        let whole = Kept::default().record();
        assert_eq!(Kept::read(&whole[..whole.len() - 1]), Err(Odd::Broken));
    }

    #[test]
    fn a_word_is_starred_once_and_the_latest_is_first() {
        let mut kept = Kept::default();
        assert!(kept.star(&en("one"), "一", 1));
        assert!(kept.star(&en(" two\r\nwords "), "二\n\t个 ", 2));
        assert!(kept.star(&en("one"), "壹", 3), "it stays where it is");
        assert_eq!(words(kept.starred()), ["two words", "one"]);
        assert_eq!(kept.starred()[0].meaning, "二 个");
        assert_eq!(
            (kept.starred()[1].meaning.as_str(), kept.starred()[1].at),
            ("一", 1)
        );
        assert!(kept.is_starred(&en("two\nwords")) && !kept.is_starred(&en("One")));
        kept.unstar(&en("two  words"));
        assert_eq!(words(kept.starred()), ["one"]);
        assert!(!kept.star(&en(" \n"), "nothing", 4));
    }

    #[test]
    fn those_seen_move_to_the_front_and_the_oldest_go() {
        let mut kept = Kept::default();
        for n in 0..MAX_SEEN as u64 + 1 {
            kept.saw(&en(&format!("w{n}")), "", n);
        }
        assert_eq!(kept.seen().len(), MAX_SEEN);
        assert_eq!(kept.seen().last().unwrap().word, "w1");
        kept.saw(&en("w1"), "found", 900);
        assert_eq!(kept.seen().len(), MAX_SEEN);
        assert_eq!(kept.seen()[0], Note::new(&en("w1"), "found", 900).unwrap());
        assert_eq!(kept.seen().last().unwrap().word, "w2");
        kept.forget_seen();
        kept.remember = false;
        kept.saw(&en("quiet"), "", 901);
        assert!(kept.seen().is_empty());
    }

    #[test]
    fn full_lists_fit_what_the_host_takes_and_no_star_is_dropped() {
        // Four bytes a character is the most, more than an escaped quote or stroke.
        let long = "𠀀".repeat(MAX_MEANING + 50);
        let note = |n: usize| Note::new(&en(&format!("{n:05}{long}")), &long, u64::MAX).unwrap();
        let mut kept = Kept {
            starred: (0..MAX_STARRED).map(note).collect(),
            seen: (0..MAX_SEEN).map(note).collect(),
            ..Kept::default()
        };
        assert!(kept.record().len() <= ft_plugin_guest::core::protocol::MAX_RECORD);
        let before = kept.clone();
        assert!(!kept.star(&en("more"), "", 1));
        assert!(
            kept.star(&en(&format!("00007{long}")), "", 1),
            "is there already"
        );
        assert_eq!(kept, before);
    }

    #[test]
    fn the_file_is_what_excel_and_anki_read() {
        let notes = [
            ("say \"hi\", you", "v. 说；打招呼", 1_798_675_509),
            ("#tag", "=1+1", 0),
            ("-ing", "＠x", 951_782_399),
        ]
        .map(|(word, meaning, at)| Note::new(&en(word), meaning, at).unwrap());
        let expected = [
            "\u{feff}\"单词\",\"释义\",\"时间\"",
            "\"say \"\"hi\"\", you\",\"v. 说；打招呼\",\"2026-12-31 08:05:09\"",
            "\"#tag\",\"'=1+1\",\"1970-01-01 08:00:00\"",
            "\"'-ing\",\"'＠x\",\"2000-02-29 07:59:59\"",
            "",
        ];
        assert_eq!(
            String::from_utf8(csv(&notes, 8 * 3600, Lang::Chinese)).unwrap(),
            expected.join("\r\n")
        );
        assert_eq!(
            csv(&[], 0, Lang::English)
                .iter()
                .filter(|b| **b == b'\n')
                .count(),
            1
        );
    }

    #[test]
    fn no_time_is_too_early_or_too_late() {
        assert_eq!(time(5, -3600), "1970-01-01 00:00:00");
        assert_eq!(time(u64::MAX, i64::MAX), "9999-12-31 23:59:59");
    }
}
