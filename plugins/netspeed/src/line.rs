//! What a person sees of the way to a server: first one sentence and the way in a few parts, then each device on it.

use crate::paint::{EDGE, FOOT, WIDE};
use crate::panel::{ms_text, Stop};
use crate::route::{Blame, Fail, Goal, Hop, Kind, Link, Route, Stretch, ROUNDS};

/// A card to be drawn. Its places are in the panel's units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub title: String,
    /// The title says that something is wrong.
    pub bad: bool,
    pub text: String,
    /// On the right of the title and of the text.
    pub corner: String,
    pub aside: String,
    pub foot: String,
    pub pills: Vec<Pill>,
    pub body: Body,
    /// A light goes along the way.
    pub moves: bool,
}

impl Card {
    /// Where each device can be pressed.
    pub fn devices(&self) -> Vec<[f32; 4]> {
        let Body::Bars { bars, .. } = &self.body else {
            return Vec::new();
        };
        let (top, high) = COLUMN;
        let place = |bar: &Bar| [bar.x - bar.wide / 2.0, top, bar.wide, high];
        bars.iter().map(place).collect()
    }
}

/// A button.
#[derive(Clone, Debug, PartialEq)]
pub struct Pill {
    pub id: &'static str,
    pub label: &'static str,
    /// Filled: Enter does it.
    pub strong: bool,
    /// Left, top, width and height.
    pub place: [f32; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Body {
    #[default]
    Nothing,
    Way {
        /// Where each place is, and its name.
        nodes: Vec<(f32, String)>,
        /// Between one and the next.
        parts: Vec<Part>,
    },
    Bars {
        bars: Vec<Bar>,
        /// What they are of: from where, to where, the name, and whether it is the bad one.
        spans: Vec<(f32, f32, &'static str, bool)>,
        chosen: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Good,
    Bad,
    /// After the bad one, which it suffers from, or where nobody answers.
    Faint,
    /// Not known yet.
    Waits,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub look: Look,
    pub text: String,
    pub name: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    /// Its middle, and how wide the place is that it has.
    pub x: f32,
    pub wide: f32,
    /// From 0 to 1. None for a device that does not answer.
    pub high: Option<f32>,
    pub look: Look,
    /// Above it. Empty where there is no room.
    pub text: String,
}

/// Top and height of what can be pressed of a device.
pub const COLUMN: (f32, f32) = (92.0, 128.0);
/// The height of a button, and the top of the one in the corner.
const PILL: f32 = 24.0;
const TOP: f32 = 26.0;
/// Of a way or of bars, on both sides.
const WAY: (f32, f32) = (62.0, 531.0);
/// Below this width there is no room for a number over every bar.
const NARROW: f32 = 25.0;
/// So many milliseconds more than the device before are worth a word.
const JUMP: f64 = 50.0;
/// The router is slow from here on, where a good one takes one to five.
const SLOW: f64 = 20.0;

enum State {
    /// With what the last round found.
    Runs(Stop, Option<Route>),
    /// And when.
    Done(Route, String),
    Failed(Fail),
    /// What was typed is no address.
    Wrong,
}

/// One check, from its beginning to what it found.
pub struct Line {
    pub goal: Goal,
    state: State,
    /// The devices are shown, and of this one what there is to say.
    chosen: Option<usize>,
    /// What came of copying it.
    copied: Option<bool>,
}

impl Line {
    pub fn begin(goal: Goal) -> (Line, Stop) {
        let stop = Stop::default();
        let line = Line {
            goal,
            state: State::Runs(stop.clone(), None),
            chosen: None,
            copied: None,
        };
        (line, stop)
    }

    pub fn wrong(typed: &str) -> Line {
        Line {
            goal: Goal::Host(typed.into()),
            state: State::Wrong,
            chosen: None,
            copied: None,
        }
    }

    pub fn running(&self) -> Option<&Stop> {
        match &self.state {
            State::Runs(stop, _) => Some(stop),
            _ => None,
        }
    }

    pub fn is_wrong(&self) -> bool {
        matches!(self.state, State::Wrong)
    }

    pub fn told(&mut self, route: &Route) {
        if let State::Runs(_, known) = &mut self.state {
            *known = Some(route.clone());
        }
    }

    /// `at` is when.
    pub fn ended(&mut self, result: Result<Route, Fail>, at: String) {
        self.state = match result {
            Ok(route) => State::Done(route, at),
            Err(fail) => State::Failed(fail),
        };
    }

    /// Whether there is one to show device by device.
    fn done(&self) -> Option<&Route> {
        match &self.state {
            State::Done(route, _) if !route.hops.is_empty() => Some(route),
            _ => None,
        }
    }

    /// Shows the devices: the one where it goes wrong first, or the last.
    pub fn unfold(&mut self) {
        let chosen = self.done().map(|route| match route.blame() {
            Blame::Here { hop, .. } => hop,
            _ => route.hops.len() - 1,
        });
        self.chosen = chosen;
        self.copied = None;
    }

    pub fn fold(&mut self) {
        self.chosen = None;
        self.copied = None;
    }

    pub fn unfolded(&self) -> bool {
        self.chosen.is_some()
    }

    pub fn choose(&mut self, hop: usize) {
        if self.chosen.is_some() && self.done().is_some_and(|route| hop < route.hops.len()) {
            self.chosen = Some(hop);
        }
    }

    pub fn copied(&mut self, copied: bool) {
        self.copied = Some(copied);
    }

    /// Where it goes, as a person calls it, in at most `most` letters.
    fn name(&self, most: usize) -> String {
        let route = match &self.state {
            State::Runs(_, route) => route.as_ref(),
            State::Done(route, _) => Some(route),
            _ => None,
        };
        let other = route.filter(|route| !route.names);
        let host = match other {
            // It goes to another one, for want of the name.
            Some(route) => route.at.to_string(),
            None if self.goal.is_own() => return "测速服务器".into(),
            None => self.goal.host().into(),
        };
        if host.chars().count() <= most {
            return host;
        }
        host.chars().take(most - 1).chain(['…']).collect()
    }

    pub fn card(&self) -> Card {
        let mut card = Card::default();
        let again = ("again", "再查一次", true);
        let mut low: Vec<(&str, &str, bool)> = Vec::new();
        match (&self.state, self.chosen) {
            (State::Done(route, _), Some(chosen)) => return self.devices(route, chosen),
            (State::Runs(_, route), _) => {
                let (round, rounds) = route.as_ref().map_or((0, ROUNDS), |r| (r.round, r.rounds));
                card.title = "正在检查线路".into();
                card.text = format!("第 {} 次，共 {rounds} 次", (round + 1).min(rounds));
                card.foot = format!("到 {}", self.name(40));
                card.body = self.way(route.as_ref(), true);
                card.moves = true;
                low.push(("halt", "停止", false));
            }
            (State::Done(route, _), None) => {
                let said = self.say(route);
                (card.title, card.text, card.foot) = (said.title, said.text, said.foot);
                card.bad = said.bad;
                if !route.hops.is_empty() {
                    card.body = self.way(Some(route), false);
                    low.push(("hops", "每一站", false));
                }
                if said.theirs {
                    low.push(("tell", self.copy_label("复制给客服"), false));
                }
                low.push(again);
            }
            (State::Failed(fail), _) => {
                let (title, text) = match fail {
                    Fail::Unknown => (
                        format!("找不到 {}", self.name(24)),
                        "检查网址有没有打错。没有连上网络时也会这样",
                    ),
                    Fail::Proxy => (
                        "查不到真正的线路".into(),
                        "代理或加速软件在这台电脑上代为应答。先关掉它再查",
                    ),
                    Fail::Stopped => ("已停止".into(), ""),
                };
                (card.title, card.text) = (title, text.into());
                card.bad = *fail != Fail::Stopped;
                low.push(again);
            }
            (State::Wrong, _) => {
                card.title = "这不像一个网址".into();
                card.text = "在上面输入，例如 github.com 或 1.1.1.1，再按 Enter".into();
            }
        }
        card.pills = row(&low);
        let wide = wide("返回测速");
        card.pills.push(Pill {
            id: "dial",
            label: "返回测速",
            strong: false,
            place: [WIDE - EDGE - wide, TOP, wide, PILL],
        });
        card
    }

    fn copy_label(&self, label: &'static str) -> &'static str {
        match self.copied {
            Some(true) => "已复制",
            Some(false) => "没有复制成功",
            None => label,
        }
    }

    fn say(&self, route: &Route) -> Said {
        let said = |title: &str, text: String, foot: &str| Said {
            title: title.into(),
            text,
            foot: foot.into(),
            bad: true,
            theirs: false,
        };
        let Some(end) = route.hops.last() else {
            return said(
                "没有任何一站回应",
                if route.open {
                    "上网是通的，只是这里的网络不让查每一站".into()
                } else {
                    "可能没有连上网络。先看看网线或 Wi-Fi".into()
                },
                "",
            );
        };
        let stretches = route.stretches();
        let has = |kind| stretches.iter().any(|s| s.kind == kind);
        let lost = |hop: &Hop| format!("{} 次丢了 {} 次", hop.asked, hop.lost());
        match route.blame() {
            Blame::Here { stretch, hop } => {
                return match stretches[stretch].kind {
                    Kind::Home => said(
                        "家里这一段有问题",
                        match route.link {
                            Link::Air => "电脑到路由器就开始丢包。靠近路由器，或改插网线再试",
                            _ => "电脑到路由器就开始丢包。检查网线，或重启路由器再试",
                        }
                        .into(),
                        "多半不是运营商的问题",
                    ),
                    Kind::Vpn => said(
                        "到 VPN 的这一段有问题",
                        "到 VPN 服务器就开始丢包。换一个节点，或关掉 VPN 再查".into(),
                        "",
                    ),
                    Kind::Line => Said {
                        theirs: true,
                        ..said(
                            "宽带线路有问题",
                            if has(Kind::Home) {
                                "家里正常，出了路由器才开始丢包。可以找运营商处理"
                            } else {
                                "一出电脑就开始丢包。检查网线，不行就找运营商处理"
                            }
                            .into(),
                            "",
                        )
                    },
                    Kind::Far | Kind::Beyond => said(
                        "外面的网络有问题",
                        if has(Kind::Home) && !has(Kind::Line) {
                            "家里正常，再往外才丢包。中途的站不回应，看不出是哪里"
                        } else if hop + 1 == route.hops.len() {
                            "到最后一站才丢包，可能是对方忙，或不理会太多询问"
                        } else {
                            "前面都正常，再往外才丢包。换个服务器，或过一会儿再试"
                        }
                        .into(),
                        "",
                    ),
                }
            }
            Blame::Unsure => {
                let text = format!("{}，还说不准是哪一段。可以再查一次", lost(end));
                return said("线路在丢包", text, "");
            }
            Blame::Nobody => {}
        }
        if !route.arrived {
            if route.open {
                return Said {
                    bad: false,
                    ..said(
                        "看不到整条线路",
                        "上网是通的，只是后面的站都不回应检查".into(),
                        "",
                    )
                };
            }
            let only_home = has(Kind::Home) && stretches.len() == 2;
            if self.goal.is_own() && only_home {
                return Said {
                    theirs: true,
                    ..said(
                        "出了路由器就不通",
                        "路由器正常，再往外没有任何回应。重启光猫，还不行就找运营商".into(),
                        "",
                    )
                };
            }
            let text = format!(
                "第 {} 站以后没有回应。很多服务器设定成不回应，不一定是断线",
                route.hops.len()
            );
            let title = "对方不回应，无法判断";
            return Said {
                bad: self.goal.is_own(),
                ..said(title, text, "")
            };
        }
        if !route.names {
            return said(
                "线路正常，但查不到网址",
                "是 DNS 的问题。重启路由器，或换一个 DNS 再试".into(),
                "",
            );
        }
        let whole = ms_text(end.ms().unwrap_or_default());
        let text = match (end.lost(), self.goal.is_own()) {
            (0, true) => format!("每一段都没有丢包，到服务器来回 {whole}"),
            (0, false) => format!("每一段都没有丢包，到 {} 来回 {whole}", self.name(32)),
            _ => format!("{}，属正常，来回 {whole}", lost(end)),
        };
        let slow = |kind, from| {
            let of = |s: &&Stretch| s.kind == kind;
            stretches.iter().find(of).and_then(|s| s.ms) >= Some(from)
        };
        let foot = if route.link == Link::Vpn {
            "正在用 VPN，查的是经过它的线路"
        } else if slow(Kind::Home, SLOW) {
            "电脑到路由器有点慢，可能是 Wi-Fi 信号不好"
        } else if slow(Kind::Far, JUMP) {
            "距离远，延迟高一些是正常的"
        } else {
            "在上面输入网址，可以查别的服务器"
        };
        Said {
            bad: false,
            ..said("线路正常", text, foot)
        }
    }

    fn way(&self, route: Option<&Route>, runs: bool) -> Body {
        let blame = match route {
            Some(route) if !runs => route.blame(),
            _ => Blame::Nobody,
        };
        let stretches = route.map_or_else(Vec::new, Route::stretches);
        let mut ends: Vec<(Kind, String, Part)> = Vec::new();
        let count = stretches.len();
        for (n, stretch) in stretches.iter().enumerate() {
            let last = n + 1 == count;
            let end = match stretch.kind {
                _ if last => self.name(17),
                Kind::Home => "路由器".into(),
                Kind::Vpn => "VPN 服务器".into(),
                Kind::Line => "运营商".into(),
                Kind::Far | Kind::Beyond => format!("第 {} 站", stretch.hops.end),
            };
            let (look, text) = match (blame, stretch.kind) {
                (_, Kind::Beyond) if runs => (Look::Waits, "…".into()),
                (_, Kind::Beyond) => (Look::Faint, "没有回应".into()),
                (Blame::Here { stretch: bad, hop }, _) if bad == n => {
                    let hop = &route.expect("it has stretches").hops[hop];
                    let text = format!("{} 次丢了 {} 次", hop.asked, hop.lost());
                    (Look::Bad, text)
                }
                (Blame::Here { stretch: bad, .. }, _) if bad < n => {
                    (Look::Faint, "跟着丢包".into())
                }
                _ => {
                    let text = match stretch.ms {
                        Some(ms) if n > 0 && ms >= 1.0 => format!("+{}", ms_text(ms)),
                        Some(ms) => ms_text(ms),
                        None => "不回应".into(),
                    };
                    (Look::Good, text)
                }
            };
            let name = match stretch.kind {
                Kind::Beyond if runs => name(Kind::Far),
                kind => name(kind),
            };
            ends.push((stretch.kind, end, Part { look, text, name }));
        }
        if ends.is_empty() {
            let waits = [
                (Kind::Home, "路由器"),
                (Kind::Line, "运营商"),
                (Kind::Far, ""),
            ];
            let server = self.name(17);
            ends = waits
                .map(|(kind, end)| {
                    let end = if end.is_empty() { &server } else { end }.to_string();
                    let part = Part {
                        look: Look::Waits,
                        text: String::new(),
                        name: name(kind),
                    };
                    (kind, end, part)
                })
                .into();
        }
        // A way that is known further takes more of the width.
        let weight = |kind: &Kind| match kind {
            Kind::Home | Kind::Vpn => 128.0,
            Kind::Line => 156.0,
            Kind::Far => 185.0,
            Kind::Beyond => 160.0,
        };
        let all: f32 = ends.iter().map(|(kind, ..)| weight(kind)).sum();
        let mut x = WAY.0;
        let mut nodes = vec![(x, "你的电脑".to_string())];
        let mut parts = Vec::new();
        for (kind, end, part) in ends {
            x += (WAY.1 - WAY.0) * weight(&kind) / all;
            nodes.push((x, end));
            parts.push(part);
        }
        Body::Way { nodes, parts }
    }

    fn devices(&self, route: &Route, chosen: usize) -> Card {
        let stretches = route.stretches();
        let blame = route.blame();
        let bad = match blame {
            Blame::Here { hop, .. } => Some(hop),
            _ => None,
        };
        let count = route.hops.len();
        let hop = &route.hops[chosen];
        let step = (WIDE - 2.0 * EDGE) / count as f32;
        let most = route.hops.iter().filter_map(Hop::ms).fold(8.0, f64::max);
        let bar = |(n, hop): (usize, &Hop)| {
            let known = step >= NARROW || n == chosen || bad == Some(n);
            let text = hop.ms().filter(|_| known).map(|ms| match ms {
                ms if ms < 1.0 => "<1".into(),
                ms => format!("{ms:.0}"),
            });
            Bar {
                x: EDGE + step * (n as f32 + 0.5),
                wide: (step - 4.0).min(58.0),
                high: hop.ms().map(|ms| (ms / most) as f32),
                look: match bad {
                    Some(bad) if bad == n => Look::Bad,
                    Some(bad) if bad < n => Look::Faint,
                    _ => Look::Good,
                },
                text: text.unwrap_or_default(),
            }
        };
        let bars = route.hops.iter().enumerate().map(bar).collect();
        let span = |(n, stretch): (usize, &Stretch)| {
            let from = EDGE + step * stretch.hops.start as f32 + 5.0;
            let to = EDGE + step * stretch.hops.end as f32 - 5.0;
            let name = match (stretch.kind, to - from) {
                (Kind::Home, wide) if wide < 30.0 => "家",
                (Kind::Line, wide) if wide < 50.0 => "宽带",
                (kind, _) => name(kind),
            };
            let is_bad = matches!(blame, Blame::Here { stretch, .. } if stretch == n);
            (from, to, name, is_bad)
        };
        let known = stretches.iter().enumerate();
        let known = known.filter(|(_, s)| !s.hops.is_empty());
        let spans = known.map(span).collect();
        let who = hop.who.map(|at| at.to_string()).unwrap_or_default();
        // An address of the new kind is as long as half the card.
        let long = who.len() > 15;
        let foot = if long {
            who.as_str()
        } else {
            "柱子越高越慢，单位 ms"
        };
        Card {
            title: self.device(route, &stretches, chosen, 26),
            bad: bad == Some(chosen),
            text: device_says(route, bad, chosen),
            corner: format!("第 {} 站，共 {count} 站", chosen + 1),
            foot: foot.into(),
            aside: if long { String::new() } else { who },
            pills: row(&[
                ("tell", self.copy_label("复制全部"), false),
                ("shut", "返回", true),
            ]),
            body: Body::Bars {
                bars,
                spans,
                chosen,
            },
            moves: false,
        }
    }

    fn device(&self, route: &Route, stretches: &[Stretch], n: usize, most: usize) -> String {
        let stretch = stretches.iter().find(|s| s.hops.contains(&n));
        let last = stretch.is_some_and(|s| s.hops.end == n + 1);
        match stretch.map(|s| s.kind) {
            _ if route.hops[n].who.is_none() => "这一站不回应".into(),
            _ if route.arrived && n + 1 == route.hops.len() => self.name(most),
            Some(Kind::Home) => "路由器".into(),
            Some(Kind::Vpn) => "VPN 服务器".into(),
            Some(Kind::Line) if last => "运营商".into(),
            _ => "网络设备".into(),
        }
    }

    /// For somebody else to read: when it was, what was found, and each device.
    pub fn copy(&self) -> Option<String> {
        let route = self.done()?;
        let State::Done(_, at) = &self.state else {
            return None;
        };
        let said = self.say(route);
        let host = self.goal.host();
        let to = match route.at.to_string() {
            _ if !route.names => route.at.to_string(),
            ip if ip == host => ip,
            ip => format!("{host}（{ip}）"),
        };
        let mut lines = vec![
            format!("检查线路 {at}，到 {to}"),
            format!("{}：{}", said.title, said.text),
        ];
        let stretches = route.stretches();
        for (n, hop) in route.hops.iter().enumerate() {
            let name = self.device(route, &stretches, n, 255);
            lines.push(match (hop.who, hop.ms()) {
                (Some(who), Some(ms)) => format!(
                    "{}　{name}　{who}　{}　{}",
                    n + 1,
                    ms_text(ms),
                    answered(hop)
                ),
                _ => format!("{}　不回应", n + 1),
            });
        }
        if !route.arrived {
            lines.push("再往后没有回应".into());
        }
        Some(lines.join("\r\n"))
    }
}

struct Said {
    title: String,
    text: String,
    foot: String,
    bad: bool,
    /// The provider has to do something about it.
    theirs: bool,
}

fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Home => "家里",
        Kind::Vpn => "VPN",
        Kind::Line => "宽带线路",
        Kind::Far => "外面的网络",
        Kind::Beyond => "再往外",
    }
}

fn answered(hop: &Hop) -> String {
    match hop.lost() {
        0 => format!("{} 次都有回应", hop.asked),
        lost => format!("{} 次丢了 {lost} 次", hop.asked),
    }
}

/// `bad` is the device where the loss begins.
fn device_says(route: &Route, bad: Option<usize>, n: usize) -> String {
    let hop = &route.hops[n];
    let Some(ms) = hop.ms() else {
        return "很多设备设定成不回应，不影响上网".into();
    };
    let (took, answered) = (ms_text(ms), answered(hop));
    match bad {
        Some(bad) if bad == n => return format!("从这里开始丢包，{answered}，来回 {took}"),
        Some(bad) if bad < n && hop.lost() > 0 => {
            return format!("跟着前面丢包，{answered}，来回 {took}")
        }
        _ => {}
    }
    let well_after = |hop: &&Hop| hop.ms().is_some() && hop.lost() * 10 <= hop.asked;
    if hop.lost() * 10 > hop.asked && route.hops[n + 1..].iter().any(|h| well_after(&h)) {
        return format!("{answered}，但后面正常：它只是不常回应，不影响上网");
    }
    let before = route.hops[..n].iter().rev().find_map(Hop::ms);
    // What comes after is as far, or it was only slow to answer.
    let stays = route.hops[n..]
        .iter()
        .filter_map(Hop::ms)
        .all(|after| before.is_some_and(|before| after - before >= JUMP));
    match before {
        Some(before) if stays => {
            let more = ms_text(ms - before);
            format!("来回 {took}，比上一站慢了 {more}，多半是距离远")
        }
        _ => format!("来回 {took}，{answered}"),
    }
}

/// How wide a button with this on it is.
fn wide(label: &str) -> f32 {
    12.0 * label.chars().count() as f32 + 26.0
}

/// Buttons in the last line, to its right end.
fn row(labels: &[(&'static str, &'static str, bool)]) -> Vec<Pill> {
    let mut right = WIDE - EDGE;
    let mut pills: Vec<Pill> = labels
        .iter()
        .rev()
        .map(|&(id, label, strong)| {
            let wide = wide(label);
            let place = [right - wide, FOOT - PILL / 2.0, wide, PILL];
            right -= wide + 8.0;
            Pill {
                id,
                label,
                strong,
                place,
            }
        })
        .collect();
    pills.reverse();
    pills
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::route::ROUNDS;

    /// Made up: nobody's addresses.
    pub fn usual(lost: [u32; 6]) -> Route {
        let who = [
            ("192.168.1.1", 0.7),
            ("203.0.113.1", 2.0),
            ("203.0.113.38", 2.1),
            ("", 0.0),
            ("198.51.100.9", 6.0),
            ("192.0.2.80", 5.1),
        ];
        let hop = |((who, ms), lost): (&(&str, f64), u32)| Hop {
            who: who.parse().ok(),
            took: match who.is_empty() {
                true => Vec::new(),
                false => vec![*ms; (ROUNDS - lost) as usize],
            },
            asked: ROUNDS,
        };
        Route {
            at: "192.0.2.80".parse().unwrap(),
            link: Link::Wire,
            names: true,
            hops: who.iter().zip(lost).map(hop).collect(),
            arrived: true,
            open: false,
            round: ROUNDS,
            rounds: ROUNDS,
        }
    }

    pub fn own() -> Goal {
        Goal::Own("speed.cloudflare.com".into(), None)
    }

    fn done(goal: Goal, route: Route) -> Line {
        let (mut line, _) = Line::begin(goal);
        line.ended(Ok(route), "01-01 15:20".into());
        line
    }

    fn looks(line: &Line) -> Vec<(Look, String, &'static str)> {
        match line.card().body {
            Body::Way { parts, .. } => parts
                .into_iter()
                .map(|p| (p.look, p.text, p.name))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn ids(line: &Line) -> Vec<&'static str> {
        line.card().pills.iter().map(|p| p.id).collect()
    }

    fn names(line: &Line) -> Vec<String> {
        match line.card().body {
            Body::Way { nodes, .. } => nodes.into_iter().map(|n| n.1).collect(),
            _ => Vec::new(),
        }
    }

    /// No text and no button lies on another: the left ones end before the right ones begin.
    fn fits(card: &Card) {
        let long = |text: &str, size: f32| -> f32 {
            let of = |c: char| if c.is_ascii() { 0.56 } else { 1.0 };
            text.chars().map(of).sum::<f32>() * size
        };
        let room = WIDE - 2.0 * EDGE;
        let low = card.pills.iter().filter(|p| p.place[1] > 200.0);
        let left = low.map(|p| p.place[0]).fold(WIDE - EDGE, f32::min);
        assert!(EDGE + long(&card.foot, 12.0) < left, "{card:?}");
        assert!(
            long(&card.text, 13.0) + long(&card.aside, 12.5) < room,
            "{card:?}"
        );
        let corner = long(&card.corner, 13.0).max(if card.corner.is_empty() { 74.0 } else { 0.0 });
        assert!(long(&card.title, 25.0) + corner < room, "{card:?}");
    }

    #[test]
    fn a_good_line_is_one_sentence_and_three_parts() {
        let line = done(own(), usual([0; 6]));
        let card = line.card();
        assert_eq!((card.title.as_str(), card.bad), ("线路正常", false));
        assert_eq!(card.text, "每一段都没有丢包，到服务器来回 5 ms");
        assert_eq!(
            looks(&line),
            [
                (Look::Good, "<1 ms".into(), "家里"),
                (Look::Good, "+1 ms".into(), "宽带线路"),
                (Look::Good, "+3 ms".into(), "外面的网络"),
            ]
        );
        assert_eq!(names(&line), ["你的电脑", "路由器", "运营商", "测速服务器"]);
        assert_eq!(ids(&line), ["hops", "again", "dial"]);
        let typed = done(Goal::Host("github.com".into()), usual([0, 0, 0, 0, 0, 1]));
        assert_eq!(typed.card().text, "10 次丢了 1 次，属正常，来回 5 ms");
        assert_eq!(names(&typed)[3], "github.com");
    }

    #[test]
    fn the_part_where_it_goes_wrong_is_red_and_what_to_do_is_said() {
        let bad = |lost, link| {
            let route = Route {
                link,
                ..usual(lost)
            };
            let line = done(own(), route);
            let card = line.card();
            assert!(card.bad);
            let looks = looks(&line).into_iter().map(|l| l.0).collect::<Vec<_>>();
            (card.title, card.text, looks, ids(&line))
        };
        let (b, f, g) = (Look::Bad, Look::Faint, Look::Good);
        let (title, text, looks, ids) = bad([3, 3, 4, 0, 3, 3], Link::Air);
        assert_eq!((title.as_str(), looks), ("家里这一段有问题", vec![b, f, f]));
        assert!(text.contains("靠近路由器") && !ids.contains(&"tell"));
        assert!(bad([3, 3, 4, 0, 3, 3], Link::Wire).1.contains("检查网线"));
        let (title, _, looks, ids) = bad([0, 4, 4, 0, 4, 4], Link::Wire);
        assert_eq!((title.as_str(), looks), ("宽带线路有问题", vec![g, b, f]));
        assert!(ids.contains(&"tell"));
        let (title, text, looks, _) = bad([0, 0, 0, 0, 0, 5], Link::Wire);
        assert_eq!((title.as_str(), looks), ("外面的网络有问题", vec![g, g, b]));
        assert!(text.contains("最后一站"));
        let (title, text, looks, _) = bad([1, 2, 1, 0, 2, 2], Link::Wire);
        assert_eq!((title.as_str(), looks), ("线路在丢包", vec![g, g, g]));
        assert!(text.contains("10 次丢了 2 次") && text.contains("说不准"));
    }

    #[test]
    fn where_it_does_not_arrive_no_more_is_said_than_is_known() {
        let short = |goal: Goal, hops: usize, open| {
            let mut route = usual([0; 6]);
            route.hops.truncate(hops);
            (route.arrived, route.open) = (false, open);
            let line = done(goal, route);
            fits(&line.card());
            (line.card().title, line.card().bad, line)
        };
        let host = || Goal::Host("example.com".into());
        let (title, bad, line) = short(own(), 1, false);
        assert_eq!((title.as_str(), bad), ("出了路由器就不通", true));
        assert_eq!(ids(&line), ["hops", "tell", "again", "dial"]);
        assert_eq!(looks(&line)[1], (Look::Faint, "没有回应".into(), "再往外"));
        // The network does not let it through, and is well.
        let (title, bad, _) = short(own(), 1, true);
        assert_eq!((title.as_str(), bad), ("看不到整条线路", false));
        let (title, bad, _) = short(host(), 5, false);
        assert_eq!((title.as_str(), bad), ("对方不回应，无法判断", false));
        let (title, _, line) = short(own(), 0, false);
        assert_eq!(title, "没有任何一站回应");
        // There is nothing to unfold or to copy.
        assert_eq!((ids(&line), line.copy()), (vec!["again", "dial"], None));
        let nameless = Route {
            names: false,
            ..usual([0; 6])
        };
        let line = done(own(), nameless);
        // That is another server, and it is called by its address.
        assert_eq!(names(&line)[3], "192.0.2.80");
        assert!(line
            .copy()
            .unwrap()
            .ends_with("6　192.0.2.80　192.0.2.80　5 ms　10 次都有回应"));
        let card = line.card();
        assert_eq!(
            (card.title.as_str(), card.bad),
            ("线路正常，但查不到网址", true)
        );
    }

    #[test]
    fn it_is_shown_as_it_goes() {
        let (mut line, stop) = Line::begin(own());
        let card = line.card();
        assert!(card.moves && card.text == "第 1 次，共 10 次");
        assert_eq!(looks(&line).len(), 3);
        assert_eq!(ids(&line), ["halt", "dial"]);
        // So far the end has not answered.
        let mut route = usual([0; 6]);
        route.hops.truncate(3);
        (route.arrived, route.round) = (false, 3);
        line.told(&route);
        assert_eq!(line.card().text, "第 4 次，共 10 次");
        let last = looks(&line).pop().unwrap();
        assert_eq!(last, (Look::Waits, "…".into(), "外面的网络"));
        // Nothing is blamed before it is over.
        line.told(&usual([3, 3, 4, 0, 3, 3]));
        assert!(looks(&line).iter().all(|l| l.0 == Look::Good));
        assert!(line
            .running()
            .is_some_and(|s| std::sync::Arc::ptr_eq(s, &stop)));
        line.ended(Err(Fail::Stopped), String::new());
        assert!(line.running().is_none() && !line.card().moves);
    }

    #[test]
    fn each_device_has_a_bar_and_something_to_say() {
        let mut line = done(own(), usual([0, 4, 4, 0, 4, 4]));
        line.choose(2);
        assert!(!line.unfolded());
        line.unfold();
        // It opens where it goes wrong.
        let card = line.card();
        assert_eq!((card.title.as_str(), card.bad), ("运营商", true));
        assert_eq!(card.text, "从这里开始丢包，10 次丢了 4 次，来回 2 ms");
        assert_eq!(
            (card.corner.as_str(), card.aside.as_str()),
            ("第 2 站，共 6 站", "203.0.113.1")
        );
        assert_eq!(card.devices().len(), 6);
        let mut says = |n| {
            line.choose(n);
            let card = line.card();
            fits(&card);
            (card.title, card.text)
        };
        assert_eq!(
            says(0),
            ("路由器".into(), "来回 <1 ms，10 次都有回应".into())
        );
        assert_eq!(says(3).0, "这一站不回应");
        assert_eq!(says(5).0, "测速服务器");
        assert!(says(5).1.starts_with("跟着前面丢包"));
        // One that there is not changes nothing.
        assert_eq!(says(9).0, "测速服务器");
        line.fold();
        assert!(!line.unfolded());
        let mut busy = done(own(), usual([6, 0, 0, 0, 0, 0]));
        busy.unfold();
        busy.choose(0);
        assert!(busy.card().text.contains("不影响上网"));
        let mut route = usual([0; 6]);
        route.hops[4].took = vec![120.0; 10];
        route.hops[5].took = vec![118.0; 10];
        let mut far = done(own(), route);
        assert_eq!(far.card().foot, "距离远，延迟高一些是正常的");
        far.unfold();
        far.choose(4);
        assert!(far.card().text.contains("比上一站慢了 118 ms"));
    }

    #[test]
    fn the_longest_texts_fit() {
        let mut route = usual([0; 6]);
        let six = "2001:db8:1234:5678:9abc:def0:1234:5678";
        route.hops[1].who = six.parse().ok();
        route.hops[1].took.truncate(3);
        let long = Goal::Host(format!("{}.example.com", "a".repeat(60)));
        let mut line = done(long.clone(), route.clone());
        fits(&line.card());
        line.unfold();
        for n in 0..6 {
            line.choose(n);
            fits(&line.card());
        }
        // As many devices as there can be, and all can be pressed.
        route.hops = vec![route.hops[0].clone(); crate::route::MOST.into()];
        let mut line = done(long.clone(), route);
        line.unfold();
        let card = line.card();
        assert!(card.devices().iter().all(|[.., wide, _]| *wide > 12.0));
        fits(&card);
        for fail in [Fail::Unknown, Fail::Proxy, Fail::Stopped] {
            let (mut line, _) = Line::begin(long.clone());
            fits(&line.card());
            line.ended(Err(fail), String::new());
            fits(&line.card());
        }
        fits(&Line::wrong("x").card());
        for lost in [
            [3, 3, 4, 0, 3, 3],
            [0, 4, 4, 0, 4, 4],
            [0, 0, 0, 0, 0, 5],
            [1, 2, 1, 0, 2, 2],
        ] {
            fits(&done(long.clone(), usual(lost)).card());
        }
    }

    #[test]
    fn it_is_copied_for_somebody_else() {
        let line = done(own(), usual([0, 4, 4, 0, 4, 4]));
        let text = line.copy().unwrap();
        let lines: Vec<&str> = text.split("\r\n").collect();
        assert_eq!(
            lines[0],
            "检查线路 01-01 15:20，到 speed.cloudflare.com（192.0.2.80）"
        );
        assert_eq!(
            lines[1],
            "宽带线路有问题：家里正常，出了路由器才开始丢包。可以找运营商处理"
        );
        assert_eq!(lines[2], "1　路由器　192.168.1.1　<1 ms　10 次都有回应");
        assert_eq!(lines[5], "4　不回应");
        assert_eq!(lines[7], "6　测速服务器　192.0.2.80　5 ms　10 次丢了 4 次");
        assert_eq!(lines.len(), 8);
    }
}
