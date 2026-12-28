//! Which letters the names in an archive are, and which folders are in one. A ZIP or a TAR need not say in what encoding a
//! name is, so all of those that say nothing are taken together and guessed.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

use preview_text::encoding::Encoding;

use crate::list::{End, Kind, Name};
use crate::whole::{self, Leads};

/// The upper half of IBM 437, that of the first PCs, which many programs write to a ZIP to this day.
/// <https://www.unicode.org/Public/MAPPINGS/VENDORS/MICSFT/PC/CP437.TXT>
const IBM_437: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐\
    └┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{A0}";

/// So much of the names is looked at to guess.
const SAMPLE: usize = 64 << 10;

/// What a name is read in that does not say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Code {
    Of(Encoding),
    Ibm437,
}

impl Code {
    pub const UTF_8: Code = Code::Of(Encoding::UTF_8);

    /// Those one can choose from.
    pub fn all(system: Encoding) -> Vec<Code> {
        let wide = [Encoding::UTF_16LE, Encoding::UTF_16BE];
        let all = Encoding::all(system)
            .into_iter()
            .filter(|e| !wide.contains(e));
        all.map(Code::Of).chain([Code::Ibm437]).collect()
    }

    pub fn name(self) -> &'static str {
        match self {
            Code::Of(encoding) => encoding.name(),
            Code::Ibm437 => "IBM 437",
        }
    }

    fn decode(self, bytes: &[u8]) -> Cow<'_, str> {
        match self {
            // The other way a mark in front would be gone.
            _ if self == Code::UTF_8 => String::from_utf8_lossy(bytes),
            Code::Of(encoding) => encoding.decode(bytes, false).text.into(),
            Code::Ibm437 => {
                static UPPER: LazyLock<Vec<char>> = LazyLock::new(|| IBM_437.chars().collect());
                let upper = &*UPPER;
                let one = |b: &u8| match b {
                    0..=0x7F => char::from(*b),
                    _ => upper[usize::from(b - 0x80)],
                };
                bytes.iter().map(one).collect()
            }
        }
    }
}

/// What the names that say nothing are most likely in, all of them together. `names` are a line each, only those with more
/// than ASCII in them.
fn guess(names: &[u8], system: Encoding) -> Code {
    if std::str::from_utf8(names).is_ok() {
        return Code::UTF_8;
    }
    let likely = Encoding::likely(names, system);
    // The letters of the one are signs in the other.
    let count = |is: fn(&u8) -> bool| names.iter().filter(|b| is(b)).count();
    let old = count(|b| matches!(b, 0x80..=0x9A | 0xA0..=0xA5 | 0xE1));
    let new = count(|b| matches!(b, 0xC0..=0xE0 | 0xE2..=0xFF));
    if likely == Encoding::WINDOWS_1252 && old > new {
        return Code::Ibm437;
    }
    Code::Of(likely)
}

/// How the names of an archive are read.
#[derive(Clone, Debug)]
pub(crate) struct Reading {
    system: Encoding,
    code: Code,
    /// What the person wants it to be.
    pub chosen: Option<Code>,
    /// Some of those that do not say what they are in.
    sample: Vec<u8>,
    /// Whether that is enough: it is not guessed again then.
    full: bool,
    leads: Leads,
    /// Which one of those it is that very long names are looked at in.
    way: u8,
}

impl Reading {
    pub fn new(system: Encoding, chosen: Option<Code>) -> Reading {
        let mut reading = Reading {
            system,
            code: chosen.unwrap_or(Code::UTF_8),
            chosen,
            sample: Vec::new(),
            full: false,
            leads: Leads::NONE,
            way: 0,
        };
        reading.set(reading.code);
        reading
    }

    fn set(&mut self, code: Code) {
        self.code = code;
        let encoding = match code {
            Code::Of(encoding) if code != Code::UTF_8 => Some(encoding),
            _ => None,
        };
        self.way = whole::way_of(encoding);
        self.leads = encoding.map_or(Leads::NONE, Leads::of);
        if !self.leads.before_slash.contains(&true) {
            self.leads = Leads::NONE;
        }
    }

