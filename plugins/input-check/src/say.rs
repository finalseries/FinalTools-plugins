//! What is said about a device. There are three verdicts and no marks out of ten: it works, look at this, or not tried. What was
//! not tried is never called broken.

use std::time::Duration;

use lang::{tr, trf, Text};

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
            Verdict::Works => tr!("正常", "OK"),
            Verdict::Look => tr!("注意", "Check"),
            Verdict::Untried => tr!("还没测", "Not tested"),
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
        Device::Keyboard => tr!("键盘", "Keyboard"),
        Device::Mouse => tr!("鼠标", "Mouse"),
        Device::Pad => tr!("手柄", "Controller"),
    }
}

pub fn mouse_button(button: Button) -> &'static str {
    match button {
        Button::Left => tr!("左键", "Left button"),
        Button::Right => tr!("右键", "Right button"),
        Button::Middle => tr!("中键", "Middle button"),
        Button::Back => tr!("后退侧键", "Back button"),
        Button::Forward => tr!("前进侧键", "Forward button"),
    }
}

pub fn pad_button(button: u8) -> String {
    let name = match button {
        button::UP => tr!("十字键上", "D-pad up"),
        button::DOWN => tr!("十字键下", "D-pad down"),
        button::LEFT => tr!("十字键左", "D-pad left"),
        button::RIGHT => tr!("十字键右", "D-pad right"),
        button::MENU => tr!("菜单", "Menu"),
        button::VIEW => tr!("视图", "View"),
        button::LS => tr!("按下左摇杆", "Left stick button"),
        button::RS => tr!("按下右摇杆", "Right stick button"),
        button::LB => tr!("LB", "Left bumper"),
        button::RB => tr!("RB", "Right bumper"),
        button::A => "A",
        button::B => "B",
        button::X => "X",
        button::Y => "Y",
        other => {
            return trf!(
                "{} 号键",
                "Button {}",
                other.saturating_sub(button::OTHER) + 1
            )
        }
    };
    name.into()
}

fn key(code: keys::Code, state: &State) -> String {
    match state.others.get(&code) {
        Some(virtual_key) => keys::other(code, *virtual_key),
        None => keys::name(code),
    }
}

/// The same at the start of a sentence.
fn keyed(code: keys::Code, state: &State) -> String {
    let name = key(code, state);
    // Some are called a key already.
    match name.starts_with("Key ") {
        true => name,
        false => trf!("{name} 键", "{name} key"),
    }
}

/// `18 毫秒`. Less than one is not nothing.
fn ms(gap: Duration) -> String {
    trf!(
        "{:.0} 毫秒",
        "{:.0} ms",
        (gap.as_secs_f32() * 1000.).max(1.)
    )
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
        1 => trf!(
            "{named}按一次，有时会出两次",
            "{named} sometimes registers twice"
        ),
        _ => trf!(
            zh: ("{named}等 {all} 个，按一次有时会出两次"),
            en: ("{named} and {} sometimes register twice", lang::count(all - 1, "other", "others"))
        ),
    };
    let (times, extra, gap) = (press.times, press.extra, ms(press.gap));
    let under = trf!(
        zh: ("按了 {times} 次，多出 {extra} 次，相隔只有 {gap}"),
        en: ("{}, {extra} extra, only {gap} apart", lang::count(times, "press", "presses"))
    );
    say(Mark::Look, title, under)
}

fn twice_row(name: String, press: &Press) -> Row {
    let (times, extra, gap) = (press.times, press.extra, ms(press.gap));
    let under = trf!(
        zh: ("按 {times} 次，多出 {extra} 次，最短相隔 {gap}"),
        en: ("{}, {extra} extra, as little as {gap} apart", lang::count(times, "press", "presses"))
    );
    row(name, under, Verdict::Look)
}

