//! What is said about a device. There are three verdicts and no marks out of ten: it works, look at this, or not tried. What was
//! not tried is never called broken.

use std::time::Duration;

use crate::keys::{self, KEYS};
use crate::state::{button, Battery, Button, Device, Mouse, Pad, Press, State, Stick, Trigger};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    None,
    /// All of it was tried and works.
    Done,
    Look,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Works,
    Look,
    Untried,
}

impl Verdict {
    pub fn word(self) -> &'static str {
        match self {
            Verdict::Works => "正常",
            Verdict::Look => "注意",
            Verdict::Untried => "还没测",
        }
    }
}

/// The two lines above the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Headline {
    pub mark: Mark,
    pub title: String,
    pub under: String,
}

fn say(mark: Mark, title: impl Into<String>, under: impl Into<String>) -> Headline {
    Headline {
        mark,
        title: title.into(),
        under: under.into(),
    }
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub under: String,
    pub verdict: Verdict,
}

fn row(name: impl Into<String>, under: impl Into<String>, verdict: Verdict) -> Row {
    Row {
        name: name.into(),
        under: under.into(),
        verdict,
    }
}

pub fn device(device: Device) -> &'static str {
    match device {
        Device::Keyboard => "键盘",
        Device::Mouse => "鼠标",
        Device::Pad => "手柄",
    }
}

pub fn mouse_button(button: Button) -> &'static str {
    match button {
        Button::Left => "左键",
        Button::Right => "右键",
        Button::Middle => "中键",
        Button::Back => "后退侧键",
        Button::Forward => "前进侧键",
    }
}

pub fn pad_button(button: u8) -> String {
    let name = match button {
        button::UP => "十字键上",
        button::DOWN => "十字键下",
        button::LEFT => "十字键左",
        button::RIGHT => "十字键右",
        button::MENU => "菜单",
        button::VIEW => "视图",
        button::LS => "按下左摇杆",
        button::RS => "按下右摇杆",
        button::LB => "LB",
        button::RB => "RB",
        button::A => "A",
        button::B => "B",
        button::X => "X",
        button::Y => "Y",
        other => return format!("{} 号键", other.saturating_sub(button::OTHER) + 1),
    };
    name.into()
}

fn key(code: keys::Code, state: &State) -> String {
    match state.others.get(&code) {
        Some(name) => name.clone(),
        None => keys::name(code),
    }
}

/// `18 毫秒`. Less than one is not nothing.
fn ms(gap: Duration) -> String {
    format!("{:.0} 毫秒", (gap.as_secs_f32() * 1000.).max(1.))
}

/// Per cent, with one digit after the point where that says more.
pub fn per_cent(part: f32) -> String {
    let part = part * 100.;
    if part >= 10. || part.fract().abs() < 0.05 {
        format!("{part:.0}%")
    } else {
        format!("{part:.1}%")
    }
}

/// The two lines about those that make two of one press: `named` is the worst of them.
fn twice(named: &str, press: &Press, all: usize) -> Headline {
    let title = match all {
        1 => format!("{named}按一次，有时会出两次"),
        _ => format!("{named}等 {all} 个，按一次有时会出两次"),
    };
    let under = format!(
        "按了 {} 次，多出 {} 次，相隔只有 {}",
        press.times,
        press.extra,
        ms(press.gap)
    );
    say(Mark::Look, title, under)
}

fn twice_row(name: String, press: &Press) -> Row {
    let under = format!(
        "按 {} 次，多出 {} 次，最短相隔 {}",
        press.times,
        press.extra,
        ms(press.gap)
    );
    row(name, under, Verdict::Look)
}

pub fn start() -> Headline {
    say(
        Mark::None,
        "碰一下，就开始",
        "按任意键，点一下鼠标，或者动一动手柄",
    )
}

/// Whether something of it was tried.
pub fn tried(device: Device, state: &State) -> bool {
    match device {
        Device::Keyboard => state.keys.iter().next().is_some(),
        Device::Mouse => state.mouse.touched(),
        Device::Pad => state.known_pad().is_some_and(Pad::touched),
    }
}

/// About all three, once the keyboard was given back.
pub fn results(state: &State) -> Headline {
    let tried = Device::ALL.into_iter().filter(|d| tried(*d, state));
    let all: Vec<_> = tried.flat_map(|d| rows(d, state)).collect();
    let bad = all.iter().filter(|r| r.verdict == Verdict::Look).count();
    let under = "检测停下了，键盘已经还给电脑";
    match (all.is_empty(), bad) {
        (true, _) => say(
            Mark::None,
            "还没有测过什么",
            "按 Enter 或「继续检测」，再碰一下设备",
        ),
        (_, 0) => say(Mark::Done, "测过的都正常", under),
        (_, n) => say(Mark::Look, format!("有 {n} 个地方要注意"), under),
    }
}

