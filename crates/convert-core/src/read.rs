//! What is written in a picture, by Windows' own recognizers. Nothing leaves the computer.
//!
//! There is one for each language that is installed, none of them says how sure it is, and each makes something of any writing. So
//! all that could be right are asked, and what they made of it tells which was.

use std::marker::PhantomData;
use std::ops::Range;

use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::{OcrEngine, OcrWord};
use windows::Storage::Streams::{DataWriter, IBuffer};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

use crate::picture::Picture;
use crate::{Failed, Go, Result};

/// Small writing is found better in a picture that is at least so long.
const LONG_ENOUGH: u32 = 1600;
/// So much larger it is made for that.
const MOST_LARGER: u32 = 4;
/// So many rows are looked at at once, of a long picture from top to bottom.
const ROWS: usize = 4000;
/// It is cut where there is the least in a row, of the last so many.
const CUT: usize = 600;

/// The recognizers here, those the person reads first.
pub struct Readers {
    all: Vec<(Writing, OcrEngine)>,
    /// Gone after them.
    _apartment: Apartment,
}

/// The thread can call Windows for as long as there is this. It stays with the thread.
struct Apartment(bool, PhantomData<*const ()>);

impl Apartment {
    fn new() -> Apartment {
        // SAFETY: it is undone by the same thread, if it was done. One that is in another apartment stays there, which is as good.
        let is_new = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
        Apartment(is_new, PhantomData)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: once for each time it was done.
            unsafe { RoUninitialize() };
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Writing {
    Japanese,
    Korean,
    Chinese,
    Cyrillic,
    Greek,
    Arabic,
    /// With the letters of English and whatever is on or under them.
    Other,
}

impl Writing {
    fn of(tag: &str) -> Writing {
        match tag.split('-').next().unwrap_or_default() {
            "ja" => Writing::Japanese,
            "ko" => Writing::Korean,
            "zh" => Writing::Chinese,
            "ru" | "uk" | "be" | "bg" | "mk" | "kk" | "ky" | "mn" | "tg" => Writing::Cyrillic,
            "sr" | "bs" | "az" | "uz" if tag.contains("-Cyrl") => Writing::Cyrillic,
            "el" => Writing::Greek,
            "ar" | "fa" | "ur" | "ug" | "ps" => Writing::Arabic,
            _ => Writing::Other,
        }
    }

    /// How much of `text` only this one has, of 1.
    fn own(self, text: &str) -> f32 {
        let is_own = |c: char| match self {
            Writing::Japanese => is_kana(c),
            Writing::Korean => matches!(c, '\u{ac00}'..='\u{d7a3}'),
            Writing::Chinese => is_han(c),
            Writing::Cyrillic => matches!(c, '\u{400}'..='\u{52f}'),
            Writing::Greek => matches!(c, '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}'),
            Writing::Arabic => matches!(c, '\u{600}'..='\u{6ff}' | '\u{fb50}'..='\u{fefc}'),
            Writing::Other => c.is_alphabetic() && !is_wide(c),
        };
        let all = text.chars().filter(|c| c.is_alphabetic()).count();
        let own = text.chars().filter(|c| is_own(*c)).count();
        own as f32 / all.max(1) as f32
    }
}

fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}')
}

fn is_han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

/// Written without spaces.
fn is_wide(c: char) -> bool {
    is_kana(c)
        || is_han(c)
        || matches!(c, '\u{3000}'..='\u{303f}' | '\u{30fb}'..='\u{30ff}' | '\u{ff00}'..='\u{ffef}' | '·')
}

