//! Which of the encodings that say nothing of themselves a text is in. Most bytes mean something in several of them, so each
//! is asked how much what it makes of them is like what people write.

use encoding_rs as rs;

use crate::encoding::Encoding;

/// So much is looked at, of the lines that are not all ASCII.
const ENOUGH: usize = 64 << 10;
/// By more than this another encoding has to be better than that of the system. It is the most that one character can be: 3
/// in one encoding, and two that hardly anybody writes in the other. One is no evidence.
const CLEARLY: i32 = 5;
/// What means nothing.
const BROKEN: i32 = -8;

/// The characters written most, by which a language is known. Other bytes read as these only by chance.
// One language: what an encoding is told by.
const CHINESE: &str = "的一是不了在人有我他中大上到子和你地出道也得就那要下以生自去之家可她小心多天而能好都然日起成事只作想看文手十用主行方又如前所本面公同三已老知民分外但身些高意把法此回二理美月明其全工己者向情部正名定女力等很最新什打便位因重被走四第相次政海口使教西再平真世信北少加化由却代入先山五太水市眼才比住九笑性通目立命活神件安表原白路期叫死常提感金何更反合放做系或司利受光王果及今京制解各任至清物台象共接它特望直服毛林建南度色字交百吃科怎元社六功指思非流每青管夫跟花快院言往展近留治周保武半候七必城父步完革深即求品士量空甚技程告江英基派式李息呢令德收倒未持取始版越史商千片容研像找友孩站改形委早房音火首影失拿香似斯石若兵弟校志究包造落喜\
    这来个国说们为时会着过学对里后么没于还发当开无经头见动两长样现将与进实点种声话儿问机给几业间电门东气关并内军产万体别处总场师书员报马张难数车应计务边风战干觉题统请爱让认论义术结连远资队带条变联权该领传红决达办运强区转众轻语满写识极黄脸钱党设双历单据导网专谁读飞观争组视济离虽\
    這來個國說們為時會著過學對裡後麼沒於還發當開無經頭見動兩長樣現將與進實點種聲話兒問機給幾業間電門東氣關並內軍產萬體別處總場師書員報馬張難數車應計務邊風戰幹覺題統請愛讓認論義術結連遠資隊帶條變聯權該領傳紅決達辦運強區轉眾輕語滿寫識極黃臉錢黨設雙歷單據導網專誰讀飛觀爭組視濟離雖";
const KOREAN: &str = "이다는을의에가고하지로어은기사리그나도시한자아대서인있를해수여정게일라과들만보부것오내전스장상동었면으원생마주구우비연세적문화모안바했학관신성공국제방중소경선계개때없";

const DOUBLE: [Encoding; 4] = [
    Encoding::BIG5,
    Encoding::GB18030,
    Encoding::SHIFT_JIS,
    Encoding::EUC_KR,
];

pub(crate) fn candidates(system: Encoding) -> impl Iterator<Item = Encoding> {
    let extra = !DOUBLE.contains(&system) && system != Encoding::WINDOWS_1252;
    extra
        .then_some(system)
        .into_iter()
        .chain(DOUBLE)
        .chain([Encoding::WINDOWS_1252])
}

/// Of bytes that are no UTF-8, and whose last character may be cut off if they are `is_cut`. When none is clearly more
/// likely, it is that of the `system`.
pub(crate) fn guess(bytes: &[u8], is_cut: bool, system: Encoding) -> Encoding {
    let sample = sample(bytes, is_cut);
    let of_system = score(&sample, system);
    let others = candidates(system).filter(|e| *e != system);
    let best = others
        .map(|e| (score(&sample, e), e))
        .max_by_key(|(score, _)| *score);
    best.filter(|(score, _)| *score > of_system + CLEARLY)
        .map_or(system, |(_, encoding)| encoding)
}

