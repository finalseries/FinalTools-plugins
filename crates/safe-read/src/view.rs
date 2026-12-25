//! What to show of a preview. How it looks is for whoever draws it; what it has to say is here.

use std::sync::Arc;

use crate::facts::{About, Fact, Picture};
use crate::kind::Format;
use crate::reason::Reason;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    /// What [`crate::Previewer::select`] gave for it. What the person does about this view is done to that choice.
    pub choice: u64,
    /// The name of what was chosen, with nothing hidden in it.
    pub name: String,
    pub state: State,
    /// What the file is, when its extension says something else.
    pub actual: Option<Format>,
    /// It was changed since, or while it was read.
    pub changed: bool,
    /// There is no file where it was.
    pub gone: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Loading,
    /// It is being fetched, as the person asked.
    Fetching,
    Content(Content),
    Card(Card),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Content {
    /// What the decoder made of the file, in order.
    pub parts: Vec<Arc<[u8]>>,
    /// More may come.
    pub coming: bool,
    /// It ended, and this is not all.
    pub partial: Option<Partial>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Partial {
    /// In what the format counts.
    pub shown: u64,
    pub total: Option<u64>,
    /// None when that is all the format shows of a file.
    pub why: Option<Reason>,
}

/// Shown in place of the content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// Why there is no content. None for what has none to show.
    pub why: Option<Why>,
    pub about: About,
    /// What Windows calls things of this kind.
    pub kind: Fact<String>,
    /// How it shows them: never what a file brings along.
    pub icon: Option<Picture>,
    pub size: Fact<u64>,
    /// In units of 100 ns since 1601.
    pub modified: Fact<u64>,
}

impl Card {
    /// One of which nothing more is known, and nothing more comes.
    pub fn of(why: Option<Why>, about: About) -> Card {
        Card {
            why,
            about,
            kind: Fact::Unknown,
            icon: None,
            size: Fact::Unknown,
            modified: Fact::Unknown,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    Failed(Reason),
    /// The content is online, and stays there until the person asks for it.
    Online,
    /// A link to this place on another computer.
    Elsewhere(String),
    /// It is a shortcut, and nobody follows it.
    Shortcut,
    /// The drive cannot be used now.
    Drive(Reason),
    Empty,
    /// No file of a disk: in a phone, an archive, the recycle bin.
    NoFile,
    /// A kind of file the person does not want to see.
    Skipped,
    Unsupported(Option<Format>),
    /// Windows lacks what it takes to show this format.
    NoSupport(Format),
}

/// What the person can do about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// [`crate::Previewer::reload`]
    Reload,
    /// [`crate::Previewer::fetch`]
    Fetch,
}

impl Why {
    pub fn text(&self) -> String {
        match self {
            Why::Failed(reason) => reason.text(),
            Why::Online => "内容只在线上，没有下载到本机".into(),
            Why::Elsewhere(_) => "这个链接指向其他位置，没有打开，也没有检查目标是否存在".into(),
            Why::Shortcut => "这是快捷方式，没有检查目标是否存在".into(),
            Why::Drive(reason) => reason.of_drive().into(),
            Why::Empty => "文件是空的".into(),
            Why::NoFile => "这里的项目不能直接预览".into(),
            Why::Skipped => "此类型已设定为略过预览".into(),
            Why::Unsupported(Some(format)) => format!("暂不支持预览 {} 文件", format.name()),
            Why::Unsupported(None) => "不支持预览这种类型的文件".into(),
            Why::NoSupport(format) => {
                format!("这是 {} 图片，系统缺少对它的支持", format.name())
            }
        }
    }
}

impl View {
    /// The button there is, and what it says.
    pub fn action(&self) -> Option<(Action, &'static str)> {
        const RETRY: &str = "重试";
        match &self.state {
            State::Card(card) => match card.why.as_ref()? {
                Why::Online => Some((Action::Fetch, "下载并预览")),
                // To look at it again would only find it online, as before.
                Why::Failed(Reason::DownloadFailed) => Some((Action::Fetch, RETRY)),
                Why::Failed(_) | Why::Drive(_) => Some((Action::Reload, RETRY)),
                _ => None,
            },
            State::Content(content) => {
                let failed = content.partial.is_some_and(|p| p.why.is_some());
                failed
                    .then_some((Action::Reload, RETRY))
                    .or(self.changed.then_some((Action::Reload, "重新加载")))
            }
            State::Loading | State::Fetching => None,
        }
    }

    /// Everything there is to say beside the content, a line each.
    pub fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if let Some(format) = self.actual {
            notes.push(format!("实际格式是 {}", format.name()));
        }
        match &self.state {
            State::Loading => notes.push("正在读取…".into()),
            State::Fetching => notes.push("正在下载…".into()),
            State::Card(card) => notes.extend(card.why.as_ref().map(Why::text)),
            State::Content(content) => {
                if let Some(partial) = content.partial {
                    notes.push(partial.text());
                }
            }
        }
        if self.gone {
            notes.push("原位置已找不到这个文件".into());
        } else if self.changed {
            notes.push("文件已更改，可以重新加载".into());
        }
        notes
    }
}

impl Partial {
    fn text(self) -> String {
        let part = match self.total {
            // There is some of each, and not all of that.
            Some(total) if total == self.shown => "内容不完整".into(),
            Some(total) => format!("只显示了一部分：{} / {total}", self.shown),
            None => format!("只显示了一部分：{}，总量未知", self.shown),
        };
        match self.why {
            Some(why) => format!("{part}。{}", why.text()),
            None => part,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(state: State) -> View {
        View {
            choice: 1,
            name: "a".into(),
            state,
            actual: None,
            changed: false,
            gone: false,
        }
    }

    fn card(why: Why) -> View {
        view(State::Card(Card::of(Some(why), About::File)))
    }

    #[test]
    fn only_what_may_go_otherwise_next_time_has_a_button() {
        for (why, action) in [
            (Why::Failed(Reason::InUse), Some(Action::Reload)),
            (Why::Failed(Reason::DownloadFailed), Some(Action::Fetch)),
            (Why::Online, Some(Action::Fetch)),
            (Why::Unsupported(None), None),
            (Why::NoSupport(Format::Heic), None),
            (Why::Empty, None),
            (Why::Shortcut, None),
            (Why::Drive(Reason::Disconnected), Some(Action::Reload)),
            (Why::Elsewhere(r"\\a\b\c".into()), None),
        ] {
            assert_eq!(card(why.clone()).action().map(|a| a.0), action, "{why:?}");
        }
    }

    #[test]
    fn a_part_says_how_much_it_is() {
        let of = |total, why| Partial {
            shown: 5,
            total,
            why,
        };
        assert_eq!(of(Some(9), None).text(), "只显示了一部分：5 / 9");
        assert_eq!(of(Some(5), None).text(), "内容不完整");
        assert!(of(None, None).text().ends_with("总量未知"));
        assert!(of(Some(9), Some(Reason::TimedOut)).text().contains("超时"));
    }

    #[test]
    fn gone_says_more_than_changed() {
        let mut view = view(State::Content(Content::default()));
        view.changed = true;
        assert_eq!(view.notes(), ["文件已更改，可以重新加载"]);
        assert_eq!(view.action(), Some((Action::Reload, "重新加载")));
        view.gone = true;
        assert_eq!(view.notes(), ["原位置已找不到这个文件"]);
    }
}
