//! What the panel shows: a ticket (`Kind::Ticket`), which is one thing at a time, and the stubs of those before.

use ft_plugin_guest::core::protocol::AccountState;
use ft_plugin_guest::core::ui::{Kind, ListRow, Node, RowButton, TextStyle, Ticket, Tree};
use lang::{tr, trf, Text};

use crate::files::Item;
use crate::hub::{Done, State};
use crate::job::{unix_now, Job, Why};
use crate::site::{Limits, New, Sent};

/// Names on the ticket, and while it is on its way.
const NAMES: usize = 8;
const NAMES_GOING: usize = 4;
/// Stubs under the ticket, and in the view of all.
const STUBS: usize = 5;
const ALL: usize = 200;
const TIMES: [u32; 4] = [1, 5, 20, 100];

const SIGN_IN: Text = Text::new("登录", "Sign In");
const PAGE_AGAIN: Text = Text::new("重新打开网页", "Reopen Page");
const GO_ON: Text = Text::new("继续传", "Keep Sending");
const BEFORE: Text = Text::new("发过的", "Sent");
const BACK: Text = Text::new("返回", "Back");
const DELETE: Text = Text::new("删除", "Delete");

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
        Some(-1) => tr!("已过期", "Expired").into(),
        Some(0) => tr!("还剩不到 1 小时", "Less than 1 hour left").into(),
        Some(h) => trf!("还剩 {}", "{} left", long(h)),
    }
}

/// So many hours, as people say it.
fn long(hours: i64) -> String {
    match (hours, (hours + 12) / 24) {
        (h, _) if h < 24 => trf!(zh: ("{h} 小时"), en: ("{}", lang::count(h, "hour", "hours"))),
        (_, days) => trf!(zh: ("{days} 天"), en: ("{}", lang::count(days, "day", "days"))),
    }
}

/// That its time was changed, and until when it is there now.
pub fn lasts(until: &str) -> String {
    match hours_left(until) {
        None => tr!("好了，链接已更新", "Done. The link was changed.").into(),
        Some(-1) => tr!("好了，这条链接已过期", "Done. The link has expired.").into(),
        Some(0) => tr!(
            "好了，这条链接还剩不到 1 小时",
            "Done. The link expires in less than 1 hour."
        )
        .into(),
        Some(h) => trf!(
            "好了，这条链接还剩 {}",
            "Done. The link expires in {}.",
            long(h)
        ),
    }
}

pub fn too_big(limits: Limits) -> String {
    trf!(
        "太大了，一次最多发 {}",
        "Too large. You can send up to {} at a time.",
        size(limits.bytes)
    )
}

/// Why this cannot be sent as it is.
pub fn too_much(state: &State) -> Option<String> {
    let limits = state.limits();
    if state.files.len() > limits.files {
        return Some(trf!(
            zh: ("太多了，一次最多发 {} 个文件", limits.files),
            en: ("Too many files. You can send up to {} at a time.", lang::grouped(&limits.files.to_string()))
        ));
    }
    let over = bytes(&state.files) > limits.bytes;
    over.then(|| too_big(limits))
}

/// Whether the site makes room for this by deleting the oldest.
pub fn no_room(state: &State) -> bool {
    let used = state.listed.as_ref().map_or(0, |l| l.used);
    used + bytes(&state.files) > state.limits().bytes
}

/// The options of a send that is on its way: they stay as they are.
#[derive(Clone, Copy)]
pub struct Fixed {
    days: u32,
    max: Option<u32>,
    password: bool,
}

impl Fixed {
    pub fn of(new: &New) -> Fixed {
        Fixed {
            days: new.days,
            max: new.max_downloads,
            password: new.password.is_some(),
        }
    }

    fn words(self) -> Vec<String> {
        let mut all = vec![trf!(
            zh: ("保留 {} 天", self.days),
            en: ("Kept for {}", lang::count(self.days, "day", "days"))
        )];
        all.extend(self.max.map(|n| {
            trf!(
                zh: ("最多下载 {n} 次"),
                en: ("Up to {}", lang::count(n, "download", "downloads"))
            )
        }));
        let password = || tr!("有密码", "Has a password").to_string();
        all.extend(self.password.then(password));
        all
    }
}

