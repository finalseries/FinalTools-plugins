//! The panel. From the top: where pictures go in, what became of them, and below that the settings, which most people set
//! once. Where FinalTools has a page for them ([`crate::page`]) there is only how hard to press, and what was set there.
//! The place to drop on never moves, since a drag may be on its way there.

use ft_plugin_guest::core::ui::{Kind, ListRow, Node, Picture, RowButton, TextStyle, Tree};
use tinyimg_core::{size_text, Format, Mode};

use crate::files::EXTENSIONS;
use crate::page::{BESIDE, REPLACE};
use crate::settings::{Job, Level};
use crate::state::{Entry, Phase, Stage, State};
use crate::tinify::key_ok;
use crate::typed::bytes_text;
use crate::work::{change_text, saved};

const LIMITS: &str =
    "可以在上面的输入框写限制：200k（每张不超过）、1920px（最长边）、70（JPG 质量），用空格隔开";

impl State {
    pub fn tree(&self) -> Tree {
        let cloud = self.uploads();
        let mut lines = vec![node(
            "drop",
            Kind::DropZone {
                label: match (cloud, self.settings.replace) {
                    (true, false) => "把图片拖到这里：上传到 Tinify 压缩，存到原图旁边",
                    (true, true) => "把图片拖到这里：上传到 Tinify 压缩，替换原图",
                    (false, false) => "把 PNG、JPG、WebP 拖到这里：压缩后存到原图旁边",
                    (false, true) => "把 PNG、JPG、WebP 拖到这里：压缩后替换原图",
                }
                .into(),
                accept: EXTENSIONS.map(String::from).into(),
                multiple: true,
                slim: false,
            },
        )];
        if !self.files.is_empty() {
            self.pictures(&mut lines);
        }
        let choosing = self.choosing.is_some();
        let choose = if choosing {
            "正在选择…"
        } else {
            "选择图片…"
        };
        let mut sources = vec![
            button("choose", choose, !choosing),
            button("paste", "添加已复制的图片", true),
        ];
        let results = self.results().count();
        if results > 0 && self.files.iter().all(|e| e.phase.finished()) {
            let label = format!("复制 {results} 张结果");
            sources.insert(0, button("copy", &label, true));
        }
        if !self.files.is_empty() {
            sources.push(button("clear", "清空列表", true));
        }
        lines.push(row("sources", sources));
        lines.push(node("over-settings", Kind::Divider));
        if !cloud {
            self.level(&mut lines);
        }
        if !cloud || self.typed.unknown.is_some() {
            lines.push(text("limits", &self.limits(), TextStyle::Hint));
        }
        if self.apart {
            let at = "存到哪里、用不用云端：管理中心 › 我的扩展 › TinyImg";
            let said = format!("{}。{at}", self.where_done());
            lines.push(text("place-meaning", &said, TextStyle::Hint));
        } else {
            self.saves(&mut lines);
            self.place(&mut lines);
        }
        // Last, next to the settings that were just changed, and so that it moves none of them when it appears.
        let outdated = self.outdated();
        if outdated > 0 {
            let label = match self.job() {
                Job::Cloud(_) => format!("上传到 Tinify 重做 {outdated} 张"),
                Job::Local(_) => format!("按新设置重做 {outdated} 张"),
            };
            lines.push(button("redo", &label, true));
        }
        Tree {
            root: node("root", Kind::Column { children: lines }),
        }
    }

    /// What became of the pictures, as a whole and one by one.
    fn pictures(&self, lines: &mut Vec<Node>) {
        let finished = self.files.iter().filter(|e| e.phase.finished()).count();
        let all = self.files.len();
        lines.push(text("summary", &self.summary(finished), TextStyle::Body));
        if finished < all {
            let value = Some(finished as f32 / all as f32);
            lines.push(node("progress", Kind::Progress { value }));
        }
        let job = self.job();
        let rows = self.files.iter().map(|e| self.row(e, &job)).collect();
        lines.push(node("files", Kind::List { rows }));
        if let Some(look) = self.look {
            lines.push(match look.stage {
                Stage::Wanted | Stage::Making => {
                    text("look-state", "正在准备对比…", TextStyle::Hint)
                }
                Stage::Failed => text(
                    "look-state",
                    "无法对比：原图或压缩后的文件读不了",
                    TextStyle::Hint,
                ),
                Stage::Shown => node(
                    "look",
                    Kind::Picture {
                        picture: Picture::Sent {
                            picture: look.picture(),
                        },
                        caption: "左：原图　右：压缩后（同一处细节，按原始像素显示）".into(),
                        large: false,
                        spots: Vec::new(),
                    },
                ),
            });
        }
    }