impl Readers {
    pub fn new() -> Result<Readers> {
        let apartment = Apartment::new();
        let all = || -> windows::core::Result<Vec<(Writing, OcrEngine)>> {
            let mut all = Vec::new();
            // It has one language for each that the person reads.
            let first = OcrEngine::TryCreateFromUserProfileLanguages()
                .and_then(|e| e.RecognizerLanguage()?.LanguageTag())
                .unwrap_or_default();
            let tags = OcrEngine::AvailableRecognizerLanguages()?;
            let tags = tags.into_iter().map(|l: Language| l.LanguageTag());
            let mut tags: Vec<HSTRING> = tags.collect::<windows::core::Result<_>>()?;
            tags.sort_by_key(|t| *t != first);
            for tag in tags {
                let writing = Writing::of(&tag.to_string_lossy());
                // Those with the same letters read each other's.
                // The two ways to write Chinese are not.
                let is_chinese = writing == Writing::Chinese;
                if !is_chinese && all.iter().any(|(w, _)| *w == writing) {
                    continue;
                }
                let made = OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&tag)?);
                all.extend(made.ok().map(|engine| (writing, engine)));
            }
            Ok(all)
        };
        let all = all().unwrap_or_default();
        if all.is_empty() {
            return Err(Failed::NoReader);
        }
        Ok(Readers {
            all,
            _apartment: apartment,
        })
    }

    /// Empty when nothing is written there.
    pub fn read(&self, from: Picture, go: &Go) -> Result<String> {
        let most = OcrEngine::MaxImageDimension().unwrap_or(2600);
        let (grays, width) = grays(from, most)?;
        let most = ROWS.min(most as usize);
        let mut texts = Vec::new();
        for (writing, engine) in &self.all {
            let mut text = String::new();
            for rows in bands(&grays, width, most) {
                go.on()?;
                let read = read(engine, *writing, rows, width).map_err(|_| Failed::Damaged)?;
                text.push_str(&read);
            }
            texts.push((*writing, text));
        }
        Ok(best(texts))
    }
}

/// A byte for each dot, as large as it is read best, and how many are in a row.
fn grays(from: Picture, most: u32) -> Result<(Vec<u8>, usize)> {
    let (width, height) = from.size;
    let long = width.max(height);
    // Of a long one the parts are looked at, but none is wider than it may be.
    let percent = if width > most {
        (u64::from(most) * 100 / u64::from(width)).max(1) as u16
    } else if long < LONG_ENOUGH {
        (LONG_ENOUGH * 100).div_ceil(long).min(MOST_LARGER * 100) as u16
    } else {
        100
    };
    let from = match percent {
        100 => from,
        _ => from.scaled(percent)?,
    };
    let width = from.size.0 as usize;
    let rgba = from.rgba()?;
    let dots = rgba.as_chunks::<4>().0;
    let light = |[r, g, b, _]: &[u8; 4]| {
        (u32::from(*r) * 77 + u32::from(*g) * 150 + u32::from(*b) * 29) >> 8
    };
    // What is seen through is black behind what is light, or that would not be seen.
    let (sum, seen) = dots.iter().fold((0_u64, 0_u64), |(sum, seen), dot| {
        let a = u64::from(dot[3]);
        (sum + u64::from(light(dot)) * a, seen + a)
    });
    let behind = if sum > seen * 160 { 0 } else { 255 };
    let gray = |dot: &[u8; 4]| {
        let a = u32::from(dot[3]);
        ((light(dot) * a + behind * (255 - a) + 127) / 255) as u8
    };
    Ok((dots.iter().map(gray).collect(), width))
}

/// The rows, no more than `most` at once, cut where nothing is written.
fn bands(grays: &[u8], width: usize, most: usize) -> impl Iterator<Item = &[u8]> {
    let mut rest = grays;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut cut = rest.len();
        if rest.len() / width > most {
            let first = most - CUT.min(most / 2);
            let changes = |row: &[u8]| -> u64 {
                let two = row.windows(2);
                two.map(|two| u64::from(two[0].abs_diff(two[1]))).sum()
            };
            let last = &rest[first * width..most * width];
            let least = last.chunks_exact(width).enumerate();
            let least = least.min_by_key(|(_, row)| changes(row));
            cut = (first + least.map_or(0, |(n, _)| n)) * width;
        }
        let (band, more) = rest.split_at(cut);
        rest = more;
        Some(band)
    })
}

fn read(
    engine: &OcrEngine,
    writing: Writing,
    grays: &[u8],
    width: usize,
) -> windows::core::Result<String> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(grays)?;
    let dots: IBuffer = writer.DetachBuffer()?;
    let size = (width as i32, (grays.len() / width) as i32);
    let picture =
        SoftwareBitmap::CreateCopyFromBuffer(&dots, BitmapPixelFormat::Gray8, size.0, size.1)?;
    let mut lines = Vec::new();
    for line in engine.RecognizeAsync(&picture)?.join()?.Lines()? {
        let word = |word: OcrWord| -> windows::core::Result<Word> {
            let at = word.BoundingRect()?;
            Ok(Word {
                text: word.Text()?.to_string_lossy(),
                x: at.X..at.X + at.Width,
                y: at.Y..at.Y + at.Height,
            })
        };
        let words = line.Words()?.into_iter().map(word);
        lines.push(words.collect::<windows::core::Result<Vec<Word>>>()?);
    }
    let lines = whole(lines);
    Ok(lines.iter().map(|l| said(l, writing) + "\n").collect())
}