/// Of each line that is not all ASCII what there is from the byte before the first other one on. No encoding here has an end
/// of a line within a character, nor a character that begins with ASCII. Each has its end but one that is cut off.
fn sample(bytes: &[u8], is_cut: bool) -> Vec<u8> {
    let mut sample = Vec::new();
    let mut lines = bytes.split(|b| matches!(b, b'\n' | b'\r')).peekable();
    while let Some(line) = lines.next() {
        let Some(first) = line.iter().position(|b| !b.is_ascii()) else {
            continue;
        };
        let line = &line[first.saturating_sub(1)..];
        let room = ENOUGH - sample.len();
        sample.extend(&line[..line.len().min(room)]);
        if line.len() >= room || (is_cut && lines.peek().is_none()) {
            break;
        }
        sample.push(b'\n');
        if sample.len() >= ENOUGH {
            break;
        }
    }
    sample
}

fn score(sample: &[u8], encoding: Encoding) -> i32 {
    if DOUBLE.contains(&encoding) {
        double(sample, encoding)
    } else {
        single(sample, encoding)
    }
}

/// The one character these bytes are.
fn character(bytes: &[u8], encoding: &'static rs::Encoding) -> Option<char> {
    let text = encoding.decode_without_bom_handling_and_without_replacement(bytes)?;
    text.chars().next()
}

#[derive(Clone, Copy)]
enum Rating {
    Unseen,
    Invalid,
    Points(i8),
}

fn rating(bytes: &[u8], encoding: Encoding) -> Rating {
    let Some(c) = character(bytes, encoding.0) else {
        return Rating::Invalid;
    };
    let bonus = match c {
        // The syllables of Japanese are among the characters of the others, where nobody writes them.
        'ぁ'..='ん' if encoding == Encoding::SHIFT_JIS => 2,
        '가'..='힣' if KOREAN.contains(c) => 2,
        // One language: a range of characters.
        '一'..='鿿' if CHINESE.contains(c) => 2,
        _ => 0,
    };
    Rating::Points(usual(bytes, encoding) + bonus)
}

/// Of an encoding with characters of more than one byte.
fn double(sample: &[u8], encoding: Encoding) -> i32 {
    let mut ratings = None;
    let mut seen = 0;
    let is_japanese = encoding == Encoding::SHIFT_JIS;
    let (mut score, mut at) = (0, 0);
    while let Some(&first) = sample.get(at) {
        if first.is_ascii() {
            at += 1;
            continue;
        }
        let second = sample.get(at + 1).copied();
        let long = match second {
            _ if is_japanese && matches!(first, 0x80 | 0xA0..=0xDF | 0xFD..) => 1,
            // The euro sign.
            _ if encoding == Encoding::GB18030 && first == 0x80 => 1,
            Some(b'0'..=b'9') if encoding == Encoding::GB18030 => 4,
            _ => 2,
        };
        let rest = &sample[at..];
        let bytes = &rest[..rest.len().min(long)];
        // Cut off by the end, unless nothing that follows could make it a character.
        if bytes.len() < long && !encoding.decode(bytes, true).broken {
            break;
        }
        // Wait for enough non-ASCII characters to justify a table, even on a long line.
        seen += 1;
        if seen == 64 && sample.len() >= 512 {
            ratings = Some(vec![Rating::Unseen; 128 * 256]);
        }
        // A single byte is determined by its lead alone. Four-byte GB18030 and incomplete
        // characters cannot be identified by a pair, so always decode those in full.
        let value = match &mut ratings {
            Some(table) if long <= 2 && bytes.len() == long => {
                let pair = [first - 128, bytes.get(1).copied().unwrap_or(0)];
                let entry = &mut table[usize::from(u16::from_be_bytes(pair))];
                if matches!(entry, Rating::Unseen) {
                    *entry = rating(bytes, encoding);
                }
                *entry
            }
            _ => rating(bytes, encoding),
        };
        let Rating::Points(points) = value else {
            score += BROKEN;
            // ASCII is there still.
            let is_ascii = second.is_some_and(|b| b.is_ascii());
            at += if long == 1 || is_ascii { 1 } else { 2 };
            continue;
        };
        score += i32::from(points);
        // An accent in the middle of a word is more like it.
        let before = at.checked_sub(1).map(|n| sample[n]);
        let in_word = |b: Option<u8>| b.is_some_and(|b| b.is_ascii_alphabetic());
        if in_word(before) && in_word(second) {
            score -= 2;
        }
        at += long;
    }
    score
}

