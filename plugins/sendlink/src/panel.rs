//! What the panel shows: a ticket (`Kind::Ticket`), which is one thing at a time, and the stubs of those before.

use ft_plugin_guest::core::protocol::AccountState;
use ft_plugin_guest::core::ui::{Kind, ListRow, Node, RowButton, TextStyle, Ticket, Tree};

use crate::files::Item;
use crate::hub::{Done, State};
use crate::job::{unix_now, Job, Why};
use crate::site::{New, Sent};

/// Names on the ticket, and while it is on its way.
const NAMES: usize = 8;
const NAMES_GOING: usize = 4;
/// Stubs under the ticket, and in the view of all.
const STUBS: usize = 5;
const ALL: usize = 200;
const TIMES: [u32; 4] = [1, 5, 20, 100];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// This FinalTools lends no account.
    Update,
    Login,
    /// The site's page is open in the browser.
    Waiting,
    Idle,
    Ready,
    Making,
    Job,
    Done,
    /// The stubs alone.
    All,
}

pub fn view(state: &State) -> View {
    match state.account {
        _ if state.all => View::All,
        _ if state.job.is_some() => View::Job,
        _ if state.done.is_some() => View::Done,
        None => View::Update,
        Some(AccountState::Waiting) => View::Waiting,
        _ if !state.signed_in() => View::Login,
        _ if state.making => View::Making,
        _ if state.files.is_empty() => View::Idle,
        _ => View::Ready,
    }
}

/// In thousands, as the site counts.
pub fn size(bytes: u64) -> String {
    let of = |unit: f64| {
        let n = bytes as f64 / unit;
        if n >= 100.0 || (n * 10.0).round() % 10.0 == 0.0 {
            format!("{n:.0}")
        } else {
            format!("{n:.1}")
        }
    };
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} KB", bytes as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{} MB", of(1e6)),
        _ => format!("{} GB", of(1e9)),
    }
}

fn bytes(items: &[Item]) -> u64 {
    items.iter().map(|i| i.bytes).sum()
}

/// Seconds since 1970 of a time as the site writes it, `2026-12-29T08:34:46.494Z`.
fn unix(at: &str) -> Option<i64> {
    let number = |from: usize, to: usize| at.get(from..to)?.parse::<i64>().ok();
    let (y, m, d) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (h, min, s) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    // The days of a year that begins in March, so that a leap day is its last.
    let y = if m <= 2 { y - 1 } else { y };
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + of_year;
    Some((days - 719_468) * 86_400 + h * 3_600 + min * 60 + s)
}

fn hours_left(until: &str) -> Option<i64> {
    let left = unix(until)? - unix_now();
    Some(if left <= 0 { -1 } else { left / 3_600 })
}

pub fn left(until: &str) -> String {
    match hours_left(until) {
        None => String::new(),
        Some(-1) => "已过期".into(),
        Some(0) => "还剩不到 1 小时".into(),
        Some(h) if h < 24 => format!("还剩 {h} 小时"),
        Some(h) => format!("还剩 {} 天", (h + 12) / 24),
    }
}

/// Why this cannot be sent as it is.
pub fn too_much(state: &State) -> Option<String> {
    let limits = state.limits();
    if state.files.len() > limits.files {
        return Some(format!("太多了，一次最多发 {} 个文件", limits.files));
    }
    let over = bytes(&state.files) > limits.bytes;
    over.then(|| format!("太大了，一次最多发 {}", size(limits.bytes)))
}

/// Whether the site makes room for this by deleting the oldest.
pub fn no_room(state: &State) -> bool {
    let used = state.listed.as_ref().map_or(0, |l| l.used);
    used + bytes(&state.files) > state.limits().bytes
}

/// The options of a send, in words: they stay as they are.
pub fn fixed(new: &New) -> Vec<String> {
    let mut all = vec![format!("保留 {} 天", new.days)];
    all.extend(new.max_downloads.map(|n| format!("最多下载 {n} 次")));
    all.extend(new.password.as_ref().map(|_| "有密码".to_string()));
    all
}