pub fn start() -> Headline {
    say(
        Mark::None,
        tr!("碰一下，就开始", "Touch a device to start"),
        tr!(
            "按任意键，点一下鼠标，或者动一动手柄",
            "Press any key, click the mouse, or use the controller"
        ),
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
    let under = tr!(
        "检测停下了，键盘已经还给电脑",
        "The test has stopped, and the keyboard works as usual again"
    );
    match (all.is_empty(), bad) {
        (true, _) => say(
            Mark::None,
            tr!("还没有测过什么", "Nothing tested yet"),
            tr!(
                "按 Enter 或「继续检测」，再碰一下设备",
                "Press Enter or click Keep Testing, and then touch a device"
            ),
        ),
        (_, 0) => say(
            Mark::Done,
            tr!("测过的都正常", "Everything you tested works"),
            under,
        ),
        (_, n) => say(
            Mark::Look,
            trf!(
                zh: ("有 {n} 个地方要注意"),
                en: ("{} to check", lang::count(n, "thing", "things"))
            ),
            under,
        ),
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
        return twice(&keyed(*code, state), press, bad.len());
    }
    match on_board(state) {
        0 if state.others.is_empty() => say(
            Mark::None,
            tr!("把每个键都按一遍", "Press every key once"),
            tr!("亮起来，就是有反应", "A key that lights up works"),
        ),
        n if n == KEYS.len() => say(
            Mark::Done,
            tr!("键盘没有问题", "Your keyboard works"),
            tr!("每个键都有反应", "Every key responds"),
        ),
        _ => say(
            Mark::None,
            tr!("按过的键都正常", "All good so far"),
            tr!(
                "把其余的键也按一遍，亮起来就是有反应",
                "Press the other keys, too. A key that lights up works"
            ),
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
        let under = trf!(
            zh: ("一直往一个方向滚，中间反了 {} 次", mouse.slips),
            en: ("It reversed {} while you scrolled one way", lang::count(mouse.slips, "time", "times"))
        );
        return say(
            Mark::Look,
            tr!("滚轮有时会往回跳", "The wheel sometimes jumps back"),
            under,
        );
    }
    let wheel = mouse.up > 0 && mouse.down > 0;
    let all = MOUSE_BUTTONS.into_iter().all(|b| mouse.buttons.seen(b));
    if all && wheel && mouse.rate.hertz().is_some() {
        return say(
            Mark::Done,
            tr!("鼠标没有问题", "Your mouse works"),
            tr!("每个键和滚轮都有反应", "Every button and the wheel respond"),
        );
    }
    if mouse.touched() {
        let under = tr!(
            "侧键和滚轮也试试，再快速移动几下",
            "Try the side buttons and the wheel, too, and then move the mouse quickly"
        );
        return say(
            Mark::None,
            tr!("到目前为止都正常", "All good so far"),
            under,
        );
    }
    say(
        Mark::None,
        tr!("每个键点几下，滚一滚", "Click each button and scroll"),
        tr!(
            "再快速移动几下，看看回报率",
            "Then move the mouse quickly to see its polling rate"
        ),
    )
}

pub const STICKS: [Text; 2] = [
    Text::new("左摇杆", "Left stick"),
    Text::new("右摇杆", "Right stick"),
];
const TRIGGERS: [Text; 2] = [
    Text::new("左扳机", "Left trigger"),
    Text::new("右扳机", "Right trigger"),
];

fn pad(pad: Option<&Pad>) -> Headline {
    let Some(pad) = pad else {
        let under = tr!(
            "插上线，或者打开它的电源，和电脑配对",
            "Plug it in, or turn it on and pair it with this PC"
        );
        return say(
            Mark::None,
            tr!("还没有接上手柄", "No controller connected"),
            under,
        );
    };
    for (stick, name) in pad.sticks.iter().zip(STICKS) {
        if let (true, Some(off)) = (stick.drifts(), stick.off()) {
            let title = trf!(
                "{name}松手后，没有回到中间",
                "{name} doesn’t return to the center"
            );
            let off = per_cent(off);
            let under = trf!(
                "停在 {off} 的位置，游戏里可能会自己走动",
                "It rests {off} off center, which can cause stick drift in games"
            );
            return say(Mark::Look, title, under);
        }
    }
    for (trigger, name) in pad.triggers.iter().zip(TRIGGERS) {
        if let (true, Some(rest)) = (trigger.sticks(), trigger.rest) {
            let title = trf!("{name}松手后，没有回到底", "{name} doesn’t release fully");
            return say(
                Mark::Look,
                title,
                trf!("还停在 {}", "It still rests at {}", per_cent(rest)),
            );
        }
    }
    let bad = pad.buttons.bad();
    if let Some((button, press)) = bad.first() {
        let name = pad_button(*button);
        // `A 键`, but `菜单键` and `3 号键`.
        let name = match *button {
            button::A..=button::Y => trf!("{name} 键", "{name} button"),
            button::LB | button::RB => trf!("{name} 键", "{name}"),
            button::MENU | button::VIEW => trf!("{name}键", "{name} button"),
            _ => name,
        };
        return twice(&name, press, bad.len());
    }
    if !pad.there {
        return say(
            Mark::None,
            tr!("手柄断开了", "Controller disconnected"),
            tr!(
                "刚才测到的还在，重新接上可以继续",
                "The results so far are kept. Reconnect it to continue"
            ),
        );
    }
    let has_stick = pad.parts.sticks.contains(&true);
    if !pad.touched() {
        let under = match pad.parts.triggers {
            true => tr!("扳机也要按到底", "Pull the triggers all the way, too"),
            false => tr!(
                "按到哪个，哪个就亮起来",
                "Each button lights up when you press it"
            ),
        };
        let title = match pad.parts.sticks {
            [true, true] => tr!(
                "每个键按一下，两个摇杆各转一圈",
                "Press each button and rotate both sticks"
            ),
            [false, false] => tr!("每个键按一下", "Press each button"),
            _ => tr!(
                "每个键按一下，摇杆转一圈",
                "Press each button and rotate the stick"
            ),
        };
        return say(Mark::None, title, under);
    }
    let sticks = (pad.sticks.iter().zip(pad.parts.sticks))
        .all(|(s, has)| !has || s.off().is_some() && s.error().is_some());
    let triggers = !pad.parts.triggers || pad.triggers.iter().all(Trigger::whole);
    if sticks && triggers && pad.all().iter().all(|b| pad.buttons.seen(*b)) {
        let under = if has_stick {
            tr!(
                "每个键都有反应，摇杆松手后会回到中间",
                "Every button responds, and the sticks return to the center"
            )
        } else {
            tr!("每个键都有反应", "Every button responds")
        };
        return say(
            Mark::Done,
            tr!("手柄没有问题", "Your controller works"),
            under,
        );
    }
    let under = match (has_stick, pad.parts.triggers) {
        (true, true) => tr!(
            "其余的键也按一下，扳机按到底，摇杆转一圈再松手",
            "Press the other buttons, pull the triggers all the way, and rotate the sticks and let go"
        ),
        (true, false) => tr!(
            "其余的键也按一下，摇杆转一圈再松手",
            "Press the other buttons, and rotate the sticks and let go"
        ),
        (false, true) => tr!(
            "其余的键也按一下，扳机按到底再松手",
            "Press the other buttons, and pull the triggers all the way and let go"
        ),
        (false, false) => tr!("其余的键也按一下", "Press the other buttons, too"),
    };
    say(
        Mark::None,
        tr!("到目前为止都正常", "All good so far"),
        under,
    )
}

/// What is written under the picture of a stick.
pub fn stick(stick: &Stick) -> String {
    match (stick.off(), stick.error()) {
        (Some(off), _) if stick.drifts() => trf!("偏了 {}", "Off by {}", per_cent(off)),
        (Some(_), Some(_)) => tr!("回中正常", "Centers fine").into(),
        (Some(_), None) => tr!("回中正常，再转一圈", "Centers fine, rotate it").into(),
        (None, Some(_)) => tr!("松开手看看", "Let go of it").into(),
        (None, None) => tr!("转一圈，再松手", "Rotate it, then let go").into(),
    }
}

pub fn battery(battery: Battery) -> Option<&'static str> {
    match battery {
        Battery::Unknown => None,
        Battery::Wired => Some(tr!("有线", "Wired")),
        Battery::Level(0) => Some(tr!("快没电了", "Almost empty")),
        Battery::Level(1) => Some(tr!("低", "Low")),
        Battery::Level(2) => Some(tr!("中", "Medium")),
        Battery::Level(_) => Some(tr!("满", "Full")),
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

/// So many of them, or so many others. English has a key for a keyboard, and a button for a pad.
fn some(n: usize, others: bool, one: &str, many: &str) -> String {
    let named = |word: &str| match others {
        true => format!("other {word}"),
        false => word.to_owned(),
    };
    let many = lang::count(n, &named(one), &named(many));
    match others {
        true => trf!("其他 {n} 个键", "{many}"),
        false => trf!("{n} 个键", "{many}"),
    }
}

fn keyboard_rows(state: &State) -> Vec<Row> {
    let bad = state.keys.bad();
    let mut rows: Vec<_> = bad
        .iter()
        .map(|(code, press)| twice_row(keyed(*code, state), press))
        .collect();
    let fine = state.keys.iter().filter(|(_, p)| p.extra == 0).count();
    if fine > 0 {
        let is_fine = |code: &keys::Code| state.keys.get(*code).is_some_and(|p| p.extra == 0);
        let names = state.others.iter().filter(|(code, _)| is_fine(code));
        let names: Vec<_> = names
            .map(|(code, virtual_key)| keys::other(*code, *virtual_key))
            .collect();
        let under = match names.is_empty() {
            true => tr!("按一次出一次", "No double presses").into(),
            false => trf!(
                "按一次出一次。图上没有的：{}",
                "No double presses. Not in the picture: {}",
                names.join(lang::comma())
            ),
        };
        rows.push(row(
            some(fine, !bad.is_empty(), "key", "keys"),
            under,
            Verdict::Works,
        ));
    }
    let left = KEYS.len() - on_board(state);
    if left > 0 {
        let under = tr!(
            "没按过不代表坏了，你的键盘也可能没有这些键。Fn 键 Windows 看不到",
            "Not pressed doesn’t mean broken, and your keyboard may not have these keys. Windows can’t detect the Fn key"
        );
        rows.push(row(
            some(left, false, "key", "keys"),
            under,
            Verdict::Untried,
        ));
    }
    rows
}

pub fn clicks(n: u32) -> String {
    trf!(zh: ("{n} 次"), en: ("{}", lang::count(n, "click", "clicks")))
}

/// How far the wheel was turned.
pub fn turned(mouse: &Mouse) -> String {
    trf!("上 {} 格，下 {} 格", "{} up, {} down", mouse.up, mouse.down)
}

fn mouse_rows(mouse: &Mouse) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut later = Vec::new();
    for button in MOUSE_BUTTONS {
        let name = mouse_button(button);
        match mouse.buttons.get(button) {
            Some(press) if press.extra > 0 => rows.push(twice_row(name.into(), press)),
            Some(press) => later.push(row(name, clicks(press.times), Verdict::Works)),
            None => later.push(row(name, "", Verdict::Untried)),
        }
    }
    let turned = turned(mouse);
    if mouse.slips > 0 {
        let under = trf!(
            zh: ("{turned}，中间反了 {} 次", mouse.slips),
            en: ("{turned}, reversed {}", lang::count(mouse.slips, "time", "times"))
        );
        rows.push(row(tr!("滚轮", "Scroll wheel"), under, Verdict::Look));
    } else if mouse.up > 0 && mouse.down > 0 {
        later.push(row(tr!("滚轮", "Scroll wheel"), turned, Verdict::Works));
    } else {
        let under = match mouse.up + mouse.down {
            0 => "",
            _ => tr!("两个方向都要滚一滚", "Scroll in both directions"),
        };
        later.push(row(tr!("滚轮", "Scroll wheel"), under, Verdict::Untried));
    }
    rows.append(&mut later);
    rows.push(match mouse.rate.hertz() {
        Some(hertz) => row(
            tr!("回报率", "Polling rate"),
            format!("{hertz} Hz"),
            Verdict::Works,
        ),
        None => row(
            tr!("回报率", "Polling rate"),
            tr!("快速移动几下", "Move the mouse quickly"),
            Verdict::Untried,
        ),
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
            .map(|e| trf!("，圆度误差 {}", ", circularity error {}", per_cent(e)))
            .unwrap_or_default();
        match stick.off() {
            Some(off) if stick.drifts() => {
                let under = trf!(
                    "松手后偏了 {}{round}",
                    "Rests {} off center{round}",
                    per_cent(off)
                );
                rows.push(row(name, under, Verdict::Look));
            }
            Some(_) => {
                later.push(row(
                    name,
                    trf!("没有测到漂移{round}", "No drift detected{round}"),
                    Verdict::Works,
                ));
            }
            None => later.push(row(
                name,
                tr!("转一圈，再松手", "Rotate it, then let go"),
                Verdict::Untried,
            )),
        }
    }
    if pad.parts.triggers {
        for (trigger, name) in pad.triggers.iter().zip(TRIGGERS) {
            if let (true, Some(rest)) = (trigger.sticks(), trigger.rest) {
                let under = trf!(
                    "松手后还停在 {}",
                    "Rests at {} when released",
                    per_cent(rest)
                );
                rows.push(row(name, under, Verdict::Look));
            } else if trigger.whole() {
                later.push(row(
                    name,
                    tr!("能从 0 到 100%", "Goes from 0 to 100%"),
                    Verdict::Works,
                ));
            } else if trigger.most > 0.02 {
                let under = trf!(
                    "最多按到 {}，再按到底试试",
                    "Reached {} at most. Try pulling it all the way",
                    per_cent(trigger.most)
                );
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
        rows.push(row(
            some(fine, !bad.is_empty(), "button", "buttons"),
            tr!("按一次出一次", "No double presses"),
            Verdict::Works,
        ));
    }
    let left: Vec<_> = (all.iter().copied())
        .filter(|b| !pad.buttons.seen(*b))
        .collect();
    if !left.is_empty() {
        let names: Vec<_> = left.iter().take(6).map(|b| pad_button(*b)).collect();
        let names = names.join(lang::comma());
        let under = match left.len() > 6 {
            true => trf!("{names} 等", "{names}, and more"),
            false => names,
        };
        rows.push(row(
            some(left.len(), false, "button", "buttons"),
            under,
            Verdict::Untried,
        ));
    }
    rows
}

/// All of it as plain text, for a message to somebody.
pub fn text(state: &State) -> String {
    let mut text = String::from(tr!("键鼠手柄检测", "Input Test"));
    let mut about = |of: Device, facts: Vec<String>| {
        let headline = headline(of, state);
        text += &trf!("\n\n【{}】{}", "\n\n[{}] {}", device(of), headline.title);
        if headline.mark == Mark::Look {
            text += &trf!("（{}）", " ({})", headline.under);
        }
        for row in rows(of, state) {
            text += &trf!("\n{}：{}", "\n{}: {}", row.name, row.verdict.word());
            if !row.under.is_empty() {
                text += &trf!("（{}）", " ({})", row.under);
            }
        }
        for fact in facts {
            text += &format!("\n{fact}");
        }
    };
    if state.keys.iter().next().is_some() {
        let most = trf!(
            "最多同时按下：{} 个键",
            "Most keys held at once: {}",
            state.most
        );
        about(Device::Keyboard, vec![most]);
    }
    if state.mouse.touched() || state.mouse.rate.hertz().is_some() {
        about(Device::Mouse, Vec::new());
    }
    if let Some(pad) = state.pad().filter(|p| p.touched()) {
        let mut facts = Vec::new();
        if let Some(hertz) = pad.rate.hertz() {
            facts.push(trf!("回报率：{hertz} Hz", "Polling rate: {hertz} Hz"));
        }
        if let Some(battery) = battery(pad.battery) {
            facts.push(trf!("电量：{battery}", "Battery: {battery}"));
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
        state.key_down(0xe030, Some(0xaf), t.after(100.));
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
