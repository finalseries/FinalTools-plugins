//! What to show of a preview. How it looks is for whoever draws it; what it has to say is here.

use std::sync::Arc;

use lang::{tr, trf, Text};
use serde::{Deserialize, Serialize};

use crate::book::Book;
use crate::facts::{About, Fact, Picture};
use crate::film::Film;
use crate::kind::Format;
use crate::play::{clock, Play, Track};
use crate::reason::{self, Reason, Unplayable};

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
    /// By what the file begins with. None for what no format can be told by, such as text.
    pub format: Option<Format>,
    /// What comes after that, one picture in place of the other, if it moves.
    pub film: Option<Film>,
    /// What plays. The parts are the picture that goes with it, if it has one: in the way of `preview-image`.
    pub play: Option<Play>,
    /// What there is to be had of it when it is asked for, if it is read as it is looked at.
    pub book: Option<Book>,
}

/// What a format counts to say how much of a file is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unit {
    /// Whatever it has: pages, pictures.
    Things,
    Bytes,
    /// Microseconds of what plays.
    Time,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Partial {
    pub shown: u64,
    pub total: Option<u64>,
    pub unit: Unit,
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
    /// It is text, in an encoding that is not shown.
    Encoding,
    /// There is only the mark of its encoding in it.
    NoText,
    /// It takes more than a password to open it.
    Protected,
    /// Windows lacks what it takes to show this format.
    NoSupport(Format),
    /// Nothing of it can be played.
    Unplayable(Unplayable),
    Closed(Closed),
}

/// Why an archive does not say what is in it, though nothing is wrong with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Closed {
    /// The list itself is encrypted.
    Locked,
    /// It is in another part of the archive.
    Parts,
    /// It has the name of such a part, and no more is known of it.
    Part,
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
            Why::Online => tr!("内容只在线上，没有下载到本机", "This file is online only and isn’t downloaded to this PC.").into(),
            Why::Elsewhere(_) => tr!("这个链接指向其他位置，没有打开，也没有检查目标是否存在", "This link points to another location. It wasn’t opened, and its target wasn’t checked.").into(),
            Why::Shortcut => tr!("这是快捷方式，没有检查目标是否存在", "This is a shortcut. Its target wasn’t checked.").into(),
            Why::Drive(reason) => reason.of_drive().into(),
            Why::Empty => tr!("文件是空的", "The file is empty.").into(),
            Why::NoFile => tr!("这里的项目不能直接预览", "Items here can’t be previewed.").into(),
            Why::Skipped => tr!("此类型已设定为略过预览", "Previews are turned off for this type of file.").into(),
            Why::Unsupported(Some(format)) => trf!("暂不支持预览 {} 文件", "{} files can’t be previewed yet.", format.name()),
            Why::Unsupported(None) => tr!("不支持预览这种类型的文件", "This type of file can’t be previewed.").into(),
            Why::Encoding => tr!("这是文本文件，但不支持它的编码（UTF-32）", "This is a text file, but its encoding (UTF-32) isn’t supported.").into(),
            Why::NoText => tr!("文件里没有文字，只有编码标记", "The file has no text, only an encoding mark.").into(),
            Why::Protected => tr!("不支持这种保护方式，没有联网，也没有使用证书", "This type of protection isn’t supported. File Preview didn’t go online or use a certificate.").into(),
            Why::NoSupport(format) => {
                trf!("这是 {} 图片，系统缺少对它的支持", "This is an image in {} format, and Windows is missing support for it.", format.name())
            }
            Why::Unplayable(why) => why.text().into(),
            Why::Closed(Closed::Locked) => tr!("压缩文件的清单已加密，因此无法列出", "The archive’s file list is encrypted, so its contents can’t be shown.").into(),
            Why::Closed(Closed::Parts) => tr!("这是分卷压缩文件的其中一个，需要其他分卷才能列出", "This is one part of a split archive. The other parts are needed to show its contents.").into(),
            Why::Closed(Closed::Part) => tr!("这可能是分卷压缩文件的其中一个，不能单独预览", "This may be one part of a split archive. It can’t be previewed on its own.").into(),
        }
    }
}

