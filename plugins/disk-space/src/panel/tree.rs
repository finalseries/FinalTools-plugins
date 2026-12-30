//! What is shown. A drive or a folder is a list at the side and its rings beside that, which FinalTools has a place for in a large
//! panel. Under the rings is one line: what may be moved, and the button for it.

use ft_plugin_guest::core::protocol::{Level, Ring};
use ft_plugin_guest::core::ui::{
    Action, Dial, DialButton, Kind as Part, ListRow, Node, Rings, TextStyle, Tree, MAX_DIALS,
    MAX_SMALL_DIALS,
};

use super::rings::{key, slices, small, Extra};
use super::source::{Entry, Kind, ROOT};
use super::state::{drive_key, is_drive, Look, Meant, State, Step, Target, View, ROWS};
use super::words::{self, count, quoted, size};
use crate::desktop::Drive;
use crate::guard::Verdict;

/// Characters of a drive's name on its card.
const CARD: usize = 14;

pub fn tree(state: &mut State) -> Tree {
    // The colours are given as the slices are made.
    let hues = match &mut state.view {
        View::Start => return start(state),
        View::Look(look) => std::mem::take(&mut look.hues),
    };
    let (tree, hues) = match &state.view {
        View::Look(look) => look_at(state, look, hues),
        View::Start => unreachable!("it was the other a moment ago"),
    };
    if let View::Look(look) = &mut state.view {
        look.hues = hues;
    }
    tree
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

fn hint(id: &str, says: impl Into<String>) -> Node {
    text(id, says, TextStyle::Hint)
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

fn start(state: &State) -> Tree {
    let mut children = Vec::new();
    let drives = match &state.drives {
        None => {
            children.push(node("wait", Part::Progress { value: None }));
            &[][..]
        }
        Some(drives) => drives,
    };
    let cards: Vec<Dial> = drives
        .iter()
        .enumerate()
        .map(|(n, d)| card(state, n, d))
        .collect();
    if !cards.is_empty() {
        let (dials, others) = cards.split_at(cards.len().min(MAX_DIALS));
        let small = |dial: &Dial| Dial {
            buttons: Vec::new(),
            label: String::new(),
            note: "可用".into(),
            ..dial.clone()
        };
        let rest = others.iter().take(MAX_SMALL_DIALS).map(small);
        let rest: Vec<_> = rest.filter(|_| state.stacks).collect();
        let more = others.iter().skip(rest.len()).map(row_of);
        let more: Vec<_> = more.collect();
        children.push(node(
            "drives",
            Part::Dials {
                dials: dials.into(),
                rest,
                stays: false,
            },
        ));
        if !more.is_empty() {
            children.push(node("more", Part::List { rows: more }));
        }
    }
    let says = match (state.meant(), &state.drives) {
        (Meant::NoDrive(letter), _) => format!("没有 {letter}: 盘"),
        (Meant::Unknown, _) => "打一个盘的字母，或文件夹的完整路径".into(),
        (_, None) => "正在看有哪些盘…".into(),
        (_, Some(drives)) if drives.is_empty() => "没有找到硬盘，可以选一个文件夹".into(),
        _ => "看看是什么占了空间".into(),
    };
    children.push(node(
        "foot",
        Part::Row {
            children: vec![
                hint("hint", says),
                button("choose", "选择文件夹…", !state.choosing),
            ],
        },
    ));
    let go = match state.meant() {
        Meant::Place(root) => {
            let title = state.title(&root);
            Some(format!("看看{}", spaced(&title, is_drive(&root))))
        }
        Meant::Nothing => state
            .system_drive()
            .map(|d| format!("看看{}", spaced(&state.title(&d.root), true))),
        Meant::NoDrive(_) | Meant::Unknown => None,
    };
    let actions = vec![
        action(
            "go",
            go.clone().unwrap_or("看看占用".into()),
            "",
            go.is_some(),
        ),
        action("choose", "选择文件夹…", "ctrl+o", !state.choosing),
        action("again", "刷新", "ctrl+r", state.drives.is_some()),
    ];
    children.push(node("actions", Part::Actions { actions }));
    Tree {
        root: node("start", Part::Column { children }),
    }
}

/// A folder's name is quoted; a drive's is not, and stands apart where it begins with a letter.
fn spaced(title: &str, drive: bool) -> String {
    match title.chars().next() {
        _ if !drive => quoted(title),
        Some(c) if c.is_ascii() => format!(" {title}"),
        _ => title.into(),
    }
}

fn card(state: &State, n: usize, drive: &Drive) -> Dial {
    let used = drive.total.saturating_sub(drive.free);
    let percent = u128::from(used) * 100 / u128::from(drive.total.max(1));
    let percent = percent.min(100) as u8;
    let level = match percent {
        95.. => Level::Error,
        90.. => Level::Warning,
        _ => Level::Info,
    };
    let (value, unit) = words::parts(drive.free);
    let look = DialButton {
        id: "look".into(),
        label: "看看占用".into(),
        enabled: true,
        strong: false,
        glow: None,
    };
    Dial {
        id: drive_key(n, drive),
        rings: vec![Ring {
            value: percent,
            level,
            mark: None,
        }],
        title: words::shorten(&state.title(&drive.root), CARD),
        value,
        unit: unit.into(),
        level,
        label: "可用".into(),
        note: format!("共 {}", size(drive.total)),
        buttons: vec![look],
        ..Dial::default()
    }
}

/// A drive there is no card for.
fn row_of(dial: &Dial) -> ListRow {
    ListRow {
        id: dial.id.clone(),
        icon: None,
        title: dial.title.clone(),
        subtitle: dial.note.clone(),
        right: format!("{} {} 可用", dial.value, dial.unit),
        buttons: Vec::new(),
    }
}

type Hues = std::collections::HashMap<super::source::Id, u8>;

fn look_at(state: &State, look: &Look, mut hues: Hues) -> (Tree, Hues) {
    let entry = look.reading.as_ref().and_then(|r| r.entry(look.open));
    let extras = state.extras(look);
    let beside: u64 = extras.iter().map(|e| e.size).sum();
    let whole = entry.as_ref().map_or(0, |e| e.size).saturating_add(beside);
    let (id, children) = match &look.step {
        Step::Ask(target) => ("ask", question(look, target)),
        Step::Moving(target) => ("moving", moving(target)),
        Step::Look => {
            let mut children = middle(state, look, entry.as_ref(), whole, &extras, &mut hues);
            children.push(about(state, look, entry.as_ref()));
            children.push(node(
                "actions",
                Part::Actions {
                    actions: actions(state, look),
                },
            ));
            ("look", children)
        }
    };
    let rows = rows(state, look, whole, &extras);
    let children = vec![
        node("list", Part::List { rows }),
        node(id, Part::Column { children }),
    ];
    let root = node("root", Part::Row { children });
    (Tree { root }, hues)
}

/// The rings; in a FinalTools without them, what would be in the middle.
fn middle(
    state: &State,
    look: &Look,
    entry: Option<&Entry>,
    whole: u64,
    extras: &[Extra],
    hues: &mut Hues,
) -> Vec<Node> {
    let title = match entry {
        Some(entry) => state.name(look, entry),
        None => state.title(&look.root),
    };
    let busy = look.reading.is_none() || look.scanning();
    let note = note(look, entry);
    let value = entry.map_or(String::new(), |_| size(whole));
    let back = look.open != ROOT;
    if !state.rings {
        let mut parts = vec![text("title", title, TextStyle::Title)];
        let both = [value, note].into_iter().filter(|t| !t.is_empty());
        let both: Vec<_> = both.collect();
        parts.push(text("amount", both.join(" · "), TextStyle::Body));
        if busy {
            parts.push(node("busy", Part::Progress { value: None }));
        }
        if back {
            let up = button("up", "返回上一层", true);
            parts.push(node("above", Part::Row { children: vec![up] }));
        }
        return parts;
    }
    let slices = look.reading.as_ref().map_or(Vec::new(), |reading| {
        let name = |e: &Entry| state.name(look, e);
        slices(&**reading, look.open, whole, extras, hues, name)
    });
    let marked = look.marked.map(key).unwrap_or_default();
    let shown = slices.iter().any(|s| s.id == marked && !s.rest);
    let rings = Rings {
        title: words::shorten(&title, 20),
        value,
        note,
        slices,
        chosen: if shown { marked } else { String::new() },
        back,
        busy,
        list: "list".into(),
    };
    vec![node("rings", Part::Rings(Box::new(rings)))]
}

fn note(look: &Look, entry: Option<&Entry>) -> String {
    let (Some(reading), Some(entry)) = (&look.reading, entry) else {
        return "正在打开…".into();
    };
    let progress = reading.progress();
    match (progress.done, look.stopped) {
        (false, _) => format!("正在扫描… {} 个文件", count(progress.files)),
        (true, true) => format!("{} 个文件 · 没有扫完", count(entry.files)),
        (true, false) => format!("{} 个文件", count(entry.files)),
    }
}

/// One line under the rings: what would be moved, or what else there is to say, and a button.
fn about(state: &State, look: &Look, entry: Option<&Entry>) -> Node {
    let typed = state.text();
    let target = look.target().filter(|t| !is_drive(&t.path));
    let nothing = entry.is_some_and(|e| e.files == 0 && e.size == 0);
    let says = match (&target, look.verdict) {
        _ if !typed.is_empty() && state.listed().is_empty() => {
            format!("没有名字里有{}的", quoted(typed))
        }
        (Some(target), Some(Verdict::Never(why))) if look.marked.is_some() => {
            format!("{}：{why}", quoted(&target.name))
        }
        (Some(_), Some(Verdict::Never(why))) => why.into(),
        (Some(target), _) if look.marked.is_some() => {
            format!("已选中{} · {}", quoted(&target.name), size(target.size))
        }
        _ if look.reading.is_none() => String::new(),
        _ if entry.is_some_and(|e| e.denied) => "没有权限查看".into(),
        _ if nothing && !look.scanning() => "里面没有文件".into(),
        (Some(target), _) => format!("{} · {}", quoted(&target.name), size(target.size)),
        (None, _) => "点一块，看看里面是什么".into(),
    };
    let button = match target {
        Some(_) => {
            let may = !matches!(look.verdict, None | Some(Verdict::Never(_)));
            button("move", "移到回收站", may)
        }
        None if look.scanning() => button("stop", "停止扫描", true),
        None => button("drives", "换一个盘", true),
    };
    let children = vec![hint("about", says), button];
    node("line", Part::Row { children })
}

/// The first is what Enter does. It never moves anything.
fn actions(state: &State, look: &Look) -> Vec<Action> {
    let mut all = Vec::new();
    if let Some(first) = state.first() {
        let verb = if first.kind == Kind::Folder {
            "打开"
        } else {
            "选中"
        };
        let name = quoted(&state.name(look, &first));
        all.push(action("first", format!("{verb}{name}"), "", true));
    }
    let target = look.target();
    all.push(action("where", "打开所在位置", "ctrl+e", target.is_some()));
    if let Some(target) = target.filter(|t| !is_drive(&t.path)) {
        let may = !matches!(look.verdict, None | Some(Verdict::Never(_)));
        let label = format!("把{}移到回收站", quoted(&target.name));
        let mut bin = action("move", label, "ctrl+d", may);
        bin.danger = true;
        all.push(bin);
    }
    if look.open != ROOT {
        all.push(action("up", "返回上一层", "ctrl+u", true));
    }
    if look.scanning() {
        all.push(action("stop", "停止扫描", "ctrl+s", true));
    }
    let open = look.reading.is_some();
    all.push(action("rescan", "重新扫描", "ctrl+r", open));
    all.push(action("drives", "换一个盘或文件夹", "ctrl+o", true));
    all
}

fn question(look: &Look, target: &Target) -> Vec<Node> {
    let mut amount = size(target.size);
    if target.folder {
        amount = format!("{amount} · {} 个文件", count(target.files));
        if look.scanning() {
            amount.push_str("，还在扫描");
        }
    }
    let mut parts = vec![
        text(
            "title",
            format!("把{}移到回收站？", quoted(&target.name)),
            TextStyle::Title,
        ),
        text("amount", amount, TextStyle::Body),
        hint("path", words::path(&target.path)),
    ];
    if let Some(why) = target.careful {
        parts.push(text("why", why, TextStyle::Body));
    }
    parts.push(hint(
        "after",
        "清空回收站之前都可以还原；清空之后，空间才会腾出来。",
    ));
    // Enter is for the one that changes nothing.
    let no = Part::Button {
        label: "取消".into(),
        enabled: true,
        strong: true,
    };
    let children = vec![node("no", no), button("yes", "移到回收站", true)];
    parts.push(node("answers", Part::Row { children }));
    parts
}

fn moving(target: &Target) -> Vec<Node> {
    let says = format!("正在把{}移到回收站…", quoted(&target.name));
    vec![
        text("title", says, TextStyle::Body),
        node("busy", Part::Progress { value: None }),
    ]
}

fn rows(state: &State, look: &Look, whole: u64, extras: &[Extra]) -> Vec<ListRow> {
    let all = state.listed();
    let more = all.len() > ROWS;
    let mut rows: Vec<(u64, ListRow)> = all
        .iter()
        .take(ROWS)
        .map(|e| (e.size, row(state, look, e, whole)))
        .collect();
    // They have no name to look for.
    for extra in extras.iter().filter(|_| state.text().is_empty()) {
        let at = rows.partition_point(|(size, _)| *size >= extra.size);
        rows.insert(at, (extra.size, extra_row(extra)));
    }
    let mut rows: Vec<_> = rows.into_iter().map(|(_, row)| row).collect();
    if more {
        rows.push(ListRow {
            id: "fewer".into(),
            icon: None,
            title: format!("只列出最大的 {ROWS} 项"),
            subtitle: "打名字可以找别的".into(),
            right: String::new(),
            buttons: Vec::new(),
        });
    }
    rows
}

fn row(state: &State, look: &Look, entry: &Entry, whole: u64) -> ListRow {
    let share = words::share(entry.size, whole);
    let subtitle = match entry.kind {
        _ if entry.denied => "没有权限查看".into(),
        Kind::Folder => format!("{share} · {} 个文件", count(entry.files)),
        _ if look.marked == Some(entry.id) => format!("已选中 · {share}"),
        _ => share,
    };
    ListRow {
        id: key(entry.id),
        icon: None,
        title: match entry.kind {
            Kind::Small => small(entry.files),
            _ => state.name(look, entry),
        },
        subtitle,
        right: size(entry.size),
        buttons: Vec::new(),
    }
}

fn extra_row(extra: &Extra) -> ListRow {
    ListRow {
        id: extra.id.into(),
        icon: None,
        title: extra.label.into(),
        subtitle: extra.about.into(),
        right: size(extra.size),
        buttons: Vec::new(),
    }
}