fn minutes(seconds: u64) -> String {
    match seconds {
        0..60 => trf!("{} 秒", "{} sec", seconds.max(1)),
        60..3_600 => trf!("{} 分钟", "{} min", seconds.div_ceil(60)),
        _ => trf!(
            "{} 小时 {} 分钟",
            "{} hr {} min",
            seconds / 3_600,
            seconds % 3_600 / 60
        ),
    }
}

/// How it stands, in a few words: the ticket has it in its largest letters.
pub fn headline(state: &State, job: &Job) -> String {
    match job.why() {
        None => {
            let percent = (job.part() * 100.0) as u32;
            return trf!("正在传 {percent}%", "Sending {percent}%");
        }
        Some(Why::Net) => tr!("等网络恢复", "No connection"),
        Some(Why::Site | Why::Slow) => tr!("等服务器回应", "No response yet"),
        Some(Why::Today) => tr!("今天的额度用完了", "Daily limit reached"),
        Some(Why::Pass) if state.signed_in() => tr!("需要你允许", "Permission needed"),
        Some(Why::Pass) => tr!("需要登录", "Sign in to continue"),
        Some(Why::File(_)) => tr!("有文件读不到", "Can’t read a file"),
        Some(Why::InUse(_)) => tr!("等文件关掉", "A file is in use"),
    }
    .into()
}