fn minutes(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{} 秒", seconds.max(1)),
        60..3_600 => format!("{} 分钟", seconds.div_ceil(60)),
        _ => format!("{} 小时 {} 分钟", seconds / 3_600, seconds % 3_600 / 60),
    }
}

/// How it stands, in a few words.
pub fn headline(state: &State, job: &Job) -> String {
    match job.why() {
        None => format!("正在传 {}%", (job.part() * 100.0) as u32),
        Some(Why::Net) => "等网络恢复".into(),
        Some(Why::Site | Why::Slow) => "等服务器回应".into(),
        Some(Why::Today) => "今天的额度用完了".into(),
        Some(Why::Pass) if state.signed_in() => "需要你允许".into(),
        Some(Why::Pass) => "需要登录".into(),
        Some(Why::File(_)) => "有文件读不到".into(),
        Some(Why::InUse(_)) => "等文件关掉".into(),
    }
}

fn going(job: &Job) -> String {
    let there = size(job.sent());
    match job.why() {
        None => {
            let left = job.eta().map(|s| format!("，约剩 {}", minutes(s)));
            format!(
                "{there} / {}{}",
                size(job.total()),
                left.unwrap_or_default()
            )
        }
        Some(Why::Net) => format!("网络断了，已传的 {there} 都还在"),
        Some(Why::Site | Why::Slow) => format!("会自动再试，已传的 {there} 都还在"),
        Some(Why::Today) => format!("额度恢复后自动接着传，已传的 {there} 都还在"),
        Some(Why::Pass) => format!("之后会接着传，已传的 {there} 都还在"),
        Some(Why::File(name)) => format!("找不到「{}」，放回原处再重试", called(name)),
        Some(Why::InUse(name)) => {
            format!("「{}」正被别的程序打开，关掉后会接着传", called(name))
        }
    }
}

/// A file as it is called in a sentence.
pub fn called(name: &str) -> String {
    line(&short(name, 24))
}

fn short(name: &str, most: usize) -> String {
    let name = name.rsplit('/').next().unwrap_or_default();
    if name.chars().count() <= most {
        return name.into();
    }
    let kept: String = name.chars().take(most - 1).collect();
    format!("{kept}…")
}

/// One line for the panel: a file's name may hold what a text may not.
fn line(text: &str) -> String {
    let plain = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    plain.take(200).collect()
}

fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

fn text(id: &str, text: impl Into<String>, style: TextStyle) -> Node {
    let text = text.into();
    node(id, Kind::Text { text, style })
}

fn button(id: &str, label: &str) -> Node {
    let (label, enabled, strong) = (label.into(), true, false);
    node(
        id,
        Kind::Button {
            label,
            enabled,
            strong,
        },
    )
}

/// The one that Enter presses.
fn main(label: &str, enabled: bool) -> Node {
    let (label, strong) = (label.into(), true);
    node(
        "main",
        Kind::Button {
            label,
            enabled,
            strong,
        },
    )
}

fn select(id: &str, label: &str, options: Vec<(u32, String)>, chosen: u32) -> Node {
    let option = |(id, label): (u32, String)| RowButton {
        id: id.to_string(),
        label,
    };
    let kind = Kind::Select {
        label: label.into(),
        options: options.into_iter().map(option).collect(),
        chosen: chosen.to_string(),
        placeholder: String::new(),
        enabled: true,
    };
    node(id, kind)
}

fn days(id: &str, most: u32, chosen: u32) -> Node {
    let mut all: Vec<u32> = [1, 3, 7].into_iter().filter(|d| *d <= most).collect();
    if !all.contains(&chosen) {
        all.push(chosen);
        all.sort_unstable();
    }
    let options = all.into_iter().map(|d| (d, format!("{d} 天")));
    select(id, "保留", options.collect(), chosen)
}

