//! AMLL's collection of words, which people write for each other: when each word is sung, and often what a line means in
//! Chinese. It is a folder of files on GitHub with a list of them. The list is kept in the plug-in's folder and searched there,
//! so nobody is told what plays but by the one file that is taken: that of the song.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use super::sheet::{plain, roman, under, with_rests, By, Pieces, Sheet, Site, Verse};
use super::{shorn, Get, Silent, Song, NEAR};
use crate::chinese;

const AT: &str = "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/";
/// The list is asked for again after this.
const FRESH: Duration = Duration::from_secs(7 * 24 * 3600);
/// When the site did not answer it is let be for so long.
const RESTS: Duration = Duration::from_secs(600);
/// Files of one name that are looked into.
const TRIES: usize = 3;
/// The most seconds a song goes on after its last word.
const OUTRO: f64 = 60.0;
/// What is added to a title that leaves the song the same, and what makes another of it.
pub(super) const SAME: &[&str] = &[
    "remaster", "feat", "ft.", "explicit", "mono", "stereo", "bonus",
];
pub(super) const OTHER: &[&str] = &["live", "remix", "acoustic", "demo", "instrumental", "cover"];

/// A song of the list, by the letters of its names alone.
#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
struct Entry {
    file: String,
    titles: Vec<String>,
    artists: Vec<String>,
    albums: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    metadata: Vec<(String, Vec<String>)>,
    raw_lyric_file: String,
}

pub(super) fn title(text: &str) -> String {
    plain(shorn(text, SAME, OTHER))
}

pub(super) fn artists(text: &str) -> impl Iterator<Item = String> + '_ {
    // One language: what stands between names.
    let several = text.split([',', '/', '&', ';', '、', '，']);
    several.map(plain).filter(|a| !a.is_empty())
}

fn entries(list: &str) -> Vec<Entry> {
    let entry = |line: &str| {
        let listed: Listed = serde_json::from_str(line).ok()?;
        // It becomes part of an address.
        let good = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        if !listed.raw_lyric_file.chars().all(good) {
            return None;
        }
        let of = |name: &'static str| {
            let all = listed.metadata.iter().filter(move |m| m.0 == name);
            all.flat_map(|m| m.1.iter())
        };
        Some(Entry {
            titles: of("musicName").map(|t| title(t)).collect(),
            artists: of("artists").flat_map(|a| artists(a)).collect(),
            albums: of("album").map(|a| plain(a)).collect(),
            file: listed.raw_lyric_file.clone(),
        })
    };
    list.lines().filter_map(entry).collect()
}

pub struct Amll {
    /// Where the list is kept.
    file: PathBuf,
    list: Vec<Entry>,
    /// When the list is asked for again.
    old: Option<Instant>,
    silent: Option<Instant>,
}

impl Amll {
    pub fn new(folder: &Path) -> Amll {
        Amll {
            file: folder.join("amll-list.json"),
            list: vec![],
            old: None,
            silent: None,
        }
    }

    /// Since when it is let be.
    pub fn silent(&self) -> Option<Instant> {
        self.silent
    }

    pub fn set_silent(&mut self, since: Option<Instant>) {
        self.silent = since;
    }

    fn ask(&mut self, path: &str, get: &Get) -> Result<Option<String>, Silent> {
        if self.silent.is_some_and(|at| at.elapsed() < RESTS) {
            return Err(Silent);
        }
        let answer = match get(&format!("{AT}{path}")) {
            Some((200, body)) => String::from_utf8(body).ok().map(Some),
            Some((404, _)) => Some(None),
            _ => None,
        };
        self.silent = answer.is_none().then(Instant::now);
        answer.ok_or(Silent)
    }