    fn summary(&self, finished: usize) -> String {
        let (mut done, mut before, mut after, mut small, mut failed) = (0, 0, 0, 0, 0);
        for entry in &self.files {
            match entry.phase {
                Phase::Done { size, .. } => {
                    (done, before, after) = (done + 1, before + entry.size, after + size)
                }
                Phase::Small => small += 1,
                Phase::Failed(_) => failed += 1,
                _ => {}
            }
        }
        let mut parts = Vec::new();
        if finished < self.files.len() {
            parts.push(format!("正在压缩 {finished}/{}", self.files.len()));
        }
        if done > 0 {
            let (change, saved) = (change_text(before, after), saved(before, after));
            parts.push(format!("{done} 张已保存：{change}，省了 {saved}"));
        }
        if small > 0 {
            parts.push(format!("{small} 张已经够小"));
        }
        if failed > 0 {
            parts.push(format!("{failed} 张失败"));
        }
        parts.join(" · ")
    }

    fn row(&self, entry: &Entry, job: &Job) -> ListRow {
        let (mut right, mut buttons) = (String::new(), Vec::new());
        let mut add = |id: &str, label: &str| {
            buttons.push(RowButton {
                id: id.into(),
                label: label.into(),
            })
        };
        let subtitle = match &entry.phase {
            Phase::Queued | Phase::QueuedDownload => "排队中".into(),
            Phase::Working => "正在处理…".into(),
            Phase::Uploading(_) => "正在上传到 Tinify…".into(),
            Phase::Downloading(_) => "正在从 Tinify 下载…".into(),
            Phase::Checking => "正在检查 Tinify 的结果…".into(),
            Phase::Writing => "正在保存…".into(),
            Phase::Done {
                size,
                width,
                height,
            } => {
                right = format!("−{}", saved(entry.size, *size));
                let shown = self.look.is_some_and(|l| l.file == entry.id);
                add("look", if shown { "收起对比" } else { "对比" });
                add("reveal", "打开位置");
                let mut said = change_text(entry.size, *size);
                if entry
                    .probe
                    .is_some_and(|p| (p.width, p.height) != (*width, *height))
                {
                    said += &format!(" · 缩到 {width}×{height}");
                }
                if entry.replaced() {
                    said += " · 已替换原图";
                }
                if let Some(note) = &entry.note {
                    said += &format!(" · {note}");
                }
                said + &over(entry, *size)
            }
            Phase::Small => {
                let lossless =
                    matches!(&entry.job, Job::Local(options) if options.mode == Mode::Lossless);
                let format = entry.probe.map(|p| p.format);
                let why = match (&entry.job, format) {
                    (Job::Local(_), Some(Format::Jpeg)) if lossless => "无损模式不压缩 JPG",
                    (Job::Local(_), Some(Format::WebP)) => "本机只能无损压缩 WebP，这张压不小",
                    _ => "已经够小，不用另存",
                };
                let mut said = format!("{}，{why}", size_text(entry.size));
                if let Some(note) = &entry.note {
                    said += &format!(" · {note}");
                }
                said + &over(entry, entry.size)
            }
            Phase::Failed(fail) => {
                if fail.retry {
                    add("retry", entry.retry_label(job));
                }
                format!("失败：{}", fail.why)
            }
        };
        if !entry.phase.finished() {
            right = size_text(entry.size);
            if entry.phase != Phase::Writing {
                add("remove", "取消");
            }
        }
        ListRow {
            id: entry.id.to_string(),
            icon: None,
            title: entry.name.clone(),
            subtitle,
            right,
            buttons,
        }
    }

    /// The level the pictures get. A typed quality stands in for it.
    fn chosen(&self) -> Option<Level> {
        let typed = self.typed.quality.is_some();
        (!typed).then_some(self.settings.level)
    }

    /// How hard to press.
    fn level(&self, lines: &mut Vec<Node>) {
        let chosen = self.chosen();
        let mut levels: Vec<Node> = Level::ALL
            .iter()
            .map(|l| choice(l.id(), l.label(), chosen == Some(*l)))
            .collect();
        levels.push(text(
            "level-meaning",
            chosen.map_or("质量按输入框里写的", Level::meaning),
            TextStyle::Hint,
        ));
        lines.push(row("levels", levels));
    }