/// The large words with some beside them.
fn title(large: impl Into<String>, beside: &str) -> Node {
    let large = text("title", large, TextStyle::Title);
    if beside.is_empty() {
        return large;
    }
    let children = vec![large, text("beside", beside, TextStyle::Hint)];
    node("titles", Kind::Row { children })
}

fn names(items: &[Item], most: usize, takes_away: bool) -> Node {
    let shown = if items.len() > most { most - 1 } else { most };
    let row = |(i, item): (usize, &Item)| ListRow {
        id: i.to_string(),
        icon: None,
        title: line(&short(&item.name, 60)),
        subtitle: String::new(),
        right: String::new(),
        buttons: takes_away
            .then(|| choice("drop", "不发"))
            .into_iter()
            .collect(),
    };
    let mut rows: Vec<ListRow> = items.iter().take(shown).enumerate().map(row).collect();
    if items.len() > shown {
        rows.push(ListRow {
            id: "more".into(),
            icon: None,
            title: format!("还有 {} 个", items.len() - shown),
            subtitle: String::new(),
            right: String::new(),
            buttons: vec![],
        });
    }
    node("names", Kind::List { rows })
}

fn choice(id: &str, label: &str) -> RowButton {
    RowButton {
        id: id.into(),
        label: label.into(),
    }
}

fn bars(value: f32) -> Node {
    let value = Some(value.clamp(0.0, 1.0));
    node("bars", Kind::Progress { value })
}

fn count(items: &[Item]) -> String {
    format!("{} 个文件", items.len())
}

/// What is on the paper, what is on the stub, and what the hints are about.
#[derive(Default)]
struct Parts {
    paper: Vec<Node>,
    stub: Vec<Node>,
    torn: bool,
    stopped: bool,
}

fn plain(large: &str, under: &str, stub: Vec<Node>) -> Parts {
    let under = text("under", under, TextStyle::Body);
    Parts {
        paper: vec![title(large, ""), under, bars(0.0)],
        stub,
        ..Parts::default()
    }
}

pub fn tree(state: &State) -> Tree {
    let now = view(state);
    let parts = match now {
        View::All => Parts::default(),
        View::Update => plain(
            "先更新 FinalTools",
            "这个版本还不能发链接，更新后再打开",
            vec![],
        ),
        View::Login => {
            let under = match (state.again, state.files.len()) {
                (true, _) => "要在浏览器里重新登录一次，才能用账号发文件".into(),
                (_, 0) => "用你的 FinalTools 账号，在浏览器里登录一次就好".into(),
                (_, n) => format!("登录一次就好，放好的 {n} 个文件都还在"),
            };
            plain("登录就能发", &under, vec![main("登录", true)])
        }
        View::Waiting => {
            let under = "按了以后会自动回到这里";
            plain(
                "去浏览器里按「允许」",
                under,
                vec![main("重新打开网页", true)],
            )
        }
        View::Idle => {
            let under = "变成一条链接，对方用浏览器就能下载";
            plain("把文件放上来", under, vec![main("选择文件", true)])
        }
        View::Ready | View::Making => ready(state, now == View::Making),
        View::Job => state
            .job
            .as_ref()
            .map(|j| job(state, j))
            .unwrap_or_default(),
        View::Done => state
            .done
            .as_ref()
            .map(|d| done(state, d))
            .unwrap_or_default(),
    };
    let ids = |nodes: &[Node]| nodes.iter().map(|n| n.id.clone()).collect::<Vec<_>>();
    let mut ticket = Ticket {
        paper: ids(&parts.paper),
        stub: ids(&parts.stub),
        torn: parts.torn,
        stopped: parts.stopped,
        ..Ticket::default()
    };
    let mut children = parts.paper;
    children.extend(parts.stub);
    if !state.next.is_empty() && now != View::All {
        let about = format!("{}，{}", count(&state.next), size(bytes(&state.next)));
        let mut waits = vec![
            text("next", "下一张", TextStyle::Body),
            text("next-about", about, TextStyle::Hint),
        ];
        if now != View::Done {
            waits.push(button("next-off", "不传了"));
        }
        ticket.next = ids(&waits);
        children.extend(waits);
    }
    if let Some((rows, soon)) = stubs(state, now == View::All) {
        let head = |label: &str| text("before", label, TextStyle::Hint);
        let many = sent(state).count();
        if now == View::All {
            let (used, most) = (
                state.listed.as_ref().map_or(0, |l| l.used),
                state.limits().bytes,
            );
            let label = format!("发过的，占了 {} / {}", size(used), size(most));
            let children_ = vec![head(&label), button("back", "返回")];
            children.push(node(
                "head",
                Kind::Row {
                    children: children_,
                },
            ));
        } else if many > STUBS {
            let all = button("all", &format!("全部 {many} 个"));
            let children_ = vec![head("发过的"), all];
            children.push(node(
                "head",
                Kind::Row {
                    children: children_,
                },
            ));
        } else {
            children.push(head("发过的"));
        }
        ticket.kept = "kept".into();
        ticket.soon = soon;
        children.push(node("kept", Kind::List { rows }));
    } else if now == View::All {
        children.push(text("before", "还没有发过的", TextStyle::Hint));
        children.push(button("back", "返回"));
    }
    children.push(node(
        "files",
        Kind::DropZone {
            label: "把文件拖到这里".into(),
            accept: vec![],
            multiple: true,
            slim: true,
        },
    ));
    children.push(node("ticket", Kind::Ticket(Box::new(ticket))));
    Tree {
        root: node("root", Kind::Column { children }),
    }
}