    /// The list, as it was kept and anew when that is some days old.
    fn load(&mut self, get: &Get) -> Result<(), Silent> {
        if self.old.is_some_and(|at| Instant::now() < at) {
            return Ok(());
        }
        let mut left = Duration::ZERO;
        if self.list.is_empty() {
            let kept = std::fs::read(&self.file).ok();
            let kept = kept.and_then(|k| serde_json::from_slice(&k).ok());
            if let Some(kept) = kept.filter(|k: &Vec<Entry>| !k.is_empty()) {
                self.list = kept;
                let since = std::fs::metadata(&self.file).and_then(|m| m.modified());
                let age = since.map(|s| SystemTime::now().duration_since(s).unwrap_or_default());
                left = FRESH.saturating_sub(age.unwrap_or(FRESH));
            }
        }
        if left.is_zero() {
            let new = match self.ask("metadata/raw-lyrics-index.jsonl", get) {
                Ok(list) => entries(&list.unwrap_or_default()),
                Err(Silent) => vec![],
            };
            if new.is_empty() {
                if self.list.is_empty() {
                    self.silent.get_or_insert_with(Instant::now);
                    return Err(Silent);
                }
                // The one from before is good enough, and nothing else is asked for it soon.
                left = RESTS;
            } else {
                self.list = new;
                left = FRESH;
                self.keep();
            }
        }
        self.old = Some(Instant::now() + left);
        Ok(())
    }

    fn keep(&self) {
        let new = self.file.with_extension("new");
        let list = serde_json::to_vec(&self.list).unwrap_or_default();
        if std::fs::write(&new, list).is_ok() {
            let _ = std::fs::rename(&new, &self.file);
        }
    }

    /// The files of that name, those of the same album first.
    fn files(&self, song: &Song) -> Vec<String> {
        let (name, album) = (title(&song.title), plain(&song.album));
        let by: Vec<String> = artists(&song.artist).collect();
        let is = |e: &&Entry| {
            !name.is_empty() && e.titles.contains(&name) && by.iter().any(|a| e.artists.contains(a))
        };
        let mut found: Vec<&Entry> = self.list.iter().filter(is).collect();
        // The later one of a song corrects the earlier.
        found.reverse();
        found.sort_by_key(|e| !e.albums.contains(&album));
        let found = found.iter().take(TRIES);
        found.map(|e| e.file.clone()).collect()
    }

    /// The words of a song, and whether they may be of this recording: they are when they agree with its `own` lines, and
    /// without those when they end where a song of its length does. Nothing when there are none.
    pub fn find(
        &mut self,
        song: &Song,
        own: Option<&Sheet>,
        get: &Get,
    ) -> Result<Option<(Sheet, bool)>, Silent> {
        self.load(get)?;
        let mut other = None;
        for file in self.files(song) {
            let Some(text) = self.ask(&format!("raw-lyrics/{file}"), get)? else {
                continue;
            };
            let Some(sheet) = read(&text, crate::win::is_traditional(), Site::Amll) else {
                continue;
            };
            let last = sheet.verses.last().map_or(0., |v| f64::from(v.at) / 1000.);
            let fits = match own {
                Some(own) => own.agrees(&sheet),
                None => (-NEAR..=OUTRO).contains(&(song.seconds - last)),
            };
            if fits {
                return Ok(Some((sheet, true)));
            }
            other = other.or(Some((sheet, false)));
        }
        Ok(other)
    }
}

/// What a file is made of, as far as it matters here.
#[derive(Debug, PartialEq)]
enum Part<'a> {
    Begin(&'a str, &'a str),
    End(&'a str),
    Text(&'a str),
}

/// The parts of an XML file. An element without content comes as its beginning and its end.
fn parts(text: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        if at > 0 {
            parts.push(Part::Text(&rest[..at]));
        }
        rest = &rest[at..];
        if let Some(note) = rest.strip_prefix("<!--") {
            rest = note.split_once("-->").map_or("", |n| n.1);
            continue;
        }
        // A `>` in quotes ends nothing.
        let mut quote = None;
        let end = rest.char_indices().find(|(_, c)| match (quote, *c) {
            (None, '>') => true,
            (None, '"' | '\'') => {
                quote = Some(*c);
                false
            }
            (Some(open), c) if c == open => {
                quote = None;
                false
            }
            _ => false,
        });
        let Some((end, _)) = end else { break };
        let inside = &rest[1..end];
        rest = &rest[end + 1..];
        if let Some(name) = inside.strip_prefix('/') {
            parts.push(Part::End(name.trim()));
        } else if !inside.starts_with(['?', '!']) {
            let (inside, alone) = match inside.strip_suffix('/') {
                Some(inside) => (inside, true),
                None => (inside, false),
            };
            let (name, more) = inside
                .split_once(char::is_whitespace)
                .unwrap_or((inside, ""));
            parts.push(Part::Begin(name, more));
            if alone {
                parts.push(Part::End(name));
            }
        }
    }
    parts
}

