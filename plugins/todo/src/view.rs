//! What the panel and the settings look like. Nothing is decided here: [`crate::desk`] says what there is.

use ft_plugin_guest::core::protocol::PictureId;
use ft_plugin_guest::core::settings::{Group, Page as Settings};
use ft_plugin_guest::core::ui::{
    Action, Kind, ListRow, Node, Picture, RowButton, TextStyle, Tree, ESC,
};

use crate::day::{Day, Moment};
use crate::desk::{Desk, Edit, Page, Undo};
use crate::tasks::{about, Draft, Due, Task, Trouble};

pub const ADD: &str = "add";
pub const SAVE: &str = "save";
pub const DELETE: &str = "delete";
pub const BACK: &str = "back";
pub const UNDO: &str = "undo";
pub const ALL_DONE: &str = "all-done";
pub const EDIT: &str = "edit";
pub const TODAY: &str = "today";
/// The lists.
pub const DRAFT: &str = "draft";
pub const DONE: &str = "done";
/// The fields of one that is being changed.
pub const TITLE: &str = "title";
pub const WHEN: &str = "when";
/// The settings.
pub const REMIND: &str = "remind";
pub const SOUND: &str = "sound";
pub const OFFER: &str = "offer";
pub const CLEAR: &str = "clear";

pub const UNSAVED: &str = "没有保存下来，重新启动后会丢失。请看看磁盘是不是满了";

/// The circle before one that is to be done, and before one that is: pressing the row turns one into the other.
pub const PICTURES: [(PictureId, &[u8]); 2] = [
    (PictureId(0), include_bytes!("../icons/open.png")),
    (PictureId(1), include_bytes!("../icons/done.png")),
];

/// Rows of a list that are shown at first, and that many more with each press of its button.
pub const BATCH: usize = 200;
/// The button under `today` is `more.today`, and what it brings is the list `today.1`.
pub const MORE: &str = "more.";
/// Characters of a title in a line about it.
const BRIEF: usize = 24;

/// 今天, 明天 and the others beside the field for the time.
const QUICK: [(&str, &str); 4] = [
    ("day.today", "今天"),
    ("day.tomorrow", "明天"),
    ("day.monday", "下周一"),
    ("day.none", "不定日期"),
];

