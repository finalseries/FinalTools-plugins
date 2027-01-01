//! What is typed after the keyword: `30` is a brightness, `-10` and `+10` are a change of it, `144hz` is a refresh rate,
//! `hdr` turns HDR on or off, and `off` the screens.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Nothing,
    /// From 0 to 100.
    To(i32),
    /// From -100 to 100, not 0.
    By(i32),
    /// In hertz.
    Rate(u32),
    /// On or off, or the other of the two.
    Hdr(Option<bool>),
    Off,
    Unclear,
}

pub fn read(text: &str) -> Typed {
    let text: String = text.trim().chars().map(narrow).collect();
    let text = text.to_ascii_lowercase();
    // One language: what may be typed is the same in both.
    match text.as_str() {
        "off" | "turn off" | "screen off" | "关屏" | "关闭屏幕" => return Typed::Off,
        "hdr" => return Typed::Hdr(None),
        _ => {}
    }
    if let Some(way) = text.strip_prefix("hdr") {
        // One language: as above.
        return match way.trim_start() {
            "on" | "开" | "开启" => Typed::Hdr(Some(true)),
            "off" | "关" | "关闭" => Typed::Hdr(Some(false)),
            _ => Typed::Unclear,
        };
    }
    if let Some(rate) = text.strip_suffix("hz").map(str::trim_end) {
        let plain = rate.len() <= 3 && rate.bytes().all(|b| b.is_ascii_digit());
        let rate = rate.parse().ok().filter(|r| plain && *r > 0);
        return rate.map_or(Typed::Unclear, Typed::Rate);
    }
    let text = text.strip_suffix('%').unwrap_or(&text).trim_end();
    if text.is_empty() {
        return Typed::Nothing;
    }
    let (sign, digits) = match text.split_at_checked(1) {
        Some(("+", rest)) => (Some(1), rest.trim_start()),
        Some(("-", rest)) => (Some(-1), rest.trim_start()),
        _ => (None, text),
    };
    if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Typed::Unclear;
    }
    match (sign, digits.parse()) {
        (None, Ok(to @ 0..=100)) => Typed::To(to),
        (Some(sign), Ok(by @ 1..=100)) => Typed::By(sign * by),
        _ => Typed::Unclear,
    }
}

/// The plain form of what an input method writes wide, and of the other minus signs.
fn narrow(c: char) -> char {
    // One language: the letters of an input method.
    match c {
        '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '−' | '–' | '—' => '-',
        '\u{3000}' => ' ',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_a_brightness_and_a_signed_one_a_change() {
        let cases = [
            ("", Typed::Nothing),
            ("  ", Typed::Nothing),
            ("%", Typed::Nothing),
            ("30", Typed::To(30)),
            (" 30 % ", Typed::To(30)),
            ("0", Typed::To(0)),
            ("100", Typed::To(100)),
            ("-10", Typed::By(-10)),
            ("+ 5", Typed::By(5)),
            ("－１０％", Typed::By(-10)),
            ("−10", Typed::By(-10)),
            ("３０", Typed::To(30)),
            ("144hz", Typed::Rate(144)),
            ("60 Hz", Typed::Rate(60)),
            ("ｈｄｒ", Typed::Hdr(None)),
            ("HDR on", Typed::Hdr(Some(true))),
            ("hdr关", Typed::Hdr(Some(false))),
            ("off", Typed::Off),
            ("Turn off", Typed::Off),
            ("关屏", Typed::Off),
        ];
        for (text, to) in cases {
            assert_eq!(read(text), to, "{text:?}");
        }
        let unclear = [
            "101", "-101", "-0", "+", "1000", "3a", "--5", "3 0", "1.5", "三十", "٣", "hz", "0hz",
            "-60hz", "1000hz", "hdr2", "h",
        ];
        for text in unclear {
            assert_eq!(read(text), Typed::Unclear, "{text:?}");
        }
    }
}