/// 1 for a character that is written often, 0 for one that is not, less for one that hardly anybody writes: by the part of
/// the encoding it is in, as each has its usual ones together.
fn usual(bytes: &[u8], encoding: Encoding) -> i8 {
    let (first, second) = (bytes[0], bytes.get(1).copied().unwrap_or(0));
    let late = second >= 0xA1;
    match encoding.0.name() {
        "Big5" => match first {
            0xA1..=0xC6 => 1,
            0xC9..=0xF9 => 0,
            _ => -1,
        },
        "gb18030" => match first {
            0xA1..=0xA3 | 0xB0..=0xD7 if late => 1,
            0xD8..=0xF7 if late => 0,
            _ => -1,
        },
        "Shift_JIS" => match first {
            _ if bytes.len() == 1 => -1,
            0x81..=0x83 | 0x88..=0x97 => 1,
            0x98..=0xEA => 0,
            _ => -1,
        },
        _ => match first {
            0xA1..=0xA3 | 0xB0..=0xC8 if late => 1,
            0xCA..=0xFD if late => 0,
            _ => -1,
        },
    }
}

/// Of an encoding with one byte for each character.
fn single(sample: &[u8], encoding: Encoding) -> i32 {
    // A letter's contribution depends on the length of its run and its ASCII neighbours.
    let mut ratings = [[[None; 128]; 2]; 2];
    let mut score = 0;
    let mut start = 0;
    while let Some(byte) = sample.get(start) {
        if byte.is_ascii() {
            start += 1;
            continue;
        }
        let rest = &sample[start..];
        let len = rest.iter().position(u8::is_ascii).unwrap_or(rest.len());
        let run = &rest[..len];
        let end = start + len;
        let beside = (start > 0 && sample[start - 1].is_ascii_alphabetic())
            || sample.get(end).is_some_and(u8::is_ascii_alphabetic);
        let long = run.len() > 2;
        let letters = &mut ratings[usize::from(long)][usize::from(beside)];
        let mut lower = false;
        for &byte in run {
            let letter = letters[usize::from(byte - 128)].get_or_insert_with(|| {
                let c = character(&[byte], encoding.0).unwrap_or('\0');
                Letter {
                    points: points(c, long, beside),
                    upper: c.is_uppercase(),
                    lower: c.is_lowercase(),
                }
            });
            score += letter.points;
            if lower && letter.upper {
                score -= 3;
            }
            lower = letter.lower;
        }
        start = end + 1;
    }
    score
}

#[derive(Clone, Copy)]
struct Letter {
    points: i32,
    upper: bool,
    lower: bool,
}

