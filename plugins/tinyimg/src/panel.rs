//! The panel. From the top: where pictures go in, what became of them, and below that the settings, which most people set
//! once. Where FinalTools has a page for them ([`crate::page`]) there is only how hard to press, and what was set there.
//! The place to drop on never moves, since a drag may be on its way there.

use ft_plugin_guest::core::ui::{Kind, ListRow, Node, Picture, RowButton, TextStyle, Tree};
use lang::{tr, trf, Text};
use tinyimg_core::{size_text, Format, Mode};

use crate::files::EXTENSIONS;
use crate::page::{BESIDE, REPLACE};
use crate::settings::{Job, Level};
use crate::state::{Entry, Phase, Stage, State};
use crate::tinify::key_ok;
use crate::typed::bytes_text;
use crate::work::{change_text, saved};

const LIMITS: Text = Text::new(
        "可以在上面的输入框写限制：200k（每张不超过）、1920px（最长边）、70（JPG 质量），用空格隔开",
        "To set limits, type them above with spaces between: 200k (largest file size), 1920px (longest side), 70 (JPG quality)"
    );

impl State {
    pub fn tree(&self) -> Tree {
        let cloud = self.uploads();
        let mut lines = vec![node(
            "drop",
            Kind::DropZone {
                label: match (cloud, self.settings.replace) {
                    (true, false) => tr!(
                        "把图片拖到这里：上传到 Tinify 压缩，存到原图旁边",
                        "Drop images here to compress them with Tinify and save next to the originals"
                    ),
                    (true, true) => tr!(
                        "把图片拖到这里：上传到 Tinify 压缩，替换原图",
                        "Drop images here to compress them with Tinify and replace the originals"
                    ),
                    (false, false) => tr!(
                        "把 PNG、JPG、WebP 拖到这里：压缩后存到原图旁边",
                        "Drop PNG, JPG, or WebP images here to compress and save next to the originals"
                    ),
                    (false, true) => tr!(
                        "把 PNG、JPG、WebP 拖到这里：压缩后替换原图",
                        "Drop PNG, JPG, or WebP images here to compress and replace the originals"
                    ),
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
            tr!("正在选择…", "Choosing…")
        } else {
            tr!("选择图片…", "Choose Images…")
        };
        let mut sources = vec![
            button("choose", choose, !choosing),
            button("paste", tr!("添加已复制的图片", "Add Copied Images"), true),
        ];
        let results = self.results().count();
        if results > 0 && self.files.iter().all(|e| e.phase.finished()) {
            let label = trf!(
                zh: ("复制 {results} 张结果"),
                en: ("Copy {}", lang::count(results, "Result", "Results"))
            );
            sources.insert(0, button("copy", &label, true));
        }
        if !self.files.is_empty() {
            sources.push(button("clear", tr!("清空列表", "Clear List"), true));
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
            let done = self.where_done();
            let said = trf!(
                "{done}。存到哪里、用不用云端：管理中心 › 我的扩展 › TinyImg",
                "{done}. To change where images are saved or use the cloud, go to Management Center › My Extensions › TinyImg."
            );
            lines.push(text("place-meaning", &said, TextStyle::Hint));
        } else {
            self.saves(&mut lines);
            self.place(&mut lines);
        }
        // Last, next to the settings that were just changed, and so that it moves none of them when it appears.
        let outdated = self.outdated();
        if outdated > 0 {
            let label = match self.job() {
                Job::Cloud(_) => trf!(
                    zh: ("上传到 Tinify 重做 {outdated} 张"),
                    en: ("Redo {} with Tinify", lang::count(outdated, "Image", "Images"))
                ),
                Job::Local(_) => trf!(
                    zh: ("按新设置重做 {outdated} 张"),
                    en: ("Redo {} with New Settings", lang::count(outdated, "Image", "Images"))
                ),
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
                Stage::Wanted | Stage::Making => text(
                    "look-state",
                    tr!("正在准备对比…", "Preparing the comparison…"),
                    TextStyle::Hint,
                ),
                Stage::Failed => text(
                    "look-state",
                    tr!(
                        "无法对比：原图或压缩后的文件读不了",
                        "Couldn’t compare. The original or the compressed file can’t be read."
                    ),
                    TextStyle::Hint,
                ),
                Stage::Shown => node(
                    "look",
                    Kind::Picture {
                        picture: Picture::Sent {
                            picture: look.picture(),
                        },
                        caption: tr!(
                            "左：原图　右：压缩后（同一处细节，按原始像素显示）",
                            "Left: original. Right: compressed. The same detail, at actual size."
                        )
                        .into(),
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
            parts.push(trf!(
                "正在压缩 {finished}/{}",
                "Compressing {finished} of {}",
                self.files.len()
            ));
        }
        if done > 0 {
            let (change, saved) = (change_text(before, after), saved(before, after));
            parts.push(trf!(
                zh: ("{done} 张已保存：{change}，省了 {saved}"),
                en: ("{} saved: {change}, {saved} smaller", lang::count(done, "image", "images"))
            ));
        }
        if small > 0 {
            parts.push(trf!("{small} 张已经够小", "{small} already small enough"));
        }
        if failed > 0 {
            parts.push(trf!("{failed} 张失败", "{failed} failed"));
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
            Phase::Queued | Phase::QueuedDownload => tr!("排队中", "Waiting").into(),
            Phase::Working => tr!("正在处理…", "Compressing…").into(),
            Phase::Uploading(_) => tr!("正在上传到 Tinify…", "Uploading to Tinify…").into(),
            Phase::Downloading(_) => tr!("正在从 Tinify 下载…", "Downloading from Tinify…").into(),
            Phase::Checking => tr!(
                "正在检查 Tinify 的结果…",
                "Checking the result from Tinify…"
            )
            .into(),
            Phase::Writing => tr!("正在保存…", "Saving…").into(),
            Phase::Done {
                size,
                width,
                height,
            } => {
                right = format!("−{}", saved(entry.size, *size));
                let shown = self.look.is_some_and(|l| l.file == entry.id);
                add(
                    "look",
                    if shown {
                        tr!("收起对比", "Hide Comparison")
                    } else {
                        tr!("对比", "Compare")
                    },
                );
                add("reveal", tr!("打开位置", "Show in Folder"));
                let mut said = change_text(entry.size, *size);
                if entry
                    .probe
                    .is_some_and(|p| (p.width, p.height) != (*width, *height))
                {
                    said += &trf!(" · 缩到 {width}×{height}", " · Resized to {width}×{height}");
                }
                if entry.replaced() {
                    said += tr!(" · 已替换原图", " · Replaced the original");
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
                    (Job::Local(_), Some(Format::Jpeg)) if lossless => tr!(
                        "无损模式不压缩 JPG",
                        "Lossless doesn’t compress JPG"
                    ),
                    (Job::Local(_), Some(Format::WebP)) => tr!(
                        "本机只能无损压缩 WebP，这张压不小",
                        "WebP is only compressed losslessly on this PC, and this image can’t get any smaller"
                    ),
                    _ => tr!("已经够小，不用另存", "Already small enough, so no copy was saved"),
                };
                let mut said = trf!("{}，{why}", "{} · {why}", size_text(entry.size));
                if let Some(note) = &entry.note {
                    said += &format!(" · {note}");
                }
                said + &over(entry, entry.size)
            }
            Phase::Failed(fail) => {
                if fail.retry {
                    add("retry", entry.retry_label(job));
                }
                trf!("失败：{}", "Failed: {}", fail.why)
            }
        };
        if !entry.phase.finished() {
            right = size_text(entry.size);
            if entry.phase != Phase::Writing {
                add("remove", tr!("取消", "Cancel"));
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
            chosen.map_or(
                tr!("质量按输入框里写的", "Uses the quality you typed"),
                Level::meaning,
            ),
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
            let most = bytes_text(bytes);
            limits.push(if lossless {
                trf!(
                    "每张不超过 {most}（无损时不保证）",
                    "Up to {most} each (not guaranteed with Lossless)"
                )
            } else {
                trf!("每张不超过 {most}", "Up to {most} each")
            });
        }
        if let Some(side) = typed.max_side {
            limits.push(trf!("最长边 {side} 像素", "Longest side {side} px"));
        }
        if let Some(quality) = typed.quality {
            limits.push(trf!("JPG 质量 {quality}", "JPG quality {quality}"));
        }
        let mut said = limits.join(" · ");
        if let Some(word) = &typed.unknown {
            if !said.is_empty() {
                said += tr!("。", ". ");
            }
            said += &trf!(
                "看不懂「{word}」：大小写 200k 或 2m，最长边写 1920px，JPG 质量写 1 到 100",
                "“{word}” isn’t a limit. Type a file size like 200k or 2m, a longest side like 1920px, or a JPG quality from 1 to 100."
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
            choice(
                "beside",
                tr!("存到原图旁边", "Save Next to Original"),
                !replace,
            ),
            choice("replace", tr!("替换原图", "Replace Original"), replace),
            text("save-meaning", &meaning, TextStyle::Hint),
        ];
        lines.push(row("saves", saves));
    }

    /// Where the work is done, in words. What follows is another sentence, so it has no full stop.
    fn where_done(&self) -> String {
        let s = &self.settings;
        let on_way = |e: &&Entry| matches!(e.job, Job::Cloud(_)) && !e.phase.finished();
        let still = self.files.iter().filter(on_way).count();
        if s.uses_cloud() && !self.uploads() {
            if still > 0 {
                trf!(
                    "写了限制：新加的在本机压缩；之前加的 {still} 张仍会用 Tinify",
                    "New images are compressed on this PC because you set a limit. Images added earlier ({still}) still go to Tinify"
                )
            } else {
                tr!(
                    "写了限制：这次在本机压缩，不会上传",
                    "These images are compressed on this PC because you set a limit. Nothing is uploaded"
                ).into()
            }
        } else if s.uses_cloud() {
            tr!(
                "画质由 Tinify 决定；图片在它的服务器上最多保留 48 小时",
                "Tinify decides the quality and keeps images on its servers for up to 48 hours"
            )
            .into()
        } else if still > 0 {
            trf!(
                "新加的在本机压缩；之前加的 {still} 张仍在和 Tinify 往来",
                "New images are compressed on this PC. Images added earlier ({still}) are still with Tinify"
            )
        } else if s.cloud {
            tr!(
                "还没有密钥，图片先在本机压缩，不会上传",
                "There’s no key yet, so images are compressed on this PC and not uploaded"
            )
            .into()
        } else {
            tr!("图片不会离开这台电脑", "Images never leave this PC").into()
        }
    }

    /// The same, to be chosen.
    fn place(&self, lines: &mut Vec<Node>) {
        let s = &self.settings;
        let places = vec![
            choice("local", tr!("本机", "This PC"), !s.cloud),
            choice("cloud", tr!("Tinify 云端", "Tinify Cloud"), s.cloud),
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
                    placeholder: tr!(
                        "粘贴你的 Tinify API 密钥，按 Enter",
                        "Paste your Tinify API key and press Enter"
                    )
                    .into(),
                    masked: true,
                },
            )]
        } else {
            let kept = if self.confirmed_key == s.key {
                tr!(
                    "密钥已加密保存在这台电脑",
                    "Your key is encrypted and saved on this PC"
                )
            } else if self.keeps {
                tr!(
                    "密钥已设置，尚未确认保存",
                    "Your key is set, but not confirmed as saved yet"
                )
            } else {
                tr!(
                    "密钥只用到面板关闭为止",
                    "Your key is used only until you close this panel"
                )
            };
            let count = self.cloud_count.as_ref().filter(|c| c.key == s.key);
            let count = count.map(|c| trf!(zh: (" · 本月已用 {} 次", c.times), en: (" · {} this month", lang::count(c.times, "compression", "compressions"))));
            let said = format!("{kept}{}", count.unwrap_or_default());
            vec![
                button("change_key", tr!("更换密钥", "Change Key"), true),
                text("key-state", &said, TextStyle::Hint),
            ]
        };
        lines.push(row("key-row", key));
        let terms = tr!(
            "密钥在 tinify.com 申请，每月 500 次免费。条款：https://tinypng.com/terms",
            "Get a key at tinify.com. 500 compressions a month are free. Terms: https://tinypng.com/terms"
        );
        lines.push(text("terms", terms, TextStyle::Hint));
    }
}

/// Said of a result that could not be made small enough.
fn over(entry: &Entry, size: u64) -> String {
    let limit = entry.over(size).map(bytes_text);
    limit.map_or_else(String::new, |l| trf!(" · 仍超过 {l}", " · Still over {l}"))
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
