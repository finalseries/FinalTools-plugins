//! What a person sees of the way to a server: first one sentence and the way in a few parts, then each device on it.

use lang::{tr, trf, Lang, Text};

use crate::paint::{EDGE, FOOT, WIDE};
use crate::panel::{at as when, ms_text, Stop};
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
const ROUTER: Text = Text::new("路由器", "Router");
const PROVIDER: Text = Text::new("运营商", "Internet provider");
const SILENT: Text = Text::new("不回应", "No reply");

/// The router is slow from here on, where a good one takes one to five.
const SLOW: f64 = 20.0;

enum State {
    /// With what the last round found.
    Runs(Stop, Option<Route>),
    /// And when, as it is kept: `01-01 15:20`.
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

    /// The way to show device by device, if there is one, and when it was found.
    fn done(&self) -> Option<(&Route, &str)> {
        match &self.state {
            State::Done(route, at) if !route.hops.is_empty() => Some((route, at)),
            _ => None,
        }
    }

    /// Shows the devices: the one where it goes wrong first, or the last.
    pub fn unfold(&mut self) {
        let chosen = self.done().map(|(route, _)| match route.blame() {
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
        if self.chosen.is_some() && self.done().is_some_and(|(route, _)| hop < route.hops.len()) {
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
            None if self.goal.is_own() => return tr!("测速服务器", "Test server").into(),
            None => self.goal.host().into(),
        };
        if host.chars().count() <= most {
            return host;
        }
        host.chars().take(most - 1).chain(['…']).collect()
    }

    pub fn card(&self) -> Card {
        let mut card = Card::default();
        let again = ("again", tr!("再查一次", "Check Again"), true);
        let mut low: Vec<(&'static str, &'static str, bool)> = Vec::new();
        match (&self.state, self.chosen) {
            (State::Done(route, _), Some(chosen)) => return self.devices(route, chosen),
            (State::Runs(_, route), _) => {
                let (round, rounds) = route.as_ref().map_or((0, ROUNDS), |r| (r.round, r.rounds));
                card.title = tr!("正在检查线路", "Checking connection…").into();
                let round = (round + 1).min(rounds);
                card.text = trf!("第 {round} 次，共 {rounds} 次", "Round {round} of {rounds}");
                card.foot = trf!("到 {}", "Destination: {}", self.name(40));
                card.body = self.way(route.as_ref(), true);
                card.moves = true;
                low.push(("halt", tr!("停止", "Stop"), false));
            }
            (State::Done(route, _), None) => {
                let said = self.say(route);
                (card.title, card.text, card.foot) = (said.title, said.text, said.foot);
                card.bad = said.bad;
                if !route.hops.is_empty() {
                    card.body = self.way(Some(route), false);
                    low.push(("hops", tr!("每一站", "Hops"), false));
                }
                if said.theirs {
                    let label = tr!("复制给客服", "Copy for Support");
                    low.push(("tell", self.copy_label(label), false));
                }
                low.push(again);
            }
            (State::Failed(fail), _) => {
                let (title, text) = match fail {
                    Fail::Unknown => (
                        trf!(
                            zh: ("找不到 {}", self.name(24)),
                            en: ("Can’t find {}", self.name(20))
                        ),
                        tr!(
                            "检查网址有没有打错。没有连上网络时也会这样",
                            "Check the address for typos. You also see this when this PC is offline"
                        ),
                    ),
                    Fail::Proxy => (
                        tr!("查不到真正的线路", "Can’t see the real route").into(),
                        tr!(
                            "代理或加速软件在这台电脑上代为应答。先关掉它再查",
                            "A proxy or accelerator app on this PC replies instead. Turn it off, then check again"
                        ),
                    ),
                    Fail::Stopped => (tr!("已停止", "Stopped").into(), ""),
                };
                (card.title, card.text) = (title, text.into());
                card.bad = *fail != Fail::Stopped;
                low.push(again);
            }
            (State::Wrong, _) => {
                card.title = tr!("这不像一个网址", "That doesn’t look like an address").into();
                card.text = tr!(
                    "在上面输入，例如 github.com 或 1.1.1.1，再按 Enter",
                    "Type one above, such as github.com or 1.1.1.1, then press Enter"
                )
                .into();
            }
        }
        card.pills = row(&low);
        let label = tr!("返回测速", "Back to Speed Test");
        let wide = wide(label);
        card.pills.push(Pill {
            id: "dial",
            label,
            strong: false,
            place: [WIDE - EDGE - wide, TOP, wide, PILL],
        });
        card
    }

    fn copy_label(&self, label: &'static str) -> &'static str {
        match self.copied {
            Some(true) => tr!("已复制", "Copied"),
            Some(false) => tr!("没有复制成功", "Couldn’t Copy"),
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
                tr!("没有任何一站回应", "No hop replied"),
                if route.open {
                    tr!(
                        "上网是通的，只是这里的网络不让查每一站",
                        "The internet works, but this network doesn’t let hops be checked"
                    )
                } else {
                    tr!(
                        "可能没有连上网络。先看看网线或 Wi-Fi",
                        "This PC may be offline. Check the network cable or Wi-Fi first"
                    )
                }
                .into(),
                "",
            );
        };
        let stretches = route.stretches();
        let has = |kind| stretches.iter().any(|s| s.kind == kind);
        match route.blame() {
            Blame::Here { stretch, hop } => {
                return match stretches[stretch].kind {
                    Kind::Home => said(
                        tr!("家里这一段有问题", "Problem on your home network"),
                        match route.link {
                            Link::Air => tr!(
                                "电脑到路由器就开始丢包。靠近路由器，或改插网线再试",
                                "Packets get lost on the way to the router. Move closer to it or use a cable, then try again"
                            ),
                            _ => tr!(
                                "电脑到路由器就开始丢包。检查网线，或重启路由器再试",
                                "Packets get lost on the way to the router. Check the cable or restart the router, then try again"
                            ),
                        }
                        .into(),
                        tr!("多半不是运营商的问题", "It’s probably not your internet provider"),
                    ),
                    Kind::Vpn => said(
                        tr!("到 VPN 的这一段有问题", "Problem on the way to the VPN"),
                        tr!(
                            "到 VPN 服务器就开始丢包。换一个节点，或关掉 VPN 再查",
                            "Packets get lost before the VPN server. Switch servers, or turn off the VPN and check again"
                        )
                        .into(),
                        "",
                    ),
                    Kind::Line => Said {
                        theirs: true,
                        ..said(
                            tr!("宽带线路有问题", "Problem on your internet line"),
                            if has(Kind::Home) {
                                tr!(
                                    "家里正常，出了路由器才开始丢包。可以找运营商处理",
                                    "Your home network is fine. Packets get lost after the router. Contact your internet provider"
                                )
                            } else {
                                tr!(
                                    "一出电脑就开始丢包。检查网线，不行就找运营商处理",
                                    "Packets get lost right after this PC. Check the cable. If that doesn’t help, contact your provider"
                                )
                            }
                            .into(),
                            "",
                        )
                    },
                    Kind::Far | Kind::Beyond => said(
                        tr!("外面的网络有问题", "Problem on the wider internet"),
                        if has(Kind::Home) && !has(Kind::Line) {
                            tr!(
                                "家里正常，再往外才丢包。中途的站不回应，看不出是哪里",
                                "Your home network is fine. Packets get lost farther out, but silent hops hide where"
                            )
                        } else if hop + 1 == route.hops.len() {
                            tr!(
                                "到最后一站才丢包，可能是对方忙，或不理会太多询问",
                                "Only the last hop loses packets. It may be busy, or ignore frequent checks"
                            )
                        } else {
                            tr!(
                                "前面都正常，再往外才丢包。换个服务器，或过一会儿再试",
                                "Packets get lost only farther out. Use another server, or try again later"
                            )
                        }
                        .into(),
                        "",
                    ),
                }
            }
            Blame::Unsure => {
                let text = trf!(
                    "{} 次丢了 {} 次，还说不准是哪一段。可以再查一次",
                    "{1} of {0} packets were lost, but it isn’t clear where yet. You can check again",
                    end.asked,
                    end.lost()
                );
                return said(tr!("线路在丢包", "Packets are getting lost"), text, "");
            }
            Blame::Nobody => {}
        }
        if !route.arrived {
            if route.open {
                return Said {
                    bad: false,
                    ..said(
                        tr!("看不到整条线路", "Can’t see the whole route"),
                        tr!(
                            "上网是通的，只是后面的站都不回应检查",
                            "The internet works, but the hops farther out don’t reply to checks"
                        )
                        .into(),
                        "",
                    )
                };
            }
            let only_home = has(Kind::Home) && stretches.len() == 2;
            if self.goal.is_own() && only_home {
                return Said {
                    theirs: true,
                    ..said(
                        tr!("出了路由器就不通", "No reply past the router"),
                        tr!(
                            "路由器正常，再往外没有任何回应。重启光猫，还不行就找运营商",
                            "The router is fine. Restart the modem. If that doesn’t help, contact your internet provider"
                        )
                        .into(),
                        "",
                    )
                };
            }
            let text = trf!(
                "第 {} 站以后没有回应。很多服务器设定成不回应，不一定是断线",
                "No reply after hop {}. Many servers are set not to reply, so this may not be an outage",
                route.hops.len()
            );
            let title = tr!("对方不回应，无法判断", "No reply. Can’t tell why");
            return Said {
                bad: self.goal.is_own(),
                ..said(title, text, "")
            };
        }
        if !route.names {
            return said(
                tr!("线路正常，但查不到网址", "Can’t look up web addresses"),
                tr!(
                    "是 DNS 的问题。重启路由器，或换一个 DNS 再试",
                    "The connection is fine, but DNS isn’t. Restart the router, or try another DNS server"
                )
                .into(),
                "",
            );
        }
        let whole = ms_text(end.ms().unwrap_or_default());
        let text = match (end.lost(), self.goal.is_own()) {
            (0, true) => trf!(
                "每一段都没有丢包，到服务器来回 {whole}",
                "No packet loss anywhere. Round trip to the server: {whole}"
            ),
            (0, false) => trf!(
                "每一段都没有丢包，到 {} 来回 {whole}",
                "No packet loss anywhere. Round trip to {}: {whole}",
                self.name(32)
            ),
            (lost, _) => trf!(
                "{} 次丢了 {lost} 次，属正常，来回 {whole}",
                "{lost} of {} packets lost, which is normal. Round trip: {whole}",
                end.asked
            ),
        };
        let slow = |kind, from| {
            let of = |s: &&Stretch| s.kind == kind;
            stretches.iter().find(of).and_then(|s| s.ms) >= Some(from)
        };
        let foot = if route.link == Link::Vpn {
            tr!(
                "正在用 VPN，查的是经过它的线路",
                "You’re using a VPN, so this is the route through it"
            )
        } else if slow(Kind::Home, SLOW) {
            tr!(
                "电脑到路由器有点慢，可能是 Wi-Fi 信号不好",
                "The link to the router is a bit slow. The Wi-Fi signal may be weak"
            )
        } else if slow(Kind::Far, JUMP) {
            tr!(
                "距离远，延迟高一些是正常的",
                "Higher latency is normal over a long distance"
            )
        } else {
            tr!(
                "在上面输入网址，可以查别的服务器",
                "To check another server, type its address above"
            )
        };
        Said {
            bad: false,
            ..said(tr!("线路正常", "Your connection is fine"), text, foot)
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
                Kind::Home => ROUTER.into(),
                Kind::Vpn => tr!("VPN 服务器", "VPN server").into(),
                Kind::Line => PROVIDER.into(),
                Kind::Far | Kind::Beyond => trf!("第 {} 站", "Hop {}", stretch.hops.end),
            };
            let (look, text) = match (blame, stretch.kind) {
                (_, Kind::Beyond) if runs => (Look::Waits, "…".into()),
                (_, Kind::Beyond) => (Look::Faint, tr!("没有回应", "No reply").into()),
                (Blame::Here { stretch: bad, hop }, _) if bad == n => {
                    let hop = &route.expect("it has stretches").hops[hop];
                    (Look::Bad, lost(hop))
                }
                (Blame::Here { stretch: bad, .. }, _) if bad < n => {
                    (Look::Faint, tr!("跟着丢包", "Loss continues").into())
                }
                _ => {
                    let text = match stretch.ms {
                        Some(ms) if n > 0 && ms >= 1.0 => format!("+{}", ms_text(ms)),
                        Some(ms) => ms_text(ms),
                        None => SILENT.into(),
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
                (Kind::Home, ROUTER.s()),
                (Kind::Line, PROVIDER.s()),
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
        let mut nodes = vec![(x, tr!("你的电脑", "Your PC").to_string())];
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
        // Below this width there is no room for the whole name of the provider's line, and two names whose middles are
        // nearer than this touch.
        let (short, apart) = match lang::current() {
            Lang::Zh => (50.0, 18.0),
            Lang::En => (74.0, 30.0),
        };
        let span = |(n, stretch): (usize, &Stretch)| {
            let from = EDGE + step * stretch.hops.start as f32 + 5.0;
            let to = EDGE + step * stretch.hops.end as f32 - 5.0;
            let name = match (stretch.kind, to - from) {
                (Kind::Home, wide) if wide < 30.0 => tr!("家", "Home"),
                (Kind::Line, wide) if wide < short => tr!("宽带", "Line"),
                (Kind::Far, wide) if wide < 80.0 => tr!("外面的网络", "Internet"),
                (kind, _) => name(kind),
            };
            let is_bad = matches!(blame, Blame::Here { stretch, .. } if stretch == n);
            (from, to, name, is_bad)
        };
        let known = stretches.iter().enumerate();
        let known = known.filter(|(_, s)| !s.hops.is_empty());
        let mut spans: Vec<_> = known.map(span).collect();
        for n in 1..spans.len() {
            let middle = |n: usize| (spans[n].0 + spans[n].1) / 2.0;
            if middle(n) - middle(n - 1) < apart {
                // The bad one keeps its name.
                let gone = if spans[n].3 { n - 1 } else { n };
                spans[gone].2 = "";
            }
        }
        let who = hop.who.map(|at| at.to_string()).unwrap_or_default();
        // An address of the new kind is as long as half the card.
        let long = who.len() > 15;
        let foot = if long {
            who.as_str()
        } else {
            tr!("柱子越高越慢，单位 ms", "Taller bars are slower (ms)")
        };
        Card {
            title: self.device(route, &stretches, chosen, 26),
            bad: bad == Some(chosen),
            text: device_says(route, bad, chosen),
            corner: trf!("第 {} 站，共 {count} 站", "Hop {} of {count}", chosen + 1),
            foot: foot.into(),
            aside: if long { String::new() } else { who },
            pills: row(&[
                ("tell", self.copy_label(tr!("复制全部", "Copy All")), false),
                ("shut", tr!("返回", "Back"), true),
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
            _ if route.hops[n].who.is_none() => {
                tr!("这一站不回应", "This hop doesn’t reply").into()
            }
            _ if route.arrived && n + 1 == route.hops.len() => self.name(most),
            Some(Kind::Home) => ROUTER.into(),
            Some(Kind::Vpn) => tr!("VPN 服务器", "VPN server").into(),
            Some(Kind::Line) if last => PROVIDER.into(),
            _ => tr!("网络设备", "Network device").into(),
        }
    }

    /// For somebody else to read: when it was, what was found, and each device.
    pub fn copy(&self) -> Option<String> {
        let (route, at) = self.done()?;
        let said = self.say(route);
        let host = self.goal.host();
        let to = match route.at.to_string() {
            _ if !route.names => route.at.to_string(),
            ip if ip == host => ip,
            ip => trf!("{host}（{ip}）", "{host} ({ip})"),
        };
        let mut lines = vec![
            trf!(
                "检查线路 {}，到 {to}",
                "Connection check, {}, to {to}",
                when(at)
            ),
            trf!("{}：{}", "{}. {}", said.title, said.text),
        ];
        let stretches = route.stretches();
        // Between two things in a line.
        let gap = tr!("　", "  ");
        for (n, hop) in route.hops.iter().enumerate() {
            let name = self.device(route, &stretches, n, 255);
            lines.push(match (hop.who, hop.ms()) {
                (Some(who), Some(ms)) => {
                    let (number, who) = ((n + 1).to_string(), who.to_string());
                    [number, name, who, ms_text(ms), answered(hop)].join(gap)
                }
                _ => format!("{}{gap}{SILENT}", n + 1),
            });
        }
        if !route.arrived {
            lines.push(tr!("再往后没有回应", "No reply after that").into());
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
        Kind::Home => tr!("家里", "Home"),
        Kind::Vpn => "VPN",
        Kind::Line => tr!("宽带线路", "Internet line"),
        Kind::Far => tr!("外面的网络", "Wider internet"),
        Kind::Beyond => tr!("再往外", "Farther out"),
    }
}

fn lost(hop: &Hop) -> String {
    trf!("{} 次丢了 {} 次", "{1} of {0} lost", hop.asked, hop.lost())
}

fn answered(hop: &Hop) -> String {
    match hop.lost() {
        0 => trf!("{0} 次都有回应", "{0} of {0} replied", hop.asked),
        _ => lost(hop),
    }
}

/// `bad` is the device where the loss begins.
fn device_says(route: &Route, bad: Option<usize>, n: usize) -> String {
    let hop = &route.hops[n];
    let Some(ms) = hop.ms() else {
        return tr!(
            "很多设备设定成不回应，不影响上网",
            "Many devices are set not to reply. Your connection isn’t affected"
        )
        .into();
    };
    let (took, answered) = (ms_text(ms), answered(hop));
    match bad {
        Some(bad) if bad == n => {
            return trf!(
                "从这里开始丢包，{answered}，来回 {took}",
                "Packet loss starts here: {answered}. Round trip: {took}"
            )
        }
        Some(bad) if bad < n && hop.lost() > 0 => {
            return trf!(
                "跟着前面丢包，{answered}，来回 {took}",
                "Loss continues from before: {answered}. Round trip: {took}"
            )
        }
        _ => {}
    }
    let well_after = |hop: &&Hop| hop.ms().is_some() && hop.lost() * 10 <= hop.asked;
    if hop.lost() * 10 > hop.asked && route.hops[n + 1..].iter().any(|h| well_after(&h)) {
        return trf!(
            "{answered}，但后面正常：它只是不常回应，不影响上网",
            "{answered}, but later hops are fine. It just doesn’t always reply, which is harmless"
        );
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
            trf!(
                "来回 {took}，比上一站慢了 {more}，多半是距离远",
                "Round trip: {took}, {more} more than the hop before. It’s probably far away"
            )
        }
        _ => trf!("来回 {took}，{answered}", "Round trip: {took}. {answered}"),
    }
}

/// How wide a button with this on it is.
pub fn wide(label: &str) -> f32 {
    let letter = match lang::current() {
        Lang::Zh => 12.0,
        // On average.
        Lang::En => 5.6,
    };
    letter * label.chars().count() as f32 + 26.0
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
    use crate::paint::measured;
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

    /// No text and no button lies on another or is cut off.
    fn fits(card: &Card) {
        // Chinese is as wide as it is high.
        let long = |text: &str, size: f32, bold| {
            let of = |c: char| if c.is_ascii() { 0.56 } else { 1.0 };
            match lang::has_chinese(text) {
                true => text.chars().map(of).sum::<f32>() * size,
                false => measured(text, size, bold),
            }
        };
        let (from, to) = (EDGE, WIDE - EDGE);
        let low = card.pills.iter().filter(|p| p.place[1] > 200.0);
        let left = low.map(|p| p.place[0]).fold(to, f32::min);
        assert!(from + long(&card.foot, 12.0, false) < left, "{card:?}");
        let text = long(&card.text, 13.0, false) + long(&card.aside, 12.5, true);
        assert!(from + text < to, "{card:?}");
        let high = card.pills.iter().filter(|p| p.place[1] < 200.0);
        let left = high.map(|p| p.place[0]).fold(to, f32::min);
        let corner = long(&card.corner, 13.0, false);
        let title = long(&card.title, 25.0, true);
        assert!(from + title + 8.0 < left - corner, "{card:?}");
        for pill in &card.pills {
            let left = pill.place[2] - long(pill.label, 12.0, false);
            assert!((14.0..32.0).contains(&left), "{pill:?}: {left}");
        }
        // What is written under each other on the way or on the bars: its middle and how wide it is.
        let row = |texts: Vec<(f32, f32)>| {
            for pair in texts.windows(2) {
                let apart = pair[1].0 - pair[0].0 - (pair[0].1 + pair[1].1) / 2.0;
                assert!(apart > -0.5, "{card:?}: {apart}");
            }
            for (x, wide) in texts {
                assert!(x - wide / 2.0 > 0.0 && x + wide / 2.0 < WIDE, "{card:?}");
            }
        };
        match &card.body {
            Body::Nothing => {}
            Body::Way { nodes, parts } => {
                row(nodes
                    .iter()
                    .map(|(x, name)| (*x, long(name, 13.0, false)))
                    .collect());
                let middle = |n: usize| (nodes[n].0 + nodes[n + 1].0) / 2.0;
                let texts = parts.iter().enumerate();
                let texts = texts.map(|(n, p)| (middle(n), long(&p.text, 13.0, false)));
                row(texts.collect());
                let names = parts.iter().enumerate();
                let names = names.map(|(n, p)| (middle(n), long(p.name, 12.0, false)));
                row(names.collect());
            }
            Body::Bars { spans, .. } => row(spans
                .iter()
                .map(|(from, to, name, _)| ((from + to) / 2.0, long(name, 12.0, false)))
                .collect()),
        }
    }

    /// One of every kind there is to see, to `goal`, which is the speed test's server or any other.
    fn every(goal: &Goal) -> Vec<Line> {
        let mut routes = vec![usual([0, 0, 0, 0, 0, 1])];
        for lost in [
            [0; 6],
            [3, 3, 4, 0, 3, 3],
            [0, 4, 4, 0, 4, 4],
            [0, 0, 0, 0, 4, 4],
            [0, 0, 0, 0, 0, 5],
            [1, 2, 1, 0, 2, 2],
            [6, 0, 0, 0, 0, 0],
        ] {
            for link in [Link::Wire, Link::Air, Link::Vpn] {
                routes.push(Route {
                    link,
                    ..usual(lost)
                });
            }
        }
        for hops in [0, 1, 5] {
            for open in [false, true] {
                let mut route = usual([0; 6]);
                route.hops.truncate(hops);
                (route.arrived, route.open) = (false, open);
                routes.push(route);
            }
        }
        let route = |change: fn(&mut Route)| {
            let mut route = usual([0; 6]);
            change(&mut route);
            route
        };
        routes.extend([
            route(|r| r.names = false),
            route(|r| r.hops[0].took = vec![30.0; 10]),
            route(|r| r.hops[4].took = vec![1200.0; 10]),
            route(|r| (r.hops[4].took, r.hops[5].took) = (vec![1200.0; 10], vec![1180.0; 10])),
            // Without a router, and where the one of the provider's does not answer.
            route(|r| {
                r.hops.remove(0);
                r.hops[0].took.truncate(5);
                r.hops[1].took.truncate(5);
                r.hops[3].took.truncate(5);
                r.hops[4].took.truncate(5);
            }),
            route(|r| {
                for hop in &mut r.hops[1..5] {
                    (hop.who, hop.took) = (None, Vec::new());
                }
                r.hops[5].took.truncate(5);
            }),
            // As many as there can be.
            route(|r| {
                let more = vec![r.hops[4].clone(); usize::from(crate::route::MOST) - r.hops.len()];
                r.hops.splice(4..4, more);
            }),
        ]);
        let mut lines = vec![Line::wrong("x"), Line::begin(goal.clone()).0];
        for fail in [Fail::Unknown, Fail::Proxy, Fail::Stopped] {
            let (mut line, _) = Line::begin(goal.clone());
            line.ended(Err(fail), String::new());
            lines.push(line);
        }
        for route in routes {
            let (mut line, _) = Line::begin(goal.clone());
            line.told(&route);
            lines.push(line);
            for hop in 0..route.hops.len() {
                let mut line = done(goal.clone(), route.clone());
                line.unfold();
                line.choose(hop);
                lines.push(line);
            }
            lines.push(done(goal.clone(), route));
        }
        lines
    }

    #[test]
    fn all_of_it_is_in_english_too_and_has_room() {
        let long = Goal::Host(format!("{}.example.com", "a".repeat(60)));
        for goal in [own(), Goal::Host("github.com".into()), long] {
            for mut line in every(&goal) {
                for copied in [None, Some(true), Some(false)] {
                    line.copied = copied;
                    fits(&line.card());
                    // The same one goes on in the other language.
                    lang::with(Lang::En, || {
                        let said = format!("{:?} {:?}", line.card(), line.copy());
                        assert!(!lang::has_chinese(&said), "{said}");
                        fits(&line.card());
                    });
                }
            }
        }
    }

    #[test]
    fn it_goes_on_in_the_other_language() {
        let mut line = done(own(), usual([0, 4, 4, 0, 4, 4]));
        let said = |line: &Line| {
            let card = line.card();
            [card.title, card.text, card.corner, card.aside]
        };
        let english = |line: &Line| lang::with(Lang::En, || said(line));
        assert_eq!(
            english(&line)[..2],
            [
                "Problem on your internet line",
                "Your home network is fine. Packets get lost after the router. Contact your internet provider"
            ]
        );
        line.unfold();
        line.choose(4);
        line.copied(true);
        let before = line.card();
        assert_eq!(
            english(&line),
            [
                "Network device",
                "Loss continues from before: 4 of 10 lost. Round trip: 6 ms",
                "Hop 5 of 6",
                "198.51.100.9"
            ]
        );
        assert_eq!(line.card(), before);
        // While it runs too.
        let (mut line, _) = Line::begin(own());
        line.told(&Route {
            round: 3,
            ..usual([0; 6])
        });
        assert_eq!(
            english(&line)[..2],
            ["Checking connection…", "Round 4 of 10"]
        );
        assert_eq!(said(&line)[1], "第 4 次，共 10 次");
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
        let text = lang::with(Lang::En, || line.copy()).unwrap();
        let lines: Vec<&str> = text.split("\r\n").collect();
        assert_eq!(
            lines[..3],
            [
                "Connection check, Jan 1, 15:20, to speed.cloudflare.com (192.0.2.80)",
                "Problem on your internet line. Your home network is fine. Packets get lost after the router. Contact your internet provider",
                "1  Router  192.168.1.1  <1 ms  10 of 10 replied",
            ]
        );
        assert_eq!(lines[5], "4  No reply");
        assert_eq!(lines[7], "6  Test server  192.0.2.80  5 ms  4 of 10 lost");
    }
}
