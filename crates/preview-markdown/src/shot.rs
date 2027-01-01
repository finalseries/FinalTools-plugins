//! One picture of a document, between the window and the process that reads: what is asked for, and what comes of it.
//!
//! Where a picture is goes as the document writes it, and is looked at again on the other side: whoever asks cannot have
//! another file read. What comes back may be from a process that a file has taken over, so why there is no picture is one of
//! a few reasons and never a text, and nothing else is believed unseen.

use std::sync::Arc;

use lang::{tr, trf};
use preview_image::still::{self, rows, Want};
use safe_read::beside;
use safe_read::source::Fault;
use safe_read::worker::{Input, Out, Problem};
use safe_read::{Ask, Reason};

use crate::picture::{names, Refused};

/// No encoding is called so.
const PICTURE: u8 = 0;
const NUMBERS: usize = 4;
/// So often it is looked at again if it was another version before all of it was read.
const TRIES: usize = 3;

/// Why there is no picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    Web,
    NotAllowed,
    /// The document is on another computer.
    Network,
    Online,
    NotFound,
    NoPermission,
    InUse,
    Disconnected,
    Unreadable,
    Damaged,
    Unsupported,
    TooLarge,
    Memory,
    Late,
    Broke,
    /// There are too many before it.
    Many,
    /// The document is another one by now.
    Changed,
}

/// What is not to be seen of a picture that is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Note {
    Moves,
    /// The file has so many, and it is this one of them.
    One {
        which: u32,
        count: u32,
    },
}

impl Note {
    pub fn text(self) -> String {
        match self {
            Note::Moves => tr!("动图，这是静态画面", "Animated image, shown as a still").into(),
            Note::One { which, count } => trf!(
                "共 {count} 张，这是第 {which} 张的静态画面",
                "Still of image {which} of {count}"
            ),
        }
    }
}

impl Why {
    const ALL: [Why; 17] = [
        Why::Web,
        Why::NotAllowed,
        Why::Network,
        Why::Online,
        Why::NotFound,
        Why::NoPermission,
        Why::InUse,
        Why::Disconnected,
        Why::Unreadable,
        Why::Damaged,
        Why::Unsupported,
        Why::TooLarge,
        Why::Memory,
        Why::Late,
        Why::Broke,
        Why::Many,
        Why::Changed,
    ];

    pub fn text(self) -> &'static str {
        match self {
            Why::Web => Refused::Web.text(),
            Why::NotAllowed => Refused::NotAllowed.text(),
            Why::Network => tr!(
                "网络位置的文档不加载图片",
                "Images aren’t loaded for documents on the network"
            ),
            Why::Online => tr!("图片只在线上，没有下载", "Image is online only"),
            Why::NotFound => tr!("找不到图片", "Image not found"),
            Why::NoPermission => tr!("没有权限读取图片", "No permission to open the image"),
            Why::InUse => tr!("图片正由其他程序使用", "Image is in use by another app"),
            Why::Disconnected => tr!(
                "图片所在的设备已断开",
                "The device with the image was disconnected"
            ),
            Why::Unreadable => tr!("无法读取图片", "Image couldn’t be read"),
            Why::Damaged => tr!(
                "图片已损坏，或内容与类型不符",
                "Image is damaged, or isn’t the type its name says"
            ),
            Why::Unsupported => tr!("不支持这种图片格式", "Image format isn’t supported"),
            Why::TooLarge => tr!("图片太大，超过上限", "Image is too large"),
            Why::Memory => tr!(
                "内存不足，没有显示图片",
                "Not enough memory to show the image"
            ),
            Why::Late => tr!("等待太久，没有显示图片", "Image took too long to load"),
            Why::Broke => tr!("解码图片时出错", "Image couldn’t be decoded"),
            Why::Many => tr!(
                "图片太多，只处理前 200 张",
                "Only the first 200 images are shown"
            ),
            Why::Changed => tr!(
                "文档已更改，重新加载后才读取图片",
                "The document has changed. Reload to see the image"
            ),
        }
    }

    fn of_reason(reason: Reason) -> Why {
        match reason {
            Reason::InUse => Why::InUse,
            Reason::NoPermission => Why::NoPermission,
            Reason::NotFound => Why::NotFound,
            Reason::Disconnected => Why::Disconnected,
            Reason::Damaged => Why::Damaged,
            Reason::TooLarge { .. } => Why::TooLarge,
            Reason::TimedOut => Why::Late,
            Reason::Unreadable | Reason::DownloadFailed => Why::Unreadable,
        }
    }

    fn of_fault(fault: Fault) -> Why {
        match fault {
            Fault::Failed(reason) => Why::of_reason(reason),
            Fault::Replaced => Why::InUse,
            Fault::Online => Why::Online,
        }
    }

    fn of_problem(problem: Problem) -> Why {
        match problem {
            Problem::Unsupported => Why::Unsupported,
            Problem::Reading(fault) => Why::of_fault(fault),
            Problem::Over(_) | Problem::TooLarge(_) => Why::TooLarge,
            Problem::TooMuchMemory(_) => Why::Memory,
            _ => Why::Damaged,
        }
    }
}

