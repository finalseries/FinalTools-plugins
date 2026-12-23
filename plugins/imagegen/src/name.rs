//! The name a picture is saved under: `{model}_{aspect}_{YYYYMMDD}_{prompt}.{ext}`.
//!
//! Ported from ima2-gen (<https://github.com/lidge-ai/ima2-gen>, commit 37592256f03469cb8ee1065ebca2764ef20a125b),
//! `lib/filename.ts`. Copyright (c) 2026 Jun. MIT licence, see `LICENSE-ima2` beside this crate's `Cargo.toml`.
//! The host numbers a name already taken, and takes fewer characters than a file system does: only letters, digits
//! and a few signs, so everything else is left out here.

const SLUG_CHARS: usize = 20;

/// The start of the prompt as a part of a file name.
fn slug(prompt: &str) -> String {
    let spaced: String = prompt
        .chars()
        .map(|c| if c.is_whitespace() { '-' } else { c })
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    let joined: Vec<&str> = spaced.split('-').filter(|part| !part.is_empty()).collect();
    let short: String = joined.join("-").chars().take(SLUG_CHARS).collect();
    match short.trim_end_matches('-') {
        "" => "untitled".into(),
        s => s.into(),
    }
}

/// `16x9` for 2048 by 1152, and for 1376 by 768, which Gemini draws for it: the shape a person knows it by, when it is
/// within a hundredth of one.
fn aspect(width: u32, height: u32) -> String {
    const KNOWN: [(u32, u32); 9] = [
        (1, 1),
        (3, 2),
        (2, 3),
        (4, 3),
        (3, 4),
        (16, 9),
        (9, 16),
        (21, 9),
        (9, 21),
    ];
    let near = |(w, h): &(u32, u32)| {
        let (a, b) = (
            f64::from(width) * f64::from(*h),
            f64::from(height) * f64::from(*w),
        );
        b > 0.0 && (a - b).abs() <= 0.01 * b
    };
    if let Some((w, h)) = KNOWN.iter().find(|k| near(k)) {
        return format!("{w}x{h}");
    }
    let (mut a, mut b) = (width, height);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let divisor = a.max(1);
    format!("{}x{}", width / divisor, height / divisor)
}

pub fn file_name(
    model: &str,
    size: Option<(u32, u32)>,
    created: Option<u64>,
    prompt: &str,
    extension: &str,
) -> String {
    let model: String = model
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
        .take(48)
        .collect();
    let mut parts = vec![if model.is_empty() || model.starts_with('.') {
        "image".into()
    } else {
        model
    }];
    parts.extend(size.map(|(w, h)| aspect(w, h)));
    parts.extend(created.map(|t| {
        let (y, m, d) = date(t);
        format!("{y:04}{m:02}{d:02}")
    }));
    parts.push(slug(prompt));
    format!("{}.{extension}", parts.join("_"))
}

/// The day of a Unix time, UTC: years counted from March, so the leap day is a year's last.
pub fn date(seconds: u64) -> (u64, u64, u64) {
    let days = seconds.min(253_402_300_799) / 86_400 + 719_468;
    let era = days / 146_097;
    let of_era = days % 146_097;
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let from_march = (5 * of_year + 2) / 153;
    let day = of_year - (153 * from_march + 2) / 5 + 1;
    let month = if from_march < 10 {
        from_march + 3
    } else {
        from_march - 9
    };
    (era * 400 + year + u64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_guest::core::protocol::is_write_name;

    #[test]
    fn a_name_says_the_model_the_shape_the_day_and_the_prompt() {
        assert_eq!(
            file_name(
                "gpt-image-2.6-flare",
                Some((2048, 1152)),
                Some(1_797_897_600),
                "a red  fox / jumping",
                "png"
            ),
            "gpt-image-2.6-flare_16x9_20261222_a-red-fox-jumping.png"
        );
        assert_eq!(
            file_name(
                "gpt-image-2.6-flare",
                None,
                None,
                "一只猫，坐在窗边",
                "webp"
            ),
            "gpt-image-2.6-flare_一只猫坐在窗边.webp"
        );
        assert_eq!(
            slug("aaaaaaaaaaaaaaaaaaa bbb"),
            "aaaaaaaaaaaaaaaaaaa",
            "no dash left at the end"
        );
    }

    #[test]
    fn a_shape_is_called_by_the_nearest_name_people_know() {
        for (size, name) in [
            ((1376, 768), "16x9"),
            ((768, 1376), "9x16"),
            ((1024, 1024), "1x1"),
            ((1536, 1024), "3x2"),
            ((1000, 500), "2x1"),
            ((0, 0), "0x0"),
        ] {
            assert_eq!(aspect(size.0, size.1), name);
        }
    }

    #[test]
    fn the_host_takes_every_name() {
        for prompt in [
            "",
            "///",
            "..",
            "con",
            "a\u{202e}gpj.exe",
            "\u{1f600}\u{1f600}",
            "x\ny\tz",
            "- -",
            &"长".repeat(500),
        ] {
            for model in ["gpt-image-2.6-flare", "", "../x", ".", &"m".repeat(300)] {
                let name = file_name(
                    model,
                    Some((1_000_003, 999_983)),
                    Some(u64::MAX),
                    prompt,
                    "png",
                );
                assert!(is_write_name(&name), "{name:?}");
            }
        }
    }

    #[test]
    fn days_are_counted_right_over_leap_years() {
        assert_eq!(date(0), (1970, 1, 1));
        assert_eq!(date(951_782_400), (2000, 2, 29));
        assert_eq!(date(951_868_800), (2000, 3, 1));
        assert_eq!(date(1_798_761_599), (2026, 12, 31));
        assert_eq!(date(1_798_761_600), (2027, 1, 1));
    }
}