pub fn headline(device: Device, state: &State) -> Headline {
    match device {
        Device::Keyboard => keyboard(state),
        Device::Mouse => mouse(&state.mouse),
        Device::Pad => pad(state.known_pad()),
    }
}

pub fn has_issue(device: Device, state: &State) -> bool {
    match device {
        Device::Keyboard => !state.keys.bad().is_empty(),
        Device::Mouse => !state.mouse.buttons.bad().is_empty() || state.mouse.slips > 0,
        Device::Pad => state.pad().is_some_and(|p| {
            !p.buttons.bad().is_empty()
                || p.sticks.iter().any(Stick::drifts)
                || p.triggers.iter().any(Trigger::sticks)
        }),
    }
}

/// How many keys of the board did something.
pub fn on_board(state: &State) -> usize {
    KEYS.iter().filter(|k| state.keys.seen(k.code)).count()
}

fn keyboard(state: &State) -> Headline {
    let bad = state.keys.bad();
    if let Some((code, press)) = bad.first() {
        return twice(&format!("{} 键", key(*code, state)), press, bad.len());
    }
    match on_board(state) {
        0 if state.others.is_empty() => say(Mark::None, "把每个键都按一遍", "亮起来，就是有反应"),
        n if n == KEYS.len() => say(Mark::Done, "键盘没有问题", "每个键都有反应"),
        _ => say(
            Mark::None,
            "按过的键都正常",
            "把其余的键也按一遍，亮起来就是有反应",
        ),
    }
}

const MOUSE_BUTTONS: [Button; 5] = [
    Button::Left,
    Button::Right,
    Button::Middle,
    Button::Forward,
    Button::Back,
];

fn mouse(mouse: &Mouse) -> Headline {
    let bad = mouse.buttons.bad();
    if let Some((button, press)) = bad.first() {
        return twice(mouse_button(*button), press, bad.len());
    }
    if mouse.slips > 0 {
        let under = format!("一直往一个方向滚，中间反了 {} 次", mouse.slips);
        return say(Mark::Look, "滚轮有时会往回跳", under);
    }
    let wheel = mouse.up > 0 && mouse.down > 0;
    let all = MOUSE_BUTTONS.into_iter().all(|b| mouse.buttons.seen(b));
    if all && wheel && mouse.rate.hertz().is_some() {
        return say(Mark::Done, "鼠标没有问题", "每个键和滚轮都有反应");
    }
    if mouse.touched() {
        let under = "侧键和滚轮也试试，再快速移动几下";
        return say(Mark::None, "到目前为止都正常", under);
    }
    say(
        Mark::None,
        "每个键点几下，滚一滚",
        "再快速移动几下，看看回报率",
    )
}

const STICKS: [&str; 2] = ["左摇杆", "右摇杆"];
const TRIGGERS: [&str; 2] = ["左扳机", "右扳机"];