/// What an attribute says.
fn attribute<'a>(all: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = all;
    loop {
        let (own, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| "\"'".contains(*c))?;
        let (value, next) = after[1..].split_once(quote)?;
        if own.trim() == name {
            return Some(value);
        }
        rest = next;
    }
}

fn unescaped(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        out += before;
        let known = after.split_once(';').and_then(|(name, next)| {
            let letter = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let number = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(number)?
                }
            };
            Some((letter, next))
        });
        let (letter, next) = known.unwrap_or(('&', after));
        out.push(letter);
        rest = next;
    }
    out + rest
}

/// `1:02:03.456`, `2:03.456` or `3.456`, as milliseconds.
fn time(text: &str) -> Option<u32> {
    let mut seconds = 0.;
    for part in text.trim().trim_end_matches('s').split(':') {
        let part = part.parse::<f64>().ok().filter(|p| p.is_finite())?;
        seconds = seconds * 60. + part;
    }
    (0. ..=1e6)
        .contains(&seconds)
        .then(|| (seconds * 1000.).round() as u32)
}

fn times(all: &str) -> Option<(u32, u32)> {
    let of = |name| attribute(all, name).and_then(time);
    Some((of("begin")?, of("end")?))
}

/// What is in a `span`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Is<'a> {
    Sung,
    /// What others sing meanwhile.
    Behind,
    /// What it means, in that language.
    Meant(&'a str),
    /// The line in Latin letters.
    Roman,
    /// How the letters before it are read, and when they are sung.
    Said,
    /// What the letters and how they are read are in.
    Pair,
    Not,
}

fn is(all: &str) -> Is<'_> {
    match (attribute(all, "ttm:role"), attribute(all, "tts:ruby")) {
        (Some("x-bg"), _) => Is::Behind,
        (Some("x-translation"), _) => Is::Meant(attribute(all, "xml:lang").unwrap_or_default()),
        (Some("x-roman"), _) => Is::Roman,
        (Some(_), _) => Is::Not,
        (_, Some("text")) => Is::Said,
        (_, Some("container" | "textContainer")) => Is::Pair,
        _ => Is::Sung,
    }
}

/// What a line means, in each language it is told in.
type Meanings<'a> = Vec<(&'a str, String)>;

fn tell<'a>(all: &mut Meanings<'a>, language: &'a str, text: &str) {
    let text = unescaped(text);
    match all.iter_mut().find(|m| m.0 == language) {
        Some(known) => known.1 += &text,
        None => all.push((language, text)),
    }
}

/// The Chinese one, in the script that is wanted.
fn chinese(all: &Meanings, traditional: bool) -> String {
    let how = |language: &str| {
        let language = language.to_ascii_lowercase();
        let own = ["hant", "tw", "hk", "mo"]
            .iter()
            .any(|l| language.contains(l));
        // Older files do not say.
        let is = language.is_empty() || language.starts_with("zh") || language.starts_with("cmn");
        is.then_some(own != traditional)
    };
    let best = all.iter().filter_map(|m| Some((how(m.0)?, &m.1)));
    let best = best.min_by_key(|b| b.0).map_or("", |b| b.1.trim());
    chinese::in_script(best, traditional)
}

/// A line in Latin letters that is told in pieces: some files leave out every blank between them.
fn joined(pieces: &[String]) -> String {
    let all = pieces.concat();
    match all.trim().contains(char::is_whitespace) {
        true => all,
        false => pieces.join(" "),
    }
}

