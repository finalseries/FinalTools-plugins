//! What the panel shows: a place to drop files on, what they can become, and what became of the last ones.

use convert_core::To;
use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Group, Kind as Set, Page, Row};
use ft_plugin_guest::core::ui::{Kind, ListRow, Node, RowButton, TextStyle, Tree};

use crate::hub::Job;
use crate::settings::Settings;
use crate::work::{into, label, name};

pub const FILES: &str = "files";
pub const CLEAR: &str = "clear";
pub const CANCEL: &str = "cancel";
pub const DONE: &str = "done";
pub const SHOW: &str = "show";
pub const RING: &str = "ring";
pub const MENU: &str = "menu";
pub const FETCH: &str = "fetch";
pub const NOT: &str = "not";
/// What is fetched of FFmpeg.
pub const SIZE: &str = "37 MB";
/// Before the number of what is to be made.
pub const MAKE: &str = "make";

/// More rows are of no use to anyone; those that failed come first.
const ROWS: usize = 100;
const NAMES: usize = 3;

/// One line of the panel.
const HOW: &str = "也可以先按住 Ctrl 再拖文件，鼠标旁会出现圆环，拖到要的格式上放开";

pub struct Look<'a> {
    pub picked: &'a [std::path::PathBuf],
    pub offers: &'a [To],
    /// The last piece of work, and how many wait after it.
    pub job: Option<&'a Job>,
    pub waiting: usize,
    /// How many files wait for FFmpeg to be fetched.
    pub asks: usize,
    pub settings: Settings,
    /// Whether these can be set elsewhere.
    pub has_page: bool,
    /// Whether 快捷圆环 has the ring.
    pub is_elsewhere: bool,
    /// Why there is no ring or no menu though there should be, or something is not kept.
    pub trouble: Option<&'a str>,
}

pub fn of(look: &Look) -> Tree {
    let mut all = Vec::new();
    all.push(node(
        FILES,
        Kind::DropZone {
            label: "把图片、PDF、视频、音频或文档拖到这里".into(),
            accept: Vec::new(),
            multiple: true,
            slim: look.job.is_some() || look.asks > 0 || !look.picked.is_empty(),
        },
    ));
    if !look.picked.is_empty() {
        let names: Vec<_> = look.picked.iter().take(NAMES).map(|f| name(f)).collect();
        let mut names = names.join("、");
        if look.picked.len() > NAMES {
            names += &format!(" 等 {} 个文件", look.picked.len());
        }
        all.push(text("picked", &names, TextStyle::Body));
        if look.offers.is_empty() {
            let none =
                "这些文件不能一起转。能一起转的是：图片和 PDF，视频和音频，Word、Markdown 和 TXT。";
            all.push(text("none", none, TextStyle::Hint));
        }
        let make = |to: &To| {
            let id = format!("{MAKE}{}", crate::work::number(*to));
            button(&id, label(*to), true)
        };
        let mut children: Vec<_> = look.offers.iter().map(make).collect();
        children.push(button(CLEAR, "清空", false));
        all.push(node("makes", Kind::Row { children }));
    }
    if look.asks > 0 {
        let what = format!(
            "这是免费的开源程序，视频和音频由它来转。从 GitHub 下载 {SIZE}，占 106 MB，只要一次。"
        );
        let children = vec![
            button(FETCH, "下载并开始转", true),
            button(NOT, "不用了", false),
        ];
        all.push(node("line0", Kind::Divider));
        let title = format!("{} 个文件在等 FFmpeg", look.asks);
        all.push(text("asks", &title, TextStyle::Title));
        all.push(text("why", &what, TextStyle::Body));
        all.push(node("answers", Kind::Row { children }));
    }
    if let Some(job) = look.job {
        all.push(node("line1", Kind::Divider));
        all.extend(job_of(job, look.waiting));
    }
    all.push(node("line2", Kind::Divider));
    if let Some(trouble) = look.trouble {
        all.push(text("trouble", trouble, TextStyle::Body));
    }
    if !look.has_page {
        for (id, label, on) in [
            (RING, "按住 Ctrl 拖文件时显示圆环", look.settings.ring),
            (MENU, "在文件的右键菜单里显示", look.settings.menu),
        ] {
            let kind = Kind::Toggle {
                label: label.into(),
                on,
                check: false,
                enabled: true,
            };
            all.push(node(id, kind));
        }
    }
    let how = match look.settings.ring {
        _ if look.is_elsewhere => {
            "圆环现在由「快捷圆环」显示：先按住 Ctrl 再拖文件，拖到要的格式上放开。"
        }
        true => HOW,
        false => "圆环已关闭，可以在「管理中心 › 我的扩展」里打开。",
    };
    // A question is not to be scrolled to.
    if look.asks == 0 {
        all.push(text("how", how, TextStyle::Hint));
    }
    Tree {
        root: node("all", Kind::Column { children: all }),
    }
}