impl From<Refused> for Why {
    fn from(refused: Refused) -> Why {
        match refused {
            Refused::Web => Why::Web,
            Refused::NotAllowed => Why::NotAllowed,
        }
    }
}

impl From<beside::Refused> for Why {
    fn from(refused: beside::Refused) -> Why {
        match refused {
            beside::Refused::Network => Why::Network,
            beside::Refused::NotAllowed => Why::NotAllowed,
            beside::Refused::Online => Why::Online,
            beside::Refused::Failed(reason) => Why::of_reason(reason),
        }
    }
}

/// To have the picture made that the document says is `at`. `square` is how large those are that are behind it, in dots.
pub(crate) fn ask(at: &str, want: &Want, square: u32) -> Ask {
    let dots = u32::try_from(want.dots).unwrap_or(u32::MAX);
    // Whole megabytes, and none too few.
    let spare = u32::try_from(want.spare.div_ceil(1 << 20)).unwrap_or(u32::MAX);
    let mut bytes = vec![PICTURE];
    for number in [want.wide, dots, spare, square] {
        bytes.extend(number.to_le_bytes());
    }
    bytes.extend(at.as_bytes());
    bytes.into()
}

fn asked(bytes: &[u8]) -> Option<(&str, Want, u32)> {
    let rest = bytes.strip_prefix(&[PICTURE])?;
    let (numbers, at) = rest.split_at_checked(4 * NUMBERS)?;
    let mut numbers = numbers.as_chunks::<4>().0.iter();
    let mut next = || Some(u32::from_le_bytes(*numbers.next()?));
    let want = Want {
        wide: next()?,
        dots: next()?.into(),
        spare: u64::from(next()?) << 20,
    };
    Some((std::str::from_utf8(at).ok()?, want, next()?))
}

/// Answers that, if it asks for a picture. The file is let go of before any of it is handed over.
pub(crate) fn answer(ask: &Ask, input: &mut Input, out: &mut Out) -> bool {
    let Some((at, want, square)) = asked(ask.bytes()) else {
        return false;
    };
    match make(at, &want, input, out) {
        Ok(still) => {
            let (whole, size, (count, which)) = (still.whole(), still.size(), still.place());
            let moves = u32::from(still.moves());
            let head = [whole.0, whole.1, size.0, size.1, count, which, moves];
            let head: Vec<u8> = head.iter().flat_map(|n| n.to_le_bytes()).collect();
            out.part(&head, 0, None);
            still.send(out, square);
        }
        Err(why) => {
            let code = Why::ALL.iter().position(|w| *w == why);
            out.part(&[code.unwrap_or_default() as u8], 0, None);
        }
    }
    true
}

fn make(at: &str, want: &Want, input: &mut Input, out: &mut Out) -> Result<still::Still, Why> {
    let names = names(at)?;
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    for _ in 0..TRIES {
        match input.beside(&names, |input| still::make(input, out, want))? {
            Ok(still) => return Ok(still),
            // Somebody is writing it.
            Err(Problem::Reading(Fault::Replaced)) => {}
            Err(problem) => return Err(Why::of_problem(problem)),
        }
    }
    Err(Why::InUse)
}

/// A picture that came. Its parts are the ones that came, of so many [`rows`] each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shot {
    /// How large it is in the file, and here.
    pub whole: (u32, u32),
    pub size: (u32, u32),
    pub count: u32,
    pub which: u32,
    pub moves: bool,
    pub parts: Vec<Arc<[u8]>>,
}

impl Shot {
    /// What came of that. Whatever does not go together is a process that went wrong.
    pub fn of(mut parts: Vec<Arc<[u8]>>, want: &Want) -> Result<Shot, Why> {
        if parts.is_empty() {
            return Err(Why::Broke);
        }
        let head = parts.remove(0);
        if let ([code], []) = (&*head, &parts[..]) {
            return Err(*Why::ALL.get(usize::from(*code)).unwrap_or(&Why::Broke));
        }
        let (numbers, []) = head.as_chunks::<4>() else {
            return Err(Why::Broke);
        };
        let numbers: Vec<u32> = numbers.iter().map(|n| u32::from_le_bytes(*n)).collect();
        let [w, h, wide, high, count, which, moves] = numbers[..] else {
            return Err(Why::Broke);
        };
        let fits = (1..=w.min(want.wide.max(1))).contains(&wide)
            && (1..=h).contains(&high)
            && u64::from(wide) * u64::from(high) <= want.dots.max(1)
            && (1..=count).contains(&which)
            && moves < 2;
        let row = wide as usize * 4;
        let lengths = (0..high as usize).step_by(rows(wide));
        let lengths = lengths.map(|y| rows(wide).min(high as usize - y) * row);
        if !fits || !lengths.eq(parts.iter().map(|part| part.len())) {
            return Err(Why::Broke);
        }
        Ok(Shot {
            whole: (w, h),
            size: (wide, high),
            count,
            which,
            moves: moves == 1,
            parts,
        })
    }

