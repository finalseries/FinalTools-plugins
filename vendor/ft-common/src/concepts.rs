//! Bilingual search terms inferred from plug-in metadata.

use crate::han::simplify;

const CONCEPTS: &[(&[&str], &[&str])] = &[
    (
        &["tinyimg", "compress", "compressor", "compression", "shrink", "minify", "tinify", "压缩", "压图"],
        &["compress", "compression", "压缩", "图片压缩", "压图"],
    ),
    (&["translate", "translator", "translation", "翻译"], &["translate", "translation", "翻译"]),
    (&["convert", "converter", "unit", "currency", "换算", "转换", "单位", "汇率"], &["convert", "unit", "换算", "转换", "单位换算"]),
    (&["qrcode", "qr", "二维码"], &["qr", "qrcode", "二维码"]),
    (&["format", "formatter", "beautify", "pretty", "格式化"], &["format", "格式化"]),
    (&["encode", "decode", "base64", "编码", "解码"], &["encode", "decode", "编码", "解码"]),
    (&["timestamp", "时间戳"], &["timestamp", "时间戳"]),
    (&["color", "colour", "palette", "颜色", "色值"], &["color", "颜色"]),
    (&["password", "passwd", "密码"], &["password", "密码"]),
    (&["hash", "md5", "sha256", "哈希", "散列", "杂凑"], &["hash", "哈希", "杂凑"]),
    (&["regex", "regexp", "正则"], &["regex", "正则"]),
    (&["ocr", "文字识别", "识图"], &["ocr", "文字识别"]),
    (&["diff", "compare", "对比", "比较"], &["diff", "compare", "对比", "比较"]),
    (&["calc", "calculator", "计算器", "计算"], &["calc", "calculator", "计算"]),
    (&["image", "photo", "picture", "图片", "图像"], &["image", "图片"]),
    (&["echo", "回声"], &["echo", "回声"]),
    // Not of any that only names music: one for the volume does.
    (&["音乐播放器"], &["music", "player", "音乐", "播放器", "音乐播放器", "听歌"]),
];

pub fn plugin_synonyms(id: &str, name: &str, keywords: &[String], description: &str) -> Vec<&'static str> {
    let mut metadata = [id, name, description].into_iter().chain(keywords.iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
    metadata.make_ascii_lowercase();
    let text = simplify(&metadata);
    let words: Vec<_> = text.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    let mut result = Vec::new();
    for &(triggers, synonyms) in CONCEPTS {
        if triggers.iter().any(|&t| if t.is_ascii() { words.contains(&t) } else { text.contains(t) }) {
            for &term in synonyms {
                if !result.contains(&term) {
                    result.push(term);
                }
            }
        }
    }
    result
}

/// Compound terms consume the whole query. Keep them out of first-word
/// matching so they cannot change the input forwarded after a keyword.
pub fn plugin_phrases(terms: &[&str]) -> Vec<&'static str> {
    let of = |(term, phrase): (&str, _)| terms.contains(&term).then_some(phrase);
    [("compress", "image compress"), ("player", "music player")].into_iter().filter_map(of).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compression_in_either_language() {
        for trigger in ["tinyimg", "Compress", "压缩", "壓縮"] {
            assert_eq!(plugin_synonyms(trigger, "", &[], ""), ["compress", "compression", "压缩", "图片压缩", "压图"]);
        }
    }

    #[test]
    fn a_music_player_is_not_all_that_names_music() {
        let player = plugin_synonyms("roon", "音乐", &["音樂播放器".into()], "");
        assert!(player.contains(&"播放器") && plugin_phrases(&player) == ["music player"]);
        let both = plugin_synonyms("both", "", &["音乐播放器".into(), "压缩".into()], "");
        assert_eq!(plugin_phrases(&both), ["image compress", "music player"]);
        assert!(plugin_synonyms("volume", "音量", &[], "正在放音乐的应用和播放器").is_empty());
    }

    #[test]
    fn tokens_and_han_in_metadata() {
        assert!(plugin_synonyms("square", "precalculation", &["img".into()], "decompress").is_empty());
        assert_eq!(
            plugin_synonyms("tools-QR", "即時翻譯", &["COLOUR".into()], "文字識別 / QR"),
            ["translate", "translation", "翻译", "qr", "qrcode", "二维码", "color", "颜色", "ocr", "文字识别"]
        );
    }
}
