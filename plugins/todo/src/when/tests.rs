//! The tables of NextTodo's `when.test.ts` are in `cases.json` (see the head of `when.rs`); 周末 and what repeats are ours.

use serde_json::Value;

use super::*;

/// Tuesday 8 December 2026, 10:00.
const TODAY: &str = "2026-12-08";

fn day(text: &str) -> Date {
    Date::try_from(text.to_owned()).unwrap()
}

fn minute(text: &str) -> u16 {
    let (h, m) = text.split_once(':').unwrap();
    h.parse::<u16>().unwrap() * 60 + m.parse::<u16>().unwrap()
}

fn at_time(text: &str) -> Moment {
    Moment {
        day: day(TODAY),
        minute: minute(text),
    }
}

fn find_at(text: &str, time: &str) -> Option<Written> {
    find(text, at_time(time))
}

fn cases(name: &str) -> Vec<Value> {
    let all: Value = serde_json::from_str(include_str!("cases.json")).unwrap();
    all[name].as_array().unwrap().clone()
}

/// What of a row's texts is there.
fn of(row: &Value, at: usize) -> Option<&str> {
    row[at].as_str()
}

/// What is written, its day, its time, and what is left.
type Seen = (String, String, Option<String>, String);

fn seen(text: &str, time: &str) -> Option<Seen> {
    let w = find_at(text, time)?;
    Some((
        text[w.from..w.to].into(),
        w.day.into(),
        w.minute.map(crate::day::clock),
        without(text, &w).trim().into(),
    ))
}