fn points(c: char, long: bool, beside: bool) -> i32 {
    let is_latin = |c: char| c.is_alphabetic() && c < '\u{250}';
    match c {
        c if c.is_control() => BROKEN,
        // Accents stand alone, or two of them.
        c if is_latin(c) => [2, -1][usize::from(long)],
        // Another script has words of its own.
        c if c.is_alphabetic() => [1, -1][usize::from(beside)],
        '\u{A0}' | '«' | '»' | '·' | '°' | '§' | '©' | '®' | '£' | '€' | '–'..='•' | '…' => {
            1
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written for this, in whole sentences: a line is an article.
    fn articles(all: &'static str) -> Vec<&'static str> {
        let all: Vec<_> = all.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(all.len(), 20);
        all
    }

    fn encoded(text: &str, encoding: Encoding) -> Vec<u8> {
        let (bytes, _, missing) = encoding.0.encode(text);
        assert!(!missing, "{} has not all of {text}", encoding.name());
        bytes.into_owned()
    }

    #[test]
    fn articles_are_read_in_the_encoding_they_were_written_in() {
        fn is_han(c: char) -> bool {
            matches!(c, '一'..='鿿')
        }
        type Own = fn(char) -> bool;
        let sets = [
            (
                Encoding::BIG5,
                include_str!("../testdata/traditional.txt"),
                is_han as Own,
            ),
            (
                Encoding::GB18030,
                include_str!("../testdata/simplified.txt"),
                is_han,
            ),
            (
                Encoding::SHIFT_JIS,
                include_str!("../testdata/japanese.txt"),
                |c| is_han(c) || matches!(c, 'ぁ'..='ヶ'),
            ),
            (
                Encoding::EUC_KR,
                include_str!("../testdata/korean.txt"),
                |c| matches!(c, '가'..='힣'),
            ),
        ];
        let mut all = Vec::new();
        for (encoding, text, is_own) in sets {
            for article in articles(text) {
                let own = article.chars().filter(|c| is_own(*c)).count();
                assert!(own >= 200, "{own}: {article}");
                all.push((encoding, article));
            }
        }
        for article in articles(include_str!("../testdata/western.txt")) {
            let words: Vec<_> = article.split_whitespace().collect();
            let accented = words
                .iter()
                .filter(|w| w.contains(|c: char| c.is_alphabetic() && !c.is_ascii()));
            let accented = accented.count();
            assert!(
                words.len() >= 200 && accented >= 20,
                "{} {accented}: {article}",
                words.len()
            );
            all.push((Encoding::WINDOWS_1252, article));
        }
        for system in [
            Encoding::BIG5,
            Encoding::GB18030,
            Encoding::SHIFT_JIS,
            Encoding::EUC_KR,
            Encoding::WINDOWS_1252,
            Encoding(rs::WINDOWS_1250),
            Encoding(rs::WINDOWS_1251),
        ] {
            let mut wrong = std::collections::BTreeMap::<_, Vec<_>>::new();
            for (encoding, article) in &all {
                let is = guess(&encoded(article, *encoding), false, system);
                // Both have the same letters for the languages of the articles, or nearly.
                let is_same = *encoding == Encoding::WINDOWS_1252 && is.0 == rs::WINDOWS_1250;
                if is != *encoding && !is_same {
                    let start: String = article.chars().take(12).collect();
                    wrong
                        .entry(encoding.name())
                        .or_default()
                        .push((is.name(), start));
                }
            }
            assert!(
                wrong.values().all(|w| w.len() <= 1),
                "{}: {wrong:?}",
                system.name()
            );
        }
    }

    #[test]
    fn the_language_of_the_system_is_known_too() {
        let system = Encoding(rs::WINDOWS_1251);
        let russian = "Съешь ещё этих мягких французских булок, да выпей чаю. В чащах юга жил бы цитрус? Да, но фальшивый экземпляр!";
        assert_eq!(guess(&encoded(russian, system), false, system), system);
        let system = Encoding(rs::WINDOWS_1250);
        let czech = "Příliš žluťoučký kůň úpěl ďábelské ódy. Vypětá dcéra grófa Maxwella s IQ nižším ako kôň núti čeľaď hrýzť hŕbu jabĺk.";
        assert_eq!(guess(&encoded(czech, system), false, system), system);
    }

    #[test]
    fn a_word_or_two_go_by_the_system() {
        for system in candidates(Encoding::BIG5) {
            for bytes in [&b"a \xA1\xB1"[..], b"\xB0\xA1\n", b"25\xB0C"] {
                assert_eq!(
                    guess(bytes, false, system),
                    system,
                    "{bytes:?} {}",
                    system.name()
                );
            }
        }
        // "€中"
        let euro = guess(b"\x80\xD6\xD0", false, Encoding::GB18030);
        assert_eq!(euro, Encoding::GB18030);
        // What is cut off at the end is only nothing against an encoding that has characters that begin so.
        let of_cut = |bytes: &[u8], system| guess(bytes, true, system).name();
        assert_eq!(of_cut(b"costs 5 \x80", Encoding::BIG5), "Windows-1252");
        assert_eq!(of_cut(b"costs 5 \x80", Encoding::EUC_KR), "Windows-1252");
        assert_eq!(of_cut(b"\xB0", Encoding::BIG5), "Big5");
        assert_eq!(of_cut(b"\x81\x30\x81", Encoding::GB18030), "GB18030");
        for (system, end) in [
            (Encoding::BIG5, &b"\x80"[..]),
            (Encoding::EUC_KR, b"\xFF"),
            (Encoding::SHIFT_JIS, b"\xFD"),
            (Encoding::GB18030, b"\xFF"),
            (Encoding::GB18030, b"\x81\x30\n"),
        ] {
            assert!(double(end, system) <= BROKEN, "{end:X?} {}", system.name());
        }
        // Unless they mean nothing there.
        let degrees = guess(b"25 \xB0\n", false, Encoding::BIG5);
        assert_eq!(degrees, Encoding::WINDOWS_1252);
        let accent = encoded("cafétéria", Encoding::WINDOWS_1252);
        assert_eq!(
            guess(&accent, false, Encoding::BIG5),
            Encoding::WINDOWS_1252
        );
        // Of anything there comes something.
        for seed in 0..2_000_u32 {
            let byte =
                |n: u32| (seed.wrapping_mul(2_654_435_761).wrapping_add(n * 40_503) >> 13) as u8;
            let bytes: Vec<u8> = (0..seed % 40).map(byte).collect();
            guess(&bytes, seed % 2 == 0, Encoding::BIG5);
        }
    }

    #[test]
    fn repeated_bytes_keep_their_context_and_error_boundaries() {
        // The same pair inside and outside a word, single-byte kana and euro,
        // and four-byte sequences with a common prefix but different validity.
        let bytes =
            b" \xa4A a\xa4A \x80 a\x80A \x81\x30\x81\x30 \x81\x30\xff\xff \xfe\xfe \x81\x30\x81\n";
        for encoding in DOUBLE {
            for end in 1..=bytes.len() {
                let mut sample = bytes.repeat(32);
                sample.extend_from_slice(&bytes[..end]);
                assert_eq!(
                    double(&sample, encoding),
                    32 * double(bytes, encoding) + double(&bytes[..end], encoding),
                    "{encoding:?} at {end}"
                );
            }
        }
        // éÉ, É, ééé. Only the first uppercase letter follows a lowercase one.
        assert_eq!(
            single(b"\xe9\xc9 \xc9 \xe9\xe9\xe9", Encoding::WINDOWS_1252),
            0
        );
        // Cyrillic а alone and next to an ASCII letter on either side.
        assert_eq!(single(b"\xe0 a\xe0 \xe0a", Encoding(rs::WINDOWS_1251)), -1);
    }

    #[test]
    fn little_that_is_not_ascii_is_found_in_much_that_is() {
        let mut bytes = b"2026-12-26 INFO nothing to see here\r\n".repeat(200_000);
        bytes.extend(encoded(
            "错误：无法打开文件，请检查路径是否正确，然后再试一次。",
            Encoding::GB18030,
        ));
        assert_eq!(guess(&bytes, false, Encoding::BIG5), Encoding::GB18030);
        // All in one line, and with more than is looked at.
        let mut line = vec![b'a'; 1 << 20];
        line.extend(encoded(
            &"設定檔案的內容已經更新，".repeat(20_000),
            Encoding::BIG5,
        ));
        assert_eq!(sample(&line, false).len(), ENOUGH);
        assert_eq!(guess(&line, false, Encoding::GB18030), Encoding::BIG5);
    }
}
