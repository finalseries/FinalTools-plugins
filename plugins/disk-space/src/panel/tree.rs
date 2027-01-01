//! What is shown. A drive or a folder is a list at the side and its rings beside that, which FinalTools has a place for in a large
//! panel. Under the rings is one line: the button for what may be moved, and beside it only what there is to say. A question comes
//! under the rings too, so that what it is about is still in sight.

use ft_plugin_guest::core::protocol::{Level, Ring};
use ft_plugin_guest::core::ui::{
    Action, Dial, DialButton, Kind as Part, ListRow, Node, Rings, TextStyle, Tree, MAX_DIALS,
    MAX_SMALL_DIALS,
};

use super::rings::{key, place, small, Extra};
use super::source::{Entry, Kind, ROOT};
use super::state::{drive_key, is_drive, Look, Meant, State, Step, Target, View, ROWS};
use super::words::{self, count, labelled, quoted, size};
use crate::desktop::Drive;
use crate::guard::{Verdict, CLOUD};

/// How wide a drive's name may be on its card, and one in the middle of the rings.
const CARD: usize = 32;
const MIDDLE: usize = 32;

pub fn tree(state: &mut State) -> Tree {
    state.refresh();
    match &state.view {
        View::Start => start(state),
        View::Look(look) => look_at(state, look),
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

fn hint(id: &str, says: impl Into<String>) -> Node {
    text(id, says, TextStyle::Hint)
}

fn button(id: &str, label: impl Into<String>, enabled: bool) -> Node {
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
        _ if state.said().is_some() => String::new(),
        (Meant::NoDrive(letter), _) => format!("没有 {letter}: 盘"),
        (Meant::Unknown, _) => "打一个盘的字母，或文件夹的完整路径".into(),
        (_, None) => "正在看有哪些盘…".into(),
        (_, Some(drives)) if drives.is_empty() => "没有找到硬盘，可以选一个文件夹".into(),
        // The cards say it all.
        _ => String::new(),
    };
    let says = match state.said() {
        Some(said) => said_text("hint", said),
        None => hint("hint", says),
    };
    children.push(node(
        "foot",
        Part::Row {
            children: vec![says, button("choose", "选择文件夹…", !state.choosing)],
        },
    ));
    let go = match state.meant() {
        Meant::Place(root) => {
            let title = state.title(&root);
            Some(format!("扫描{}", spaced(&title, is_drive(&root))))
        }
        Meant::Nothing => state
            .system_drive()
            .map(|d| format!("扫描{}", spaced(&state.title(&d.root), true))),
        Meant::NoDrive(_) | Meant::Unknown => None,
    };
    let actions = vec![
        action(
            "go",
            go.clone().unwrap_or("开始扫描".into()),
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
        label: "开始扫描".into(),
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

/// What came of the last thing the person did. A warning is not to be missed.
fn said_text(id: &str, (said, level): &(String, Level)) -> Node {
    let style = match level {
        Level::Info => TextStyle::Hint,
        _ => TextStyle::Body,
    };
    text(id, said.clone(), style)
}

fn look_at(state: &State, look: &Look) -> Tree {
    let mut children = Vec::new();
    // An older FinalTools has no rings to keep in sight.
    if state.rings || look.step == Step::Look {
        children = middle(state, look);
    }
    match &look.step {
        Step::Ask(target) => children.extend(question(state, look, target)),
        Step::Moving(target) => children.extend(moving(target)),
        Step::Look => {
            let actions = actions(state, look);
            children.push(line(state, look));
            children.push(node("actions", Part::Actions { actions }));
        }
    }
    let rows = rows(state, look);
    let children = vec![
        node("list", Part::List { rows }),
        node("look", Part::Column { children }),
    ];
    Tree {
        root: node("root", Part::Row { children }),
    }
}

/// The rings; in a FinalTools without them, what would be in the middle.
fn middle(state: &State, look: &Look) -> Vec<Node> {
    let shot = &look.shot;
    let title = match &shot.entry {
        Some(entry) => state.name(look, entry),
        None => state.title(&look.root),
    };
    let busy = look.reading.is_none() || look.scanning();
    let note = note(state, look);
    let value = shot
        .entry
        .as_ref()
        .map_or(String::new(), |_| size(shot.whole));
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
    let rings = Rings {
        title: words::shorten(&title, MIDDLE),
        value,
        note,
        slices: shot.slices.clone(),
        chosen: chosen(state, look).unwrap_or_default(),
        back,
        busy,
        list: "list".into(),
    };
    vec![node("rings", Part::Rings(Box::new(rings)))]
}

/// The marked file's slice, if it has one. FinalTools marks its row, too.
fn chosen(state: &State, look: &Look) -> Option<String> {
    let marked = key(look.marked.filter(|_| state.rings)?);
    let mut slices = look.shot.slices.iter();
    slices.any(|s| s.id == marked && !s.rest).then_some(marked)
}

/// How much was found, in few words: they are in the middle of the rings. That it goes on is seen by their light.
fn note(state: &State, look: &Look) -> String {
    let (Some(_), Some(entry)) = (&look.reading, &look.shot.entry) else {
        return "正在打开…".into();
    };
    if look.scanning() {
        let drive = state.drive(&look.root).filter(|_| look.open == ROOT);
        let used = drive.map_or(0, |d| d.total.saturating_sub(d.free));
        if entry.size > 0 && entry.size <= used {
            return format!("已扫描 {}", words::found(entry.size, used));
        }
    } else if look.stopped {
        return "没有扫完".into();
    }
    count(entry.files, "个文件")
}

/// One line under the rings. There is always a button in it, for the rings to have the same room.
fn line(state: &State, look: &Look) -> Node {
    let aimed = state.aimed();
    let says = match state.said() {
        Some(said) => said_text("about", said),
        None => hint("about", about(state, look, aimed.is_some())),
    };
    let button = match aimed {
        Some(target) => {
            let label = format!("把{}移到回收站", labelled(&target.name));
            button("move", label, may_go(look))
        }
        None if look.scanning() => button("stop", "停止扫描", true),
        None => button("drives", "换一个盘", true),
    };
    node(
        "line",
        Part::Row {
            children: vec![says, button],
        },
    )
}

fn may_go(look: &Look) -> bool {
    !matches!(look.verdict, None | Some(Verdict::Never(_)))
}

/// Why something is not as one would think. Nothing where it is.
fn about(state: &State, look: &Look, aimed: bool) -> String {
    let typed = state.text();
    let entry = look.shot.entry.as_ref();
    match look.verdict {
        _ if look.reading.is_none() => String::new(),
        _ if !typed.is_empty() && state.listed(look).is_empty() => {
            format!("没有名字里有{}的", quoted(typed))
        }
        Some(Verdict::Never(why)) if aimed => why.into(),
        _ if entry.is_some_and(|e| e.denied) => denied(entry.is_some_and(|e| e.files > 0)).into(),
        _ if entry.is_some_and(|e| e.files == 0 && e.size == 0) && !look.scanning() => {
            "里面没有文件".into()
        }
        _ => String::new(),
    }
}

/// Of a folder that could not be read, or not all of it. Nearly always the person may not, but that is not known for sure.
fn denied(some: bool) -> &'static str {
    if some {
        "有些内容没能查看"
    } else {
        "没能查看，可能没有权限"
    }
}

/// The first is what Enter does, and Ctrl+Enter: what is listed first. It never moves anything, nor ends a scan.
fn actions(state: &State, look: &Look) -> Vec<Action> {
    let first = match state.first() {
        Some(first) => {
            let verb = match first.kind {
                Kind::Folder => "打开",
                _ if look.marked == Some(first.id) => "取消选中",
                _ => "选中",
            };
            let name = quoted(&state.name(look, first));
            action("first", format!("{verb}{name}"), "", true)
        }
        None => action("first", "打开", "", false),
    };
    let open = look.reading.is_some();
    let mut all = vec![first, action("where", "打开所在位置", "ctrl+e", open)];
    if let Some(target) = state.aimed() {
        let label = format!("把{}移到回收站", quoted(&target.name));
        let mut bin = action("move", label, "ctrl+d", may_go(look));
        bin.danger = true;
        all.push(bin);
    }
    if look.open != ROOT {
        // An older FinalTools has Esc for itself.
        let keys = if state.rings { "esc" } else { "ctrl+u" };
        all.push(action("up", "返回上一层", keys, true));
    }
    if look.scanning() {
        all.push(action("stop", "停止扫描", "ctrl+s", true));
    }
    all.push(action("rescan", "重新扫描", "ctrl+r", open));
    all.push(action("drives", "换一个盘或文件夹", "ctrl+o", true));
    all
}

fn question(state: &State, look: &Look, target: &Target) -> Vec<Node> {
    let mut facts = size(target.size);
    if target.folder {
        facts = format!("{facts} · {}", count(target.files, "个文件"));
        if look.scanning() {
            facts.push_str("，还在扫描");
        }
    }
    let title = format!("把{}移到回收站？", quoted(&target.name));
    let mut parts = vec![
        text("question", title, TextStyle::Title),
        text("facts", facts, TextStyle::Body),
        hint("path", words::path(&target.path)),
    ];
    if let Some(why) = target.careful {
        parts.push(text("why", why, TextStyle::Body));
    }
    // Of what a cloud drive syncs the reason says that it may not come back.
    let after = if target.careful == Some(CLOUD) {
        "清空回收站之后，空间才会腾出来。"
    } else {
        "清空回收站之前都可以还原；清空之后，空间才会腾出来。"
    };
    // Where the button was that asked, for a press too many to change nothing.
    let no = Part::Button {
        label: "取消".into(),
        enabled: true,
        strong: true,
    };
    let yes = button("yes", "移到回收站", true);
    let children = vec![hint("after", after), yes, node("no", no)];
    parts.push(node("answers", Part::Row { children }));
    if state.rings {
        let actions = vec![action("no", "取消", "esc", true)];
        parts.push(node("actions", Part::Actions { actions }));
    }
    parts
}

fn moving(target: &Target) -> Vec<Node> {
    let says = format!("正在把{}移到回收站…", quoted(&target.name));
    vec![
        text("question", says, TextStyle::Body),
        node("wait", Part::Progress { value: None }),
    ]
}

fn rows(state: &State, look: &Look) -> Vec<ListRow> {
    let all = state.listed(look);
    let more = all.len() > ROWS;
    let unmarked = look.marked.filter(|_| chosen(state, look).is_none());
    let mut rows: Vec<(u64, ListRow)> = Vec::new();
    for entry in all.iter().take(ROWS) {
        let row = row(state, look, entry, unmarked == Some(entry.id));
        rows.push((entry.size, row));
    }
    // They have no name to look for.
    for extra in look.shot.extras.iter().filter(|_| state.text().is_empty()) {
        let at = place(rows.iter().map(|(size, _)| *size), extra.size);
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

/// `marked`: it says so itself.
fn row(state: &State, look: &Look, entry: &Entry, marked: bool) -> ListRow {
    let share = words::share(entry.size, look.shot.whole);
    let subtitle = match entry.kind {
        _ if entry.denied => denied(entry.files > 0).into(),
        Kind::Folder => format!("{share} · {}", count(entry.files, "个文件")),
        _ if marked => format!("已选中 · {share}"),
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