impl View {
    /// The button there is, and what it says.
    pub fn action(&self) -> Option<(Action, &'static str)> {
        const RETRY: Text = Text::new("重试", "Try Again");
        match &self.state {
            State::Card(card) => match card.why.as_ref()? {
                Why::Online => Some((Action::Fetch, tr!("下载并预览", "Download and Preview"))),
                // To look at it again would only find it online, as before.
                Why::Failed(Reason::DownloadFailed) => Some((Action::Fetch, RETRY.s())),
                Why::Failed(_) | Why::Drive(_) | Why::Unplayable(Unplayable::Unheard) => {
                    Some((Action::Reload, RETRY.s()))
                }
                _ => None,
            },
            State::Content(content) => {
                let failed = content.partial.is_some_and(|p| p.why.is_some());
                let play = content.play.as_ref();
                let unheard = play.is_some_and(|play| play.media().sound == Track::Unheard);
                (failed || unheard)
                    .then_some((Action::Reload, RETRY.s()))
                    .or(self
                        .changed
                        .then_some((Action::Reload, tr!("重新加载", "Reload"))))
            }
            State::Loading | State::Fetching => None,
        }
    }

    /// Everything there is to say beside the content, a line each.
    pub fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if let Some(format) = self.actual {
            notes.push(trf!(
                "实际格式是 {}",
                "The actual format is {}.",
                format.name()
            ));
        }
        match &self.state {
            State::Loading => notes.push(tr!("正在读取…", "Loading…").into()),
            State::Fetching => notes.push(tr!("正在下载…", "Downloading…").into()),
            State::Card(card) => notes.extend(card.why.as_ref().map(Why::text)),
            State::Content(content) => {
                if let Some(partial) = content.partial {
                    notes.push(partial.text());
                }
            }
        }
        if self.gone {
            notes.push(
                tr!(
                    "原位置已找不到这个文件",
                    "The file is no longer in its original location."
                )
                .into(),
            );
        } else if self.changed {
            notes.push(
                tr!(
                    "文件已更改，可以重新加载",
                    "The file has changed. Reload to see the latest version."
                )
                .into(),
            );
        }
        notes
    }
}

/// One sentence after another, whether the first one has its full stop or not.
pub fn sentences(first: &str, then: &str) -> String {
    // One language: how a sentence ends in each.
    let chinese = first.ends_with(['。', '？', '！', '…', '：']);
    let english = first.ends_with(['.', '?', '!', '…', ':']);
    let (zh, en) = (
        if chinese { "" } else { "。" },
        if english { "" } else { "." },
    );

    trf!("{first}{zh}{then}", "{first}{en} {then}")
}

impl Partial {
    fn text(self) -> String {
        let of = |n: u64| match self.unit {
            Unit::Things => n.to_string(),
            Unit::Bytes => reason::size(n),
            Unit::Time => clock(n),
        };
        let part = match self.total {
            _ if self.unit == Unit::Time => {
                let total = self.total.map(|t| format!(" / {}", of(t)));
                trf!(
                    "已停在 {}{}",
                    "Stopped at {}{}",
                    of(self.shown),
                    total.unwrap_or_default()
                )
            }
            // There is some of each, and not all of that.
            Some(total) if total == self.shown => {
                tr!("内容不完整", "The content is incomplete.").into()
            }
            // Rounded they are the same.
            Some(total) if of(total) == of(self.shown) => {
                trf!(
                    zh: ("只显示了一部分：{} / {total} 字节", self.shown),
                    en: (
                        "Showing only part: {} of {} bytes",
                        lang::grouped(&self.shown.to_string()),
                        lang::grouped(&total.to_string())
                    ),
                )
            }
            Some(total) => trf!(
                "只显示了一部分：{} / {}",
                "Showing only part: {} of {}",
                of(self.shown),
                of(total)
            ),
            None => trf!(
                "只显示了一部分：{}，总量未知",
                "Showing only part: {} of an unknown total",
                of(self.shown)
            ),
        };
        match self.why {
            Some(why) => sentences(&part, &why.text()),
            None => part,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_has_one_end() {
        for (first, both) in [
            ("甲", ["甲。B", "甲. B"]),
            ("甲。", ["甲。B", "甲。. B"]),
            ("A.", ["A.。B", "A. B"]),
            ("甲…", ["甲…B", "甲… B"]),
        ] {
            let said = [lang::Lang::Zh, lang::Lang::En];
            assert_eq!(said.map(|l| lang::with(l, || sentences(first, "B"))), both);
        }
    }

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
            (Why::Encoding, None),
            (Why::NoText, None),
            (Why::Unplayable(Unplayable::Unknown), None),
            (Why::Protected, None),
            (Why::Closed(Closed::Locked), None),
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
            unit: Unit::Things,
            why,
        };
        assert_eq!(of(Some(9), None).text(), "只显示了一部分：5 / 9");
        assert_eq!(of(Some(5), None).text(), "内容不完整");
        let bytes = |total| Partial {
            shown: 8 << 20,
            unit: Unit::Bytes,
            ..of(total, None)
        };
        let text = |total| bytes(total).text();
        assert_eq!(text(Some(20 << 30)), "只显示了一部分：8 MB / 20 GB");
        assert_eq!(
            text(Some((8 << 20) + 1)),
            "只显示了一部分：8388608 / 8388609 字节"
        );
        assert_eq!(text(None), "只显示了一部分：8 MB，总量未知");
        assert!(of(None, None).text().ends_with("总量未知"));
        assert!(of(Some(9), Some(Reason::TimedOut)).text().contains("超时"));
        let time = |total| Partial {
            shown: 62_500_000,
            unit: Unit::Time,
            ..of(total, None)
        };
        assert_eq!(time(Some(3_600_000_000)).text(), "已停在 1:02 / 1:00:00");
        assert_eq!(time(None).text(), "已停在 1:02");
    }

