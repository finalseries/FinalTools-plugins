//! What the panel shows: a place to drop files on, what they can become, and what became of the last ones.

use convert_core::To;
use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::settings::{Group, Kind as Set, Page, Row};
use ft_plugin_guest::core::ui::{Kind, ListRow, Node, RowButton, TextStyle, Tree};
use lang::{tr, trf, Text};

use crate::hub::Job;
use crate::settings::Settings;
use crate::work::{did, label, name};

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
const HOW: Text = Text::new(
    "也可以先按住 Ctrl 再拖文件，鼠标旁会出现圆环，拖到要的格式上放开",
    "You can also hold Ctrl and then drag files. A ring appears by the pointer. Drop the files on a format"
);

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
            label: tr!(
                "把图片、PDF、视频、音频或文档拖到这里",
                "Drop images, PDFs, videos, audio, or documents here"
            )
            .into(),
            accept: Vec::new(),
            multiple: true,
            slim: look.job.is_some() || look.asks > 0 || !look.picked.is_empty(),
        },
    ));
    if !look.picked.is_empty() {
        let names: Vec<_> = look.picked.iter().take(NAMES).map(|f| name(f)).collect();
        let mut names = names.join(lang::comma());
        let count = look.picked.len();
        if count > NAMES {
            names += &trf!(zh: (" 等 {count} 个文件"), en: (", and {} more", count - NAMES));
        }
        all.push(text("picked", &names, TextStyle::Body));
        if look.offers.is_empty() {
            let none =
                tr!(
                    "这些文件不能一起转。能一起转的是：图片和 PDF，视频和音频，Word、Markdown 和 TXT。",
                    "These files can’t be converted together. You can combine images with PDFs, videos with audio, or Word, Markdown, and TXT files."
                );
            all.push(text("none", none, TextStyle::Hint));
        }
        let make = |to: &To| {
            let id = format!("{MAKE}{}", crate::work::number(*to));
            button(&id, label(*to), true)
        };
        let mut children: Vec<_> = look.offers.iter().map(make).collect();
        children.push(button(CLEAR, tr!("清空", "Clear"), false));
        all.push(node("makes", Kind::Row { children }));
    }
    if look.asks > 0 {
        let what = trf!(
            "这是免费的开源程序，视频、音频、WebP 和 AVIF 由它来转。从 GitHub 下载 {SIZE}，占 106 MB，只要一次。",
            "FFmpeg is a free, open-source app that converts video, audio, WebP, and AVIF. It’s a one-time {SIZE} download from GitHub and takes up 106 MB."
        );
        let children = vec![
            button(FETCH, tr!("下载并开始转", "Download and Convert"), true),
            button(NOT, tr!("不用了", "Not Now"), false),
        ];
        all.push(node("line0", Kind::Divider));
        let title = trf!(
            zh: ("{} 个文件在等 FFmpeg", look.asks),
            en: ("{} waiting for FFmpeg", lang::count(look.asks, "file", "files"))
        );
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
            (
                RING,
                tr!(
                    "按住 Ctrl 拖文件时显示圆环",
                    "Show the ring when dragging files with Ctrl"
                ),
                look.settings.ring,
            ),
            (
                MENU,
                tr!(
                    "在文件的右键菜单里显示",
                    "Show in the right-click menu of files"
                ),
                look.settings.menu,
            ),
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
            tr!(
                "圆环现在由「快捷圆环」显示：先按住 Ctrl 再拖文件，拖到要的格式上放开。",
                "Quick Ring shows the ring. Hold Ctrl, drag files, and drop them on a format."
            )
        }
        true => HOW.s(),
        false => tr!(
            "圆环已关闭，可以在「管理中心 › 我的扩展」里打开。",
            "The ring is off. Turn it on in Management Center › My Extensions."
        ),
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
            let more = trf!(
                zh: ("后面还有 {waiting} 批"),
                en: ("{} waiting", lang::count(waiting, "more batch", "more batches"))
            );
            all.push(text("waiting", &more, TextStyle::Hint));
        }
        all.push(button(CANCEL, tr!("取消", "Cancel"), false));
    }
    let row = |n: usize| {
        let path = &job.files[n];
        let (subtitle, buttons) = match &job.results[n] {
            None if job.is_going() && job.parts[n] > 0.0 => (
                trf!("已完成 {}%", "{}% done", (job.parts[n] * 100.0) as u32),
                Vec::new(),
            ),
            None if job.is_going() => (tr!("还没开始", "Not started").into(), Vec::new()),
            None => (String::new(), Vec::new()),
            Some(Err(why)) => (why.to_string(), Vec::new()),
            Some(Ok(made)) if made == path => (
                tr!(
                    "已经够小，没有另存",
                    "Already small enough, so no copy was saved"
                )
                .into(),
                Vec::new(),
            ),
            Some(Ok(made)) => {
                let show = RowButton {
                    id: SHOW.into(),
                    label: tr!("打开位置", "Show in Folder").into(),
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
        let more = trf!(
            "只列出 {ROWS} 个，一共 {} 个",
            "Showing {ROWS} of {}",
            job.files.len()
        );
        all.push(text("more", &more, TextStyle::Hint));
    }
    all
}

/// 我的扩展's.
pub fn page(settings: Settings, is_elsewhere: bool) -> Page {
    let mut page = Page::new();
    let ring_title = tr!("拖放圆环", "Drop ring");
    let ring = match is_elsewhere {
        true => Row {
            id: RING.into(),
            title: ring_title.into(),
            detail: tr!(
                "装了「快捷圆环」，由它来显示。在它的设置里开关",
                "Quick Ring is installed and shows the ring. Turn it on or off in Quick Ring’s settings"
            ).into(),
            off: false,
            kind: Set::Info {
                value: tr!("快捷圆环", "Quick Ring").into(),
                level: Level::Info,
            },
        },
        false => Row {
            id: RING.into(),
            title: ring_title.into(),
            detail: tr!(
                "先按住 Ctrl 再拖文件，鼠标旁出现圆环，选一个格式就转",
                "Hold Ctrl, then drag files. A ring appears by the pointer. Choose a format to convert them"
            ).into(),
            off: false,
            kind: Set::Switch { on: settings.ring },
        },
    };
    page.groups.push(Group {
        rows: vec![
            ring,
            Row {
                id: MENU.into(),
                title: tr!("右键菜单", "Right-click menu").into(),
                detail: trf!(
                    "右键点文件，在「显示更多选项 › {}」里",
                    "Right-click a file, then choose Show more options › {}",
                    crate::menu::TITLE
                ),
                off: false,
                kind: Set::Switch { on: settings.menu },
            },
        ],
        note: tr!(
            "在关闭面板后也要用，请保持「在后台运行」开启。\
            拖到一半才按 Ctrl，还是原来的复制；以管理员身份运行的窗口里没有作用。\
            只在按住 Ctrl 拖动时才看拖的是什么文件，不记录，不上传。",
            "To keep using these after you close the panel, leave “Run in background” on. \
            Pressing Ctrl after you start dragging still copies files as usual. These don’t work in windows that run as \
            administrator. Files you drag are checked only while you hold Ctrl. Nothing is recorded or uploaded."
        )
        .into(),
        ..Group::default()
    });
    page
}

/// When all is done.
pub fn finished(job: &Job) -> String {
    let failed = job.failed();
    let is_other = crate::work::is_other(job.to);
    let files = |n| lang::count(n, "file", "files");
    match (job.results.iter().flatten().count() - failed, failed) {
        _ if job.cancelled => tr!("已取消", "Canceled").into(),
        (_, 0) if job.is_as_small() => tr!(
            "已经够小，没有另存",
            "Already small enough, so no copy was saved"
        )
        .into(),
        (_, 0) => match job.saved() {
            Some(percent) => trf!("{}，小了 {percent}%", "{}, {percent}% smaller", did(job.to)),
            None => did(job.to),
        },
        (0, 1) if is_other => tr!("没有转成", "The file couldn’t be converted").into(),
        (0, 1) => tr!("没有做成", "The file couldn’t be processed").into(),
        (0, n) if is_other => {
            trf!(
                "{n} 个都没有转成",
                "None of the {n} files could be converted"
            )
        }
        (0, n) => trf!(
            "{n} 个都没有做成",
            "None of the {n} files could be processed"
        ),
        (_, n) if is_other => {
            trf!(zh: ("有 {n} 个没有转成"), en: ("{} couldn’t be converted", files(n)))
        }
        (_, n) => trf!(zh: ("有 {n} 个没有做成"), en: ("{} couldn’t be processed", files(n))),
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