    pub fn bytes(&self) -> u64 {
        u64::from(self.size.0) * u64::from(self.size.1) * 4
    }

    /// What is to be known of it: nobody would see that there is more in the file.
    pub fn note(&self) -> Option<Note> {
        if self.moves {
            Some(Note::Moves)
        } else if self.count > 1 {
            let (count, which) = (self.count, self.which);
            Some(Note::One { which, count })
        } else {
            None
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const WANT: Want = Want {
        wide: 300,
        dots: 1_000_000,
        spare: 5 << 20,
    };

    /// What the other process says of a picture that is `whole` large and was made `size`.
    pub fn said(whole: (u32, u32), size: (u32, u32), moves: bool) -> Vec<Arc<[u8]>> {
        let head = [whole.0, whole.1, size.0, size.1, 1, 1, moves.into()];
        let head: Vec<u8> = head.iter().flat_map(|n: &u32| n.to_le_bytes()).collect();
        let mut parts = vec![head.into()];
        let rows = rows(size.0);
        for y in (0..size.1 as usize).step_by(rows) {
            let rows = rows.min(size.1 as usize - y);
            parts.push(vec![9; rows * size.0 as usize * 4].into());
        }
        parts
    }

    /// And of one there is not.
    pub fn refused(why: Why) -> Vec<Arc<[u8]>> {
        let code = Why::ALL.iter().position(|w| *w == why).unwrap();
        vec![vec![code as u8].into()]
    }

    #[test]
    fn what_is_asked_is_what_is_heard() {
        for at in ["a.png", "圖/%20b.png", ""] {
            let ask = ask(at, &WANT, 12);
            assert_eq!(asked(ask.bytes()), Some((at, WANT, 12)));
        }
        // A part of a megabyte is one.
        let want = Want { spare: 1, ..WANT };
        let ask = ask("a", &want, 1);
        assert_eq!(asked(ask.bytes()).unwrap().1.spare, 1 << 20);
        for not in [
            &b""[..],
            b"utf-8",
            &[0],
            &[0; 16],
            &[&[0; 17][..], &[0xFF]].concat(),
        ] {
            assert_eq!(asked(not), None, "{not:?}");
        }
    }

    #[test]
    fn each_reason_is_heard_as_it_is_said() {
        for why in Why::ALL {
            assert_eq!(Shot::of(refused(why), &WANT), Err(why));
            // With anything after it, it is none.
            let more = [refused(why), vec![vec![1].into()]].concat();
            assert_eq!(Shot::of(more, &WANT), Err(Why::Broke));
        }
        assert_eq!(Shot::of(vec![vec![99].into()], &WANT), Err(Why::Broke));
        let mut texts: Vec<_> = Why::ALL.iter().map(|why| why.text()).collect();
        texts.sort();
        texts.dedup();
        assert_eq!(texts.len(), Why::ALL.len());
    }

    #[test]
    fn what_does_not_go_together_is_no_picture() {
        let good = said((900, 1_800), (300, 600), true);
        let shot = Shot::of(good.clone(), &WANT).unwrap();
        assert_eq!((shot.whole, shot.size), ((900, 1_800), (300, 600)));
        assert_eq!(shot.bytes(), 300 * 600 * 4);
        assert_eq!(shot.parts.len(), 3);
        assert!(shot.note().is_some());
        let with = |at: usize, number: u32| {
            let mut parts = good.clone();
            let mut head = parts[0].to_vec();
            head[at * 4..][..4].copy_from_slice(&number.to_le_bytes());
            parts[0] = head.into();
            parts
        };
        for (at, number) in [
            (0, 299),
            (0, 0),
            (1, 599),
            (2, 0),
            (2, 301),
            (2, 299),
            (2, u32::MAX),
            (3, 0),
            (3, 601),
            (3, u32::MAX),
            (4, 0),
            (5, 0),
            (5, 2),
            (6, 2),
        ] {
            assert_eq!(Shot::of(with(at, number), &WANT), Err(Why::Broke), "{at}");
        }
        assert_eq!(Shot::of(Vec::new(), &WANT), Err(Why::Broke));
        assert_eq!(Shot::of(good[..3].to_vec(), &WANT), Err(Why::Broke));
        assert_eq!(Shot::of(good[1..].to_vec(), &WANT), Err(Why::Broke));
        // And never more than was asked for.
        let narrow = Want { wide: 299, ..WANT };
        assert_eq!(Shot::of(good.clone(), &narrow), Err(Why::Broke));
        let few = Want {
            dots: 179_999,
            ..WANT
        };
        assert_eq!(Shot::of(good, &few), Err(Why::Broke));
    }

    #[test]
    fn why_there_is_none_is_said_in_english_too() {
        lang::with(lang::Lang::En, || {
            for why in Why::ALL {
                assert!(!lang::has_chinese(why.text()), "{}", why.text());
            }
            let one = Note::One { which: 2, count: 9 };
            assert_eq!(one.text(), "Still of image 2 of 9");
            assert!(!lang::has_chinese(&Note::Moves.text()));
        });
    }
}