/// The day a button beside the field for the time means; the inner one is none for no day at all.
pub fn quick_day(id: &str, today: Day) -> Option<Option<Day>> {
    Some(match id {
        "day.today" => Some(today),
        "day.tomorrow" => Some(today.plus(1)),
        "day.monday" => Some(today.plus(7 - (today.weekday() + 6) % 7)),
        "day.none" => None,
        _ => return None,
    })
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

fn hint(id: &str, says: impl Into<String>) -> Node {
    text(id, says, TextStyle::Hint)
}

fn press(id: &str, label: &str) -> Node {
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

fn action(id: &str, label: &str, shortcut: &str, enabled: bool) -> Action {
    Action {
        id: id.into(),
        label: label.into(),
        shortcut: shortcut.into(),
        enabled,
        danger: id == DELETE,
    }
}

fn brief(title: &str) -> String {
    match title.chars().nth(BRIEF) {
        None => format!("「{title}」"),
        Some(_) => format!("「{}…」", title.chars().take(BRIEF).collect::<String>()),
    }
}

fn circle(done: bool) -> Option<Picture> {
    let picture = PICTURES[usize::from(done)].0;
    Some(Picture::Sent { picture })
}

/// Which list a task is in, and with that what is said of it there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Today,
    Late,
    Other,
    Done,
}

fn row(task: &Task, part: Part, now: Moment) -> ListRow {
    let mut says = match part {
        Part::Today => task.due.hours(),
        _ => task.due.said(now.day),
    };
    // 15:00 is over, and it is still to be done.
    if part == Part::Today && task.due.moment().is_some_and(|m| m < now) {
        says += " · 时间已过";
    }
    says += &again(task);
    let button = |id: &str, label: &str| RowButton {
        id: id.into(),
        label: label.into(),
    };
    let mut buttons = vec![];
    if part == Part::Late {
        buttons.push(button(TODAY, "移到今天"));
    }
    if part != Part::Done {
        buttons.push(button(EDIT, "修改"));
    }
    buttons.push(button(DELETE, "删除"));
    ListRow {
        id: task.id.clone(),
        icon: circle(part == Part::Done),
        title: task.title.clone(),
        subtitle: says,
        right: String::new(),
        buttons,
    }
}

/// What `today.1` is the rest of.
pub fn part_of(list: &str) -> &str {
    list.split('.').next().unwrap_or(list)
}

/// As many as are to be shown, and a button for the others.
fn list(desk: &Desk, id: &str, tasks: &[&Task], part: Part, to: &mut Vec<Node>) {
    let now = desk.now().wall;
    let batches = 1 + desk.more.get(id).copied().unwrap_or(0);
    for (n, tasks) in tasks.chunks(BATCH).take(batches).enumerate() {
        let rows = tasks.iter().map(|t| row(t, part, now)).collect();
        let id = match n {
            0 => id.into(),
            n => format!("{id}.{n}"),
        };
        to.push(node(&id, Kind::List { rows }));
    }
    let rest = tasks.len().saturating_sub(BATCH * batches);
    if rest > 0 {
        to.push(press(
            &format!("{MORE}{id}"),
            &format!("还有 {rest} 件，显示更多"),
        ));
    }
}

/// What is said of a task with this day and time. One whose card is up, or comes again, is not over with its time.
fn says(desk: &Desk, task: &Task, due: &Due) -> String {
    let (now, remind) = (desk.now().wall, desk.book.settings.remind);
    let over = due.moment().is_some_and(|m| m <= now);
    match task.rings() {
        Some(_) if over && remind && *due == task.due => due.said(now.day) + &again(task),
        _ if task.done.is_some() && !due.is_none() => due.said(now.day),
        _ => about(due, now, remind, false),
    }
}

fn again(task: &Task) -> String {
    let again = task.again.filter(|_| task.rings().is_some());
    again.map_or(String::new(), |m| {
        format!(" · {} 再提醒", crate::day::clock(m.minute))
    })
}

pub fn tree(desk: &Desk) -> Tree {
    let now = desk.now().wall;
    let mut children = troubles(desk);
    match &desk.page {
        Page::Edit(edit) => edit_page(desk, edit, now, &mut children),
        Page::Done => done_page(desk, &mut children),
        Page::List => {
            let draft = desk.draft.as_ref().filter(|_| desk.added.is_none());
            children.extend(undo(desk));
            match draft {
                Some(draft) => draft_page(desk, draft, now, &mut children),
                None => lists(desk, now, &mut children),
            }
        }
    }
    Tree {
        root: node("all", Kind::Column { children }),
    }
}

fn troubles(desk: &Desk) -> Vec<Node> {
    let mut all = vec![];
    let says = match desk.trouble {
        Some(Trouble::Newer) => {
            Some("待办是用更新的版本记的，这个版本看不懂。请更新「待办」，现在记的不会保存")
        }
        Some(Trouble::Locked) => {
            Some("读不到保存的待办，可能被别的程序占用。请重新启动 FinalTools，现在记的不会保存")
        }
        None if desk.unsaved => Some(UNSAVED),
        None => None,
    };
    all.extend(says.map(|says| text("trouble", says, TextStyle::Body)));
    if desk.aside {
        let says =
            "原来的待办文件坏了，已经改名留在插件文件夹里（todo.broken-…json），这里从空的开始";
        all.push(text("aside", says, TextStyle::Body));
    }
    all
}

/// What was done last, and the button that takes it back.
fn undo(desk: &Desk) -> Option<Node> {
    let text_of = match desk.undo.as_ref()? {
        Undo::Added(id) => {
            let task = desk.book.find(id)?;
            let about = says(desk, task, &task.due);
            format!("已记下{} · {about}", brief(&task.title))
        }
        Undo::Done(task) => format!("已完成{}", brief(&task.title)),
        Undo::Removed(task) => format!("已删除{}", brief(&task.title)),
        Undo::Changed(task) => {
            let task = desk.book.find(&task.id)?;
            let about = says(desk, task, &task.due);
            format!("已改成{} · {about}", brief(&task.title))
        }
    };
    let children = vec![text("did", text_of, TextStyle::Body), press(UNDO, "撤销")];
    Some(node("last", Kind::Row { children }))
}

fn lists(desk: &Desk, now: Moment, to: &mut Vec<Node>) {
    let all = desk.book.sorted(now.day);
    let parts = [
        ("today", "今天", Part::Today, &all.today),
        ("late", "以前没做完的", Part::Late, &all.late),
        ("later", "以后", Part::Other, &all.later),
        ("some", "没有日期", Part::Other, &all.some),
    ];
    let mut any = false;
    for (id, title, part, tasks) in parts {
        if tasks.is_empty() {
            continue;
        }
        any = true;
        to.push(hint(&format!("{id}.title"), title));
        list(desk, id, tasks, part, to);
    }
    if !any {
        to.push(text("none", "没有要做的事", TextStyle::Title));
        let says = "在上面写一句，按 Enter 记下。比如：明天下午3点 给小王回电话";
        to.push(hint("how", says));
    }
    let done = desk.book.done().len();
    if done > 0 {
        to.push(press(ALL_DONE, &format!("已完成 {done} 件")));
    }
}

fn draft_page(desk: &Desk, draft: &Draft, now: Moment, to: &mut Vec<Node>) {
    let rows = vec![ListRow {
        id: "new".into(),
        icon: None,
        title: draft.title.clone(),
        subtitle: draft.about(now, desk.book.settings.remind),
        right: "Enter 记下".into(),
        buttons: vec![],
    }];
    to.push(node(DRAFT, Kind::List { rows }));
    // What is typed finds what is there as well.
    let wanted = desk.text.trim().to_lowercase();
    let all = desk.book.sorted(now.day);
    let there = [all.today, all.late, all.later, all.some].concat();
    let there: Vec<_> = there
        .into_iter()
        .filter(|t| t.title.to_lowercase().contains(&wanted))
        .collect();
    if !there.is_empty() {
        to.push(hint("there.title", "已经有的"));
        list(desk, "there", &there, Part::Other, to);
    }
    let actions = vec![action(ADD, "记下", "", true)];
    to.push(node("actions", Kind::Actions { actions }));
}

fn done_page(desk: &Desk, to: &mut Vec<Node>) {
    to.extend(undo(desk));
    let done = desk.book.done();
    to.push(hint("done.title", "已完成。点一下，放回要做的"));
    list(desk, DONE, &done, Part::Done, to);
    to.push(press(BACK, "返回"));
}

fn edit_page(desk: &Desk, edit: &Edit, now: Moment, to: &mut Vec<Node>) {
    let field = |id: &str, value: &str, placeholder: &str| {
        let (value, placeholder) = (value.into(), placeholder.into());
        let masked = false;
        node(
            id,
            Kind::TextField {
                value,
                placeholder,
                masked,
            },
        )
    };
    if desk.book.find(&edit.id).is_some_and(|t| t.done.is_some()) {
        let says = "这件事刚在提醒卡片上完成了。保存只改内容，仍然算完成";
        to.push(text("is-done", says, TextStyle::Body));
    }
    to.push(hint("title.label", "要做的事"));
    to.push(field(TITLE, &edit.title, "写点什么"));
    to.push(hint("when.label", "时间"));
    to.push(field(
        WHEN,
        &edit.when,
        "比如 明天下午3点，留空就是没有日期",
    ));
    let days = QUICK.map(|(id, label)| press(id, label)).into();
    to.push(node("days", Kind::Row { children: days }));
    let due = edit.due(now);
    let means = match due.as_ref().zip(desk.book.find(&edit.id)) {
        Some((due, task)) => says(desk, task, due),
        None => "没认出这个时间。可以写：周五 15:00、1月19日、半小时后".into(),
    };
    to.push(hint("means", means));
    let right = due.is_some() && !edit.title.trim().is_empty();
    let esc = desk.takes_esc();
    let mut actions = vec![action(SAVE, "保存", "", right)];
    actions.push(action(DELETE, "删除", "ctrl+d", true));
    if esc {
        actions.push(action(BACK, "返回", ESC, true));
    } else {
        to.push(press(BACK, "返回"));
    }
    to.push(node("actions", Kind::Actions { actions }));
}

pub fn settings(desk: &Desk) -> Settings {
    let s = &desk.book.settings;
    let own = Group::new()
        .toggle(REMIND, "到时间提醒", s.remind)
        .detail("右下角出现提醒，不会抢走键盘；电脑没开时错过的，下次启动会补上")
        .toggle(SOUND, "提醒时响一声", s.sound)
        .enabled(s.remind)
        .toggle(OFFER, "选中或复制文字时，显示「加到待办」", s.offer)
        .detail("按了才会加进来，平时不保存这些文字");
    let done = desk.book.done().len();
    let kept = match done {
        0 => Group::new().info("none-done", "已完成的待办", "没有"),
        n => Group::new().danger(
            CLEAR,
            &format!("已完成的待办：{n} 件"),
            "清除后不能恢复。",
            "清除",
        ),
    };
    let says = "待办全部存在这台电脑，不联网。移除这个扩展时会一起删除。";
    Settings::new().group(own).group(kept.note(says))
}