    #[test]
    fn all_of_it_is_in_english_too() {
        let elsewhere = Why::Elsewhere(r"\\a\b".into());
        let all = [
            Why::Online,
            elsewhere,
            Why::Shortcut,
            Why::Empty,
            Why::NoFile,
            Why::Skipped,
            Why::Unsupported(Some(Format::Heic)),
            Why::Unsupported(None),
            Why::Encoding,
            Why::NoText,
            Why::Protected,
            Why::NoSupport(Format::Heic),
            Why::Unplayable(Unplayable::NoPlayer),
            Why::Unplayable(Unplayable::Unknown),
            Why::Unplayable(Unplayable::Protected),
            Why::Unplayable(Unplayable::Nothing),
            Why::Unplayable(Unplayable::Unheard),
            Why::Closed(Closed::Locked),
            Why::Closed(Closed::Parts),
            Why::Closed(Closed::Part),
        ];
        let part = Partial {
            shown: 8 << 20,
            total: Some((8 << 20) + 1),
            unit: Unit::Bytes,
            why: None,
        };
        lang::with(lang::Lang::En, || {
            for why in all {
                let text = why.text();
                assert!(!lang::has_chinese(&text) && text.ends_with('.'), "{text}");
            }
            assert_eq!(
                part.text(),
                "Showing only part: 8,388,608 of 8,388,609 bytes"
            );
            let late = Partial {
                total: Some(20 << 30),
                why: Some(Reason::TimedOut),
                ..part
            };
            let is = "Showing only part: 8 MB of 20 GB. Reading timed out. No data was received.";
            assert_eq!(late.text(), is);
            let whole = Partial {
                total: Some(part.shown),
                ..late
            };
            let is = "The content is incomplete. Reading timed out. No data was received.";
            assert_eq!(whole.text(), is);
            let mut card = card(Why::Failed(Reason::InUse));
            (card.gone, card.actual) = (true, Some(Format::Heic));
            assert_eq!(card.action(), Some((Action::Reload, "Try Again")));
            assert!(!card.notes().iter().any(|note| lang::has_chinese(note)));
        });
    }

    #[test]
    fn once_there_is_something_to_be_heard_on_it_can_be_tried_again() {
        let retry = Some((Action::Reload, "重试"));
        assert_eq!(card(Why::Unplayable(Unplayable::Unheard)).action(), retry);
        assert_eq!(card(Why::Unplayable(Unplayable::Unknown)).action(), None);
        // The same of a film that is only seen for now.
        for (sound, action) in [(Track::Unheard, retry), (Track::Cannot, None)] {
            let media = crate::play::Media {
                sound,
                ..Default::default()
            };
            let content = Content {
                play: Some(Play::by_hand(media, |_| {})),
                ..Content::default()
            };
            assert_eq!(view(State::Content(content)).action(), action);
        }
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