fn pad(pad: Option<&Pad>) -> Headline {
    let Some(pad) = pad else {
        let under = "插上线，或者打开它的电源，和电脑配对";
        return say(Mark::None, "还没有接上手柄", under);
    };
    for (stick, name) in pad.sticks.iter().zip(STICKS) {
        if let (true, Some(off)) = (stick.drifts(), stick.off()) {
            let title = format!("{name}松手后，没有回到中间");
            let off = per_cent(off);
            let under = format!("停在 {off} 的位置，游戏里可能会自己走动");
            return say(Mark::Look, title, under);
        }
    }
    for (trigger, name) in pad.triggers.iter().zip(TRIGGERS) {
        if let (true, Some(rest)) = (trigger.sticks(), trigger.rest) {
            let title = format!("{name}松手后，没有回到底");
            return say(Mark::Look, title, format!("还停在 {}", per_cent(rest)));
        }
    }
    let bad = pad.buttons.bad();
    if let Some((button, press)) = bad.first() {
        let name = pad_button(*button);
        // `A 键`, but `菜单键` and `3 号键`.
        let name = match *button {
            button::LB..=button::Y => format!("{name} 键"),
            button::MENU | button::VIEW => format!("{name}键"),
            _ => name,
        };
        return twice(&name, press, bad.len());
    }
    if !pad.there {
        return say(Mark::None, "手柄断开了", "刚才测到的还在，重新接上可以继续");
    }
    let has_stick = pad.parts.sticks.contains(&true);
    if !pad.touched() {
        let under = match pad.parts.triggers {
            true => "扳机也要按到底",
            false => "按到哪个，哪个就亮起来",
        };
        let title = match pad.parts.sticks {
            [true, true] => "每个键按一下，两个摇杆各转一圈",
            [false, false] => "每个键按一下",
            _ => "每个键按一下，摇杆转一圈",
        };
        return say(Mark::None, title, under);
    }
    let sticks = (pad.sticks.iter().zip(pad.parts.sticks))
        .all(|(s, has)| !has || s.off().is_some() && s.error().is_some());
    let triggers = !pad.parts.triggers || pad.triggers.iter().all(Trigger::whole);
    if sticks && triggers && pad.all().iter().all(|b| pad.buttons.seen(*b)) {
        let under = if has_stick {
            "每个键都有反应，摇杆松手后会回到中间"
        } else {
            "每个键都有反应"
        };
        return say(Mark::Done, "手柄没有问题", under);
    }
    let under = match (has_stick, pad.parts.triggers) {
        (true, true) => "其余的键也按一下，扳机按到底，摇杆转一圈再松手",
        (true, false) => "其余的键也按一下，摇杆转一圈再松手",
        (false, true) => "其余的键也按一下，扳机按到底再松手",
        (false, false) => "其余的键也按一下",
    };
    say(Mark::None, "到目前为止都正常", under)
}

/// What is written under the picture of a stick.
pub fn stick(stick: &Stick) -> String {
    match (stick.off(), stick.error()) {
        (Some(off), _) if stick.drifts() => format!("偏了 {}", per_cent(off)),
        (Some(_), Some(_)) => "回中正常".into(),
        (Some(_), None) => "回中正常，再转一圈".into(),
        (None, Some(_)) => "松开手看看".into(),
        (None, None) => "转一圈，再松手".into(),
    }
}

pub fn battery(battery: Battery) -> Option<&'static str> {
    match battery {
        Battery::Unknown => None,
        Battery::Wired => Some("有线"),
        Battery::Level(0) => Some("快没电了"),
        Battery::Level(1) => Some("低"),
        Battery::Level(2) => Some("中"),
        Battery::Level(_) => Some("满"),
    }
}

/// The list of all that was and was not tried.
pub fn rows(device: Device, state: &State) -> Vec<Row> {
    match device {
        Device::Keyboard => keyboard_rows(state),
        Device::Mouse => mouse_rows(&state.mouse),
        Device::Pad => state.known_pad().map_or(Vec::new(), pad_rows),
    }
}

fn keyboard_rows(state: &State) -> Vec<Row> {
    let bad = state.keys.bad();
    let mut rows: Vec<_> = bad
        .iter()
        .map(|(code, press)| twice_row(format!("{} 键", key(*code, state)), press))
        .collect();
    let fine = state.keys.iter().filter(|(_, p)| p.extra == 0).count();
    if fine > 0 {
        let other = if bad.is_empty() { "" } else { "其他 " };
        let is_fine = |code: &keys::Code| state.keys.get(*code).is_some_and(|p| p.extra == 0);
        let names = state.others.iter().filter(|(code, _)| is_fine(code));
        let names: Vec<_> = names.map(|(_, name)| name.as_str()).collect();
        let under = match names.is_empty() {
            true => "按一次出一次".into(),
            false => format!("按一次出一次。图上没有的：{}", names.join("、")),
        };
        rows.push(row(format!("{other}{fine} 个键"), under, Verdict::Works));
    }
    let left = KEYS.len() - on_board(state);
    if left > 0 {
        let under = "没按过不代表坏了，你的键盘也可能没有这些键。Fn 键 Windows 看不到";
        rows.push(row(format!("{left} 个键"), under, Verdict::Untried));
    }
    rows
}

