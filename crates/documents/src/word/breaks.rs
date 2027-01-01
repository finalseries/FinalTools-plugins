//! Line breaking of mixed Chinese and Latin text. Pure: widths come in, ranges go out.

/// A field, a picture or an equation in the text.
pub const OBJECT: char = '\u{FFFC}';

/// Characters that stand on their own in a line: a break may come on either side of them.
fn full_width(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x115F | 0x2E80..=0xA4CF | 0xA960..=0xA97F | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE10..=0xFE1F
        | 0xFE30..=0xFE6F | 0xFF01..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1FAFF | 0x20000..=0x3FFFD)
}

/// Punctuation Chinese and Latin text share. It is as wide as the text around it.
fn shared(c: char) -> bool {
    matches!(c, '“' | '”' | '‘' | '’' | '…' | '—' | '·' | '‰' | '①'..='⓿' | '■'..='◿' | '×' | '÷' | '±' | '°' | 'Ⅰ'..='ↈ')
}

/// Which characters take the East Asian font.
pub fn wide(text: &[char]) -> Vec<bool> {
    let mut out: Vec<bool> = text.iter().map(|&c| full_width(c)).collect();
    // Shared punctuation goes with the text before it or after it.
    for back in [false, true] {
        let mut near = false;
        for i in 0..text.len() {
            let i = if back { text.len() - 1 - i } else { i };
            if shared(text[i]) {
                out[i] |= near;
            } else if text[i] != ' ' {
                near = full_width(text[i]);
            }
        }
    }
    out
}

// One language: the marks that lines of text in files do not start with.
fn never_starts(c: char) -> bool {
    "，。、；：？！）】》〉」』”’…—·,.;:?!)]}%‰℃°々ー～〕｝］％．ぁぃぅぇぉっゃゅょァィゥェォッャュョ".contains(c)
}

// One language: the marks that they do not end with.
fn never_ends(c: char) -> bool {
    "（【《〈「『“‘([{〔｛［￥＄$￡".contains(c)
}

/// An ideograph or a kana: not punctuation.
pub fn ideograph(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0xAC00..=0xD7A3 | 0x20000..=0x3FFFD)
}

