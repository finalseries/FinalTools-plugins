//! What is shown: a card for each disk, and for one of them all it says at the side of what that means.

use disk_smart::verdict::Grade;
use ft_plugin_guest::core::protocol::{Level, Ring};
use ft_plugin_guest::core::ui::{
    Action, Dial, DialButton, DialLine, Kind as Part, ListRow, Node, TextStyle, Tree, MAX_DIALS,
    MAX_SMALL_DIALS,
};

use super::state::{row, Disk, State, View};
use super::words;

pub fn tree(state: &State) -> Tree {
    match state.view {
        View::One(id) | View::Wake(id) => match state.disk(id) {
            Some(disk) => one(state, disk),
            None => all(state),
        },
        View::All => all(state),
    }
}

fn node(id: &str, kind: Part) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

fn text(id: &str, text: impl Into<String>, style: TextStyle) -> Node {
    let text = text.into();
    node(id, Part::Text { text, style })
}

fn button(id: &str, label: &str, enabled: bool) -> Node {
    let (label, strong) = (label.into(), false);
    node(
        id,
        Part::Button {
            label,
            enabled,
            strong,
        },
    )
}

fn action(id: &str, label: impl Into<String>, shortcut: &str, enabled: bool) -> Action {
    Action {
        id: id.into(),
        label: label.into(),
        shortcut: shortcut.into(),
        enabled,
        danger: false,
    }
}

fn all(state: &State) -> Tree {
    let listed = state.listed();
    let mut children = Vec::new();
    if !listed.is_empty() {
        let (large, rest) = listed.split_at(listed.len().min(MAX_DIALS));
        let small: Vec<_> = rest
            .iter()
            .take(MAX_SMALL_DIALS)
            .filter(|_| state.stacks)
            .collect();
        let more: Vec<_> = rest.iter().skip(small.len()).map(|d| line_of(d)).collect();
        let dials = large.iter().map(|d| card(d, true)).collect();
        let rest = small.into_iter().map(|d| card(d, false)).collect();
        let stays = false;
        children.push(node("disks", Part::Dials { dials, rest, stays }));
        if !more.is_empty() {
            children.push(node("more", Part::List { rows: more }));
        }
    }
    let (says, style) = match &state.said {
        Some((said, level)) => (said.to_string(), style(*level)),
        None => (sum(state, listed.len()), TextStyle::Hint),
    };
    children.push(text("sum", says, style));
    let first = match listed.first() {
        Some(disk) => action("first", format!("查看 {}", disk.model()), "", true),
        None => action("first", "查看", "", false),
    };
    let again = action("again", "重新检测硬盘", "ctrl+r", !state.looking);
    let actions = vec![first, again];
    children.push(node("actions", Part::Actions { actions }));
    let root = node("all", Part::Column { children });
    Tree { root }
}

fn style(of: Level) -> TextStyle {
    match of {
        Level::Info => TextStyle::Hint,
        _ => TextStyle::Body,
    }
}

/// How it stands with all of them, whatever is typed.
fn sum(state: &State, listed: usize) -> String {
    let all = state.disks.len();
    if state.failed {
        let old = if all > 0 {
            "，下面是之前的结果"
        } else {
            ""
        };
        return format!("没能取得硬盘清单{old}。按 Ctrl+R 再试一次");
    }
    if all == 0 {
        let none = "没有找到硬盘";
        return if state.looking {
            "正在查找硬盘…"
        } else {
            none
        }
        .into();
    }
    if listed == 0 {
        return format!("没有型号、盘符或连接方式是“{}”的硬盘", state.text());
    }
    let of = |grade| {
        state
            .disks
            .iter()
            .filter(|d| d.grade() == Some(grade))
            .count()
    };
    let mut parts = vec![format!("{all} 块硬盘")];
    for grade in [Grade::Backup, Grade::Attend, Grade::Clear, Grade::Unknown] {
        match of(grade) {
            0 => {}
            n if n == all => parts.push(format!("都{}", words::grade(Some(grade)))),
            n => parts.push(format!("{n} 块{}", words::grade(Some(grade)))),
        }
    }
    if listed < all {
        parts.push(format!("显示 {listed} / {all}"));
    }
    parts.join(" · ")
}