fn mouse_rows(mouse: &Mouse) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut later = Vec::new();
    for button in MOUSE_BUTTONS {
        let name = mouse_button(button);
        match mouse.buttons.get(button) {
            Some(press) if press.extra > 0 => rows.push(twice_row(name.into(), press)),
            Some(press) => later.push(row(name, format!("{} 次", press.times), Verdict::Works)),
            None => later.push(row(name, "", Verdict::Untried)),
        }
    }
    let turned = format!("上 {} 格，下 {} 格", mouse.up, mouse.down);
    if mouse.slips > 0 {
        let under = format!("{turned}，中间反了 {} 次", mouse.slips);
        rows.push(row("滚轮", under, Verdict::Look));
    } else if mouse.up > 0 && mouse.down > 0 {
        later.push(row("滚轮", turned, Verdict::Works));
    } else {
        let under = match mouse.up + mouse.down {
            0 => "",
            _ => "两个方向都要滚一滚",
        };
        later.push(row("滚轮", under, Verdict::Untried));
    }
    rows.append(&mut later);
    rows.push(match mouse.rate.hertz() {
        Some(hertz) => row("回报率", format!("{hertz} Hz"), Verdict::Works),
        None => row("回报率", "快速移动几下", Verdict::Untried),
    });
    rows
}

fn pad_rows(pad: &Pad) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut later = Vec::new();
    for ((stick, name), has) in pad.sticks.iter().zip(STICKS).zip(pad.parts.sticks) {
        if !has {
            continue;
        }
        let round = stick
            .error()
            .map(|e| format!("，圆度误差 {}", per_cent(e)))
            .unwrap_or_default();
        match stick.off() {
            Some(off) if stick.drifts() => {
                let under = format!("松手后偏了 {}{round}", per_cent(off));
                rows.push(row(name, under, Verdict::Look));
            }
            Some(_) => {
                later.push(row(name, format!("没有测到漂移{round}"), Verdict::Works));
            }
            None => later.push(row(name, "转一圈，再松手", Verdict::Untried)),
        }
    }
    if pad.parts.triggers {
        for (trigger, name) in pad.triggers.iter().zip(TRIGGERS) {
            if let (true, Some(rest)) = (trigger.sticks(), trigger.rest) {
                let under = format!("松手后还停在 {}", per_cent(rest));
                rows.push(row(name, under, Verdict::Look));
            } else if trigger.whole() {
                later.push(row(name, "能从 0 到 100%", Verdict::Works));
            } else if trigger.most > 0.02 {
                let under = format!("最多按到 {}，再按到底试试", per_cent(trigger.most));
                later.push(row(name, under, Verdict::Untried));
            } else {
                later.push(row(name, "", Verdict::Untried));
            }
        }
    }
    let bad = pad.buttons.bad();
    rows.extend(
        bad.iter()
            .map(|(b, press)| twice_row(pad_button(*b), press)),
    );
    rows.append(&mut later);
    let all = pad.all();
    let fine = pad.buttons.iter().filter(|(_, p)| p.extra == 0).count();
    if fine > 0 {
        let other = if bad.is_empty() { "" } else { "其他 " };
        rows.push(row(
            format!("{other}{fine} 个键"),
            "按一次出一次",
            Verdict::Works,
        ));
    }
    let left: Vec<_> = (all.iter().copied())
        .filter(|b| !pad.buttons.seen(*b))
        .collect();
    if !left.is_empty() {
        let names: Vec<_> = left.iter().take(6).map(|b| pad_button(*b)).collect();
        let more = if left.len() > 6 { " 等" } else { "" };
        let under = format!("{}{more}", names.join("、"));
        rows.push(row(format!("{} 个键", left.len()), under, Verdict::Untried));
    }
    rows
}

