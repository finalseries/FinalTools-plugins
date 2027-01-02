//! The rings in the input row, and the panel.

use std::collections::BTreeMap;

use ft_plugin_guest::core::protocol::{
    Gauge, GaugeCard, GaugeLine, GaugeOther, Glow, GlowLook, Level, PictureId, Ring, MAX_BADGE,
    MAX_GAUGE_LINES, MAX_GAUGE_TEXT,
};
use ft_plugin_guest::core::ui::{
    Dial, DialButton, DialLine, Kind, Node, Picture, RowButton, TextStyle, Tree, MAX_DIALS,
    MAX_DIAL_LINES,
};

use lang::{count, tr, trf, Text};

use crate::ask::Outcome;
use crate::hub::{Signing, State, Using, View, MOST};
use crate::kept::{Remind, DAYS};
use crate::service::{Account, Card, Failure, Limit, Reading, Service, ALL};
use crate::urge::{self, Urge};

/// What is older than this is shown with its time.
const OLD: u64 = 30 * 60;
const HOUR: u64 = 60 * 60;

/// Where a FinalTools that has a page for them has the plug-in's settings.
const PLACE: Text = Text::new(
    "「管理中心 › 我的扩展 › AI 额度」",
    "Management Center › My Extensions › AI Usage",
);

/// What a card is called on its button, which has room for no more in English where five dials are side by side.
const CARD: Text = Text::new("重置卡", "Reset");
/// The same in a sentence or a table.
const CREDIT: Text = Text::new("重置卡", "Reset credit");
const CHECKING: Text = Text::new("正在查询……", "Checking…");
const UPDATE: Text = Text::new("更新", "Update");
const DONE: Text = Text::new("完成", "Done");
const CANCEL: Text = Text::new("取消", "Cancel");
const TRY_LATER: Text = Text::new("请稍后再试", "Try again later");
const NOT_FOUND: Text = Text::new("没有查到", "No usage found");
/// How much there is of a limit that is next to none.
const NEAR: Text = Text::new("快用完", "Near limit");

/// Reads the clock on the wall: year, month, day, hour, minute.
pub type Clock<'a> = &'a dyn Fn(u64) -> Option<[u16; 5]>;

fn level(left: u8) -> Level {
    match left {
        50.. => Level::Info,
        20.. => Level::Warning,
        _ => Level::Error,
    }
}

/// Days since a day long ago, for the distance between two.
fn day([year, month, day, ..]: [u16; 5]) -> i64 {
    // The year begins in March, so that the odd day is its last.
    let (y, m) = (i64::from(year), i64::from(month));
    let (y, m) = if m < 3 { (y - 1, m + 9) } else { (y, m - 3) };
    365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + i64::from(day)
}

/// `unix` as a person says it at `now`: 今天 18:00, 周三 2:00, 1 月 9 日; `today 18:00`, `Wed 2:00`, `Jan 9`.
fn when(unix: u64, now: u64, clock: Clock) -> Option<String> {
    let (then, today) = (clock(unix)?, clock(now)?);
    let [_, month, date, hour, minute] = then;
    let time = format!("{hour}:{minute:02}");
    Some(match day(then) - day(today) {
        0 => trf!("今天 {time}", "today {time}"),
        1 => trf!("明天 {time}", "tomorrow {time}"),
        -1 => trf!("昨天 {time}", "yesterday {time}"),
        2..=6 => {
            // The first of March of the year 0 was a Wednesday.
            let name = match day(then).rem_euclid(7) {
                0 => tr!("周二", "Tue"),
                1 => tr!("周三", "Wed"),
                2 => tr!("周四", "Thu"),
                3 => tr!("周五", "Fri"),
                4 => tr!("周六", "Sat"),
                5 => tr!("周日", "Sun"),
                _ => tr!("周一", "Mon"),
            };
            format!("{name} {time}")
        }
        _ => of_year(month, date),
    })
}

fn of_year(month: u16, date: u16) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    trf!(
        zh: ("{month} 月 {date} 日"),
        en: ("{} {date}", MONTHS[usize::from(month.clamp(1, 12)) - 1])
    )
}

