//! The same words in the other Chinese script. A library has names in the one its files or the shop had, and Roon finds only
//! what is written as it was typed, so all ways to write it are searched for.
//!
//! One language: the signs of the two scripts.

use crate::win;

/// Each is a search of its own, also at the services Roon asks.
const MOST: usize = 4;

/// Simplified characters that stand for several traditional ones, the likeliest in names of music first. Windows' own table
/// knows one for each.
const SEVERAL: [(char, &str); 38] = [
    ('发', "發髮"),
    ('后', "後后"),
    ('里', "裡裏里"),
    ('台', "台臺"),
    ('面', "面麵"),
    ('干', "乾幹干"),
    ('复', "復複"),
    ('钟', "鐘鍾"),
    ('只', "只隻"),
    ('松', "松鬆"),
    ('云', "雲云"),
    ('余', "餘余"),
    ('范', "范範"),
    ('着', "著着"),
    ('为', "為爲"),
    ('杰', "杰傑"),
    ('斗', "鬥斗"),
    ('谷', "谷穀"),
    ('丑', "醜丑"),
    ('几', "幾几"),
    ('冲', "衝沖"),
    ('卷', "卷捲"),
    ('征', "征徵"),
    ('志', "志誌"),
    ('注', "注註"),
    ('游', "遊游"),
    ('系', "系係繫"),
    ('制', "制製"),
    ('周', "周週"),
    ('尽', "盡儘"),
    ('历', "歷曆"),
    ('当', "當噹"),
    ('弦', "弦絃"),
    ('群', "群羣"),
    ('线', "線綫"),
    ('峰', "峰峯"),
    ('吃', "吃喫"),
    ('岩', "岩巖"),
];
/// Words in which it is not the likeliest one.
const WORDS: [(&str, &str); 14] = [
    ("皇后", "皇后"),
    ("王后", "王后"),
    ("天后", "天后"),
    ("太后", "太后"),
    ("头发", "頭髮"),
    ("长发", "長髮"),
    ("短发", "短髮"),
    ("白发", "白髮"),
    ("秀发", "秀髮"),
    ("理发", "理髮"),
    ("方便面", "方便麵"),
    ("日历", "日曆"),
    ("一只", "一隻"),
    ("两只", "兩隻"),
];

/// Every way to write `text` that is to be searched for, itself first. Only that when it is the same in both scripts.
pub fn ways(text: &str) -> Vec<String> {
    let simplified = simplified(text);
    let mut ways = vec![text.to_string()];
    // Who typed the traditional ones knows which was meant.
    let few = if simplified == text { MOST } else { 1 };
    let traditional = traditional(&simplified).take(few);
    for way in std::iter::once(simplified).chain(traditional) {
        if !ways.contains(&way) {
            ways.push(way);
        }
        if ways.len() == MOST {
            break;
        }
    }
    ways
}

/// The text in one of the two scripts, whichever it is in.
pub fn in_script(text: &str, is_traditional: bool) -> String {
    let own = simplified(text);
    match is_traditional {
        true => traditional(&own).next().unwrap_or(own),
        false => own,
    }
}

pub fn simplified(text: &str) -> String {
    let one = |c: char| {
        // Also for the ones Windows leaves as they are.
        let known = SEVERAL.iter().find(|s| s.1.contains(c));
        known.map_or(c, |s| s.0)
    };
    win::in_script(text, true).chars().map(one).collect()
}

/// The likeliest first, and then those that are another in one character. Each is made when it is asked for: a long text may
/// have thousands.
fn traditional(text: &str) -> impl Iterator<Item = String> {
    let chars: Vec<char> = text.chars().collect();
    let mut first: Vec<char> = Vec::with_capacity(chars.len());
    let mut others: Vec<(usize, char)> = Vec::new();
    while first.len() < chars.len() {
        let (at, rest) = (first.len(), &chars[first.len()..]);
        let begins = |word: &&(&str, &str)| {
            let word = word.0.chars();
            word.clone().count() <= rest.len() && word.zip(rest).all(|(a, b)| a == *b)
        };
        if let Some((_, word)) = WORDS.iter().find(begins) {
            first.extend(word.chars());
        } else if let Some((_, many)) = SEVERAL.iter().find(|s| s.0 == rest[0]) {
            let mut many = many.chars();
            first.extend(many.next());
            others.extend(many.map(|c| (at, c)));
        } else {
            let one = win::in_script(&rest[0].to_string(), false);
            first.push(one.chars().next().unwrap_or(rest[0]));
        }
    }
    let likeliest = std::iter::once(first.iter().collect());
    likeliest.chain(others.into_iter().map(move |(at, other)| {
        let mut way = first.clone();
        way[at] = other;
        way.into_iter().collect()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_scripts_are_searched_whichever_was_typed() {
        for (typed, wanted) in [
            ("周杰伦", "周杰倫"),
            ("周杰倫", "周杰伦"),
            ("林俊杰", "林俊傑"),
            ("林俊傑", "林俊杰"),
            ("陈奕迅", "陳奕迅"),
            ("孙燕姿", "孫燕姿"),
            ("后来", "後來"),
            ("後來", "后来"),
            ("你的背包 头发乱了", "你的背包 頭髮亂了"),
            ("發如雪", "发如雪"),
            ("发如雪", "髮如雪"),
            ("这里", "這裡"),
            ("这里", "這裏"),
            ("這裏", "这里"),
            ("舞台", "舞臺"),
            ("Beyond 海阔天空", "Beyond 海闊天空"),
        ] {
            let ways = ways(typed);
            assert_eq!(ways[0], typed);
            assert!(ways[1..].contains(&wanted.to_string()), "{typed}: {ways:?}");
            assert!(ways.len() <= MOST);
        }
    }

    #[test]
    fn what_is_the_same_in_both_is_one_search() {
        for same in ["", "月光", "Miles Davis", "夜曲", "안녕 🎵", "あいみょん"] {
            assert_eq!(ways(same), [same]);
        }
        // A word that says which of the two it is.
        assert_eq!(traditional("皇后大道东").next().unwrap(), "皇后大道東");
        assert!(!ways("皇后").iter().any(|w| w.contains('後')));
    }

    #[test]
    fn a_long_text_is_not_written_in_all_its_ways() {
        // All of them would be some 20 GB.
        assert_eq!(ways(&"里".repeat(60_000)).len(), MOST);
    }
}