/// Of the song's parts, those that come again and again.
fn is_chorus(all: &str) -> bool {
    let part = ["itunes:song-part", "itunes:songPart"];
    let part = part.iter().find_map(|name| attribute(all, name));
    let again = ["chorus", "refrain", "hook"];
    part.is_some_and(|part| again.iter().any(|a| part.eq_ignore_ascii_case(a)))
}

/// The lines of a file, which is `from` there. None when it has none.
pub(super) fn read(text: &str, traditional: bool, from: Site) -> Option<Sheet> {
    let parts = parts(text);
    // What lines mean may be told before them, by their keys.
    let mut told: Vec<(&str, Meanings)> = Vec::new();
    let (mut language, mut key) = (None, None);
    // So may be how they are said.
    let (mut romans, mut pieces): (Vec<(&str, String)>, Vec<String>) = (vec![], vec![]);
    let mut is_roman = false;
    // Who is at the left: the first singer, and all of them together.
    let (mut left, mut first): (Vec<&str>, Option<&str>) = (vec![], None);
    // Who else there is, and whether what comes is of the chorus.
    let (mut groups, mut others): (Vec<&str>, Vec<&str>) = (vec![], vec![]);
    let mut chorus = false;
    let mut verses: Vec<(Verse, u32)> = Vec::new();
    struct Line<'a> {
        time: (u32, u32),
        key: Option<&'a str>,
        sung: Pieces,
        behind: Pieces,
        meant: Meanings<'a>,
        /// Of what is sung, and of what is behind it.
        roman: [String; 2],
        right: bool,
        by: By,
        chorus: bool,
        spans: Vec<(Is<'a>, Option<(u32, u32)>)>,
    }
    let mut line: Option<Line> = None;
    for part in parts {
        let Some(own) = &mut line else {
            match part {
                Part::Begin("translation", all) => {
                    let of = attribute(all, "xml:lang").unwrap_or_default();
                    language = (attribute(all, "type") != Some("replacement")).then_some(of);
                }
                Part::End("translation") => language = None,
                Part::Begin("transliteration", _) => is_roman = true,
                Part::End("transliteration") => is_roman = false,
                Part::Begin("text", all) if is_roman || language.is_some() => {
                    key = attribute(all, "for");
                }
                Part::End("text") => {
                    let pieces = std::mem::take(&mut pieces);
                    let new = key.filter(|k| is_roman && romans.iter().all(|r| r.0 != *k));
                    romans.extend(new.map(|key| (key, joined(&pieces))));
                    key = None;
                }
                Part::Text(text) if is_roman && key.is_some() => pieces.push(unescaped(text)),
                Part::Begin("ttm:agent", all) => {
                    let id = attribute(all, "xml:id");
                    let kind = attribute(all, "type");
                    if kind == Some("group") {
                        left.extend(id);
                        groups.extend(id);
                    } else if kind == Some("person") && first.is_none() {
                        first = id;
                        left.extend(id);
                    } else {
                        others.extend(id);
                    }
                }
                Part::Text(text) => {
                    if let (Some(language), Some(key)) = (language, key) {
                        let at = told.iter().position(|t| t.0 == key).unwrap_or_else(|| {
                            told.push((key, vec![]));
                            told.len() - 1
                        });
                        tell(&mut told[at].1, language, text);
                    }
                }
                Part::Begin("div", all) => chorus = is_chorus(all),
                Part::Begin("p", all) => {
                    let by = attribute(all, "ttm:agent").filter(|by| !by.is_empty());
                    let right = first.is_some() && by.is_some_and(|by| !left.contains(&by));
                    let place = |by| others.iter().position(|o| *o == by).unwrap_or(0);
                    let by = match by {
                        Some(by) if groups.contains(&by) => By::All,
                        Some(by) if right => By::One(1 + place(by).min(200) as u8),
                        _ => By::default(),
                    };
                    line = times(all).map(|time| Line {
                        time,
                        key: attribute(all, "itunes:key"),
                        sung: Pieces::default(),
                        behind: Pieces::default(),
                        meant: vec![],
                        roman: Default::default(),
                        right,
                        by,
                        chorus,
                        spans: vec![],
                    });
                }
                _ => {}
            }
            continue;
        };
        let behind = own.spans.iter().any(|s| s.0 == Is::Behind);
        match part {
            Part::Begin("span", all) => {
                let (is, time) = (is(all), times(all));
                if let (Is::Said, Some((from, to))) = (is, time) {
                    let to_ = if behind {
                        &mut own.behind
                    } else {
                        &mut own.sung
                    };
                    to_.time_last(from, to);
                }
                if let Is::Meant(language) = is {
                    // A second one, of what is sung behind it, is not to stick to the first.
                    if own.meant.iter().any(|m| m.0 == language) {
                        tell(&mut own.meant, language, " ");
                    }
                }
                if is == Is::Roman {
                    own.roman[usize::from(behind)].push(' ');
                }
                own.spans.push((is, time));
            }
            Part::End("span") => {
                if let Some((Is::Behind, Some((from, to)))) = own.spans.pop() {
                    own.behind.time_all(from, to);
                }
            }
            // How the file is laid out, not a blank between two words.
            Part::Text(text)
                if text.trim().is_empty() && own.spans.last().is_some_and(|s| s.0 == Is::Pair) => {}
            Part::Text(text) => {
                let mut spans = own.spans.iter().rev();
                let other = spans.find(|s| !matches!(s.0, Is::Sung | Is::Behind | Is::Pair));
                match other.map(|s| s.0) {
                    Some(Is::Meant(language)) => tell(&mut own.meant, language, text),
                    Some(Is::Roman) => own.roman[usize::from(behind)] += &unescaped(text),
                    Some(Is::Said) => {
                        let to = if behind {
                            &mut own.behind
                        } else {
                            &mut own.sung
                        };
                        to.read_last(&unescaped(text));
                    }
                    Some(_) => {}
                    None => {
                        let text = unescaped(text);
                        let time = own.spans.last().filter(|s| s.0 == Is::Sung);
                        let time = time.and_then(|s| s.1).filter(|_| !text.trim().is_empty());
                        let to = if behind {
                            &mut own.behind
                        } else {
                            &mut own.sung
                        };
                        to.add(&text, time);
                    }
                }
            }
            Part::End("p") => {
                let Some(mut own) = line.take() else { continue };
                own.sung.join(own.behind);
                let mut verse = own.sung.verse(own.time.0);
                if verse.text.is_empty() {
                    continue;
                }
                let told = told.iter().find(|t| Some(t.0) == own.key).map(|t| &t.1);
                let meant = [Some(&own.meant), told].into_iter().flatten();
                let mut meant = meant.map(|m| chinese(m, traditional));
                let meant = meant.find(|m| !m.is_empty()).unwrap_or_default();
                verse.under = under(&meant, &verse.text);
                let own_roman = roman(&own.roman.join(" "), &verse.text);
                let told = romans.iter().find(|r| Some(r.0) == own.key);
                verse.roman = match told.filter(|_| own_roman.is_empty()) {
                    Some(told) => roman(&told.1, &verse.text),
                    None => own_roman,
                };
                (verse.right, verse.by, verse.chorus) = (own.right, own.by, own.chorus);
                verses.push((verse, own.time.1));
            }
            _ => {}
        }
    }
    // One who sings alone has nobody to be opposite to.
    if verses.iter().all(|v| v.0.right) {
        verses.iter_mut().for_each(|v| v.0.right = false);
    }
    verses.sort_by_key(|v| v.0.at);
    let sheet = Sheet::new(with_rests(verses), from);
    (!sheet.verses.is_empty()).then_some(sheet)
}

