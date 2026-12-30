//! What the panel shows: a place to drop files on, what they can become, and what became of the last ones.

use convert_core::To;
use ft_plugin_guest::core::settings::{Group, Kind as Set, Page, Row};
use ft_plugin_guest::core::ui::{Kind, ListRow, Node, RowButton, TextStyle, Tree};

use crate::hub::Job;
use crate::settings::Settings;
use crate::work::{label, name, result};

pub const FILES: &str = "files";
pub const CLEAR: &str = "clear";
pub const CANCEL: &str = "cancel";
pub const DONE: &str = "done";
pub const SHOW: &str = "show";
pub const RING: &str = "ring";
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
    pub settings: Settings,
    /// Whether these can be set elsewhere.
    pub has_page: bool,
    /// Why there is no ring though there should be, or something is not kept.
    pub trouble: Option<&'a str>,
}

pub fn of(look: &Look) -> Tree {
    let mut all = Vec::new();
    all.push(node(
        FILES,
        Kind::DropZone {
            label: "把图片或 PDF 拖到这里".into(),
            accept: Vec::new(),
            multiple: true,
            slim: look.job.is_some() || !look.picked.is_empty(),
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
            let none = "这些文件里有不能转的。能转的是图片（JPG、PNG、HEIC、WebP、GIF、BMP、TIFF、AVIF、相机 RAW）和 PDF。";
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
    if let Some(job) = look.job {
        all.push(node("line1", Kind::Divider));
        all.extend(job_of(job, look.waiting));
    }
    all.push(node("line2", Kind::Divider));
    if let Some(trouble) = look.trouble {
        all.push(text("trouble", trouble, TextStyle::Body));
    }
    if !look.has_page {
        let kind = Kind::Toggle {
            label: "按住 Ctrl 拖文件时显示圆环".into(),
            on: look.settings.ring,
            check: false,
            enabled: true,
        };
        all.push(node(RING, kind));
    }
    let how = match look.settings.ring {
        true => HOW,
        false => "圆环已关闭，可以在「管理中心 › 我的扩展」里打开。",
    };
    all.push(text("how", how, TextStyle::Hint));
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
            None if job.is_going() => ("还没转".into(), Vec::new()),
            None => (String::new(), Vec::new()),
            Some(Err(why)) => (why.clone(), Vec::new()),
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
pub fn page(settings: Settings) -> Page {
    let mut page = Page::new();
    page.groups.push(Group {
        rows: vec![Row {
            id: RING.into(),
            title: "拖放圆环".into(),
            detail: "先按住 Ctrl 再拖文件，鼠标旁出现圆环，选一个格式就转".into(),
            off: false,
            kind: Set::Switch { on: settings.ring },
        }],
        note: "在关闭面板后也要用，请保持「在后台运行」开启。\
            拖到一半才按 Ctrl，还是原来的复制；以管理员身份运行的窗口里没有作用。\
            只在按住 Ctrl 拖动时才看拖的是什么文件，不记录，不联网。"
            .into(),
        ..Group::default()
    });
    page
}

/// When all is done.
pub fn finished(job: &Job) -> String {
    let failed = job.failed();
    let made = result(job.to);
    match (job.results.iter().flatten().count() - failed, failed) {
        _ if job.cancelled => "已取消".into(),
        (_, 0) => format!("已转成{}{made}", if made.is_ascii() { " " } else { "" }),
        (0, 1) => "没有转成".into(),
        (0, n) => format!("{n} 个都没有转成"),
        (_, n) => format!("有 {n} 个没有转成"),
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