fn ready(state: &State, making: bool) -> Parts {
    let limits = state.limits();
    let total = bytes(&state.files);
    let mut paper = vec![
        title(count(&state.files), &size(total)),
        names(&state.files, NAMES, !making),
    ];
    let much = too_much(state);
    let stopped = much.is_some() || state.said.is_some();
    let room = || {
        let said = if state.room {
            "空间不够，再按一次就先删掉你最早发的"
        } else {
            "空间不够，会先删掉你最早发的"
        };
        no_room(state).then(|| said.to_string())
    };
    if let Some(note) = much.clone().or(state.said.clone()).or_else(room) {
        paper.push(text("note", note, TextStyle::Hint));
    }
    paper.push(bars(0.0));
    let times = TIMES.map(|n| (n, format!("{n} 次")));
    let times = [(0, "不限".to_string())].into_iter().chain(times);
    let password = Kind::TextField {
        value: state.password.clone(),
        placeholder: "密码（可以不填）".into(),
        masked: false,
    };
    let stub = if making {
        vec![main("正在准备…", false)]
    } else {
        vec![
            days("days", limits.max_days, state.days),
            select("max", "下载次数", times.collect(), state.max.unwrap_or(0)),
            node("password", password),
            main("生成链接", much.is_none()),
            button("choose", "再加文件"),
        ]
    };
    Parts {
        paper,
        stub,
        stopped,
        ..Parts::default()
    }
}

fn job(state: &State, job: &Job) -> Parts {
    let held = job.why().is_some();
    let paper = vec![
        title(headline(state, job), ""),
        names(&job.kept.items, NAMES_GOING, false),
        text("line", going(job), TextStyle::Hint),
        bars(job.part()),
    ];
    let mut stub: Vec<Node> = Vec::new();
    for (i, option) in state.fixed.iter().enumerate() {
        stub.push(text(&format!("fixed-{i}"), option, TextStyle::Hint));
    }
    if state.sure {
        stub.push(button("go-on", "继续传"));
        stub.push(button("call-off", "确定取消"));
    } else {
        if held {
            stub.push(main(retry(state, job), true));
        }
        stub.push(button("stop", "取消"));
    }
    Parts {
        paper,
        stub,
        stopped: held,
        ..Parts::default()
    }
}