fn job_of(job: &Job, waiting: usize) -> Vec<Node> {
    let mut all = vec![text("job", &job.says(), TextStyle::Title)];
    if job.is_going() {
        let part = job.part();
        all.push(node("part", Kind::Progress { value: Some(part) }));
        if waiting > 0 {
            let more = format!("后面还有 {waiting} 批");
            all.push(text("waiting", &more, TextStyle::Hint));
        }
        all.push(button(CANCEL, "取消", false));
    }
    let row = |n: usize| {
        let path = &job.files[n];
        let (subtitle, buttons) = match &job.results[n] {
            None if job.is_going() && job.parts[n] > 0.0 => (
                format!("已完成 {}%", (job.parts[n] * 100.0) as u32),
                Vec::new(),
            ),
            None if job.is_going() => ("还没开始".into(), Vec::new()),
            None => (String::new(), Vec::new()),
            Some(Err(why)) => (why.clone(), Vec::new()),
            Some(Ok(made)) if made == path => ("已经够小，没有另存".into(), Vec::new()),
            Some(Ok(made)) => {
                let show = RowButton {
                    id: SHOW.into(),
                    label: "打开位置".into(),
                };
                (format!("→ {}", name(made)), vec![show])
            }
        };
        ListRow {
            id: format!("r{n}"),
            icon: None,
            title: name(path),
            subtitle,
            right: String::new(),
            buttons,
        }
    };
    let mut order: Vec<usize> = (0..job.files.len()).collect();
    if job.to == To::OnePdf {
        // There is one result, and it is of the first, or of the one it failed at.
        let told = job.results.iter().position(|r| r.is_some());
        order = told.into_iter().collect();
    }
    order.sort_by_key(|n| !matches!(job.results[*n], Some(Err(_))));
    let rows: Vec<_> = order.into_iter().take(ROWS).map(row).collect();
    if !rows.is_empty() {
        all.push(node(DONE, Kind::List { rows }));
    }
    if job.files.len() > ROWS && job.to != To::OnePdf {
        let more = format!("只列出 {ROWS} 个，一共 {} 个", job.files.len());
        all.push(text("more", &more, TextStyle::Hint));
    }
    all
}

/// 我的扩展's.
pub fn page(settings: Settings, is_elsewhere: bool) -> Page {
    let mut page = Page::new();
    let ring = match is_elsewhere {
        true => Row {
            id: RING.into(),
            title: "拖放圆环".into(),
            detail: "装了「快捷圆环」，由它来显示。在它的设置里开关".into(),
            off: false,
            kind: Set::Info {
                value: "快捷圆环".into(),
                level: Level::Info,
            },
        },
        false => Row {
            id: RING.into(),
            title: "拖放圆环".into(),
            detail: "先按住 Ctrl 再拖文件，鼠标旁出现圆环，选一个格式就转".into(),
            off: false,
            kind: Set::Switch { on: settings.ring },
        },
    };
    page.groups.push(Group {
        rows: vec![
            ring,
            Row {
                id: MENU.into(),
                title: "右键菜单".into(),
                detail: format!("右键点文件，在「显示更多选项 › {}」里", crate::menu::TITLE),
                off: false,
                kind: Set::Switch { on: settings.menu },
            },
        ],
        note: "在关闭面板后也要用，请保持「在后台运行」开启。\
            拖到一半才按 Ctrl，还是原来的复制；以管理员身份运行的窗口里没有作用。\
            只在按住 Ctrl 拖动时才看拖的是什么文件，不记录，不上传。\
            一次选了超过 100 个文件时，Windows 不显示这个右键菜单，请用圆环。"
            .into(),
        ..Group::default()
    });
    page
}

/// When all is done.
pub fn finished(job: &Job) -> String {
    let failed = job.failed();
    let not = match crate::work::is_other(job.to) {
        true => "没有转成",
        false => "没有做成",
    };
    match (job.results.iter().flatten().count() - failed, failed) {
        _ if job.cancelled => "已取消".into(),
        (_, 0) if job.is_as_small() => "已经够小，没有另存".into(),
        (_, 0) => match job.saved() {
            Some(percent) => format!("已{}，小了 {percent}%", into(job.to)),
            None => format!("已{}", into(job.to)),
        },
        (0, 1) => not.into(),
        (0, n) => format!("{n} 个都{not}"),
        (_, n) => format!("有 {n} 个{not}"),
    }
}

fn button(id: &str, label: &str, strong: bool) -> Node {
    let kind = Kind::Button {
        label: label.into(),
        enabled: true,
        strong,
    };
    node(id, kind)
}

fn text(id: &str, text: &str, style: TextStyle) -> Node {
    let text = text.into();
    node(id, Kind::Text { text, style })
}

fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}
