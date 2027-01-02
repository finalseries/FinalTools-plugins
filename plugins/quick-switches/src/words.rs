//! Lengths and times of the day as they are written in the language of the interface.

use lang::{tr, trf, Lang, Text};

/// A time of the day here, and whether Windows is set to write it with AM and PM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub hour: u32,
    pub minute: u32,
    /// How many days after today that is. A day of 23 hours may lie between, so a day from now is not always tomorrow.
    pub days: u32,
    pub twelve: bool,
}

const MINUTE: (Text, Text) = (Text::new("分钟", "minute"), Text::new("分钟", "minutes"));
const HOUR: (Text, Text) = (Text::new("小时", "hour"), Text::new("小时", "hours"));

/// A length as a number and its unit.
pub fn length(minutes: u32) -> (String, &'static str) {
    let unit = |(one, many): (Text, Text), is_one| if is_one { one.s() } else { many.s() };
    match (minutes / 60, minutes % 60) {
        (0, m) => (m.to_string(), unit(MINUTE, m == 1)),
        (h, 0) => (h.to_string(), unit(HOUR, h == 1)),
        (h, m) => (format!("{h}:{m:02}"), unit(HOUR, false)),
    }
}

/// The same in one piece: `45 分钟`, `1.5 小时` as `1:30 小时`.
pub fn long(minutes: u32) -> String {
    let (number, unit) = length(minutes);
    format!("{number} {unit}")
}

pub fn time(at: Clock) -> String {
    let Clock {
        hour,
        minute,
        days,
        twelve,
    } = at;
    let of = match hour % 12 {
        0 => 12,
        h => h,
    };
    let time = match (twelve, lang::current()) {
        (false, _) => format!("{hour}:{minute:02}"),
        (true, Lang::En) => format!("{of}:{minute:02} {}", if hour < 12 { "AM" } else { "PM" }),
        (true, Lang::Zh) => format!(
            "{} {of}:{minute:02}",
            if hour < 12 {
                tr!("上午", "AM")
            } else {
                tr!("下午", "PM")
            }
        ),
    };
    match days {
        0 => time,
        1 => trf!(zh: ("明天{}", apart(&time)), en: ("{time} tomorrow")),
        _ => trf!(zh: ("后天{}", apart(&time)), en: ("{time} the day after tomorrow")),
    }
}

/// `text` after Chinese words: a number stands a space off from them.
fn apart(text: &str) -> String {
    let space = if text.starts_with(|c: char| c.is_ascii_digit()) {
        " "
    } else {
        ""
    };
    format!("{space}{text}")
}

/// How long something goes on that would begin now.
pub fn until(at: Clock) -> String {
    let time = time(at);
    trf!(zh: ("到{} 为止", apart(&time)), en: ("Until {time}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_and_times_are_written_as_people_do() {
        let at = |hour, minute, days, twelve| {
            time(Clock {
                hour,
                minute,
                days,
                twelve,
            })
        };
        assert_eq!(
            [1, 42, 60, 72, 120, 1440].map(long),
            [
                "1 分钟",
                "42 分钟",
                "1 小时",
                "1:12 小时",
                "2 小时",
                "24 小时"
            ]
        );
        assert_eq!(
            [
                at(21, 5, 0, false),
                at(0, 5, 1, false),
                at(0, 30, 2, false),
                at(0, 5, 0, true),
                at(21, 28, 1, true)
            ],
            [
                "21:05",
                "明天 0:05",
                "后天 0:30",
                "上午 12:05",
                "明天下午 9:28"
            ]
        );
        let to = |hour, days, twelve| {
            until(Clock {
                hour,
                minute: 5,
                days,
                twelve,
            })
        };
        assert_eq!(
            [to(21, 0, false), to(0, 1, false), to(21, 0, true)],
            ["到 21:05 为止", "到明天 0:05 为止", "到下午 9:05 为止"]
        );
        lang::with(Lang::En, || {
            assert_eq!(to(9, 0, true), "Until 9:05 AM");
            assert_eq!(
                [1, 42, 60, 72].map(long),
                ["1 minute", "42 minutes", "1 hour", "1:12 hours"]
            );
            assert_eq!(
                [
                    at(12, 0, 0, true),
                    at(9, 5, 1, true),
                    at(0, 30, 2, true),
                    at(21, 5, 0, false)
                ],
                [
                    "12:00 PM",
                    "9:05 AM tomorrow",
                    "12:30 AM the day after tomorrow",
                    "21:05"
                ]
            );
        });
    }
}