fn level(of: Option<Grade>) -> Level {
    match of {
        Some(Grade::Backup) => Level::Error,
        Some(Grade::Attend) => Level::Warning,
        _ => Level::Info,
    }
}

/// `large`: one with room for more than its number.
fn card(disk: &Disk, large: bool) -> Dial {
    let grade = disk.grade();
    let level = level(grade);
    // While it is asked again, what was seen before stays, paler.
    let seen = disk.seen.as_ref().filter(|_| disk.trouble.is_none());
    let numbers = seen.and_then(|s| s.verdict.numbers());
    let capacity = disk.seen.as_ref().and_then(|s| s.report.size);
    let capacity = capacity.map_or(String::new(), |s| words::size(s.into()));
    let place = [words::letters(&disk.letters), capacity];
    let place: Vec<_> = place.into_iter().filter(|t| !t.is_empty()).collect();
    let mut dial = Dial {
        id: row(disk.id),
        title: disk.model().into(),
        subtitle: place.join(" · "),
        level,
        pale: disk.busy() && disk.seen.is_some(),
        halo: (level != Level::Info).then_some(level),
        ..Dial::default()
    };
    match numbers {
        Some(numbers) => {
            let degrees = numbers.temperature.map(|t| format!("{t} °C"));
            let third = match numbers.used {
                Some(_) => ("累计写入", numbers.written.map(words::size), Level::Info),
                None => ("通电时间", numbers.hours.map(words::hours), Level::Info),
            };
            let lines = [
                ("结论", Some(words::grade(grade).into()), level),
                (
                    "温度",
                    degrees.filter(|_| numbers.used.is_some()),
                    Level::Info,
                ),
                third,
            ];
            let (value, unit, label) = match (numbers.used, numbers.temperature) {
                (Some(255), _) => (">254".into(), "%", "已用寿命"),
                (Some(used), _) => (used.to_string(), "%", "已用寿命"),
                // One that does not wear out by being written to, or does not say how much.
                (None, Some(degrees)) => (degrees.to_string(), "°C", "温度"),
                (None, None) => (String::new(), "", words::grade(grade)),
            };
            let ring = |used: u8| Ring {
                value: used.min(100),
                level,
                mark: None,
            };
            dial.rings = numbers.used.map(ring).into_iter().collect();
            (dial.value, dial.unit, dial.label) = (value, unit.into(), label.into());
            let line = |(left, right, level): (&str, Option<String>, Level)| {
                let left = left.into();
                Some(DialLine {
                    left,
                    right: right?,
                    level,
                })
            };
            dial.lines = lines.into_iter().filter_map(line).collect();
        }
        None => {
            dial.label = words::brief(disk).into();
            // One that expects to fail says no more than that.
            dial.note = match grade {
                Some(Grade::Backup | Grade::Attend) => words::grade(grade).into(),
                _ => String::new(),
            };
        }
    }
    if large {
        let button = |id: &str, label: &str, enabled| DialButton {
            id: id.into(),
            label: label.into(),
            enabled,
            strong: false,
            glow: None,
        };
        dial.buttons = match numbers {
            None if disk.may_be_asked() => {
                vec![button("check", "检查", true), button("open", "详情", true)]
            }
            _ => vec![button("open", "查看详情", true)],
        };
    } else {
        // A small one has one line under its number.
        if numbers.is_some() {
            dial.note = words::grade(grade).into();
        }
        if dial.value.is_empty() {
            dial.value = std::mem::take(&mut dial.label);
        }
        dial.label = String::new();
        dial.lines = Vec::new();
    }
    dial
}

/// A disk there is no card for.
fn line_of(disk: &Disk) -> ListRow {
    ListRow {
        id: row(disk.id),
        icon: None,
        title: disk.model().into(),
        subtitle: words::letters(&disk.letters),
        right: match disk.grade() {
            Some(Grade::Unknown) | None => words::brief(disk).into(),
            grade => words::grade(grade).into(),
        },
        buttons: Vec::new(),
    }
}