struct Word {
    text: String,
    x: Range<f32>,
    y: Range<f32>,
}

/// Where there is a wide mark in a line, it may come in parts, and not one after the other.
fn whole(lines: Vec<Vec<Word>>) -> Vec<Vec<Word>> {
    /// So far from each other, in heights of the letters, are not even narrow columns.
    const FAR: f32 = 1.3;
    let around = |line: &[Word], of: fn(&Word) -> &Range<f32>| {
        let first = f32::INFINITY..f32::NEG_INFINITY;
        line.iter().map(of).fold(first, |all, one| {
            all.start.min(one.start)..all.end.max(one.end)
        })
    };
    let is_one = |one: &[Word], other: &[Word]| {
        let (x, y) = (around(one, |w| &w.x), around(one, |w| &w.y));
        let (beside, level) = (around(other, |w| &w.x), around(other, |w| &w.y));
        let both = y.end.min(level.end) - y.start.max(level.start);
        let less = (y.end - y.start).min(level.end - level.start);
        let gap = (x.start - beside.end).max(beside.start - x.end);
        both > less * 0.7 && (0.0..less * FAR).contains(&gap)
    };
    let mut all: Vec<Vec<Word>> = Vec::new();
    for mut line in lines {
        let mut at = all.len();
        // With each it reaches further.
        while let Some(n) = all.iter().position(|other| is_one(&line, other)) {
            line.append(&mut all.remove(n));
            at = at.min(n);
            line.sort_by(|a, b| a.x.start.total_cmp(&b.x.start));
        }
        all.insert(at.min(all.len()), line);
    }
    all
}

/// The words of a line, with spaces between them.
fn said(line: &[Word], writing: Writing) -> String {
    let mut text = String::new();
    let mut ends = 0.0;
    for word in line {
        let far = (word.x.start - ends) / (word.y.end - word.y.start).max(1.0);
        let two = text.chars().last().zip(word.text.chars().next());
        if two.is_some_and(|(one, other)| is_apart(one, other, far, writing)) {
            text.push(' ');
        }
        text.push_str(&word.text);
        ends = word.x.end;
    }
    numbers(&text)
}

/// Whether there is a space between two words that end and begin so, and are `far` from each other in heights of the letters.
fn is_apart(one: char, other: char, far: f32, writing: Writing) -> bool {
    use Writing::*;
    if !matches!(writing, Japanese | Korean | Chinese) {
        return true;
    }
    // Of the others each letter may be a word, and what is between them in a word of letters or a number is not always seen.
    let is_mark = |c: char| is_wide(c) && !c.is_alphanumeric();
    if is_mark(one) || is_mark(other) || is_wide(one) && is_wide(other) {
        return false;
    }
    if matches!(other, ',' | '.' | ':' | ';' | '!' | '?' | ')') {
        return false;
    }
    let is_thin = |c: char| c.is_ascii_digit() || c.is_ascii_punctuation();
    far > if is_thin(one) && is_thin(other) {
        0.4
    } else {
        0.25
    }
}

/// The marks in numbers as they are in numbers: the one for Chinese has them as wide as its letters.
fn numbers(text: &str) -> String {
    let all: Vec<char> = text.chars().collect();
    let is_digit = |n: Option<usize>| n.and_then(|n| all.get(n)).is_some_and(char::is_ascii_digit);
    // One language: what was read from the picture.
    let one = |(n, c): (usize, &char)| match c {
        '，' if is_digit(n.checked_sub(1)) && is_digit(Some(n + 1)) => ',',
        '．' | '·' if is_digit(n.checked_sub(1)) && is_digit(Some(n + 1)) => '.',
        c => *c,
    };
    all.iter().enumerate().map(one).collect()
}