/// Reads all files of a folder and counts, without telling a word of them.
#[cfg(test)]
pub fn read_all(folder: &Path) {
    let (mut files, mut none, mut meant, mut by_word, mut unlike) = (0, 0, 0, 0, 0);
    let (mut ruby, mut romans, mut right) = (0, 0, 0);
    let (mut shared, mut behind, mut chorus, mut at_once) = (0, 0, 0, 0);
    for file in std::fs::read_dir(folder).unwrap().flatten() {
        let path = file.path();
        if path.extension().is_none_or(|e| e != "ttml") {
            continue;
        }
        files += 1;
        let Some(sheet) = read(&std::fs::read_to_string(&path).unwrap(), false, Site::Amll) else {
            println!("none: {}", path.display());
            none += 1;
            continue;
        };
        meant += usize::from(sheet.meant.is_some());
        by_word += usize::from(sheet.is_by_word());
        let any = |is: fn(&Verse) -> bool| usize::from(sheet.verses.iter().any(is));
        ruby += any(|v| !v.ruby.is_empty());
        romans += any(|v| !v.roman.is_empty());
        right += any(|v| v.right);
        shared += usize::from(sheet.is_shared());
        behind += any(|v| v.behind.is_some());
        chorus += any(|v| v.chorus);
        let over = |w: &[Verse]| !w[1].text.is_empty() && w[0].at + w[0].lasts > w[1].at + 300;
        at_once += usize::from(sheet.verses.windows(2).any(over));
        for v in &sheet.verses {
            let count = v.text.chars().count();
            let good = v
                .sung
                .windows(2)
                .all(|w| w[0].0 <= w[1].0 && w[0].1 <= w[1].1);
            let last = v.sung.last().is_none_or(|l| usize::from(l.1) == count);
            let mut before = 0;
            let apart = v.ruby.iter().all(|(from, to, _)| {
                let good = before <= *from && from < to && usize::from(*to) <= count;
                before = *to;
                good
            });
            let behind = v.behind.as_ref().is_none_or(|b| {
                let mut before = (0, b.from);
                let good = b.sung.iter().all(|m| {
                    let good = before.0 <= m.0 && before.1 <= m.1 && usize::from(m.1) <= count;
                    before = *m;
                    good
                });
                good && b.from > 0 && usize::from(b.from) < count
            });
            unlike +=
                usize::from(!behind || !good || !last || !apart || v.text.contains(['<', '&']));
        }
    }
    println!("{files} files, {none} without lines, {meant} meant, {by_word} by word, {unlike} lines unlike");
    println!("{ruby} with readings, {romans} in Latin letters, {right} with two sides");
    println!("{shared} by several, {behind} with others behind, {chorus} with a chorus, {at_once} with lines at once");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;
    use std::sync::{Arc, Mutex};

    // All of it is made up.
    const FILE: &str = r#"<?xml version="1.0"?><!-- <p> --><tt xmlns="http://www.w3.org/ns/ttml"><head><metadata>
        <ttm:agent type="group" xml:id="v1000"/><ttm:agent type="person" xml:id="v1"><ttm:name>x</ttm:name></ttm:agent><ttm:agent type="other" xml:id="v2"/>
        <iTunesMetadata><translations><translation type="subtitle" xml:lang="zh-Hans"><text for="L3">我们数着灯</text></translation></translations>
        <transliterations><transliteration><text for="L1">no</text><text for="L3"><span begin="14.500" end="15.000">ka</span><span begin="15.000" end="16.000">zoe</span></text></transliteration></transliterations></iTunesMetadata></metadata></head>
        <body><div begin="1.000" end="59.0">
        <p begin="1.000" end="3.000" ttm:agent="v1" itunes:key="L1"><span begin="1.000" end="1.400">We&apos;re</span> <span begin="1.500" end="3.000">here</span><span ttm:role="x-bg" begin="2.000" end="3.200"><span begin="2.000" end="3.200">(oh)</span><span ttm:role="x-translation" xml:lang="zh-CN">（喔）</span><span ttm:role="x-roman">oo</span></span><span ttm:role="x-translation" xml:lang="en">no</span><span ttm:role="x-translation" xml:lang="zh-CN">我们在这里</span><span ttm:role="x-roman">wi a  hia</span></p>
        <p begin="00:12.000" end="00:14.000" ttm:agent="v2" itunes:key="L2"><span tts:ruby="container">
          <span tts:ruby="base">灯</span><span tts:ruby="textContainer"><span tts:ruby="text" begin="12.000" end="12.500">あ</span><span tts:ruby="text" begin="12.500" end="13.000">かり</span></span></span><span begin="13.000" end="14.000">を</span></p>
        <p begin="14.500" end="16.000" ttm:agent="v1000" itunes:key="L3"><span begin="14.500" end="15.000">count </span><span begin="15.000" end="16.000">lights</span></p>
        <p begin="16.000" end="17.000"/></div></body></tt>"#;

    #[test]
    fn a_file_is_read_with_its_words_and_what_they_mean() {
        let sheet = read(FILE, false, Site::Amll).unwrap();
        assert_eq!((sheet.from, sheet.is_by_word()), (Site::Amll, true));
        let lines: Vec<_> = sheet
            .verses
            .iter()
            .map(|v| (v.at, v.text.as_str(), v.under.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                (1_000, "We're here (oh)", "（喔） 我们在这里"),
                (3_000, "", ""),
                (12_000, "灯を", ""),
                (14_500, "count lights", "我们数着灯"),
                (16_000, "", ""),
            ]
        );
        assert_eq!(sheet.verses[2].sung, [(0, 0), (1_000, 1), (2_000, 2)]);
        let ruby: Vec<_> = sheet.verses.iter().map(|v| v.ruby.len()).collect();
        assert_eq!(ruby, [0, 0, 1, 0, 0]);
        assert_eq!(sheet.verses[2].ruby, [(0, 1, "あかり".into())]);
        let romans: Vec<_> = sheet.verses.iter().map(|v| v.roman.as_str()).collect();
        assert_eq!(romans, ["wi a hia oo", "", "", "ka zoe", ""]);
        let right: Vec<_> = sheet.verses.iter().map(|v| v.right).collect();
        assert_eq!(right, [false, false, true, false, false]);
        assert_eq!(
            read(FILE, true, Site::Amll).unwrap().verses[3].under,
            "我們數著燈"
        );
        let by: Vec<_> = sheet.verses.iter().map(|v| v.by).collect();
        let first = By::default();
        assert_eq!(by, [first, first, By::One(1), By::All, first]);
        assert!(sheet.is_shared());
        // "(oh)" begins before "here" is over.
        let behind = sheet.verses[0].behind.as_ref().unwrap();
        assert_eq!(behind.sung, [(1_000, 11), (2_200, 15)]);
        assert_eq!((behind.from, behind.time()), (11, Some((1_000, 2_200))));
        assert_eq!(behind.letters(0), Some(11.));
        assert_eq!(behind.letters(1_600), Some(13.));
        assert!(sheet.verses[1..].iter().all(|v| v.behind.is_none()));
        let lasts: Vec<_> = sheet.verses.iter().map(|v| v.lasts).collect();
        assert_eq!(lasts, [2_000, 0, 2_000, 1_500, 0]);
        for none in [
            "",
            "<p",
            "<tt><p begin='1' end='2'></p></tt>",
            "<p begin='x' end='2'>a</p>",
        ] {
            assert_eq!(read(none, false, Site::Amll), None, "{none}");
        }
    }

    #[test]
    fn how_letters_are_read_needs_no_time_and_who_sings_alone_is_at_the_left() {
        let pair = r#"<span tts:ruby="container"><span tts:ruby="base">海</span><span tts:ruby="textContainer"><span tts:ruby="text">うみ</span></span></span>"#;
        let file = format!(
            r#"<ttm:agent type="person" xml:id="v1"/><ttm:agent type="person" xml:id="v2"/>
            <p begin="1" end="2" ttm:agent="v2">の{pair}<span ttm:role="x-bg" begin="1" end="2">({pair})</span></p>"#
        );
        let verse = read(&file, false, Site::Amll).unwrap().verses.remove(0);
        assert_eq!((verse.text.as_str(), verse.right), ("の海 (海)", false));
        let ruby = [(1, 2, "うみ".to_string()), (4, 5, "うみ".into())];
        assert_eq!(verse.ruby, ruby);
    }

    #[test]
    fn it_is_known_which_part_a_line_is_of() {
        let part = |name: &str, part: &str| {
            format!(r#"<div {name}="{part}"><p begin="1" end="2">a</p></div>"#)
        };
        let file = [
            part("itunes:song-part", "Verse"),
            part("itunes:song-part", "PreChorus"),
            part("itunes:song-part", "Chorus"),
            part("begin", "1"),
            part("itunes:songPart", "Hook"),
            part("itunes:songPart", "refrain"),
        ];
        let sheet = read(&file.concat(), false, Site::Amll).unwrap();
        let chorus: Vec<_> = sheet.verses.iter().map(|v| v.chorus).collect();
        // The last one is the rest after them.
        assert_eq!(chorus, [false, false, true, false, true, true, false]);
        assert!(!sheet.is_shared());
    }

    #[test]
    fn times_and_letters_are_read_in_every_way_they_are_written() {
        assert_eq!(
            ["1.5", "02:03.456", "1:00:00", "7s"].map(time),
            [Some(1_500), Some(123_456), Some(3_600_000), Some(7_000)]
        );
        assert_eq!(["", "a", "-1", "NaN", "1e9"].map(time), [None; 5]);
        assert_eq!(
            unescaped("a &amp;&#x4e00;&#19968; & b &no; &lt;"),
            "a &一一 & b &no; <"
        );
        assert_eq!(attribute(r#"a="1" b:c = '2>"' "#, "b:c"), Some("2>\""));
        assert_eq!(attribute("a", "a"), None);
    }

    fn line(name: &str, artist: &str, album: &str, file: &str) -> String {
        format!(
            r#"{{"metadata":[["musicName",["{name}"]],["artists",["{artist}"]],["album",["{album}"]]],"rawLyricFile":"{file}"}}"#
        )
    }

    fn song(title: &str, seconds: f64) -> Song {
        Song {
            title: title.into(),
            artist: "一 / 二".into(),
            album: "圆".into(),
            seconds,
        }
    }

    #[test]
    fn a_song_is_found_in_the_list_that_is_kept() {
        let folder = Folder::new();
        let list = [
            line("Lights (Remaster 2011)", "二", "圆", "a.ttml"),
            line("Lights", "二", "别的", "b.ttml"),
            line("Lights (Live)", "二", "圆", "c.ttml"),
            line("Lights", "三", "圆", "d.ttml"),
            line("Lights", "二", "圆", "../e.ttml"),
        ]
        .join("\n");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (asks, online) = (asked.clone(), Arc::new(Mutex::new(true)));
        let on = online.clone();
        let get: Get = Arc::new(move |url: &str| {
            let path = url.strip_prefix(AT).unwrap().to_string();
            let body = if path.ends_with("jsonl") { &list } else { FILE };
            asks.lock().unwrap().push(path);
            on.lock().unwrap().then(|| (200, body.as_bytes().to_vec()))
        });
        let mut amll = Amll::new(&folder.0);
        let (sheet, fits) = amll
            .find(&song("LIGHTS", 40.), None, &get)
            .unwrap()
            .unwrap();
        assert!(fits && sheet.verses.len() == 5);
        // Of another recording there is still what it means.
        assert!(
            !amll
                .find(&song("Lights - 2011 Remaster", 90.), None, &get)
                .unwrap()
                .unwrap()
                .1
        );
        assert_eq!(amll.find(&song("Light", 40.), None, &get), Ok(None));
        let index = "metadata/raw-lyrics-index.jsonl";
        let all = std::mem::take(&mut *asked.lock().unwrap());
        assert_eq!(
            all,
            [
                index,
                "raw-lyrics/a.ttml",
                "raw-lyrics/a.ttml",
                "raw-lyrics/b.ttml"
            ]
        );
        // Another time the list is there, and when nobody answers there is no telling, and nobody is asked again soon.
        *online.lock().unwrap() = false;
        let mut amll = Amll::new(&folder.0);
        assert_eq!(amll.find(&song("Light", 40.), None, &get), Ok(None));
        for _ in 0..2 {
            assert_eq!(amll.find(&song("Lights", 40.), None, &get), Err(Silent));
        }
        assert_eq!(asked.lock().unwrap().len(), 1);
        assert_eq!(
            Amll::new(&folder.0.join("no")).find(&song("Lights", 40.), None, &get),
            Err(Silent)
        );
    }
}