fn retry(state: &State, job: &Job) -> &'static str {
    match job.why() {
        Some(Why::Pass) if state.account == Some(AccountState::Waiting) => "重新打开网页",
        Some(Why::Pass) if !state.signed_in() => "登录",
        Some(Why::Pass) => "继续传",
        _ => "立即重试",
    }
}

fn done(state: &State, done: &Done) -> Parts {
    let link = done.link.trim_start_matches("https://");
    let about = format!("{} 个文件，{}", done.count, size(done.bytes));
    let large = if done.copied {
        "链接已复制"
    } else {
        "链接好了"
    };
    let copy = if done.copied {
        "再复制"
    } else {
        "复制链接"
    };
    let another = if state.next.is_empty() {
        "再发一个"
    } else {
        "传下一张"
    };
    Parts {
        paper: vec![
            title(large, ""),
            text("link", link, TextStyle::Title),
            text("about", about, TextStyle::Body),
            bars(1.0),
        ],
        stub: vec![
            days("done-days", state.limits().max_days, done.days),
            main(copy, true),
            button("another", another),
        ],
        torn: true,
        stopped: false,
    }
}

/// Those before, but for the one on the ticket.
fn sent(state: &State) -> impl Iterator<Item = &Sent> {
    let going = state.job.as_ref().map(|j| j.kept.id.as_str());
    let done = state.done.as_ref().map(|d| d.id.as_str());
    let on_it = move |s: &&Sent| Some(s.id.as_str()) != going && Some(s.id.as_str()) != done;
    let all = state.listed.iter().flat_map(|l| &l.sends);
    all.filter(on_it)
}

/// The rows, and which of them are over soon.
fn stubs(state: &State, all: bool) -> Option<(Vec<ListRow>, Vec<String>)> {
    let most = if all { ALL } else { STUBS };
    let (mut rows, mut soon) = (Vec::new(), Vec::new());
    for s in sent(state).take(most) {
        let ready = s.state == "ready";
        let subtitle = match (ready, s.downloads, s.max_downloads) {
            (false, ..) => "没有传完".into(),
            (_, n, Some(most)) => format!("下载 {n} / {most} 次"),
            (_, 0, None) => "还没人下载".into(),
            (_, n, None) => format!("下载 {n} 次"),
        };
        if hours_left(&s.expires_at).is_some_and(|h| h < 24) {
            soon.push(s.id.clone());
        }
        let buttons = if state.deleting.as_ref() == Some(&s.id) {
            vec![choice("delete", "确定删除"), choice("leave", "留着")]
        } else if ready {
            let copy = choice("copy", "复制");
            vec![copy, choice("longer", "延长"), choice("ask", "删除")]
        } else {
            vec![choice("ask", "删除")]
        };
        rows.push(ListRow {
            id: s.id.clone(),
            icon: None,
            title: line(&s.title),
            subtitle: format!("{} · {subtitle}", size(s.bytes)),
            right: left(&s.expires_at),
            buttons,
        });
    }
    (!rows.is_empty()).then_some((rows, soon))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_times_are_said_shortly() {
        let sizes = [
            0,
            999,
            1_000,
            914_000,
            4_600_000,
            48_000_000,
            310_400_000,
            1_800_000_000,
        ];
        let said = sizes.map(size);
        let want = [
            "0 B", "999 B", "1 KB", "914 KB", "4.6 MB", "48 MB", "310 MB", "1.8 GB",
        ];
        assert_eq!(said, want);
        assert_eq!(unix("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(unix("2024-02-29T12:00:01.000Z"), Some(1_709_208_001));
        assert_eq!(unix("2026-12-29T08:34:46.494Z"), Some(1_798_533_286));
        assert_eq!(
            (unix(""), unix("soon"), left("soon")),
            (None, None, String::new())
        );
        assert_eq!(left("2020-01-01T00:00:00.000Z"), "已过期");
        assert_eq!(
            [5, 60, 61, 4_000].map(minutes),
            ["5 秒", "1 分钟", "2 分钟", "1 小时 6 分钟"]
        );
    }
}