fn can_break(a: (char, bool), b: (char, bool)) -> bool {
    if b.0 == ' ' || b.0 == '\u{A0}' || a.0 == '\u{A0}' {
        return false;
    }
    if a.0 == ' ' || a.0 == '\t' || b.0 == '\t' {
        return true;
    }
    if never_ends(a.0) || never_starts(b.0) {
        return false;
    }
    a.1 || b.1 || a.0 == OBJECT || b.0 == OBJECT || a.0 == '-'
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineRange {
    pub start: usize,
    pub end: usize,
    /// The width without the spaces at its end.
    pub width: f32,
    /// It ends the paragraph or was ended by hand: not justified.
    pub last: bool,
}

/// Breaks `text` into lines. `first` and `rest` are where the lines start and `right` where they end; `tab` gives the
/// width of a tab at an x, which is written back into `adv`.
#[allow(clippy::too_many_arguments)]
pub fn lines(
    text: &[char],
    wide: &[bool],
    adv: &mut [f32],
    first: f32,
    rest: f32,
    right: f32,
    tab: &dyn Fn(f32, usize, &[f32]) -> f32,
) -> Vec<LineRange> {
    let mut out = Vec::new();
    let (mut start, mut i, mut x) = (0, 0, first);
    let mut chance = None;
    let ink = |start: usize, end: usize, adv: &[f32]| {
        let mut e = end;
        while e > start && matches!(text[e - 1], ' ' | '\n') {
            e -= 1;
        }
        adv[start..e].iter().sum::<f32>()
    };
    while i < text.len() {
        let c = text[i];
        if c == '\n' {
            out.push(LineRange {
                start,
                end: i + 1,
                width: ink(start, i + 1, adv),
                last: true,
            });
            (start, i, x, chance) = (i + 1, i + 1, rest, None);
            continue;
        }
        if i > start && can_break((text[i - 1], wide[i - 1]), (c, wide[i])) {
            chance = Some(i);
        }
        if c == '\t' {
            adv[i] = tab(x, i, adv);
        }
        // Spaces hang over the edge.
        if x + adv[i] > right + 0.05 && i > start && c != ' ' {
            let at = chance.unwrap_or(i);
            out.push(LineRange {
                start,
                end: at,
                width: ink(start, at, adv),
                last: false,
            });
            (start, i, x, chance) = (at, at, rest, None);
            continue;
        }
        x += adv[i];
        i += 1;
    }
    out.push(LineRange {
        start,
        end: text.len(),
        width: ink(start, text.len(), adv),
        last: true,
    });
    out
}

/// Where a justified line takes extra space: after these characters.
pub fn gaps(text: &[char], wide: &[bool], r: &LineRange) -> Vec<usize> {
    let mut e = r.end;
    while e > r.start && text[e - 1] == ' ' {
        e -= 1;
    }
    // What stands before a tab stays where the tab put it.
    let s = (r.start..e)
        .rev()
        .find(|&i| text[i] == '\t')
        .map_or(r.start, |i| i + 1);
    (s..e.saturating_sub(1))
        .filter(|&i| text[i] == ' ' || wide[i] || wide[i + 1])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &str, chars: f32) -> Vec<String> {
        let t: Vec<char> = s.chars().collect();
        let w = wide(&t);
        let mut adv: Vec<f32> = w.iter().map(|&w| if w { 1.0 } else { 0.5 }).collect();
        lines(&t, &w, &mut adv, 0., 0., chars, &|_, _, _| 1.)
            .iter()
            .map(|l| t[l.start..l.end].iter().collect())
            .collect()
    }

    #[test]
    fn chinese_breaks_anywhere_and_latin_words_stay_whole() {
        assert_eq!(run("为进一步规范文档", 3.), ["为进一", "步规范", "文档"]);
        assert_eq!(run("使用word编辑", 3.), ["使用", "word编", "辑"]);
    }

    #[test]
    fn punctuation_does_not_start_or_end_a_line() {
        assert_eq!(run("文档管理，提高", 4.), ["文档管", "理，提高"]);
        assert_eq!(
            run("并将《报告》报送", 3.),
            ["并将", "《报", "告》报", "送"]
        );
        assert_eq!(run("他说“好的”吗", 5.), ["他说“好", "的”吗"]);
    }

    #[test]
    fn a_word_longer_than_a_line_is_cut_and_spaces_hang() {
        assert_eq!(run("abcdefgh", 2.), ["abcd", "efgh"]);
        assert_eq!(run("ab cd", 1.), ["ab ", "cd"]);
        assert_eq!(run("010-12345678。", 5.), ["010-", "12345678。"]);
    }

    #[test]
    fn hard_breaks_leave_an_empty_last_line() {
        assert_eq!(run("甲\n", 5.), ["甲\n", ""]);
        assert_eq!(run("", 5.), [""]);
    }

    #[test]
    fn every_character_is_in_exactly_one_line() {
        // Any text, any width: no loop, nothing lost.
        let pool: Vec<char> = "中，“”（）ab -\t\n \u{FFFC}1.《".chars().collect();
        let mut seed = 7u64;
        for n in 0..3000 {
            let mut rnd = |m: usize| {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                (seed >> 33) as usize % m
            };
            let s: String = (0..rnd(40)).map(|_| pool[rnd(pool.len())]).collect();
            assert_eq!(run(&s, (n % 9) as f32 * 0.5).concat(), s);
        }
    }

    #[test]
    fn quotes_are_as_wide_as_their_text() {
        assert_eq!(wide(&['“', 'a', '”']), [false; 3]);
        assert_eq!(wide(&['“', '好', '”']), [true; 3]);
    }
}