    /// The limits typed for this task.
    fn limits(&self) -> String {
        let (typed, chosen) = (&self.typed, self.chosen());
        let mut limits = Vec::new();
        if let Some(bytes) = typed.max_bytes {
            let lossless = chosen == Some(Level::Lossless);
            let but = if lossless {
                "（无损时不保证）"
            } else {
                ""
            };
            limits.push(format!("每张不超过 {}{but}", bytes_text(bytes)));
        }
        if let Some(side) = typed.max_side {
            limits.push(format!("最长边 {side} 像素"));
        }
        if let Some(quality) = typed.quality {
            limits.push(format!("JPG 质量 {quality}"));
        }
        let mut said = limits.join(" · ");
        if let Some(word) = &typed.unknown {
            let gap = if said.is_empty() { "" } else { "。" };
            said += &format!(
                "{gap}看不懂「{word}」：大小写 200k 或 2m，最长边写 1920px，JPG 质量写 1 到 100"
            );
        }
        if said.is_empty() {
            said = LIMITS.into();
        }
        said
    }

    /// Where the results go.
    fn saves(&self, lines: &mut Vec<Node>) {
        let replace = self.settings.replace;
        let meaning = if replace { REPLACE } else { BESIDE };
        let saves = vec![
            choice("beside", "存到原图旁边", !replace),
            choice("replace", "替换原图", replace),
            text("save-meaning", meaning, TextStyle::Hint),
        ];
        lines.push(row("saves", saves));
    }

    /// Where the work is done, in words.
    fn where_done(&self) -> String {
        let s = &self.settings;
        let on_way = |e: &&Entry| matches!(e.job, Job::Cloud(_)) && !e.phase.finished();
        let still = self.files.iter().filter(on_way).count();
        if s.uses_cloud() && !self.uploads() {
            if still > 0 {
                format!("写了限制：新加的在本机压缩；之前加的 {still} 张仍会用 Tinify")
            } else {
                "写了限制：这次在本机压缩，不会上传".into()
            }
        } else if s.uses_cloud() {
            "画质由 Tinify 决定；图片在它的服务器上最多保留 48 小时".into()
        } else if still > 0 {
            format!("新加的在本机压缩；之前加的 {still} 张仍在和 Tinify 往来")
        } else if s.cloud {
            "还没有密钥，图片先在本机压缩，不会上传".into()
        } else {
            "图片不会离开这台电脑".into()
        }
    }

    /// The same, to be chosen.
    fn place(&self, lines: &mut Vec<Node>) {
        let s = &self.settings;
        let places = vec![
            choice("local", "本机", !s.cloud),
            choice("cloud", "Tinify 云端", s.cloud),
            text("place-meaning", &self.where_done(), TextStyle::Hint),
        ];
        lines.push(row("places", places));
        if !s.cloud {
            return;
        }
        let key = if self.key_editing || !key_ok(&s.key) {
            vec![node(
                "key",
                Kind::TextField {
                    value: self.key_draft.clone(),
                    placeholder: "粘贴你的 Tinify API 密钥，按 Enter".into(),
                    masked: true,
                },
            )]
        } else {
            let kept = if self.confirmed_key == s.key {
                "密钥已加密保存在这台电脑"
            } else if self.keeps {
                "密钥已设置，尚未确认保存"
            } else {
                "密钥只用到面板关闭为止"
            };
            let count = self.cloud_count.as_ref().filter(|c| c.key == s.key);
            let count = count.map(|c| format!(" · 本月已用 {} 次", c.times));
            let said = format!("{kept}{}", count.unwrap_or_default());
            vec![
                button("change_key", "更换密钥", true),
                text("key-state", &said, TextStyle::Hint),
            ]
        };
        lines.push(row("key-row", key));
        let terms = "密钥在 tinify.com 申请，每月 500 次免费。条款：https://tinypng.com/terms";
        lines.push(text("terms", terms, TextStyle::Hint));
    }
}

/// Said of a result that could not be made small enough.
fn over(entry: &Entry, size: u64) -> String {
    let limit = entry.over(size).map(bytes_text);
    limit.map_or_else(String::new, |l| format!(" · 仍超过 {l}"))
}

fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

fn row(id: &str, children: Vec<Node>) -> Node {
    node(id, Kind::Row { children })
}

fn text(id: &str, text: &str, style: TextStyle) -> Node {
    let text = text.into();
    node(id, Kind::Text { text, style })
}

fn button(id: &str, label: &str, enabled: bool) -> Node {
    let label = label.into();
    node(
        id,
        Kind::Button {
            label,
            enabled,
            strong: false,
        },
    )
}

/// One of several of which one is chosen. Its width does not change with the choice.
fn choice(id: &str, label: &str, chosen: bool) -> Node {
    let mark = if chosen { '●' } else { '○' };
    button(id, &format!("{mark} {label}"), true)
}