/// What was read by the one whose writing it is.
fn best(mut texts: Vec<(Writing, String)>) -> String {
    use Writing::*;
    texts.retain(|(_, text)| !text.trim().is_empty());
    let letters = |text: &str| text.chars().filter(|c| c.is_alphabetic()).count();
    let most = texts.iter().map(|(_, text)| letters(text)).max();
    let of = |writing: Writing, least: f32| {
        let mut all = texts.iter();
        all.find(|(w, text)| *w == writing && writing.own(text) >= least)
    };
    // Of writing that is not theirs these make a few letters here and there.
    let all_of = |writing| of(writing, 0.5).filter(|(_, t)| letters(t) * 2 > most.unwrap_or(0));
    let found = of(Japanese, 0.15)
        .or_else(|| of(Korean, 0.3))
        .or_else(|| [Cyrillic, Greek, Arabic].into_iter().find_map(all_of))
        .or_else(|| of(Chinese, 0.2))
        .or_else(|| of(Other, 0.0))
        .or(texts.first());
    found
        .map(|(_, text)| text.trim().to_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_one_whose_writing_it_is_is_believed() {
        let of = |letters: &str, japanese: &str, chinese: &str| {
            let all = [
                (Writing::Other, letters),
                (Writing::Japanese, japanese),
                (Writing::Chinese, chinese),
            ];
            best(all.map(|(w, t)| (w, t.to_owned())).into())
        };
        let chinese = "右键选中的文件，就能直接转换。";
        assert_eq!(
            of("-R 25", "右揵逸中的文件 , 就能直接特換。", chinese),
            chinese
        );
        let japanese = "ファイルを右クリックして変換します。";
        assert_eq!(
            of("(ihL)", japanese, "丿亻右夕丿、丿夕 C 变換 C 圭矿。"),
            japanese
        );
        let letters = "Größe ändern für schöne Bücher";
        assert_eq!(
            of(letters, "Größe andern", "Größe ändern 秘 r schöne"),
            letters
        );
        assert_eq!(of("", "", ""), "");
        assert_eq!(of("", "", "12345"), "12345");
        let russian = "Выберите файлы";
        let two = |other: &str| {
            let all = [(Writing::Other, other), (Writing::Cyrillic, russian)];
            best(all.map(|(w, t)| (w, t.to_owned())).into())
        };
        assert_eq!(two("Bbl6epMTe"), russian);
        // A few of them in much else are a mistake.
        assert_eq!(
            two("Something much longer than that is"),
            "Something much longer than that is"
        );
    }

    #[test]
    fn spaces_are_where_they_are_seen() {
        let apart = |a, b, far| is_apart(a, b, far, Writing::Chinese);
        assert!(!apart('右', '键', 0.3));
        assert!(!apart('0', '，', 0.5) && !apart('：', '1', 1.0));
        assert!(!apart('1', '1', 0.33) && apart('8', '7', 0.5));
        assert!(apart('持', 'W', 0.35) && !apart('第', '1', 0.1));
        assert!(is_apart('n', 'j', 0.1, Writing::Other));
        assert!(is_apart('е', 'ф', -3.0, Writing::Cyrillic));
        assert_eq!(numbers("1，280·50，或 2．5"), "1,280.50，或 2.5");
    }

    #[test]
    fn parts_of_a_line_are_one_and_columns_are_not() {
        let line = |text: &str, x: f32, y: f32| {
            let text = text.to_owned();
            vec![Word {
                text,
                x: x..x + 100.0,
                y: y..y + 20.0,
            }]
        };
        let parts = vec![
            line("之后", 240.0, 2.0),
            line("之前：", 0.0, 0.0),
            line("下面", 0.0, 30.0),
            line("中间", 120.0, 1.0),
            line("旁边", 500.0, 0.0),
        ];
        let whole = whole(parts);
        let said: Vec<String> = whole.iter().map(|l| said(l, Writing::Chinese)).collect();
        assert_eq!(said, ["之前：中间之后", "下面", "旁边"]);
    }

    #[test]
    fn a_long_one_is_cut_where_nothing_is() {
        // Something in every row but one.
        let width = 4;
        let row = |n: usize| {
            if n == ROWS - 100 {
                [9; 4]
            } else {
                [0, 255, 0, 255]
            }
        };
        let all: Vec<u8> = (0..ROWS + 50).flat_map(row).collect();
        let cut: Vec<usize> = bands(&all, width, ROWS).map(|b| b.len() / width).collect();
        assert_eq!(cut, [ROWS - 100, 150]);
        assert_eq!(bands(&all[..width], width, ROWS).count(), 1);
        // Another Windows may take less at once.
        assert!(bands(&all, width, 900).all(|b| !b.is_empty() && b.len() / width <= 900));
    }
}