/// With a capital letter, where a text begins with it.
fn capital(mut text: String) -> String {
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

/// How long it is until `resets`, without spaces in Chinese, for the narrowest dial has just room for it: 6天20时, 3时20分,
/// 5分钟; `6d 20h`, `3h 20m`, `5 min`.
fn left(resets: u64, now: u64) -> String {
    let minutes = resets.saturating_sub(now).div_ceil(60);
    let (days, hours, rest) = (minutes / 1_440, minutes / 60 % 24, minutes % 60);
    match (days, hours, rest) {
        (0, 0, _) => trf!("{rest}分钟", "{rest} min"),
        (0, _, 0) => trf!(zh: ("{hours}小时"), en: ("{}", count(hours, "hour", "hours"))),
        (0, ..) => trf!("{hours}时{rest}分", "{hours}h {rest}m"),
        (_, 0, _) => trf!(zh: ("{days}天"), en: ("{}", count(days, "day", "days"))),
        _ => trf!("{days}天{hours}时", "{days}d {hours}h"),
    }
}

/// The same as what it is: 距重置6天20时, `Resets in 6d 20h`.
fn until(resets: u64, now: u64) -> String {
    trf!("距重置{}", "Resets in {}", left(resets, now))
}

/// The mark is where the ring would end if the limit were used evenly until it starts anew.
fn ring(limit: &Limit, now: u64) -> Ring {
    Ring {
        value: limit.left,
        level: level(limit.left),
        mark: limit.time_left(now),
    }
}

/// The longest limit outside, the shortest inside. Without the longest, where there are more than one logo has room for.
fn rings(state: &State, limits: &[&Limit], now: u64) -> Vec<Ring> {
    let from = limits.len().saturating_sub(state.rings());
    limits[from..].iter().map(|l| ring(l, now)).collect()
}

/// How what is left stands to the time that is, without spaces as [`left`]: 比匀速多用12%, 比匀速少用5%, 用得很平均.
fn pace(limit: &Limit, now: u64) -> Option<String> {
    let ahead = i16::from(limit.left) - i16::from(limit.time_left(now)?);
    Some(match ahead {
        -1..=1 => tr!("用得很平均", "On pace").into(),
        2.. => trf!("比匀速少用{ahead}%", "{ahead}% under pace"),
        _ => trf!("比匀速多用{}%", "{}% over pace", -ahead),
    })
}

/// As much of `text` as a gauge can say, on one line.
fn cut(text: &str) -> String {
    let mut all = text.chars().filter(|c| !c.is_control());
    let mut cut: String = all.by_ref().take(MAX_GAUGE_TEXT).collect();
    if all.next().is_some() {
        cut.pop();
        cut.push('…');
    }
    cut
}

/// How a card asks to be seen in its last days, and how long it has.
pub fn glow(card: &Card, remind: Remind, now: u64, clock: Clock) -> (Option<Glow>, String) {
    let Some(expires) = card.expires else {
        return (None, String::new());
    };
    let left = expires.saturating_sub(now);
    let days = left.div_ceil(24 * HOUR);
    let words = match days {
        0 | 1 if left < HOUR => trf!("还剩 {} 分钟", "{} min left", left.div_ceil(60)),
        0 | 1 => trf!(
            zh: ("还剩 {} 小时", left / HOUR),
            en: ("{} left", count(left / HOUR, "hour", "hours"))
        ),
        _ if days <= u64::from(remind.days.max(3)) => trf!(
            zh: ("还剩 {days} 天"),
            en: ("{} left", count(days, "day", "days"))
        ),
        _ => match clock(expires) {
            Some([_, month, date, ..]) => {
                trf!("{}到期", "Expires {}", of_year(month, date))
            }
            None => String::new(),
        },
    };
    let soon = remind.days > 0 && days <= u64::from(remind.days);
    let glow = soon.then(|| Glow {
        // Red on the last day, orange on the one before, yellow until then.
        step: 4_u64.saturating_sub(days).clamp(1, 3) as u8,
        // On the last day the hours the words say.
        left: if days <= 1 {
            (left / HOUR).max(1)
        } else {
            left.div_ceil(HOUR)
        } as u16,
        of: u16::from(remind.days) * 24,
        look: remind.look,
    });
    (glow, words)
}

pub type Badges = BTreeMap<Account, String>;

/// Shown accounts are in service order. A stack can put a different account first, so keep each badge with its account.
pub fn badges(state: &State, shown: &[Account]) -> Badges {
    let mut badges = Badges::new();
    for same in shown.chunk_by(|a, b| a.service == b.service) {
        if same.len() > 1 {
            service_badges(state, same, &mut badges);
        }
    }
    badges
}

/// Which account it is, where its service has another: the first two characters of its address. Where others begin with the
/// same two, the first and the one from which on they differ. Its number, if that does not tell them apart either.
fn service_badges(state: &State, same: &[Account], badges: &mut Badges) {
    let name = |a: &Account| -> Vec<char> {
        let mail = state.kept.said.get(a).and_then(|r| r.mail.as_deref());
        let name = mail.unwrap_or_default().split('@').next();
        name.unwrap_or_default()
            .to_ascii_lowercase()
            .chars()
            .collect()
    };
    let names: Vec<_> = same.iter().map(name).collect();
    let short = |name: &[char]| -> String {
        let begins = &name[..name.len().min(MAX_BADGE)];
        let alike = || names.iter().filter(|n| n.starts_with(begins));
        if alike().count() < 2 {
            return begins.iter().collect();
        }
        let differs = (0..name.len()).find(|k| alike().any(|n| n.get(*k) != name.get(*k)));
        name.iter()
            .take(1)
            .chain(differs.map(|k| &name[k]))
            .collect()
    };
    // Compare the original abbreviations, before capitalizing them or substituting numbers.
    let shorts: Vec<_> = names.iter().map(|name| short(name)).collect();
    for (&account, mine) in same.iter().zip(&shorts) {
        let once = shorts.iter().filter(|s| *s == mine).count() == 1;
        let mut badge = if once && !mine.is_empty() {
            mine.clone()
        } else {
            (account.nth() % 100).to_string()
        };
        if let Some(first) = badge.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        badges.insert(account, badge);
    }
}

/// Light for what has no glow: blue where something would be lost, red where next to nothing is left.
fn halo(urge: Option<Urge>) -> Option<Level> {
    match urge? {
        Urge::Unused(_) => Some(Level::Info),
        Urge::Low(_) => Some(Level::Error),
        Urge::LastDay(_) | Urge::Card(_) => None,
    }
}

/// The same in words.
fn asks(state: &State, account: Account, now: u64) -> Option<String> {
    match urge::urge(state, account, now)? {
        Urge::Unused(_) => Some(tr!("快重置，还剩很多", "Plenty left to use").into()),
        Urge::Low(_) => Some(low(state, account, now)),
        Urge::LastDay(_) | Urge::Card(_) => None,
    }
}

/// That next to nothing is left, and of what, where that is not the limit the account is told by.
fn low(state: &State, account: Account, now: u64) -> String {
    let (first, scarce) = (
        urge::first(state, account, now),
        urge::scarce(state, account, now),
    );
    match scarce.filter(|l| Some(*l) != first) {
        Some(limit) => trf!(
            zh: ("{}快用完", limit.name()),
            en: ("Near {} limit", limit.name().to_lowercase())
        ),
        None => NEAR.into(),
    }
}

/// Whose an account is: its address, or which it is of several that have none.
pub fn whose(state: &State, account: Account) -> Option<String> {
    let mail = state.kept.said.get(&account).and_then(|r| r.mail.clone());
    let same = |a: &Account| a.service == account.service;
    let many = || state.accounts().iter().filter(|a| same(a)).count() > 1;
    mail.or_else(|| (account.service.asked_here() && many()).then(|| nth(account)))
}

pub fn nth(account: Account) -> String {
    trf!("账号 {}", "Account {}", account.nth())
}

/// Whose an account is, as short as it can be said.
fn short(state: &State, account: Account) -> String {
    let mail = state
        .kept
        .said
        .get(&account)
        .and_then(|r| r.mail.as_deref());
    match mail
        .and_then(|m| m.split('@').next())
        .filter(|n| !n.is_empty())
    {
        Some(name) => cut(name),
        None if account.nth() > 1 => nth(account),
        None => account.service.program().into(),
    }
}

/// The ring in the input row that is there for a service: `front`, with `others` over it.
pub fn stack(
    state: &State,
    front: Account,
    others: &[Account],
    badges: &Badges,
    now: u64,
    clock: Clock,
) -> Gauge {
    let mut gauge = gauge(state, front, badges, now, clock);
    if !urge::named(state, front, others, now) {
        gauge.badge.clear();
    }
    gauge.others = others
        .iter()
        .map(|a| other(state, *a, badges, now, clock))
        .collect();
    gauge
}

/// One that stands over that ring.
fn other(state: &State, account: Account, badges: &Badges, now: u64, clock: Clock) -> GaugeOther {
    let of = gauge(state, account, badges, now, clock);
    let (name, urge) = (short(state, account), urge::urge(state, account, now));
    let limit = urge::first(state, account, now);
    let resets = limit.and_then(|l| l.resets).map(|r| until(r, now));
    let note = match (urge, limit) {
        (_, None) => of.card.as_ref().map(|c| c.foot.clone()),
        (Some(Urge::LastDay(_) | Urge::Card(_)), _) => first_card(state, account, now, clock),
        (Some(Urge::Unused(_)), _) => resets.map(|r| trf!("{r}，还剩很多", "{r}, plenty left")),
        (Some(Urge::Low(_)), _) => {
            let resets = urge::scarce(state, account, now).and_then(|l| l.resets);
            let words = low(state, account, now);
            Some(match resets {
                Some(r) => format!("{words} · {}", until(r, now)),
                None => words,
            })
        }
        (None, _) => resets,
    };
    GaugeOther {
        title: cut(&match limit {
            Some(limit) => format!("{name} · {}%", limit.left),
            None => name,
        }),
        note: cut(&note.unwrap_or_default()),
        rings: of.rings,
        badge: of.badge,
        glow: of.glow,
        halo: of.halo,
    }
}

/// How long the card of an account that is over first has: 重置卡还剩 20 小时.
fn first_card(state: &State, account: Account, now: u64, clock: Clock) -> Option<String> {
    let card = state.kept.said.get(&account)?.cards(now).first().copied()?;
    Some(card_has(&glow(card, state.kept.remind, now, clock).1))
}

/// `left` is what [`glow`] says.
fn card_has(left: &str) -> String {
    trf!("重置卡{left}", "Reset credit: {left}")
}

/// The rings of an account in the input row and what they say.
pub fn gauge(state: &State, account: Account, badges: &Badges, now: u64, clock: Clock) -> Gauge {
    let of = state.now(account);
    let reading = state.kept.said.get(&account);
    let limits = reading.map_or(Vec::new(), |r| r.limits(now));
    let name = account.service.name();
    let mut words = match (&limits[..], of.failure) {
        ([], Some(failure)) if !of.busy => failure.words(account.service),
        ([], None) if !of.busy && reading.is_some() => {
            trf!("{name} 待更新", "{name}: needs update")
        }
        ([], _) => trf!("{name} 正在查询……", "{name}: checking…"),
        (limits, _) => {
            let each = limits.iter().map(|l| {
                trf!(
                    zh: ("{}剩 {}%", l.name(), l.left),
                    en: ("{} {}%", l.name().to_lowercase(), l.left)
                )
            });
            let each = each.collect::<Vec<_>>().join(tr!("，", ", "));
            trf!("{name} {each}", "{name}: {each} left")
        }
    };
    let (mut glows, mut more) = (None, None);
    if let Some(card) = reading.and_then(|r| r.cards(now).first().copied()) {
        let (glow, left) = glow(card, state.kept.remind, now, clock);
        (glows, more) = (glow, glow.map(|_| card_has(&left)));
    }
    let old = reading.filter(|r| !limits.is_empty() && now.saturating_sub(r.at) > OLD);
    let old = old.and_then(|r| when(r.at, now, clock));
    let more = more.or_else(|| match &old {
        Some(at) => Some(found(at)),
        None => reading
            .and_then(|r| r.first(now)?.resets)
            .map(|at| until(at, now)),
    });
    // The address last: it is what may have no room.
    let mail = reading.and_then(|r| r.mail.clone());
    for more in more.into_iter().chain(mail) {
        words.push_str(" · ");
        words.push_str(&more);
    }
    Gauge {
        rings: rings(state, &limits, now),
        text: cut(&words),
        badge: badges.get(&account).cloned().unwrap_or_default(),
        glow: glows,
        halo: halo(urge::urge(state, account, now)),
        card: Some(gauge_card(state, account, now, clock)),
        ..Gauge::default()
    }
}

/// Of when a number is that is not new.
fn found(at: &str) -> String {
    trf!("{at} 查到", "As of {at}")
}

/// What the rings of an account say one thing under another: each limit, and at the foot what there is to know of it now.
fn gauge_card(state: &State, account: Account, now: u64, clock: Clock) -> GaugeCard {
    let (service, of) = (account.service, state.now(account));
    let reading = state.kept.said.get(&account);
    let limits = reading.map_or(Vec::new(), |r| r.limits(now));
    // Numbers of an hour ago say little of how fast it goes.
    let fresh = reading.is_some_and(|r| now.saturating_sub(r.at) <= OLD);
    let line = |l: &&Limit| {
        let when = l.resets.map(|r| until(r, now));
        let pace = pace(l, now).filter(|_| fresh);
        GaugeLine {
            left: cut(&l.name()),
            right: trf!("剩 {}%", "{}% left", l.left),
            ring: Some(ring(l, now)),
            note: when.into_iter().chain(pace).collect::<Vec<_>>().join(" · "),
        }
    };
    let failed = of.failure.filter(|_| !of.busy).map(|f| f.words(service));
    let foot = if limits.is_empty() {
        failed.unwrap_or_else(|| match reading {
            Some(_) if !of.busy => tr!("待更新", "Needs update").into(),
            _ => CHECKING.into(),
        })
    } else {
        let old = reading.filter(|r| now.saturating_sub(r.at) > OLD);
        let old = old.and_then(|r| when(r.at, now, clock));
        let cards = reading.map_or(Vec::new(), |r| r.cards(now));
        let soon = cards.first().and_then(|card| {
            let (glow, left) = glow(card, state.kept.remind, now, clock);
            glow.map(|_| card_has(&left))
        });
        match (soon, failed, old) {
            (Some(soon), _, Some(at)) => format!("{soon} · {}", found(&at)),
            (Some(soon), _, None) => soon,
            (None, Some(failed), Some(at)) => {
                trf!("{failed}，这是{at} 的", "{failed} · As of {at}")
            }
            (None, Some(failed), None) => failed,
            (None, None, Some(at)) => found(&at),
            (None, None, None) => asks(state, account, now).unwrap_or_default(),
        }
    };
    GaugeCard {
        title: service.name().into(),
        subtitle: cut(reading.and_then(|r| r.mail.as_deref()).unwrap_or_default()),
        lines: limits.iter().take(MAX_GAUGE_LINES).map(line).collect(),
        foot: cut(&foot),
    }
}

/// What the logo of `service` is sent under.
pub fn logo(service: Service, dark: bool) -> u32 {
    2 * service as u32 + u32::from(dark)
}

fn icon(service: Service, dark: bool) -> Picture {
    let picture = PictureId(logo(service, dark));
    Picture::Sent { picture }
}

fn node(id: impl Into<String>, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

fn text(id: impl Into<String>, text: impl Into<String>, style: TextStyle) -> Node {
    let text = text.into();
    node(id, Kind::Text { text, style })
}

fn button(id: impl Into<String>, label: impl Into<String>, enabled: bool) -> Node {
    let label = label.into();
    let strong = false;
    node(
        id,
        Kind::Button {
            label,
            enabled,
            strong,
        },
    )
}

fn press(id: &str, label: impl Into<String>, enabled: bool) -> DialButton {
    DialButton {
        id: id.into(),
        label: label.into(),
        enabled,
        strong: false,
        glow: None,
    }
}

pub fn panel(state: &State, now: u64, dark: bool, clock: Clock) -> Tree {
    // Google's page has the whole panel. Esc in FinalTools' box gives it up, as it does in the page.
    let page = state.signing.as_ref().filter(|s| !s.stopping());
    if let Some(page) = page.and_then(|s| s.page) {
        let kind = Kind::Window {
            window: page.window,
            height: page.height,
            back: true,
            keys: false,
            action: None,
        };
        return Tree {
            root: node("window", kind),
        };
    }
    let children = match &state.view {
        View::Dials => dials(state, now, dark, clock),
        View::Edit { .. } if state.settings => status(state),
        View::Edit { more } => edit(state, *more, dark),
        View::Key { account, .. } => key(state, *account),
        View::Remind => remind(state.kept.remind, now, dark, clock),
        View::Card(using) => {
            let dial = card(state, using, now, dark, clock);
            vec![node(
                "dials",
                Kind::Dials {
                    dials: vec![dial],
                    rest: Vec::new(),
                    stays: true,
                },
            )]
        }
    };
    Tree {
        root: node("root", Kind::Column { children }),
    }
}

fn dials(state: &State, now: u64, dark: bool, clock: Clock) -> Vec<Node> {
    let shown = state.shown();
    let mut all = Vec::new();
    if shown.is_empty() {
        let none = tr!("没有可以显示的账号", "No accounts to show");
        let place = if state.settings {
            PLACE.s()
        } else {
            tr!("「编辑」", "Edit")
        };
        let advice = trf!(
            "装好并登录 Claude Code、Codex、Grok CLI 或 Antigravity CLI，有哪个就显示哪个。Gemini 和 OpenCode 在{place}里添加。",
            "Install and sign in to Claude Code, Codex, Grok CLI, or Antigravity CLI, and it appears here. Add Gemini and OpenCode in {place}."
        );
        all.push(text("none", none, TextStyle::Body));
        all.push(text("advice", advice, TextStyle::Hint));
    } else if shown.len() > MAX_DIALS {
        let (large, rest) = urge::large(state, &shown, state.picked, now);
        let large = large.iter().map(|a| tight(state, *a, now, dark, clock));
        let rest = rest.iter().map(|a| small(state, *a, now, dark, clock));
        let kind = Kind::Dials {
            dials: large.collect(),
            rest: rest.collect(),
            stays: false,
        };
        all.push(node("dials", kind));
    } else {
        // Characters of an address on one line, where so many cards stand side by side.
        let room = match shown.len() {
            0..=3 => 28,
            4 => 20,
            _ => 15,
        };
        let mail = |a: &Account| Some(state.kept.said.get(a)?.mail.as_ref()?.chars().count());
        let longest = shown.iter().filter_map(mail).max();
        let (mails, narrow) = (longest.is_some(), longest > Some(room));
        let one = |a: &Account| {
            let mut dial = dial(state, *a, now, dark, clock);
            if narrow {
                dial.subtitle = dial.subtitle.replacen('@', "\n@", 1);
                if dial.lines.len() > 1 {
                    // A line for each limit has the place of the pace, or the card would be higher than the panel has room for.
                    dial.note = resets(&dial).into();
                }
            }
            // So that the numbers stand on one line.
            if mails && dial.subtitle.is_empty() {
                dial.subtitle = if narrow { " \n " } else { " " }.into();
            }
            dial
        };
        let dials = shown.iter().map(one).collect();
        all.push(node(
            "dials",
            Kind::Dials {
                dials,
                rest: Vec::new(),
                stays: false,
            },
        ));
    }
    let busy = shown.iter().any(|a| state.now(*a).busy);
    let failed = shown.iter().find_map(|a| {
        let known = state.kept.said.get(a)?;
        let failure = state.now(*a).failure?;
        (!known.limits(now).is_empty()).then(|| failure.words(a.service))
    });
    let last = shown.iter().filter_map(|a| state.kept.said.get(a));
    let last = last.map(|r| r.at).max();
    let words = match (busy, failed, last) {
        _ if state.unread => tr!(
            "读不了保存的设置，改动不会保存",
            "Couldn’t read your saved settings. Changes won’t be saved"
        )
        .into(),
        (true, ..) => CHECKING.into(),
        (_, Some(failed), _) => failed,
        (_, _, Some(at)) if now.saturating_sub(at) < 60 => {
            tr!("刚刚更新", "Updated just now").into()
        }
        (_, _, Some(at)) => {
            when(at, now, clock).map_or(String::new(), |at| trf!("{at} 更新", "Updated {at}"))
        }
        _ => String::new(),
    };
    let mut children = vec![
        text("when", words, TextStyle::Hint),
        button("again", UPDATE, !busy),
        button(
            "edit",
            if state.settings {
                tr!("设置", "Settings")
            } else {
                tr!("编辑", "Edit")
            },
            true,
        ),
    ];
    if state.unread {
        children.insert(
            1,
            button("restart", tr!("重新设置", "Reset Settings"), true),
        );
    }
    all.push(node("foot", Kind::Row { children }));
    all
}

/// One account on the panel.
fn dial(state: &State, account: Account, now: u64, dark: bool, clock: Clock) -> Dial {
    let (service, of) = (account.service, state.now(account));
    let reading = state.kept.said.get(&account);
    let limits = reading.map_or(Vec::new(), |r| r.limits(now));
    let mut dial = Dial {
        id: account.to_string(),
        icon: Some(icon(service, dark)),
        rings: rings(state, &limits, now),
        title: service.name().into(),
        subtitle: whose(state, account).unwrap_or_default(),
        ..Dial::default()
    };
    let Some(first) = reading.and_then(|r| r.first(now)) else {
        (dial.label, dial.note) = match of.failure.filter(|_| !of.busy) {
            None if !of.busy && reading.is_some() => (
                tr!("待更新", "Needs update").into(),
                tr!("请按「更新」", "Click Update").into(),
            ),
            None | Some(Failure::Missing) => (CHECKING.into(), String::new()),
            Some(Failure::SignedOut) if account.added() => {
                let signing = state.signing.is_some();
                let (words, again) = if service.by_key() {
                    (
                        tr!("密钥不能用", "Key doesn’t work"),
                        tr!("换一个密钥", "Change Key"),
                    )
                } else {
                    (
                        tr!("登录过期了", "Sign-in expired"),
                        tr!("重新登录", "Sign In Again"),
                    )
                };
                dial.buttons = vec![press("sign", again, !signing)];
                (words.into(), String::new())
            }
            Some(Failure::SignedOut) => {
                let how = trf!(
                    "在终端运行 {}\n登录后按「更新」",
                    "Run {} in\na terminal, sign in,\nand click Update",
                    service.command()
                );
                (tr!("没有登录", "Not signed in").into(), how)
            }
            Some(Failure::Silent) => (tr!("没有回应", "No response").into(), TRY_LATER.into()),
            Some(Failure::Unknown) if service.asked_here() => (NOT_FOUND.into(), TRY_LATER.into()),
            Some(Failure::Unknown) => {
                let how = trf!(
                    "在终端运行 {}\n看是不是最新版",
                    "Run {} in\na terminal to see if\nit’s up to date",
                    service.command()
                );
                (NOT_FOUND.into(), how)
            }
        };
        return dial;
    };
    // The week is the number, always; the rest is under it.
    dial.value = first.left.to_string();
    dial.unit = "%".into();
    dial.level = level(first.left);
    dial.label = trf!("{}剩余", "{} limit left", first.name());
    let old = reading.filter(|r| now.saturating_sub(r.at) > OLD && !of.busy);
    dial.pale = old.is_some();
    dial.note = match old.and_then(|r| when(r.at, now, clock)) {
        // The hour of yesterday is more than a narrow card has room for in English.
        Some(at) => trf!(
            zh: ("{at} 的数据"),
            en: ("As of {}", if at.starts_with("yesterday") { "yesterday" } else { &at })
        ),
        None => {
            let when = first.resets.map(|r| until(r, now));
            // Not of old numbers, also while they are asked for again.
            let fresh = reading.is_some_and(|r| now.saturating_sub(r.at) <= OLD);
            let pace = pace(first, now).filter(|_| fresh);
            let both = when.into_iter().chain(pace);
            both.collect::<Vec<_>>().join("\n")
        }
    };
    let rest = limits.iter().filter(|l| ***l != *first);
    let line = |l: &&Limit| DialLine {
        left: l.name(),
        right: format!("{}%", l.left),
        level: if l.left < 20 {
            Level::Error
        } else {
            Level::Info
        },
    };
    dial.lines = rest.take(MAX_DIAL_LINES).map(line).collect();
    let cards = reading.map_or(Vec::new(), |r| r.cards(now));
    if let Some(card) = cards.first() {
        let (glow, left) = glow(card, state.kept.remind, now, clock);
        // Claude's are used on its page.
        let away = if service == Service::Claude {
            " ↗"
        } else {
            ""
        };
        let label = format!("{CARD} ×{}{away}", cards.len());
        // Not where nobody knows whose it is, unless it is used elsewhere.
        let known = service == Service::Claude || !dial.subtitle.is_empty();
        dial.buttons = vec![DialButton {
            glow,
            ..press("card", label, known)
        }];
        dial.foot = left;
    }
    let urge = urge::urge(state, account, now);
    dial.halo = halo(urge);
    if let Some(words) = asks(state, account, now) {
        // In place of the pace, which says the same less plainly and would make the card higher than the panel has room for.
        dial.note = resets(&dial).into();
        if dial.foot.is_empty() {
            dial.foot = words;
        } else {
            dial.note = format!("{}\n{words}", dial.note).trim_start().into();
        }
    }
    dial
}

/// The first line of what a dial notes: when it starts anew.
fn resets(dial: &Dial) -> &str {
    dial.note.split('\n').next().unwrap_or_default()
}

/// One of the three that are large over small ones: with less room, so what [`dial`] says in lines is said in one.
fn tight(state: &State, account: Account, now: u64, dark: bool, clock: Clock) -> Dial {
    let mut dial = dial(state, account, now, dark, clock);
    if dial.value.is_empty() {
        return dial;
    }
    // Of several the one with the least left.
    let reading = state.kept.said.get(&account);
    let first = reading.and_then(|r| r.first(now));
    let limits = reading.map_or(Vec::new(), |r| r.limits(now));
    let rest = limits.into_iter().filter(|l| Some(*l) != first);
    let line = rest.min_by_key(|l| l.left);
    // The foot of one with a button goes into the button, so what it asks for is said here.
    let words = asks(state, account, now).filter(|_| !dial.buttons.is_empty());
    let more = words.or_else(|| line.map(|l| format!("{} {}%", l.name(), l.left)));
    let each = [resets(&dial).to_string()].into_iter().chain(more);
    let mut each: Vec<_> = each.filter(|t| !t.is_empty()).collect();
    // With no time to say, the note is already what it asks for.
    each.dedup();
    dial.note = each.join(" · ");
    dial.label.clear();
    dial.lines.clear();
    if let Some(button) = dial.buttons.first_mut() {
        // The button says how long the card has, or the card would be higher than the panel has room for.
        let left = std::mem::take(&mut dial.foot);
        if button.glow.is_some() && !left.is_empty() {
            button.label = format!("{} · {left}", button.label);
        }
    }
    dial
}

/// A small one: a press makes it large.
fn small(state: &State, account: Account, now: u64, dark: bool, clock: Clock) -> Dial {
    let of = dial(state, account, now, dark, clock);
    let urge = urge::urge(state, account, now);
    // Beside the number there is room for a few characters. The large ones over it say what the time is until.
    let note = match urge {
        _ if of.value.is_empty() => of.label.clone(),
        Some(Urge::LastDay(_) | Urge::Card(_)) => CREDIT.into(),
        Some(Urge::Low(_)) => NEAR.into(),
        // An old number has its time here, and no other.
        _ if of.pale => resets(&of).into(),
        _ => {
            let reading = state.kept.said.get(&account);
            let first = reading.and_then(|r| r.first(now));
            let resets = first.and_then(|l| l.resets);
            resets.map_or_else(|| self::resets(&of).into(), |at| left(at, now))
        }
    };
    Dial {
        title: short(state, account),
        subtitle: String::new(),
        label: String::new(),
        lines: Vec::new(),
        buttons: Vec::new(),
        foot: String::new(),
        note,
        ..of
    }
}

/// A limit as what a card fills: 本周额度, 5 小时额度; `Weekly limit`.
fn quota(limit: &Limit) -> String {
    trf!("{}额度", "{} limit", limit.name())
}

/// What a card would do, that it is being used, or what came of it. The dial is the one the person pressed, so that its
/// rings go on from where they were.
fn card(state: &State, using: &Using, now: u64, dark: bool, clock: Clock) -> Dial {
    let (account, outcome) = (using.account, using.outcome);
    let none = Reading::default();
    let reading = state
        .kept
        .said
        .get(&account)
        .filter(|r| r.mail.as_ref() == Some(&using.pending.mail))
        .unwrap_or(&none);
    let (limits, cards) = (reading.limits(now), reading.cards(now));
    let (name, program) = (account.service.name(), account.service.program());
    let whose = format!("{name} · {}", using.pending.mail);
    let first = reading.first(now);
    let busy = state.spending == Some(account);
    let again = using.asked && !busy;
    let line = |left: &str, right: String| DialLine {
        left: left.into(),
        right,
        level: Level::Info,
    };
    // How it is now, as far as it is known.
    let left = || first.map(|l| line(&quota(l), format!("{}%", l.left)));
    let credits = tr!("重置卡", "Reset credits");
    let count = || match cards.len() {
        _ if reading.mail.is_none() => None,
        0 => Some(line(credits, tr!("没有了", "None left").into())),
        count => Some(line(credits, trf!("还有 {count} 张", "{count} left"))),
    };
    let expires = || {
        let at = when(using.pending.expires?, now, clock)?;
        let this = if cards.len() > 1 {
            tr!("这张到期", "This one expires")
        } else {
            tr!("到期", "Expires")
        };
        Some(line(this, capital(at)))
    };
    // This time it was not. The time before nobody knows.
    let unused = || {
        let unused = if state.kept.pending.contains(&using.pending) {
            tr!("还是不知道有没有用掉", "Still not sure if it was used")
        } else {
            tr!("没有用掉", "Not used")
        };
        Some(line(CREDIT.s(), unused.into()))
    };
    let same = tr!(
        "再按一次只会确认同一张，不会多用一张",
        "Confirming again won’t use another credit"
    );
    let gone = tr!(
        "可能已经用掉，或者到期了",
        "It may have been used or expired"
    );
    let (title, lines, note) = match outcome {
        None if again => {
            let none = trf!(
                "没有收到 {program} 的确认",
                "No confirmation from {program}"
            );
            let before = line(tr!("上次", "Last time"), none);
            (
                tr!("再确认一次？", "Confirm Again?"),
                [Some(before), expires(), None],
                same.into(),
            )
        }
        None => {
            let fills = match first {
                Some(l) => line(&quota(l), format!("{}% → 100%", l.left)),
                None => line(
                    tr!("额度", "Limit"),
                    tr!("恢复到 100%", "Back to 100%").into(),
                ),
            };
            let one = match cards.len() {
                // It is used already, and the new number is on its way.
                0 => None,
                1 => Some(line(credits, tr!("1 张 → 用完", "1 → 0").into())),
                count => Some(line(
                    credits,
                    trf!("{count} 张 → {} 张", "{count} → {}", count - 1),
                )),
            };
            let note = tr!(
                "用掉后不能撤回，每周重置的时间也会改变",
                "Can’t be undone. Also changes your weekly reset time"
            );
            (
                tr!("使用 1 张重置卡？", "Use 1 Reset Credit?"),
                [Some(fills), one, expires()],
                note.into(),
            )
        }
        Some(Outcome::Reset | Outcome::Already) if first.is_none() => (
            tr!("已经重置", "Limit Reset"),
            [
                Some(line(
                    tr!("新的额度", "New limit"),
                    tr!("还没有查到", "Not available yet").into(),
                )),
                None,
                None,
            ],
            tr!(
                "请稍后返回，点「更新」再看",
                "Come back later and click Update"
            )
            .into(),
        ),
        Some(Outcome::Reset | Outcome::Already) => {
            let next = first.and_then(|l| when(l.resets?, now, clock));
            let next = next.map(|at| line(tr!("下次重置", "Next reset"), capital(at)));
            (
                tr!("已经重置", "Limit Reset"),
                [left(), count(), next],
                String::new(),
            )
        }
        Some(Outcome::Nothing) => (
            tr!("现在用不了", "Can’t Use It Now"),
            [left(), unused(), None],
            trf!(
                "{program} 说没有需要重置的额度\n额度少一些之后再试",
                "{program} says there’s nothing to reset\nTry again after you’ve used more"
            ),
        ),
        Some(Outcome::NoCard) => (
            tr!("没有可用的重置卡", "No Reset Credits Available"),
            [left(), None, None],
            gone.into(),
        ),
        Some(Outcome::Gone) => (
            tr!("这张重置卡不在了", "This Reset Credit Is Gone"),
            [left(), count(), None],
            gone.into(),
        ),
        Some(Outcome::Elsewhere) => (
            tr!("账号换了", "Account Changed"),
            [unused(), None, None],
            trf!(
                "{program} 现在登录的是另一个账号\n请回去看新的账号",
                "{program} is now signed in to another account\nGo back to see the new account"
            ),
        ),
        Some(Outcome::Unsent) => (
            tr!("这次没有问成", "Couldn’t Send the Request"),
            [unused(), None, None],
            trf!(
                "没有问到 {program}，或者没法保存这次的记录\n请稍后再试",
                "Couldn’t reach {program} or save a record of this request\nTry again later"
            ),
        ),
        Some(Outcome::Unsure) => {
            let unknown = tr!("不知道有没有用掉", "Not sure if it was used");
            (
                tr!("没有收到确认", "No Confirmation Received"),
                [Some(line(CREDIT.s(), unknown.into())), expires(), None],
                same.into(),
            )
        }
    };
    let strong = |label: &str, enabled| DialButton {
        strong: true,
        ..press("use", label, enabled)
    };
    let ready = !state.now(account).busy && reading.mail.is_some();
    let confirm = tr!("再确认一次", "Confirm Again");
    let buttons = match outcome {
        None if busy => vec![
            press("back", CANCEL, false),
            strong(tr!("正在使用……", "Using…"), false),
        ],
        None if again => vec![press("back", CANCEL, true), strong(confirm, ready)],
        None => vec![
            press("back", CANCEL, true),
            strong(tr!("使用重置卡", "Use Reset Credit"), ready),
        ],
        Some(Outcome::Unsure) => vec![
            press("back", tr!("返回", "Back"), true),
            strong(confirm, ready),
        ],
        Some(_) => vec![press("back", DONE, true)],
    };
    Dial {
        id: account.to_string(),
        icon: Some(icon(account.service, dark)),
        rings: rings(state, &limits, now),
        title: title.into(),
        subtitle: whose,
        note,
        lines: lines.into_iter().flatten().collect(),
        buttons,
        ..Dial::default()
    }
}

/// Accounts the page has room for: a panel has so many parts. More than [`MOST`] are there only if somebody wrote them in.
pub const ROWS: usize = 100;

/// Whose an account is or how it is asked about; for one whose program is not there, what to do.
pub fn about(state: &State, account: Account) -> String {
    let service = account.service;
    match whose(state, account) {
        _ if state.now(account).missing => {
            trf!(
                "没有找到 {}，装好并登录后就会出现",
                "Couldn’t find {}. It’ll appear after you install it and sign in",
                service.program()
            )
        }
        Some(mail) => mail,
        None if service.by_key() => tr!("用你贴上的密钥查询", "Uses the key you pasted").into(),
        None if service == Service::Gemini => tr!(
            "用你在这里登录的 Google 账号查询",
            "Uses the Google account you signed in to here"
        )
        .into(),
        None => trf!(
            "账号由 {} 登录",
            "Uses the account signed in to {}",
            service.program()
        ),
    }
}

/// What a sign-in waits for.
pub fn progress(signing: &Signing) -> &'static str {
    match signing.account.service {
        _ if signing.stopping() => tr!("正在取消……", "Canceling…"),
        Service::Antigravity => tr!(
            "请在打开的窗口和浏览器里登录……",
            "Sign in using the window and browser that opened…"
        ),
        service if service.by_key() => tr!("正在确认密钥……", "Checking the key…"),
        _ if signing.passed => tr!(
            "登录好了，正在查 Gemini 的额度……",
            "Signed in. Checking Gemini usage…"
        ),
        Service::Gemini => tr!(
            "正在打开 Google 的登录页……",
            "Opening Google’s sign-in page…"
        ),
        _ => tr!(
            "请在浏览器里登录要添加的账号……",
            "In your browser, sign in to the account you want to add…"
        ),
    }
}

/// How a sign-in goes on or went, and where FinalTools has the plug-in's settings.
fn status(state: &State) -> Vec<Node> {
    let signing = state.signing.as_ref();
    let words = match (signing, &state.note) {
        (Some(signing), _) => progress(signing).into(),
        (None, Some(note)) => note.words(),
        (None, None) => trf!(
            "显示哪些账号、添加账号和到期提醒，都在{PLACE}里",
            "Choose which accounts to show, add accounts, and set expiration reminders in {PLACE}"
        ),
    };
    let mut children = vec![text("note", words, TextStyle::Hint)];
    children.extend(signing.map(stop));
    children.push(button("done", DONE, true));
    vec![node("foot", Kind::Row { children })]
}

fn stop(signing: &Signing) -> Node {
    let by_key = signing.account.service.by_key();
    let label = if by_key {
        CANCEL.s()
    } else {
        tr!("取消登录", "Cancel Sign-In")
    };
    button("stop", label, !signing.stopping())
}

/// The settings, for a FinalTools that has no page for them.
fn edit(state: &State, more: bool, dark: bool) -> Vec<Node> {
    let mut all = Vec::new();
    let full = state.shown().len() >= state.room();
    for account in state.accounts().into_iter().take(ROWS) {
        let service = account.service;
        let missing = state.now(account).missing;
        let on = !missing && !state.kept.off.contains(&account);
        let hint = about(state, account);
        let id = |what: &str| format!("{what}.{account}");
        let words = vec![
            text(id("name"), service.name(), TextStyle::Body),
            text(id("whose"), hint, TextStyle::Hint),
        ];
        let logo = Kind::Icon {
            picture: icon(service, dark),
        };
        let mut children = vec![
            node(id("logo"), logo),
            node(id("words"), Kind::Column { children: words }),
            // A text takes what is left of the row: the switches stand at its end.
            text(id("room"), "", TextStyle::Hint),
        ];
        if account.added() {
            let sure = state.removing == Some(account);
            let label = if sure {
                tr!("确定移除", "Confirm Removal")
            } else {
                tr!("移除", "Remove")
            };
            children.push(button(id("remove"), label, true));
        }
        let switch = Kind::Toggle {
            label: String::new(),
            on,
            check: false,
            // One more than there is room for is not to be had.
            enabled: !missing && (on || !full),
        };
        children.push(node(account.to_string(), switch));
        all.push(node(id("row"), Kind::Row { children }));
        all.push(node(id("line"), Kind::Divider));
    }
    let there: Vec<_> = ALL.into_iter().filter(|s| state.takes_more(*s)).collect();
    let signing = state.signing.as_ref();
    let words = match (signing, &state.note) {
        (Some(signing), _) => progress(signing).into(),
        _ if more => tr!(
            "添加哪一家的账号？",
            "Which service’s account do you want to add?"
        )
        .into(),
        (None, Some(note)) => note.words(),
        (None, None) => trf!(
            "最多同时显示 {} 个",
            "Up to {} can be shown at once",
            state.room()
        ),
    };
    let mut children = vec![text("note", words, TextStyle::Hint)];
    match signing {
        Some(signing) => children.push(stop(signing)),
        None if more => {
            let one = |s: &Service| button(format!("new.{}", s.command()), s.name(), true);
            children.extend(there.iter().map(one));
            children.push(button("less", CANCEL, true));
        }
        None if !there.is_empty() && state.kept.added.len() < MOST => {
            children.push(button("add", tr!("添加账号", "Add Account"), true))
        }
        None => {}
    }
    if !more && signing.is_none() {
        children.push(button(
            "remind",
            tr!("到期提醒", "Expiration Reminders"),
            true,
        ));
    }
    if !more || signing.is_some() {
        children.push(button("done", DONE, true));
    }
    all.push(node("foot", Kind::Row { children }));
    all
}

/// Where the key of an account is typed, or of a new one.
fn key(state: &State, account: Option<Account>) -> Vec<Node> {
    let title = match account {
        Some(_) => tr!("换一个 OpenCode 密钥", "Change OpenCode Key"),
        None => tr!("添加 OpenCode Go", "Add OpenCode Go"),
    };
    let hint = tr!(
        "在 opencode.ai 复制 API 密钥，贴在下面。它会加密保存在这台电脑上，只用来查额度。",
        "Copy your API key at opencode.ai and paste it below. It’s stored encrypted on this PC and used only to check your usage."
    );
    // What is typed is not told to FinalTools again, which keeps it.
    let field = Kind::TextField {
        value: String::new(),
        placeholder: tr!(
            "点这里，再按 Ctrl+V 贴上，不会显示出来",
            "Click here and press Ctrl+V to paste. It won’t be shown"
        )
        .into(),
        masked: true,
    };
    let children = vec![
        button("keys", tr!("打开 opencode.ai", "Open opencode.ai"), true),
        button("less", CANCEL, true),
        button("enter", tr!("确定", "OK"), state.has_key()),
    ];
    vec![
        text("title", title, TextStyle::Title),
        text("hint", hint, TextStyle::Hint),
        node("key", field),
        node("foot", Kind::Row { children }),
    ]
}

/// The looks there are to choose from, as each is sent and called.
pub const LOOKS: [(GlowLook, &str, Text); 5] = [
    (
        GlowLook::Stripes,
        "stripes",
        Text::new("警戒线", "Caution Tape"),
    ),
    (GlowLook::Crumble, "crumble", Text::new("消散", "Dissolve")),
    (GlowLook::Dust, "dust", Text::new("星尘", "Stardust")),
    (GlowLook::Count, "count", Text::new("倒计时", "Countdown")),
    (GlowLook::Fuse, "fuse", Text::new("引线", "Fuse")),
];

/// When a card begins to ask to be seen and how, with what that is on each of its days.
fn remind(remind: Remind, now: u64, dark: bool, clock: Clock) -> Vec<Node> {
    let Remind { days, look, .. } = remind;
    let choice = |id: &str, label: &str, options, chosen: String, enabled| {
        let label = label.into();
        let kind = Kind::Choice {
            label,
            options,
            chosen,
            enabled,
            arrows: false,
        };
        node(id, kind)
    };
    let option = |id: String, label: String| RowButton { id, label };
    let day = |d: &u8| {
        let label = match d {
            0 => tr!("不提醒", "Off").into(),
            d => trf!(zh: ("{d} 天"), en: ("{}", count(*d, "day", "days"))),
        };
        option(d.to_string(), label)
    };
    let looks = LOOKS.iter();
    let chosen = looks.clone().find(|l| l.0 == look).map_or("", |l| l.1);
    let looks = looks.map(|(_, id, name)| option((*id).into(), (*name).into()));
    let mut all = vec![
        text(
            "what",
            tr!(
                "重置卡到期前多久开始提醒，用什么样子",
                "Choose how long before a reset credit expires to be reminded, and how the reminder looks"
            ),
            TextStyle::Hint,
        ),
        choice(
            "days",
            tr!("提前", "How early"),
            DAYS.iter().map(day).collect(),
            days.to_string(),
            true,
        ),
        choice(
            "look",
            tr!("样子", "Style"),
            looks.collect(),
            chosen.into(),
            days > 0,
        ),
    ];
    // The first day it is seen, the one before the last, and the last.
    let mut each = vec![days, 2, 1];
    each.retain(|d| (1..=days).contains(d));
    each.dedup();
    let example = |d: u8| {
        // Some of the last day is gone.
        let left = if d == 1 { 19 } else { u64::from(d) * 24 };
        let expires = Some(now + left * HOUR);
        let (glow, words) = glow(&Card { id: None, expires }, remind, now, clock);
        Dial {
            id: format!("example-{d}"),
            icon: Some(icon(Service::ChatGpt, dark)),
            rings: vec![Ring {
                value: 64,
                level: level(64),
                mark: None,
            }],
            title: if d == 1 {
                tr!("最后一天", "Last day").into()
            } else {
                trf!(zh: ("还剩 {d} 天"), en: ("{} left", count(d, "day", "days")))
            },
            buttons: vec![DialButton {
                glow,
                ..press("example", format!("{CARD} ×1"), true)
            }],
            foot: if d == 1 { words } else { " ".into() },
            ..Dial::default()
        }
    };
    if each.is_empty() {
        let words = tr!(
            "卡片上还是会写什么时候到期。",
            "The card still shows when it expires."
        );
        all.push(text("none", words, TextStyle::Hint));
    } else {
        let dials = each.into_iter().map(example).collect();
        all.push(node(
            "dials",
            Kind::Dials {
                dials,
                rest: Vec::new(),
                stays: false,
            },
        ));
    }
    let children = vec![
        text(
            "note",
            tr!("以上是示范", "These are examples"),
            TextStyle::Hint,
        ),
        button("edit", DONE, true),
    ];
    all.push(node("foot", Kind::Row { children }));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::Ask;
    use crate::testing::World;
    use std::sync::Arc;

    #[test]
    fn badges_match_the_individual_gauges_for_the_accounts_shown_together() {
        use Service::{ChatGpt, Claude, Gemini};

        // Expected badges from drawing each account separately. A number substituted for a duplicate
        // does not compete with a name, and only ASCII letters change case.
        let cases = [
            (Claude, 1, Some("demo.a"), ""),
            (ChatGpt, 1, Some("demo.A@one"), "1"),
            (ChatGpt, 2, Some("DEMO.a@two"), "2"),
            (ChatGpt, 3, Some("demo.β"), "Dβ"),
            (ChatGpt, 4, Some("1"), "1"),
            (ChatGpt, 5, Some("Écho"), "Éc"),
            (ChatGpt, 6, Some("écho"), "éc"),
            (ChatGpt, 7, Some("𠮷田"), "𠮷"),
            (ChatGpt, 8, Some("𠮷田二"), "𠮷二"),
            (ChatGpt, 9, Some("@empty"), "9"),
            (ChatGpt, 10, Some(""), "10"),
            (Gemini, 2, Some("demo.a"), "De"),
            (Gemini, 101, None, "0"),
            (Gemini, 255, None, "54"),
        ];
        let mut state = State::default();
        let shown = cases.map(|(service, number, _, _)| Account { service, number });
        for (account, (_, _, mail, _)) in shown.into_iter().zip(cases) {
            if account.number != 255 {
                state.kept.said.entry(account).or_default().mail = mail.map(String::from);
            }
        }
        let all = badges(&state, &shown);
        for (account, (_, _, _, expected)) in shown.into_iter().zip(cases).rev() {
            let drawn = gauge(&state, account, &all, 0, &|_| None);
            assert_eq!(drawn.badge, expected, "{account}");
        }

        // On the next draw the two duplicates are off.
        assert_eq!(badges(&state, &shown[3..])[&shown[3]], "De");
    }

    #[test]
    fn a_time_is_said_as_a_person_does() {
        let world = Arc::new(World::default());
        let clock = |unix| world.local(unix);
        // Friday, 2026-12-25, 12:00.
        let now = 1_798_200_000_u64;
        let said = |after: i64| when(now.checked_add_signed(after).unwrap(), now, &clock).unwrap();
        let day = 86_400;
        assert_eq!(said(6 * 3_600 + 300), "今天 18:05");
        assert_eq!(said(12 * 3_600), "明天 0:00");
        assert_eq!(said(2 * day), "周日 12:00");
        assert_eq!(said(5 * day), "周三 12:00");
        assert_eq!(said(6 * day), "周四 12:00");
        assert_eq!(said(7 * day), "1 月 1 日");
        assert_eq!(said(-day), "昨天 12:00");
        assert_eq!(said(-2 * day), "12 月 23 日");
        assert_eq!(when(now, now, &|_| None), None);
        lang::with(lang::Lang::En, || {
            assert_eq!(said(6 * 3_600 + 300), "today 18:05");
            assert_eq!(said(12 * 3_600), "tomorrow 0:00");
            assert_eq!(said(-day), "yesterday 12:00");
            assert_eq!(said(5 * day), "Wed 12:00");
            assert_eq!(said(7 * day), "Jan 1");
        });
    }

    #[test]
    fn what_is_left_is_compared_with_the_time_that_is() {
        // Half of its time is gone.
        let said = |left| pace(&Limit::new(300, left, Some(150 * 60)), 0).unwrap();
        assert_eq!(said(62.0), "比匀速少用12%");
        assert_eq!(said(52.0), "比匀速少用2%");
        assert_eq!([said(51.0), said(49.0)], ["用得很平均", "用得很平均"]);
        assert_eq!(said(0.0), "比匀速多用50%");
        assert_eq!(pace(&Limit::new(300, 9.0, None), 0), None);
        lang::with(lang::Lang::En, || {
            let all = [said(62.0), said(51.0), said(0.0)];
            assert_eq!(all, ["12% under pace", "On pace", "50% over pace"]);
        });
    }

    #[test]
    fn a_reset_is_said_as_the_time_until_it() {
        let day = 24 * HOUR;
        let said = |after: u64| until(1_000 + after, 1_000);
        assert_eq!(said(6 * day + 20 * HOUR + 59), "距重置6天20时");
        assert_eq!(said(5 * day + 59 * 60), "距重置5天");
        assert_eq!(said(day), "距重置1天");
        assert_eq!(said(day - 60), "距重置23时59分");
        assert_eq!(said(3 * HOUR + 20 * 60), "距重置3时20分");
        assert_eq!(said(HOUR), "距重置1小时");
        assert_eq!(said(HOUR - 60), "距重置59分钟");
        assert_eq!(said(1), "距重置1分钟");
        lang::with(lang::Lang::En, || {
            assert_eq!(said(6 * day + 20 * HOUR), "Resets in 6d 20h");
            assert_eq!(said(5 * day), "Resets in 5 days");
            assert_eq!(said(day), "Resets in 1 day");
            assert_eq!(said(3 * HOUR + 20 * 60), "Resets in 3h 20m");
            assert_eq!(said(HOUR), "Resets in 1 hour");
            assert_eq!(said(HOUR - 60), "Resets in 59 min");
        });
    }

    #[test]
    fn a_card_is_louder_every_day_of_its_last_ones() {
        let world = Arc::new(World::default());
        let clock = |unix| world.local(unix);
        let now = 1_798_200_000_u64;
        let look = GlowLook::Fuse;
        let at = |days, left: u64| {
            let expires = Some(now + left);
            let card = Card { id: None, expires };
            let (glow, words) = glow(
                &card,
                Remind {
                    days,
                    look,
                    last: 3,
                },
                now,
                &clock,
            );
            assert!(glow.is_none_or(|g| g.fits() && g.look == look));
            (glow.map(|g| (g.step, g.left, g.of)), words)
        };
        let is = |glow, words: &str| (glow, words.to_string());
        assert_eq!(at(3, 9 * 24 * HOUR), is(None, "1 月 3 日到期"));
        assert_eq!(at(3, 72 * HOUR + 1), is(None, "12 月 28 日到期"));
        assert_eq!(at(3, 72 * HOUR), is(Some((1, 72, 72)), "还剩 3 天"));
        assert_eq!(at(3, 48 * HOUR + 1), is(Some((1, 49, 72)), "还剩 3 天"));
        assert_eq!(at(3, 48 * HOUR), is(Some((2, 48, 72)), "还剩 2 天"));
        assert_eq!(at(3, 24 * HOUR), is(Some((3, 24, 72)), "还剩 24 小时"));
        assert_eq!(at(3, 20 * HOUR + 59), is(Some((3, 20, 72)), "还剩 20 小时"));
        assert_eq!(at(3, HOUR), is(Some((3, 1, 72)), "还剩 1 小时"));
        assert_eq!(at(3, HOUR - 1), is(Some((3, 1, 72)), "还剩 60 分钟"));
        assert_eq!(at(3, 1), is(Some((3, 1, 72)), "还剩 1 分钟"));
        // As early as the person wants, or not at all.
        assert_eq!(at(7, 168 * HOUR), is(Some((1, 168, 168)), "还剩 7 天"));
        assert_eq!(at(7, 168 * HOUR + 1), is(None, "1 月 1 日到期"));
        assert_eq!(at(1, 25 * HOUR), is(None, "还剩 2 天"));
        assert_eq!(at(1, 24 * HOUR), is(Some((3, 24, 24)), "还剩 24 小时"));
        assert_eq!(at(0, HOUR), is(None, "还剩 1 小时"));
        let none = glow(&Card::default(), Remind::default(), now, &clock);
        assert_eq!(none, (None, String::new()));
        lang::with(lang::Lang::En, || {
            let says = |left| at(3, left).1;
            let all = [1, HOUR, 20 * HOUR, 48 * HOUR, 9 * 24 * HOUR].map(says);
            let wanted = [
                "1 min left",
                "1 hour left",
                "20 hours left",
                "2 days left",
                "Expires Jan 3",
            ];
            assert_eq!(all, wanted);
        });
    }
}
