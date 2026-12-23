//! What the person types after the keyword: the limits of this one task, as numbers with their unit. `200k` is the most a
//! picture may weigh, `1920px` its longer side, a bare number up to 100 the JPEG quality; in any order, with spaces
//! between.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    pub quality: Option<u8>,
    pub max_bytes: Option<u64>,
    pub max_side: Option<u32>,
    /// The first word that is none of these.
    pub unknown: Option<String>,
}

/// Nothing useful is smaller; also what a limit is on its way to while it is typed.
const LEAST_BYTES: u64 = 1_000;
const LEAST_SIDE: u32 = 16;

pub fn parse(text: &str) -> Typed {
    let mut typed = Typed::default();
    for word in text.split_whitespace() {
        if !take(&mut typed, &word.to_lowercase()) && typed.unknown.is_none() {
            typed.unknown = Some(word.chars().take(20).collect());
        }
    }
    typed
}

fn take(typed: &mut Typed, word: &str) -> bool {
    let at = word
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(word.len());
    let (number, unit) = word.split_at(at);
    let Ok(value) = number.parse::<f64>() else {
        return false;
    };
    // A thousand and not 1,024: a form that takes 200 KB may count either way, and this fits both.
    let bytes = |unit: f64| {
        let bytes = (value * unit) as u64;
        (bytes >= LEAST_BYTES).then_some(bytes)
    };
    // What is no limit leaves the one typed before it as it is.
    match unit {
        "" => {
            let quality = number.parse().ok().filter(|q| (1..=100).contains(q));
            typed.quality = quality.or(typed.quality);
            quality.is_some()
        }
        "k" | "kb" | "m" | "mb" => {
            let most = bytes(if unit.starts_with('k') { 1e3 } else { 1e6 });
            typed.max_bytes = most.or(typed.max_bytes);
            most.is_some()
        }
        "px" | "像素" => {
            let side = number.parse().ok().filter(|s| *s >= LEAST_SIDE);
            typed.max_side = side.or(typed.max_side);
            side.is_some()
        }
        _ => false,
    }
}

impl Typed {
    /// Something is asked for that only this computer's own compression does.
    pub fn limits(&self) -> bool {
        self.quality.is_some() || self.max_bytes.is_some() || self.max_side.is_some()
    }
}

/// A limit as it was typed.
pub fn bytes_text(bytes: u64) -> String {
    let (value, unit) = if bytes >= 1_000_000 {
        (bytes as f64 / 1e6, "MB")
    } else {
        (bytes as f64 / 1e3, "KB")
    };
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} {unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_mean_what_their_unit_says() {
        let all = parse(" 1920px  200k 70 ");
        let expected = Typed {
            quality: Some(70),
            max_bytes: Some(200_000),
            max_side: Some(1920),
            unknown: None,
        };
        assert_eq!(all, expected);
        assert_eq!(parse("1.5MB").max_bytes, Some(1_500_000));
        assert_eq!(parse("1080像素").max_side, Some(1080));
        assert_eq!(parse(""), Typed::default());
    }

    #[test]
    fn a_word_that_is_no_limit_takes_none_away() {
        let typed = parse("200k 0k 1920px 3px 70 700");
        assert_eq!(typed.max_bytes, Some(200_000));
        assert_eq!((typed.max_side, typed.quality), (Some(1920), Some(70)));
        assert_eq!(typed.unknown.as_deref(), Some("0k"));
    }

    #[test]
    fn what_is_no_limit_is_named() {
        for text in [
            "200", "0", "0k", "5px", "abc", "1.2.3k", "-5", "70%", "1e3", "70.5",
        ] {
            let typed = parse(text);
            assert_eq!(typed.unknown.as_deref(), Some(text));
            let nothing = Typed {
                unknown: typed.unknown.clone(),
                ..Typed::default()
            };
            assert_eq!(typed, nothing);
        }
        let typed = parse("hello 200k");
        assert_eq!(
            (typed.max_bytes, typed.unknown.as_deref()),
            (Some(200_000), Some("hello"))
        );
    }

    #[test]
    fn a_limit_is_said_as_it_was_typed() {
        for (typed, said) in [
            ("200k", "200 KB"),
            ("1.5m", "1.5 MB"),
            ("2mb", "2 MB"),
            ("1500k", "1.5 MB"),
        ] {
            assert_eq!(bytes_text(parse(typed).max_bytes.unwrap()), said);
        }
    }
}