fn one(state: &State, disk: &Disk) -> Tree {
    let mut dial = card(disk, true);
    dial.buttons = Vec::new();
    // All of it is at the side.
    dial.lines = Vec::new();
    let (dials, rest, stays) = (vec![dial], Vec::new(), false);
    let mut children = vec![node("disk", Part::Dials { dials, rest, stays })];
    if matches!(state.view, View::Wake(_)) {
        children.extend(question());
    } else {
        children.extend(says(state, disk));
    }
    let look = node("look", Part::Column { children });
    let rows = rows(disk);
    let children = match rows.is_empty() {
        true => vec![look],
        false => vec![node("facts", Part::List { rows }), look],
    };
    let root = node("one", Part::Row { children });
    Tree { root }
}

fn says(state: &State, disk: &Disk) -> Vec<Node> {
    let grade = disk.grade();
    let mut all = Vec::new();
    let title = match disk.busy() {
        true => words::brief(disk),
        false => words::grade(grade),
    };
    all.push(text("verdict", title, TextStyle::Title));
    let seen = disk.seen.as_ref();
    if let Some(trouble) = disk.trouble {
        all.push(text("trouble", words::trouble(trouble), TextStyle::Body));
    }
    if let Some(seen) = seen {
        // What was wrong the last time may still be: it is told, and that it is from then.
        let old = disk.trouble.is_some();
        for (n, found) in seen.verdict.findings.iter().enumerate() {
            let found = words::finding(*found);
            let found = if old {
                format!("上次（{}）：{found}", words::clock(seen.at))
            } else {
                found
            };
            all.push(text(&format!("finding{n}"), found, TextStyle::Body));
        }
        if !old || !seen.verdict.findings.is_empty() {
            all.push(text(
                "advice",
                words::advice(&seen.verdict),
                TextStyle::Hint,
            ));
        }
    }
    let about = match (&state.said, seen) {
        (Some((said, level)), _) => text("about", *said, style(*level)),
        (None, Some(seen)) => text(
            "about",
            format!("{} 检查", words::clock(seen.at)),
            TextStyle::Hint,
        ),
        (None, None) => text("about", "", TextStyle::Hint),
    };
    let (idle, may) = (!disk.busy(), disk.may_be_asked());
    let check = if disk.sleeps() {
        "仍然检查…"
    } else {
        "重新检查"
    };
    let children = vec![
        about,
        button("copy", "复制结果", idle),
        button("check", check, may),
    ];
    all.push(node("line", Part::Row { children }));
    let back = if state.rings { "esc" } else { "ctrl+u" };
    let actions = vec![
        action("check", check, "ctrl+r", may),
        action("copy", "复制结果", "ctrl+shift+c", idle),
        action("back", "返回全部硬盘", back, true),
    ];
    all.push(node("actions", Part::Actions { actions }));
    all
}

fn question() -> Vec<Node> {
    let says = "检查会让休眠的硬盘转起来，可能要等十几秒，也会有一点声音。";
    vec![
        text("question", "唤醒这块硬盘来检查？", TextStyle::Title),
        text("why", says, TextStyle::Body),
        node(
            "line",
            Part::Row {
                children: vec![
                    button("no", "取消", true),
                    button("yes", "唤醒并检查", true),
                ],
            },
        ),
        node(
            "actions",
            Part::Actions {
                actions: vec![
                    action("no", "取消", "", true),
                    action("yes", "唤醒并检查", "ctrl+shift+w", true),
                ],
            },
        ),
    ]
}

fn rows(disk: &Disk) -> Vec<ListRow> {
    let seen = disk.seen.as_ref();
    let facts = seen.map_or(Vec::new(), |s| words::facts(&s.verdict));
    let all = facts
        .into_iter()
        .chain(words::about(disk))
        .chain(seen.map_or(Vec::new(), |s| words::attributes(&s.verdict)))
        .enumerate();
    let row = |(n, (name, is, about)): (usize, words::Fact)| ListRow {
        id: format!("fact{n}"),
        icon: None,
        title: name,
        subtitle: about,
        right: is,
        buttons: Vec::new(),
    };
    all.map(row).collect()
}