fn fails(wrong: Vec<String>, of: usize) {
    assert!(
        wrong.is_empty(),
        "{} of {of} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn every_rule_is_one() {
    assert!(ALL.iter().all(|rule| !rule.as_str().is_empty()));
}

#[test]
fn a_day_and_a_time_are_read_and_taken_out() {
    let all = cases("read");
    let mut wrong = vec![];
    for row in &all {
        let text = of(row, 0).unwrap();
        let [written, date, rest] = [1, 2, 4].map(|at| of(row, at).unwrap().to_owned());
        let expected = (written, date, of(row, 3).map(Into::into), rest);
        let got = seen(text, "10:00");
        if got.as_ref() != Some(&expected) {
            wrong.push(format!("{text}: {got:?}"));
        }
    }
    fails(wrong, all.len());
}

#[test]
fn what_is_no_day_to_come_is_left() {
    let all = cases("none");
    let mut wrong = vec![];
    for text in all.iter().map(|t| t.as_str().unwrap()) {
        if let Some(got) = seen(text, "10:00") {
            wrong.push(format!("{text}: {got:?}"));
        }
    }
    fails(wrong, all.len());
}

#[test]
fn a_time_of_no_part_of_the_day_is_the_one_still_to_come() {
    for row in cases("late") {
        let got = seen(of(&row, 0).unwrap(), "15:28").unwrap();
        assert_eq!(
            (Some(&*got.1), got.2.as_deref()),
            (of(&row, 1), of(&row, 2)),
            "{row}"
        );
    }
}

#[test]
fn a_span_ends_at_its_time_and_starts_before() {
    for row in cases("spans") {
        let text = of(&row, 0).unwrap();
        let w = find_at(text, "10:00").unwrap_or_else(|| panic!("{text}"));
        let got = (
            Some(&text[w.from..w.to]),
            String::from(w.day),
            w.starts,
            w.minute,
        );
        let [starts, ends] = [3, 4].map(|at| of(&row, at).map(minute));
        assert_eq!(
            got,
            (of(&row, 1), of(&row, 2).unwrap().into(), starts, ends),
            "{text}"
        );
    }
    for row in cases("going") {
        let (text, time) = (of(&row, 0).unwrap(), of(&row, 1).unwrap());
        let w = find_at(text, time).unwrap_or_else(|| panic!("{text}"));
        let [starts, ends] = [3, 4].map(|at| of(&row, at).map(minute));
        let got = (String::from(w.day), w.starts, w.minute);
        assert_eq!(
            got,
            (of(&row, 2).unwrap().into(), starts, ends),
            "{text} at {time}"
        );
    }
    for text in [
        "15:00-14:00 开会",
        "晚上10点到2点 夜车",
        "22:00到次日6:00 停机",
        "三点到四楼",
    ] {
        assert_eq!(find_at(text, "10:00"), None, "{text}");
    }
    assert_eq!(seen("3点到公司", "10:00").unwrap().0, "3点");
}

#[test]
fn a_long_text_is_read_at_once() {
    let began = std::time::Instant::now();
    for day in cases("blanks") {
        let day = day.as_str().unwrap();
        let long = format!("{day}{}交报告", " ".repeat(100_000));
        let expected = find_at(&format!("{day} 交报告"), "10:00").map(|w| w.day);
        assert_eq!(find_at(&long, "10:00").map(|w| w.day), expected, "{day}");
    }
    for days in cases("over") {
        // As many as are ever brought along.
        assert_eq!(find_at(&days.as_str().unwrap().repeat(600), "10:00"), None);
    }
    // Far more than it takes; what it was once without the anchors is minutes.
    assert!(began.elapsed().as_secs() < 30, "{:?}", began.elapsed());
}

#[test]
fn the_small_hours_of_a_night_are_todays_once_it_is_past_midnight() {
    let at = |text: &str| {
        let got = seen(text, "00:30").unwrap();
        (got.1, got.2.unwrap())
    };
    let (today, one) = ("2026-12-08".to_owned(), "01:00".to_owned());
    for text in ["今晚1点看球", "今天凌晨1点看球", "今晚凌晨1点看球"] {
        assert_eq!(at(text), (today.clone(), one.clone()), "{text}");
    }
    assert_eq!(at("明晚1点看球"), ("2026-12-10".into(), one));
    let got = seen("20分钟后", "23:50").unwrap();
    assert_eq!((&*got.1, got.2.as_deref()), ("2026-12-09", Some("00:10")));
}

#[test]
fn no_part_of_the_day_is_said_by_what_only_looks_so() {
    assert_eq!(seen("最晚8点前交", "10:00").unwrap().0, "8点前");
    assert_eq!(seen("春晚8点开始", "10:00").unwrap().2.unwrap(), "20:00");
    for text in ["晚一点去", "早点睡", "如今天气冷", "前晚8点"] {
        assert_eq!(find_at(text, "10:00"), None, "{text}");
    }
    assert_eq!(seen("周五一点点整理", "10:00").unwrap().0, "周五");
    assert_eq!(
        seen("😀tomorrow 3pm report", "10:00").unwrap().0,
        "tomorrow 3pm"
    );
    assert_eq!(seen("明天开会 周五", "10:00").unwrap().0, "明天");
}

#[test]
fn a_weekend_is_the_next_saturday() {
    let got = seen("周末下午3点 爬山", "10:00").unwrap();
    assert_eq!(
        got,
        (
            "周末下午3点".into(),
            "2026-12-12".into(),
            Some("15:00".into()),
            "爬山".into()
        )
    );
    assert_eq!(seen("下周末搬家", "10:00").unwrap().1, "2026-12-19");
    assert_eq!(find_at("上周末的照片", "10:00"), None);
    // On a Sunday it is not over yet.
    let sunday = Moment {
        day: day("2026-12-13"),
        minute: 600,
    };
    assert_eq!(find("这周末洗车", sunday).unwrap().day, day("2026-12-13"));
    // The time is gone: the next weekend begins on Saturday. On a Saturday it is a week until then.
    let first = |now| find("每周末早上9点跑步", now).unwrap().day;
    assert_eq!(first(sunday), day("2026-12-19"));
    let saturday = Moment {
        day: day("2026-12-12"),
        ..sunday
    };
    assert_eq!(first(saturday), day("2026-12-19"));
    let early = Moment {
        minute: 480,
        ..sunday
    };
    assert_eq!(first(early), day("2026-12-13"));
}

#[test]
fn what_repeats_is_read_for_the_first_time() {
    for (text, date, time) in [
        ("每天下午3点吃药", "2026-12-08", Some("15:00")),
        ("每天 9:00 站会", "2026-12-09", Some("09:00")),
        ("每晚10点半睡觉", "2026-12-08", Some("22:30")),
        ("每周五开会", "2026-12-11", None),
        ("每周二 9:00 例会", "2026-12-15", Some("09:00")),
        ("每个星期天大扫除", "2026-12-13", None),
        ("每两周周五复盘", "2026-12-11", None),
        ("每周末给家里打电话", "2026-12-12", None),
        ("Review every Friday 3pm", "2026-12-11", Some("15:00")),
    ] {
        let w = find_at(text, "10:00").unwrap_or_else(|| panic!("{text}"));
        let got = (String::from(w.day), w.minute.map(crate::day::clock));
        assert_eq!(got, (date.into(), time.map(Into::into)), "{text}");
        assert!(w.repeats, "{text}");
    }
    assert!(!find_at("每周例会 明天下午3点", "10:00").unwrap().repeats);
    for text in [
        "每天背单词",
        "每周一三五健身",
        "每周一到周五打卡",
        "每月5号下午3点对账",
    ] {
        assert_eq!(find_at(text, "10:00"), None, "{text}");
    }
}

#[test]
fn a_day_is_looked_for_as_far_as_the_next_there_is() {
    let now = |date: &str, minute| Moment {
        day: day(date),
        minute,
    };
    let first = |text: &str, now| find(text, now).map(|w| (String::from(w.day), w.minute));
    let morning = now("2026-12-08", 600);
    let on = |date: &str, hour: u16| Some((date.to_owned(), Some(hour * 60)));
    assert_eq!(first("2月29日早上9点体检", morning), on("2028-02-29", 9));
    let late = now("2097-01-01", 600);
    assert_eq!(first("2月29日早上9点体检", late), on("2104-02-29", 9));
    assert_eq!(first("2027年2月29日早上9点体检", morning), None);
    assert_eq!(first("2月30日早上9点体检", morning), None);
    let end = now("2027-01-31", 600);
    assert_eq!(first("30号上午9点还款", end), on("2027-03-30", 9));
    assert_eq!(first("32号上午9点还款", end), None);
}

#[test]
fn a_day_of_this_week_that_is_over_is_not_the_next() {
    assert_eq!(find_at("本周一下午3点开会", "10:00"), None);
    assert_eq!(find_at("这周一开会", "10:00"), None);
    assert_eq!(find_at("Meeting this Monday 3pm", "10:00"), None);
    for (text, date) in [
        ("本周二下午3点开会", "2026-12-08"),
        ("这周五开会", "2026-12-11"),
        ("本周日大扫除", "2026-12-13"),
        ("周一开会", "2026-12-14"),
        ("Meeting Monday", "2026-12-14"),
        ("Meeting this Sunday", "2026-12-13"),
        ("下周一开会", "2026-12-14"),
    ] {
        assert_eq!(find_at(text, "10:00").unwrap().day, day(date), "{text}");
    }
    let sunday = Moment {
        day: day("2026-12-13"),
        minute: 600,
    };
    assert_eq!(find("本周日大扫除", sunday).unwrap().day, sunday.day);
    assert_eq!(find("本周六大扫除", sunday), None);
}

#[test]
fn an_hour_no_day_has_is_no_time() {
    for text in ["今晚36点交报告", "今天晚上48点开会"] {
        assert!(
            find_at(text, "10:00").is_none_or(|w| w.minute.is_none()),
            "{text}"
        );
    }
    assert_eq!(
        find_at("今晚24点交报告", "10:00").unwrap().minute,
        Some(1439)
    );
}

#[test]
fn every_day_at_a_time_repeats() {
    let w = find_at("Take medicine every day at 9am", "10:00").unwrap();
    assert_eq!(
        (w.day, w.minute, w.repeats),
        (day("2026-12-09"), Some(540), true)
    );
}

#[test]
fn a_time_ends_where_another_word_begins() {
    for (text, minute, left) in [
        ("明天早上8点一起出发", 480, "一起出发"),
        ("明天早上8点三个人开会", 480, "三个人开会"),
        ("明天3:30pm开会", 930, "开会"),
        ("明天3pm开会", 900, "开会"),
        ("明天8点3个人开会", 480, "3个人开会"),
        ("明天8点一刻开会", 495, "开会"),
    ] {
        let w = find_at(text, "10:00").unwrap_or_else(|| panic!("{text}"));
        assert_eq!(
            (w.day, w.minute),
            (day("2026-12-09"), Some(minute)),
            "{text}"
        );
        assert_eq!(without(text, &w), left, "{text}");
    }
    for (text, not) in [("明天8点三", 480), ("明天3:30pmx", 930)] {
        assert_ne!(find_at(text, "10:00").unwrap().minute, Some(not), "{text}");
    }
}

#[test]
fn what_repeats_has_its_day_and_time() {
    for (text, date, minute) in [
        ("每天八点吃药", "2026-12-09", 480),
        ("每天十一点吃药", "2026-12-08", 660),
        ("Exercise every Sat 9am", "2026-12-12", 540),
        ("Exercise every sun at 9am", "2026-12-13", 540),
    ] {
        let w = find_at(text, "10:00").unwrap_or_else(|| panic!("{text}"));
        assert_eq!(
            (w.day, w.minute, w.repeats),
            (day(date), Some(minute), true),
            "{text}"
        );
    }
    for text in [
        "每天一点进步",
        "每天十个俯卧撑",
        "We sat there",
        "Sun cream",
    ] {
        assert_eq!(find_at(text, "10:00"), None, "{text}");
    }
}