/// All of it as plain text, for a message to somebody.
pub fn text(state: &State) -> String {
    let mut text = String::from("键鼠手柄检测");
    let mut about = |of: Device, facts: Vec<String>| {
        let headline = headline(of, state);
        text += &format!("\n\n【{}】{}", device(of), headline.title);
        if headline.mark == Mark::Look {
            text += &format!("（{}）", headline.under);
        }
        for row in rows(of, state) {
            text += &format!("\n{}：{}", row.name, row.verdict.word());
            if !row.under.is_empty() {
                text += &format!("（{}）", row.under);
            }
        }
        for fact in facts {
            text += &format!("\n{fact}");
        }
    };
    if state.keys.iter().next().is_some() {
        let most = format!("最多同时按下：{} 个键", state.most);
        about(Device::Keyboard, vec![most]);
    }
    if state.mouse.touched() || state.mouse.rate.hertz().is_some() {
        about(Device::Mouse, Vec::new());
    }
    if let Some(pad) = state.pad().filter(|p| p.touched()) {
        let mut facts = Vec::new();
        if let Some(hertz) = pad.rate.hertz() {
            facts.push(format!("回报率：{hertz} Hz"));
        }
        if let Some(battery) = battery(pad.battery) {
            facts.push(format!("电量：{battery}"));
        }
        about(Device::Pad, facts);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::Clock;
    use crate::state::{PadId, Report};

    fn press(state: &mut State, t: &mut Clock, code: keys::Code, gap: f32) {
        state.key_down(code, None, t.after(gap));
        state.key_up(code, t.after(60.));
    }

    #[test]
    fn a_keyboard_from_the_first_key_to_the_last() {
        let (mut state, mut t) = (State::default(), Clock::new());
        assert_eq!(headline(Device::Keyboard, &state).title, "把每个键都按一遍");
        for key in KEYS.iter() {
            assert_eq!(headline(Device::Keyboard, &state).mark, Mark::None);
            press(&mut state, &mut t, key.code, 100.);
        }
        let all = headline(Device::Keyboard, &state);
        assert_eq!((all.mark, all.title.as_str()), (Mark::Done, "键盘没有问题"));
        assert_eq!(rows(Device::Keyboard, &state).len(), 1);
        press(&mut state, &mut t, 0x12, 100.);
        press(&mut state, &mut t, 0x12, 18.);
        let bad = headline(Device::Keyboard, &state);
        assert_eq!(bad.title, "E 键按一次，有时会出两次");
        assert_eq!(bad.under, "按了 2 次，多出 1 次，相隔只有 18 毫秒");
        assert!(has_issue(Device::Keyboard, &state));
        assert!(!has_issue(Device::Mouse, &state));
        press(&mut state, &mut t, 0x36, 10.);
        press(&mut state, &mut t, 0x36, 10.);
        let bad = headline(Device::Keyboard, &state).title;
        assert!(bad.ends_with(" 键等 2 个，按一次有时会出两次"), "{bad}");
    }

    #[test]
    fn what_was_not_tried_is_not_called_broken() {
        let (mut state, mut t) = (State::default(), Clock::new());
        press(&mut state, &mut t, 0x1e, 100.);
        state.key_down(0xe030, Some("音量 +".into()), t.after(100.));
        let rows = rows(Device::Keyboard, &state);
        assert_eq!(rows[0].name, "2 个键");
        assert!(rows[0].under.contains("音量 +"));
        // One of these with a fault is not among those that are fine.
        let mut worn = state.clone();
        worn.key_up(0xe030, t.after(60.));
        worn.key_down(0xe030, None, t.after(10.));
        let list = super::rows(Device::Keyboard, &worn);
        assert_eq!(list[0].verdict, Verdict::Look);
        assert_eq!(
            (list[1].name.as_str(), list[1].under.as_str()),
            ("其他 1 个键", "按一次出一次")
        );
        assert_eq!(
            (rows[1].name.as_str(), rows[1].verdict),
            ("103 个键", Verdict::Untried)
        );
        let text = text(&state);
        assert!(text.contains("【键盘】按过的键都正常"), "{text}");
        assert!(
            !text.contains("【鼠标】") && !text.contains("【手柄】"),
            "{text}"
        );
    }

    #[test]
    fn a_mouse() {
        let (mut state, mut t) = (State::default(), Clock::new());
        assert_eq!(
            headline(Device::Mouse, &state).title,
            "每个键点几下，滚一滚"
        );
        for button in [
            Button::Left,
            Button::Right,
            Button::Middle,
            Button::Back,
            Button::Forward,
        ] {
            state.button(button, true, t.after(100.));
            state.button(button, false, t.after(50.));
        }
        assert_eq!(headline(Device::Mouse, &state).title, "到目前为止都正常");
        state.wheel(120, t.after(300.));
        state.wheel(-120, t.after(300.));
        for _ in 0..600 {
            state.moved(1, t.after(1.));
        }
        let done = headline(Device::Mouse, &state);
        assert_eq!(done.mark, Mark::Done);
        assert!(text(&state).contains("回报率：正常（1000 Hz）"));
        state.button(Button::Back, true, t.after(100.));
        state.button(Button::Back, false, t.after(50.));
        state.button(Button::Back, true, t.after(9.));
        let bad = headline(Device::Mouse, &state);
        assert_eq!(bad.title, "后退侧键按一次，有时会出两次");
        assert_eq!(rows(Device::Mouse, &state)[0].verdict, Verdict::Look);
    }

    #[test]
    fn a_partial_push_counts_without_testing_drift() {
        let (mut state, mut t) = (State::default(), Clock::new());
        state.pad_came(Pad::xbox(0));
        for x in [0.4, 0., 0.] {
            let mut r = Report::default();
            r.sticks[0].0 = x;
            state.pad_says(PadId::Xbox(0), r, 1, t.after(1000.));
        }
        assert_eq!(state.touched.0, Some(Device::Pad));
        assert!(text(&state).contains("【手柄】"));
        assert!(state.pad().unwrap().sticks[0].off().is_none());
    }

    #[test]
    fn a_button_only_pad_has_no_stick_instructions_or_results() {
        let (mut state, mut t) = (State::default(), Clock::new());
        let id = PadId::Other(1);
        let parts = crate::state::Parts {
            buttons: 2,
            cross: false,
            sticks: [false; 2],
            triggers: false,
        };
        state.pad_came(Pad::new(id, parts));
        for buttons in [0, 1, 3] {
            let r = Report {
                buttons: buttons << button::OTHER,
                ..Report::default()
            };
            state.pad_says(id, r, 1, t.after(50.));
            let h = headline(Device::Pad, &state);
            assert!(!h.title.contains("摇杆") && !h.under.contains("摇杆"));
            assert_eq!(h.mark == Mark::Done, buttons == 3);
        }
    }

    #[test]
    fn a_pad() {
        let (mut state, mut t) = (State::default(), Clock::new());
        assert_eq!(headline(Device::Pad, &state).title, "还没有接上手柄");
        let id = PadId::Xbox(0);
        state.pad_came(Pad::xbox(0));
        let first = headline(Device::Pad, &state).title;
        assert_eq!(first, "每个键按一下，两个摇杆各转一圈");
        for bit in 0..button::COUNT {
            for buttons in [1 << bit, 0] {
                let report = Report {
                    buttons,
                    ..Default::default()
                };
                state.pad_says(id, report, 1, t.after(60.));
            }
        }
        assert_eq!(headline(Device::Pad, &state).title, "到目前为止都正常");
        let mut both = |state: &mut State, rest: f32| {
            for n in 0..=720 {
                let a = (n as f32).to_radians();
                let at = (a.cos(), a.sin());
                let report = Report {
                    sticks: [at, at],
                    triggers: [1., 1.],
                    ..Default::default()
                };
                state.pad_says(id, report, 1, t.after(1.));
            }
            let report = Report {
                sticks: [(0., 0.), (rest, 0.)],
                ..Default::default()
            };
            for _ in 0..600 {
                state.pad_says(id, report, 1, t.after(1.));
            }
        };
        both(&mut state, 0.);
        assert_eq!(headline(Device::Pad, &state).title, "手柄没有问题");
        both(&mut state, 0.085);
        let bad = headline(Device::Pad, &state);
        assert_eq!(bad.title, "右摇杆松手后，没有回到中间");
        assert_eq!(bad.under, "停在 8.5% 的位置，游戏里可能会自己走动");
        assert_eq!(stick(&state.pad().unwrap().sticks[1]), "偏了 8.5%");
        assert_eq!(rows(Device::Pad, &state)[0].name, "右摇杆");
        state.pad_left(id);
        assert!(text(&state).contains("【手柄】右摇杆松手后"));
    }

    #[test]
    fn the_results_are_of_all_three() {
        let (mut state, mut t) = (State::default(), Clock::new());
        assert_eq!(results(&state).title, "还没有测过什么");
        state.pad_came(Pad::xbox(0));
        assert!(!tried(Device::Pad, &state), "it only came");
        assert_eq!(results(&state).mark, Mark::None);
        press(&mut state, &mut t, 0x1e, 100.);
        let fine = results(&state);
        assert_eq!(
            (fine.mark, fine.title.as_str()),
            (Mark::Done, "测过的都正常")
        );
        press(&mut state, &mut t, 0x1e, 10.);
        state.button(Button::Left, true, t.after(100.));
        state.button(Button::Left, false, t.after(50.));
        state.button(Button::Left, true, t.after(9.));
        assert_eq!(results(&state).title, "有 2 个地方要注意");
        assert!(tried(Device::Mouse, &state) && !tried(Device::Pad, &state));
    }

    #[test]
    fn numbers_are_short() {
        assert_eq!(per_cent(0.085), "8.5%");
        assert_eq!(per_cent(0.05), "5%");
        assert_eq!(per_cent(0.654), "65%");
        assert_eq!(per_cent(1.), "100%");
        assert_eq!(ms(Duration::from_micros(300)), "1 毫秒");
    }
}