fn going(job: &Job) -> String {
    let there = size(job.sent());
    match job.why() {
        None => {
            let total = size(job.total());
            match job.eta().map(minutes) {
                Some(left) => trf!(
                    "{there} / {total}，约剩 {left}",
                    "{there} of {total}, about {left} left"
                ),
                None => trf!("{there} / {total}", "{there} of {total}"),
            }
        }
        Some(Why::Net) => trf!(
            "网络断了，已传的 {there} 都还在",
            "The connection was lost. The {there} already sent is kept."
        ),
        Some(Why::Site | Why::Slow) => trf!(
            "会自动再试，已传的 {there} 都还在",
            "Trying again automatically. The {there} already sent is kept."
        ),
        Some(Why::Today) => trf!(
            "额度恢复后自动接着传，已传的 {there} 都还在",
            "Sending continues when the limit resets. The {there} already sent is kept."
        ),
        Some(Why::Pass) => trf!(
            "之后会接着传，已传的 {there} 都还在",
            "Then sending continues. The {there} already sent is kept."
        ),
        Some(Why::File(name)) => trf!(
            "找不到「{}」，放回原处再重试",
            "Couldn’t find “{}”. Put it back and try again.",
            called(name)
        ),
        Some(Why::InUse(name)) => trf!(
            "「{}」正被别的程序打开，关掉后会接着传",
            "“{}” is open in another app. Sending continues when it’s closed.",
            called(name)
        ),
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
    let options = all.into_iter().map(|d| {
        let days = trf!(zh: ("{d} 天"), en: ("{}", lang::count(d, "day", "days")));
        (d, days)
    });
    select(id, tr!("保留", "Keep for"), options.collect(), chosen)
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
            .then(|| choice("drop", tr!("不发", "Remove")))
            .into_iter()
            .collect(),
    };
    let mut rows: Vec<ListRow> = items.iter().take(shown).enumerate().map(row).collect();
    if items.len() > shown {
        rows.push(ListRow {
            id: "more".into(),
            icon: None,
            title: trf!("还有 {} 个", "{} more", items.len() - shown),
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

fn count(files: usize) -> String {
    trf!(zh: ("{files} 个文件"), en: ("{}", lang::count(files, "file", "files")))
}

/// How many and how much.
fn much(files: usize, bytes: u64) -> String {
    format!("{}{}{}", count(files), tr!("，", ", "), size(bytes))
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
            tr!("先更新 FinalTools", "Update FinalTools"),
            tr!(
                "这个版本还不能发链接，更新后再打开",
                "This version of FinalTools can’t send links yet. Open this again after the update."
            ),
            vec![],
        ),
        View::Login => {
            let under = match (state.again, state.files.len()) {
                (true, _) => tr!(
                    "要在浏览器里重新登录一次，才能用账号发文件",
                    "Sign in again in your browser to send files with your account"
                )
                .into(),
                (_, 0) => tr!(
                    "用你的 FinalTools 账号，在浏览器里登录一次就好",
                    "Sign in once in your browser with your FinalTools account"
                )
                .into(),
                (_, n) => trf!(
                    zh: ("登录一次就好，放好的 {n} 个文件都还在"),
                    en: ("You only need to do this once. {} ready to send.", match n {
                        1 => "Your file is".into(),
                        _ => format!("Your {} files are", lang::grouped(&n.to_string())),
                    })
                ),
            };
            let large = tr!("登录就能发", "Sign in to send");
            plain(large, &under, vec![main(&SIGN_IN, true)])
        }
        View::Waiting => {
            let large = tr!("去浏览器里按「允许」", "Click Allow");
            let under = tr!(
                "按了以后会自动回到这里",
                "Do this in your browser. You’ll come back here automatically."
            );
            plain(large, under, vec![main(&PAGE_AGAIN, true)])
        }
        View::Idle => {
            let under = tr!(
                "变成一条链接，对方用浏览器就能下载",
                "They become a link that anyone can download from in a browser"
            );
            let choose = main(tr!("选择文件", "Choose Files…"), true);
            plain(tr!("把文件放上来", "Add your files"), under, vec![choose])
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
        let about = much(state.next.len(), bytes(&state.next));
        let mut waits = vec![
            text("next", tr!("下一张", "Next up"), TextStyle::Body),
            text("next-about", about, TextStyle::Hint),
        ];
        if now != View::Done {
            waits.push(button("next-off", tr!("不传了", "Don’t Send")));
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
            let label = trf!(
                "发过的，占了 {} / {}",
                "Sent, using {} of {}",
                size(used),
                size(most)
            );
            let children_ = vec![head(&label), button("back", &BACK)];
            children.push(node(
                "head",
                Kind::Row {
                    children: children_,
                },
            ));
        } else if many > STUBS {
            let all = button("all", &trf!("全部 {many} 个", "Show All {many}"));
            let children_ = vec![head(&BEFORE), all];
            children.push(node(
                "head",
                Kind::Row {
                    children: children_,
                },
            ));
        } else {
            children.push(head(&BEFORE));
        }
        ticket.kept = "kept".into();
        ticket.soon = soon;
        children.push(node("kept", Kind::List { rows }));
    } else if now == View::All {
        let none = tr!("还没有发过的", "Nothing sent yet");
        children.push(text("before", none, TextStyle::Hint));
        children.push(button("back", &BACK));
    }
    children.push(node(
        "files",
        Kind::DropZone {
            label: tr!("把文件拖到这里", "Drop files here").into(),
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
        title(count(state.files.len()), &size(total)),
        names(&state.files, NAMES, !making),
    ];
    let over = too_much(state);
    let stopped = over.is_some() || state.said.is_some();
    let room = || {
        let said = if state.room {
            tr!(
                "空间不够，再按一次就先删掉你最早发的",
                "Not enough space. Click again to delete your oldest links first."
            )
        } else {
            tr!(
                "空间不够，会先删掉你最早发的",
                "Not enough space. Your oldest links will be deleted first."
            )
        };
        no_room(state).then(|| said.to_string())
    };
    let said = || state.said.as_ref().map(|s| s.words(limits));
    if let Some(note) = over.clone().or_else(said).or_else(room) {
        paper.push(text("note", note, TextStyle::Hint));
    }
    paper.push(bars(0.0));
    let times = TIMES.map(|n| (n, trf!("{n} 次", "{n}")));
    let times = [(0, tr!("不限", "Unlimited").to_string())]
        .into_iter()
        .chain(times);
    let password = Kind::TextField {
        value: state.password.clone(),
        placeholder: tr!("密码（可以不填）", "Password (optional)").into(),
        masked: false,
    };
    let stub = if making {
        vec![main(tr!("正在准备…", "Getting Ready…"), false)]
    } else {
        vec![
            days("days", limits.max_days, state.days),
            select(
                "max",
                tr!("下载次数", "Downloads"),
                times.collect(),
                state.max.unwrap_or(0),
            ),
            node("password", password),
            main(tr!("生成链接", "Create Link"), over.is_none()),
            button("choose", tr!("再加文件", "Add Files…")),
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
    for (i, option) in state.fixed.iter().flat_map(|f| f.words()).enumerate() {
        stub.push(text(&format!("fixed-{i}"), option, TextStyle::Hint));
    }
    if state.sure {
        stub.push(button("go-on", &GO_ON));
        stub.push(button("call-off", tr!("确定取消", "Stop Sending")));
    } else {
        if held {
            stub.push(main(retry(state, job), true));
        }
        stub.push(button("stop", tr!("取消", "Cancel")));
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
        Some(Why::Pass) if state.account == Some(AccountState::Waiting) => PAGE_AGAIN.s(),
        Some(Why::Pass) if !state.signed_in() => SIGN_IN.s(),
        Some(Why::Pass) => GO_ON.s(),
        _ => tr!("立即重试", "Try Again"),
    }
}

fn done(state: &State, done: &Done) -> Parts {
    let link = done.link.trim_start_matches("https://");
    let about = much(done.count, done.bytes);
    let large = if done.copied {
        tr!("链接已复制", "Link copied")
    } else {
        tr!("链接好了", "Link ready")
    };
    let copy = if done.copied {
        tr!("再复制", "Copy Again")
    } else {
        tr!("复制链接", "Copy Link")
    };
    let another = if state.next.is_empty() {
        tr!("再发一个", "Send Another")
    } else {
        tr!("传下一张", "Send Next")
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
            (false, ..) => tr!("没有传完", "Not fully sent").into(),
            (_, n, Some(most)) => trf!(
                zh: ("下载 {n} / {most} 次"),
                en: ("{n}/{}", lang::count(most, "download", "downloads"))
            ),
            (_, 0, None) => tr!("还没人下载", "No downloads").into(),
            (_, n, None) => trf!(
                zh: ("下载 {n} 次"),
                en: ("{}", lang::count(n, "download", "downloads"))
            ),
        };
        if hours_left(&s.expires_at).is_some_and(|h| h < 24) {
            soon.push(s.id.clone());
        }
        let buttons = if state.deleting.as_ref() == Some(&s.id) {
            vec![
                choice("delete", tr!("确定删除", "Delete Permanently")),
                choice("leave", tr!("留着", "Keep")),
            ]
        } else if ready {
            let copy = choice("copy", tr!("复制", "Copy"));
            vec![
                copy,
                choice("longer", tr!("延长", "Extend")),
                choice("ask", &DELETE),
            ]
        } else {
            vec![choice("ask", &DELETE)]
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
        lang::with(lang::Lang::Zh, || {
            assert_eq!(left("2020-01-01T00:00:00.000Z"), "已过期");
            assert_eq!(
                [5, 60, 61, 4_000].map(minutes),
                ["5 秒", "1 分钟", "2 分钟", "1 小时 6 分钟"]
            );
        });
    }

    #[test]
    fn how_long_a_link_lasts_is_said_the_same_everywhere() {
        let hours = [1, 2, 23, 24, 35, 36, 168];
        let (gone, far) = ("2020-01-01T00:00:00.000Z", "2999-01-01T00:00:00.000Z");
        lang::with(lang::Lang::Zh, || {
            assert_eq!(
                hours.map(long),
                [
                    "1 小时",
                    "2 小时",
                    "23 小时",
                    "1 天",
                    "1 天",
                    "2 天",
                    "7 天"
                ]
            );
            let days = long(hours_left(far).unwrap());
            assert_eq!(left(far), format!("还剩 {days}"));
            assert_eq!(lasts(far), format!("好了，这条链接还剩 {days}"));
            assert_eq!(lasts(gone), "好了，这条链接已过期");
            assert_eq!(lasts("soon"), "好了，链接已更新");
        });
        lang::with(lang::Lang::En, || {
            assert_eq!(
                hours.map(long),
                ["1 hour", "2 hours", "23 hours", "1 day", "1 day", "2 days", "7 days"]
            );
            let days = long(hours_left(far).unwrap());
            assert_eq!(left(far), format!("{days} left"));
            assert_eq!(lasts(far), format!("Done. The link expires in {days}."));
            assert_eq!(lasts(gone), "Done. The link has expired.");
            assert_eq!(lasts("soon"), "Done. The link was changed.");
        });
    }
}