    fn way(&self, sure: bool) -> u8 {
        if sure {
            whole::way_of(None)
        } else {
            self.way
        }
    }

    /// Whether it is one of those in how this name is read.
    fn is_in(&self, ways: u8, sure: bool) -> bool {
        ways >> self.way(sure) & 1 != 0
    }

    /// The same for each that is the same, if it is too long to be there whole: that leads to the same place, or if that is
    /// to be `exact`, is written in the same way.
    pub fn hash(&self, name: &Name, exact: bool) -> Option<u64> {
        let found = name.end?.found;
        let hash = if exact {
            found.exact
        } else {
            found.hash[usize::from(self.way(name.sure))]
        };
        // The same bytes are other letters if only one of them says it is UTF-8.
        let is_other = !found.is_ascii && !name.sure && self.code != Code::UTF_8;
        Some(hash ^ u64::from(is_other))
    }

    pub fn code(&self) -> Code {
        self.code
    }

    /// Whether there are names that would be others in another encoding.
    pub fn is_unsure(&self) -> bool {
        !self.sample.is_empty()
    }

    pub fn choices(&self) -> Vec<Code> {
        Code::all(self.system)
    }

    /// From the next [`Reading::guess`] on.
    pub fn choose(&mut self, code: Code) {
        self.chosen = Some(code);
    }

    /// One more to guess by.
    pub fn hear(&mut self, name: &Name) {
        if self.full || name.sure || name.bytes.is_ascii() {
            return;
        }
        self.sample.extend(name.bytes);
        self.sample.push(b'\n');
        self.full = self.sample.len() >= SAMPLE;
    }

    /// With what there is by now. True if they are read in another way than before.
    pub fn guess(&mut self) -> bool {
        let code = match self.chosen {
            Some(code) => code,
            None if self.sample.is_empty() => return false,
            None => guess(&self.sample, self.system),
        };
        let is_new = code != self.code;
        if is_new {
            self.set(code);
        }
        is_new
    }

    pub fn text<'a>(&self, bytes: &'a [u8], sure: bool) -> Cow<'a, str> {
        match std::str::from_utf8(bytes) {
            Ok(text) if sure || text.is_ascii() => text.into(),
            _ if sure => String::from_utf8_lossy(bytes),
            _ => self.code.decode(bytes),
        }
    }

    /// The end of the last bytes of a long name, whose first may be the middle of a letter.
    pub fn last(&self, end: &End, sure: bool, count: usize) -> String {
        let bytes = end.bytes;
        let from = if sure || self.code == Code::UTF_8 {
            bytes.iter().position(|b| !(0x80..0xC0).contains(b))
        } else {
            // No letter goes on behind one of these.
            let half = &bytes[..bytes.len() / 2];
            half.iter().position(|b| *b < 0x30)
        };
        let from = from.unwrap_or_else(|| self.is_in(end.found.half, sure).into());
        // Who says these may be wrong about them.
        let text = self.text(bytes.get(from..).unwrap_or_default(), sure);
        let skip = text.chars().count().saturating_sub(count);
        text.chars().skip(skip).collect()
    }

    /// The next `/` or `\` from there on, which has to be where a letter begins.
    fn separator(&self, name: &Name, from: usize) -> Option<usize> {
        let bytes = &name.bytes[from..];
        let is = |b: &u8| matches!(b, b'/' | b'\\');
        let first = bytes.iter().position(is)?;
        if name.sure || bytes[first] == b'/' || bytes[..first].is_ascii() {
            return Some(from + first);
        }
        let mut at = 0;
        while let Some(&byte) = bytes.get(at) {
            if is(&byte) {
                return Some(from + at);
            }
            let next = bytes.get(at + 1);
            let is_two = next.is_some_and(|next| self.leads.is_two(byte, *next));
            at += if is_two { 2 } else { 1 };
        }
        None
    }

    /// The next folder of a path from there on, or what is in the last one, and where to go on. Several separators are one,
    /// and `.` is nothing.
    pub fn step(&self, name: &Name, mut from: usize) -> Option<(Range<usize>, usize)> {
        while from < name.bytes.len() {
            let end = self.separator(name, from).unwrap_or(name.bytes.len());
            let step = from..end;
            from = end + 1;
            if !matches!(&name.bytes[step.clone()], b"" | b".") {
                return Some((step, from));
            }
        }
        None
    }

    /// One that leads out of where it is unpacked to: it is said, and is in no folder.
    pub fn is_odd(&self, name: &Name) -> bool {
        let bytes = name.bytes;
        let mut from = 0;
        let up = b"..";
        if matches!(bytes.first(), Some(b'/' | b'\\')) || bytes.contains(&b':') {
            return true;
        }
        if let Some(end) = name.end {
            return self.is_in(end.found.odd, name.sure);
        }
        if !bytes.windows(2).any(|two| two == up) {
            return false;
        }
        while let Some((step, next)) = self.step(name, from) {
            if &bytes[step] == up {
                return true;
            }
            from = next;
        }
        false
    }

    /// One whose name ends as that of a folder is one, whatever else is known of it.
    pub fn is_folder(&self, name: &Name, kind: Kind) -> bool {
        match kind {
            Kind::Folder => true,
            Kind::File => match name.bytes.last() {
                _ if name.end.is_some() => name
                    .end
                    .is_some_and(|end| self.is_in(end.found.folder, name.sure)),
                Some(b'/') => true,
                Some(b'\\') => {
                    let mut from = 0;
                    let last = name.bytes.len() - 1;
                    while let Some(at) = self.separator(name, from) {
                        if at == last {
                            return true;
                        }
                        from = at + 1;
                    }
                    false
                }
                _ => false,
            },
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::Long;
    use crate::list::{LAST, LONG};

    fn read(code: Code) -> Reading {
        Reading::new(Encoding::BIG5, Some(code))
    }

    fn steps(reading: &Reading, bytes: &[u8], sure: bool) -> Vec<String> {
        let name = Name::new(bytes, sure);
        let (mut from, mut all) = (0, Vec::new());
        while let Some((step, next)) = reading.step(&name, from) {
            all.push(reading.text(&bytes[step], sure).into_owned());
            from = next;
        }
        all
    }

    /// The same, by what is written there once it is read.
    fn plainly(text: &str) -> Vec<String> {
        let steps = text.split(['/', '\\']);
        let steps = steps.filter(|step| !matches!(*step, "" | "."));
        steps.map(String::from).collect()
    }

    #[test]
    fn a_letter_with_a_backslash_in_it_is_no_folder() {
        // "功" and "表" in the one and the other.
        let big5 = read(Code::Of(Encoding::BIG5));
        assert_eq!(steps(&big5, b"\xA5\x5C\\a", false), ["功", "a"]);
        assert_eq!(
            steps(&big5, b"\\\xA5\x5C\xA5\x5C//./b\\", false),
            ["功功", "b"]
        );
        let japanese = read(Code::Of(Encoding::SHIFT_JIS));
        assert_eq!(steps(&japanese, b"\x95\x5C\\a", false), ["表", "a"]);
        // The same bytes are three names in another one, and in UTF-8 what they are.
        assert_eq!(
            steps(&read(Code::Ibm437), b"\x95\x5C\\a", false),
            ["ò", "a"]
        );
        assert_eq!(steps(&big5, "功\\a".as_bytes(), true), ["功", "a"]);
        assert!(!big5.is_folder(&Name::new(b"\xA5\x5C", false), Kind::File));
        assert!(big5.is_folder(&Name::new(b"\xA5\x5C\x5C", false), Kind::File));
        assert!(big5.is_folder(&Name::new(b"a/", false), Kind::File));
        assert!(!big5.is_folder(&Name::new(b"a/", false), Kind::Link));
    }

    #[test]
    fn folders_are_where_the_text_has_them_in_every_encoding() {
        // Bytes as they come: any, but more of those that make a difference.
        let mut seed = 1_u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for code in Code::all(Encoding::BIG5) {
            let reading = read(code);
            for _ in 0..20_000 {
                let bytes: Vec<u8> = (0..next() % 12)
                    .map(|_| match next() % 4 {
                        0 => b'\\',
                        1 => b"/.a0"[next() as usize % 4],
                        _ => next() as u8 | 0x80,
                    })
                    .collect();
                let text = reading.text(&bytes, false);
                let name = Name::new(&bytes, false);
                let what = format!("{} {bytes:X?} {text}", code.name());
                let steps = steps(&reading, &bytes, false);
                assert_eq!(steps.len(), plainly(&text).len(), "{what}");
                // Of what means nothing there may be more or less when it is cut off.
                if !text.contains('\u{FFFD}') {
                    assert_eq!(steps, plainly(&text), "{what}");
                }
                let is_folder = text.ends_with(['/', '\\']);
                assert_eq!(reading.is_folder(&name, Kind::File), is_folder, "{what}");
                let is_odd = text.starts_with(['/', '\\']) || plainly(&text).contains(&"..".into());
                assert_eq!(reading.is_odd(&name), is_odd, "{what}");
            }
        }
    }

    #[test]
    fn what_leads_elsewhere_is_odd_and_the_rest_is_not() {
        let reading = read(Code::UTF_8);
        for odd in [
            "../../a.txt",
            "/etc/a",
            "\\a",
            "Z:\\a.txt",
            "\\\\server\\share\\a",
            "a:b",
            "a/../b",
            "a\\..",
            "..",
        ] {
            assert!(reading.is_odd(&Name::new(odd.as_bytes(), true)), "{odd}");
        }
        for plain in ["./b.txt", "CON", "a ", "a.", "", "a..b", "...", "a/.../b"] {
            assert!(
                !reading.is_odd(&Name::new(plain.as_bytes(), true)),
                "{plain}"
            );
        }
    }

    /// Of one that is not kept whole the same is said as of a short one.
    #[test]
    fn a_very_long_name_is_looked_at_whole() {
        let steps: [&[u8]; 9] = [
            b"/..",
            b"\\..",
            b"/",
            b"\\",
            b":",
            b"..",
            b"x",
            b"\xA5\x5C",
            b"\xA4\xA4",
        ];
        for first in [
            &b"x"[..],
            b"\xA4\xA4",
            b"\xA5\x5C",
            b"\x81\x30\x81\x30",
            b"\xB1",
        ] {
            // On either side of what is kept, and of its middle.
            for count in [LONG - 2, LONG + 1, LONG + LAST, 20_000, 20_001] {
                for (n, step) in steps.iter().enumerate() {
                    let other = steps[(n * 5 + count) % steps.len()];
                    let mut bytes = first.repeat(count / first.len() + 1);
                    bytes.truncate(count);
                    bytes.extend(*step);
                    let at_end = [&bytes[..], other].concat();
                    bytes.extend(other);
                    bytes.extend(first.repeat(300));
                    for bytes in [&at_end, &bytes] {
                        let name = Name::new(bytes, false);
                        let mut long = Long::default();
                        bytes.chunks(777).for_each(|piece| long.add(piece));
                        assert_eq!(long.name(false), name);
                        let whole = Name {
                            end: None,
                            bytes,
                            sure: false,
                        };
                        for code in Code::all(Encoding::BIG5) {
                            let reading = read(code);
                            let what =
                                format!("{} {first:X?} {count} {step:X?} {other:X?}", code.name());
                            assert_eq!(reading.is_odd(&name), reading.is_odd(&whole), "{what}");
                            let is_folder = |name| reading.is_folder(name, Kind::File);
                            assert_eq!(is_folder(&name), is_folder(&whole), "{what}");
                            let text = reading.text(bytes, false);
                            // Of letters of four bytes nobody knows where one begins.
                            let is_clear = first.len() < 4 && !text.contains('\u{FFFD}');
                            if let Some(end) = name.end.filter(|_| is_clear) {
                                let from = text.char_indices().nth_back(31).unwrap().0;
                                assert_eq!(reading.last(&end, false, 32), text[from..], "{what}");
                            }
                        }
                    }
                }
            }
        }
        // A colon that is the first of those that are kept of the end, and ten thousand times "中" in a folder.
        let colon = [&[b'x'; 20_000][..], b":", &[b'x'; LAST - 1]].concat();
        assert!(read(Code::Ibm437).is_odd(&Name::new(&colon, false)));
        let folder = [&b"\xA4\xA4".repeat(10_000)[..], b"\\"].concat();
        let big5 = read(Code::Of(Encoding::BIG5));
        assert!(big5.is_folder(&Name::new(&folder, false), Kind::File));
    }

    /// There is no other encoding a `\` may be in a letter of, whatever this Windows is in.
    #[test]
    fn every_encoding_with_such_letters_is_looked_at() {
        for system in [
            Encoding::BIG5,
            Encoding::WINDOWS_1252,
            Encoding::of_system(),
        ] {
            for code in Code::all(system) {
                let reading = Reading::new(system, Some(code));
                let has = reading.leads.before_slash.contains(&true);
                assert!(
                    !has || reading.way != whole::way_of(None),
                    "{}",
                    code.name()
                );
            }
        }
    }

    #[test]
    fn it_is_guessed_by_all_names_together() {
        let guessed = |names: &[&[u8]], system| {
            let mut reading = Reading::new(system, None);
            for name in names {
                reading.hear(&Name::new(name, false));
            }
            reading.guess();
            reading.code()
        };
        let big5 = Encoding::BIG5;
        assert_eq!(guessed(&["é".as_bytes(), b"a"], big5), Code::UTF_8);
        // "功能說明" and one letter that is not enough to tell.
        let some: [&[u8]; 2] = [b"\xA5\x5C\xAF\xE0\xBB\xA1\xA9\xFA.txt", b"b"];
        assert_eq!(guessed(&some, Encoding::GB18030), Code::Of(big5));
        assert_eq!(guessed(&[b"\xA4\xA4"], big5), Code::Of(big5));
        // "Übersicht, café, naïve, señor" by an old program and a newer one.
        let old: [&[u8]; 4] = [b"\x9Abersicht", b"caf\x82.txt", b"na\x8Bve", b"se\xA4or"];
        assert_eq!(guessed(&old, Encoding::WINDOWS_1252), Code::Ibm437);
        let new: [&[u8]; 4] = [b"\xDCbersicht", b"caf\xE9.txt", b"na\xEFve", b"se\xF1or"];
        let latin = Code::Of(Encoding::WINDOWS_1252);
        assert_eq!(guessed(&new, Encoding::WINDOWS_1252), latin);
        // What says so itself is not asked, and what is chosen is not guessed.
        let mut reading = Reading::new(big5, Some(Code::Ibm437));
        reading.hear(&Name::new("é".as_bytes(), true));
        assert!(!reading.is_unsure());
        reading.hear(&Name::new(b"\xA4\xA4", false));
        assert!(reading.is_unsure() && !reading.guess());
        assert_eq!(reading.code(), Code::Ibm437);
    }

    /// Twenty archives in each of the four, with two hundred letters of it in their names.
    #[test]
    fn names_in_four_languages_are_read_right() {
        let languages = [
            (
                Encoding::BIG5,
                encoding_rs::BIG5,
                "會議記錄 財務報表 專案計畫 照片備份 使用說明 年度預算 客戶名單 合約範本 旅遊行程 課程講義 \
                 產品型錄 設計圖稿 音樂收藏 考試題目 薪資明細 活動企劃 功能列表 許可申請 測試結果 家庭相簿",
            ),
            (
                Encoding::GB18030,
                encoding_rs::GB18030,
                "会议记录 财务报表 项目计划 照片备份 使用说明 年度预算 客户名单 合同模板 旅游行程 课程讲义 \
                 产品目录 设计图纸 音乐收藏 考试题目 工资明细 活动策划 功能列表 许可申请 测试结果 家庭相册",
            ),
            (
                Encoding::SHIFT_JIS,
                encoding_rs::SHIFT_JIS,
                "会議の議事録 売上レポート 新しいフォルダ 写真のバックアップ 使い方ガイド 予算表 お客様リスト \
                 契約書のひな形 旅行のしおり 授業ノート 製品カタログ 設計図 お気に入りの音楽 試験問題 給与明細 \
                 イベント企画 機能一覧 申請書 テスト結果 家族のアルバム",
            ),
            (
                Encoding::EUC_KR,
                encoding_rs::EUC_KR,
                "회의록 재무보고서 프로젝트계획 사진백업 사용설명서 연간예산 고객명단 계약서양식 여행일정 강의자료 \
                 제품목록 설계도면 음악모음 시험문제 급여명세서 행사기획 기능목록 허가신청 시험결과 가족앨범",
            ),
        ];
        let mut seed = 3_u32;
        let mut next = move || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as usize
        };
        for (is, how, words) in languages {
            let words: Vec<&str> = words.split_whitespace().collect();
            let mut right = 0;
            for _ in 0..20 {
                // Whatever this Windows is in.
                let system = [Encoding::BIG5, Encoding::GB18030, Encoding::WINDOWS_1252];
                let mut reading = Reading::new(system[next() % 3], None);
                let mut letters = 0;
                while letters < 200 {
                    let (folder, name) = (words[next() % 20], words[next() % 20]);
                    let path = format!("{folder}/{name}{}.txt", next() % 100);
                    letters += folder.chars().count() + name.chars().count();
                    reading.hear(&Name::new(&how.encode(&path).0, false));
                }
                reading.guess();
                right += usize::from(reading.code() == Code::Of(is));
            }
            assert!(right >= 19, "{}: {right}", is.name());
        }
    }

    #[test]
    fn one_can_choose_from_seven() {
        let all: Vec<_> = Code::all(Encoding::BIG5)
            .into_iter()
            .map(Code::name)
            .collect();
        let names = [
            "UTF-8",
            "Big5",
            "GB18030",
            "Shift_JIS",
            "EUC-KR",
            "Windows-1252",
            "IBM 437",
        ];
        assert_eq!(all, names);
        assert_eq!(IBM_437.chars().count(), 128);
        let text = read(Code::Ibm437)
            .text(b"\x80\x81\xA5\xE1\xB0\xDB\xFE\xFF", false)
            .into_owned();
        assert_eq!(text, "ÇüÑß░█■\u{A0}");
    }

    #[test]
    fn the_end_of_a_long_name_begins_with_a_whole_letter() {
        let utf8 = read(Code::UTF_8);
        let bytes = "中文名称.txt".as_bytes();
        let end = |bytes| End {
            bytes,
            found: Default::default(),
        };
        assert_eq!(utf8.last(&end(&bytes[1..]), true, 7), "文名称.txt");
        assert_eq!(utf8.last(&end(&bytes[1..]), true, 5), "称.txt");
        let mut none = end(b"");
        none.found.half = !0;
        assert_eq!(read(Code::Of(Encoding::BIG5)).last(&none, false, 5), "");
        let big5 = read(Code::Of(Encoding::BIG5));
        assert_eq!(big5.last(&end(b"\x5C \xA5\x5C.txt"), false, 32), " 功.txt");
    }
}
