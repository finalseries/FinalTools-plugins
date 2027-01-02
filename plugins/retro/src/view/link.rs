//! A game for two: one of them opens a room and sends its invitation, the other comes to it with that. What is sent goes by way of
//! the clipboard, and with whatever the two write each other with.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{div, px, AnyElement, ClipboardItem, Context, SharedString};
use lang::{tr, trf, Text};

use super::pages::title;
use super::parts::{self, icon, main, other, On};
use super::stage::{layer, round};
use super::which::Then;
use super::{lock, theme, Board, Page};
use crate::edition::{check, Make};
use crate::find;
use crate::kept::Known;
use crate::link::code::Code;
use crate::link::{to_id, End, Link, Offer, Phase};
use crate::play::{saved, words, From, UNREADABLE};
use crate::when;
use crate::win::Place;

/// How often it is looked what the other one does, also while nobody looks at the window.
const LOOKS: Duration = Duration::from_millis(150);
/// How long the guest's computer tries by itself until the other person is asked to help.
const TRIES: Duration = Duration::from_secs(6);
/// How long it is said why it ended.
const WHY: Duration = Duration::from_secs(6);

const NO_INVITATION: Text = Text::new(
    "先复制朋友发来的邀请码，再点这里",
    "Copy the invitation code from your friend first, then click here",
);
const NOT_HERE: Text = Text::new(
    "这个游戏已经不在游戏库里了",
    "This game isn’t in your library anymore",
);
const NOT_LINKED: [Text; 2] = [
    Text::new(
        "读不出上次停下的地方，所以没有开始联机",
        "Couldn’t read where you left off, so the session didn’t start",
    ),
    Text::new(
        "没能先存下原来的进度，所以没有开始联机",
        "Couldn’t save your old progress first, so the session didn’t start",
    ),
];

pub struct Linking {
    game: Arc<str>,
    name: String,
    /// What it says of itself.
    make: Make,
    /// The friend's game was not in the library when they connected, and is there now.
    came: bool,
    /// There is none until the person says which of the two they are, and none after it failed.
    link: Option<Link>,
    guest: bool,
    phase: Phase,
    /// Since when the other one is waited for.
    since: Instant,
    /// What the other one needs was copied, and theirs was given here.
    copied: bool,
    answered: bool,
    /// For a picture: it stays as it is.
    #[cfg(test)]
    still: bool,
}

/// Why there is no link at all.
fn not_opened(why: ErrorKind) -> Text {
    match why {
        // Said before anything is sent.
        ErrorKind::InvalidInput => Text::new(
            "这个游戏的存档太大或不对，不能联机",
            "This game’s save is too large or isn’t right, so it can’t be played together",
        ),
        _ => Text::new(
            "没能打开网络连接，请再试一次",
            "Couldn’t open a network connection. Try again",
        ),
    }
}

impl Linking {
    /// What is known of the link now. True when the person gave the other one a code that is not the one any more: where this
    /// computer is to be reached was only found out later, or has changed.
    fn sees(&mut self, phase: Phase) -> bool {
        let other = match (&self.phase, &phase) {
            (Phase::Waits { code: old, .. }, Phase::Waits { code: new, .. }) => old != new,
            _ => false,
        };
        self.phase = phase;
        other && std::mem::take(&mut self.copied)
    }
}

type Does = fn(&mut Board, &mut Context<Board>);
/// A button: what it is known by, its icon, its words, and what it does.
type Key = (&'static str, &'static str, &'static str, Does);

/// What the page says. The first of its buttons is the one that is meant.
struct Says {
    head: String,
    words: String,
    small: Option<&'static str>,
    keys: Vec<Key>,
}

impl Board {
    /// Whether two can play it.
    pub(super) fn is_for_two(&self, game: usize) -> bool {
        let game = &self.games[game];
        let known = self.kept.known.get(&game.found.path);
        !game.is_away() && known.is_some_and(|k| k.gba)
    }

    pub(super) fn open_link(&mut self, cx: &mut Context<Self>) {
        let Some(game) = self.game().filter(|g| self.is_for_two(*g)) else {
            return;
        };
        self.linking = Some(Linking {
            game: self.games[game].id.clone(),
            name: self.games[game].found.name.clone(),
            make: self.make(game).unwrap_or_default(),
            came: false,
            link: None,
            guest: false,
            phase: Phase::Opens,
            since: Instant::now(),
            copied: false,
            answered: false,
            #[cfg(test)]
            still: false,
        });
        (self.page, self.menu, self.said) = (Page::Link, false, None);
        // Another program may have had some of them when they were to be looked up.
        let unread = |k: &Known| k.gba && k.make.is_none();
        if self.kept.known.values().any(unread) {
            self.look_for_games();
        }
        self.changed(cx);
    }

    /// Looks up the person's own game, and the friend's or what is nearest to it, in what is known of the library by now.
    pub(super) fn compare_editions(&mut self) {
        let Some(linking) = &mut self.linking else {
            return;
        };
        #[cfg(test)]
        if linking.still {
            return;
        }
        let known = self.kept.known.values();
        let own = known
            .clone()
            .find(|k| k.id.as_deref() == Some(&*linking.game));
        linking.make = own.and_then(|k| k.make).unwrap_or(linking.make);
        if let Phase::Ends(End::Lacks(lack, id)) = &mut linking.phase {
            let id = to_id(id);
            linking.came = known.clone().any(|k| k.id.as_ref() == Some(&id));
            let own = lack.game.nearest(&[linking.make]);
            let all = || known.filter_map(|k| k.make).collect::<Vec<_>>();
            lack.near = own.or_else(|| lack.game.nearest(&all()));
        }
    }

    /// What a game says of itself. It is read here when it was not looked up yet, as in a library from before that was done. None
    /// when another program has the file just now.
    fn make(&self, game: usize) -> Option<Make> {
        let game = &self.games[game];
        let known = self.kept.known.get(&game.found.path);
        let read = || {
            let rom = find::read(&game.found.path).ok().flatten();
            let rom = rom.filter(|rom| *find::id(rom) == *game.id)?;
            Some(Make::of(&rom))
        };
        known.and_then(|k| k.make).or_else(read)
    }

    pub(super) fn close_link(&mut self, cx: &mut Context<Self>) {
        self.linking = None;
        // Something may have been typed meanwhile.
        self.page = self.home(match self.text.is_empty() {
            true => Page::Wall,
            false => Page::Results,
        });
        self.find();
        // What was given meanwhile.
        self.ask_console(cx);
        self.changed(cx);
    }

    /// What this computer brings to a game for two. An error says why it cannot.
    fn offer(&mut self) -> Result<Offer, Text> {
        let linking = self.linking.as_ref().ok_or(NOT_HERE)?;
        let game = self.games.iter().position(|g| g.id == linking.game);
        let game = game.ok_or(NOT_HERE)?;
        // It may not have been there when the page was opened. The page shows the same that is sent.
        let found = self.make(game);
        let linking = self.linking.as_mut().ok_or(NOT_HERE)?;
        linking.make = found.unwrap_or(linking.make);
        let make = linking.make;
        let order = self.order(game, From::Start);
        let (save, late) = saved(&order)?;
        let known = self.kept.known.iter().filter(|(_, k)| k.gba);
        let files: BTreeMap<_, _> = known
            .filter_map(|(path, k)| Some((k.id.clone()?, path.clone())))
            .collect();
        Ok(Offer {
            game: order.id,
            save,
            files,
            make,
            // As it is now. The link adds how long the room waits until both are there.
            clock: when::on_the_wall(when::now()),
            late,
        })
    }

    /// Whether the save that is brought is the one that is wanted. If not, what was asked for is done when that is settled.
    fn has_save(&mut self, then: Then, cx: &mut Context<Self>) -> bool {
        let own = self.linking.as_ref().map(|l| l.game.clone());
        let Some(game) = self.games.iter().position(|g| Some(&g.id) == own.as_ref()) else {
            // That is said by what comes after.
            return true;
        };
        match self.order(game, From::Start).one().newer() {
            Ok(None) => return true,
            Ok(Some(newer)) => self.settle(game, newer, then, cx),
            Err(_) => self.say(|| UNREADABLE.s(), cx),
        }
        false
    }

    pub(super) fn open_room(&mut self, cx: &mut Context<Self>) {
        if !self.has_save(Then::Room, cx) {
            return;
        }
        let link = self.offer().map(Link::open);
        self.links_by(false, link, cx);
    }

    /// With the invitation that the person copied.
    pub(super) fn join_room(&mut self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|held| held.text());
        self.join_with(&text.unwrap_or_default(), cx);
    }

    pub(super) fn join_with(&mut self, text: &str, cx: &mut Context<Self>) {
        let code = match Code::find(text) {
            Some(code @ Code::Invitation { .. }) => code,
            Some(_) => {
                return self.say(
                    || {
                        tr!(
                            "这是回复码，要给开房间的人用",
                            "This is a reply code. It’s for the person who opened the room"
                        )
                    },
                    cx,
                )
            }
            None => return self.say(|| NO_INVITATION.s(), cx),
        };
        if !self.has_save(Then::Join(text.into()), cx) {
            return;
        }
        let link = self.offer().and_then(|offer| {
            let link = Link::join(offer, &code);
            link.ok_or(NO_INVITATION)
        });
        self.links_by(true, link, cx);
    }

    fn links_by(
        &mut self,
        guest: bool,
        link: Result<std::io::Result<Link>, Text>,
        cx: &mut Context<Self>,
    ) {
        let link = match link {
            Ok(Ok(link)) => link,
            Ok(Err(e)) => {
                let words = not_opened(e.kind());
                return self.say(move || words.s(), cx);
            }
            Err(words) => return self.say(move || words.s(), cx),
        };
        let Some(linking) = &mut self.linking else {
            return;
        };
        linking.phase = link.phase();
        (linking.link, linking.guest) = (Some(link), guest);
        (linking.copied, linking.answered) = (false, false);
        linking.since = Instant::now();
        self.looks_at_link(cx);
        self.changed(cx);
    }

    /// Looks again and again, until nobody is there to play with any more.
    fn looks_at_link(&mut self, cx: &mut Context<Self>) {
        self.link_looks = cx.spawn(async move |board, cx| loop {
            cx.background_executor().timer(LOOKS).await;
            let goes_on = board.update(cx, |board, cx| {
                board.watch(cx);
                if board.page != Page::Play {
                    cx.notify();
                }
                board.linking.as_ref().is_some_and(|l| l.link.is_some())
                    || board.session.as_ref().is_some_and(|s| s.linked)
            });
            if !matches!(goes_on, Ok(true)) {
                return;
            }
        });
    }

    /// What became of the one that is waited for. As soon as both are there, they play.
    pub(super) fn watch_link(&mut self, cx: &mut Context<Self>) {
        let Some(linking) = &mut self.linking else {
            return;
        };
        #[cfg(test)]
        if linking.still {
            return;
        }
        let Some(link) = &linking.link else { return };
        let phase = link.phase();
        if linking.sees(phase) {
            let words = || {
                tr!(
                    "码更新了，请再复制一次发给朋友",
                    "The code changed. Copy it again and send it to your friend"
                )
            };
            return self.say(words, cx);
        }
        match linking.phase {
            Phase::Ready => {}
            Phase::Ends(end) => {
                linking.link = None;
                if matches!(end, End::Lacks(..)) {
                    self.compare_editions();
                    // The files may be others by now. What comes of it is compared again.
                    self.look_for_games();
                }
                return;
            }
            _ => return,
        }
        let linking = self.linking.take();
        let Some((id, link)) = linking.and_then(|l| Some((l.game, l.link?))) else {
            return;
        };
        let Some(game) = self.games.iter().position(|g| g.id == id) else {
            self.leave(cx);
            return self.say(|| NOT_HERE.s(), cx);
        };
        // The game is switched on for this, so where it was left would be gone.
        let Some(kept) = self.keep_left(game, NOT_LINKED, cx) else {
            return;
        };
        self.begin_with(game, From::Start, Some(link), cx);
        // Whoever is in another program, where the invitation was sent from, is called and not taken away from it.
        if !self.test && Place::of(lock(&self.reach).own).is_none() {
            let words = tr!(
                "朋友来了。回到 FinalTools 就能一起玩",
                "Your friend is here. Go back to FinalTools to play"
            );
            self.remote
                .notify(words, ft_plugin_guest::core::protocol::Level::Info);
        }
        let words = move || match kept {
            true => tr!(
                "已接上朋友。你原来停下的地方在「存档」里",
                "Connected. Where you left off is in Saves"
            ),
            false => tr!("已接上朋友", "Connected to your friend"),
        };
        self.say(words, cx);
    }

    /// The two do not play together any more.
    pub(super) fn went_apart(&mut self, why: Text, cx: &mut Context<Self>) {
        self.say_for(WHY, move || why.s(), cx);
        // What could not be written down is said instead.
        self.let_go(cx);
    }

    fn copy_code(&mut self, cx: &mut Context<Self>) {
        let Some(linking) = &mut self.linking else {
            return;
        };
        let Phase::Waits { code, .. } = &linking.phase else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
        // It does not say when another program holds the clipboard.
        let there = cx.read_from_clipboard().and_then(|held| held.text());
        let copied = there.as_ref() == Some(code);
        // Who was given it before still has it.
        linking.copied |= copied;
        let words = move || match copied {
            true => tr!("已复制，去粘贴给朋友", "Copied. Paste it to your friend"),
            false => tr!("没能复制，请再试一次", "Couldn’t copy. Try again"),
        };
        self.say(words, cx);
    }

    fn take_answer(&mut self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|held| held.text());
        self.answer_with(&text.unwrap_or_default(), cx);
    }

    pub(super) fn answer_with(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(linking) = &mut self.linking else {
            return;
        };
        let words = match (Code::find(text), &linking.link) {
            (Some(code @ Code::Answer { .. }), Some(link)) => {
                let takes = link.answer(&code);
                linking.answered |= takes;
                match takes {
                    true => Text::new("收到，正在接上朋友…", "Got it. Connecting to your friend…"),
                    false => Text::new(
                        "这个回复码是别的房间的，让朋友再复制一次",
                        "This reply code is for another room. Ask your friend to copy it again",
                    ),
                }
            }
            (Some(_), _) => Text::new(
                "这是邀请码。要粘贴的是朋友发回来的回复码",
                "This is an invitation code. Paste the reply code from your friend",
            ),
            (None, _) => Text::new(
                "先复制朋友发回来的回复码，再点这里",
                "Copy the reply code from your friend first, then click here",
            ),
        };
        self.say(move || words.s(), cx);
    }

    /// Back to where one chooses what to do, and from there to the wall.
    fn back_from_link(&mut self, cx: &mut Context<Self>) {
        match &mut self.linking {
            Some(linking) if linking.link.is_some() || matches!(linking.phase, Phase::Ends(_)) => {
                (linking.link, linking.phase) = (None, Phase::Opens);
                self.changed(cx);
            }
            _ => self.close_link(cx),
        }
    }

    pub(super) fn key_link(&mut self, key: &str, cx: &mut Context<Self>) {
        match key {
            "escape" | "backspace" => self.back_from_link(cx),
            "enter" => {
                let first = self.linking.as_ref().map(says);
                if let Some((.., does)) = first.and_then(|s| s.keys.into_iter().next()) {
                    does(self, cx);
                }
            }
            _ => {}
        }
    }

    pub(super) fn link_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(linking) = &self.linking else {
            return layer().into_any_element();
        };
        let says = says(linking);
        let mut row = div().mt(px(30.)).flex().gap(px(10.));
        for (n, (id, name, mut words, does)) in says.keys.into_iter().enumerate() {
            if self.friends && id == "back" {
                words = tr!("换个游戏", "Choose Another Game");
            }
            let key = match n {
                0 if id != "back" => main(id, name, words, On::Library),
                _ => other(id, name, Some(words.into()), On::Library),
            };
            row = row.child(key.on_click(cx.listener(move |b, _, _, cx| does(b, cx))));
        }
        let badge = div()
            .size(px(96.))
            .rounded(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::accent())
            .child(icon(parts::friends, 52., gpui::white()));
        let text = |words: SharedString, large: f32| {
            div()
                .max_w(px(720.))
                .text_center()
                .text_size(px(large))
                .line_height(px((large * 1.5).round()))
                .text_color(theme::dim())
                .child(words)
        };
        layer()
            .bg(theme::ground())
            .rounded_b(px(round(self.size)))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(badge)
            .child(title(30.).mt(px(26.)).child(says.head))
            .child(text(says.words.into(), 15.).mt(px(8.)))
            .child(row)
            .child(
                div()
                    .mt(px(26.))
                    .h(px(40.))
                    .children(says.small.map(|words| text(words.into(), 13.))),
            )
            .into_any_element()
    }
}

/// Why it did not come to a game for two.
fn why(end: End, linking: &Linking) -> String {
    let own = (&linking.make, linking.name.as_str());
    match end {
        End::Lacks(..) if linking.came => tr!(
            "朋友玩的那个游戏，你的游戏库里现在有一样的文件了。\n再联机一次就行。",
            "Your library now has a file that matches your friend’s game.\nConnect again to play."
        )
        .into(),
        End::Lacks(lack, _) => lack.words(true, own),
        End::Lacked(lack) => lack.words(false, own),
        end => words(end).s().into(),
    }
}

/// What the two can compare before they begin.
fn own_edition(linking: &Linking) -> String {
    let check = check(&linking.game);
    match linking.make.edition() {
        Some(edition) => trf!(
            "你的是{edition}，核对码 {check}。",
            "Yours is the {edition}, check code {check}."
        ),
        None => trf!("核对码 {check}。", "Check code {check}."),
    }
}

fn says(linking: &Linking) -> Says {
    let stop: Key = (
        "back",
        parts::close,
        tr!("取消", "Cancel"),
        Board::back_from_link,
    );
    let (link, guest) = (linking.link.is_some(), linking.guest);
    match &linking.phase {
        Phase::Ends(end) => Says {
            head: tr!("没有接上", "Couldn’t connect").into(),
            words: why(*end, linking),
            small: None,
            keys: vec![
                ("again", parts::again, tr!("再试一次", "Try Again"), Board::back_from_link),
                ("back", parts::close, tr!("回游戏库", "Back to Library"), Board::close_link),
            ],
        },
        _ if !link => Says {
            head: tr!("和朋友一起玩", "Play with a friend").into(),
            words: trf!(
                "用「{}」和远方的朋友联机，就像两台 GBA 接上连接线。\n一个人开房间，另一个人用邀请码加入。\n{}玩同一个游戏时，朋友那边要一样。",
                "Play “{}” with a friend far away, as if a cable linked your two GBAs.\nOne of you opens a room, and the other joins with its code.\n{} For the same game, your friend’s must match.",
                linking.name,
                own_edition(linking)
            ),
            small: Some(
                tr!("游戏要支持连接线联机，而且两个人都要有对方玩的那个游戏的文件。\n接上后，你们会把各自这个游戏的存档传给对方，也包括别的模拟器留在游戏文件旁边的。\n网络地址要问 Cloudflare 和 Google 的公共服务器，别的只在两台电脑之间传。", "The game has to support the link cable, and you both need the files of the games you’re both playing.\nOnce connected, you each send the other your save for your game, also one that another emulator left next to the game file.\nCloudflare and Google servers are asked for your internet address. Everything else goes straight between your PCs."),
            ),
            keys: vec![
                ("room", parts::friends, tr!("开房间", "Open a Room"), Board::open_room),
                ("join", parts::file, tr!("用邀请码加入", "Join with Code"), Board::join_room),
                ("back", parts::close, tr!("先不要", "Not Now"), Board::close_link),
            ],
        },
        Phase::Opens => Says {
            head: tr!("正在准备…", "Getting ready…").into(),
            words: tr!("马上就好。", "This takes a moment.").into(),
            small: None,
            keys: vec![stop],
        },
        Phase::Waits { near, .. } if !guest => {
            let copy = match linking.copied {
                true => tr!("再复制一次", "Copy Again"),
                false => tr!("复制邀请码", "Copy Invitation Code"),
            };
            Says {
                head: match (linking.answered, linking.copied) {
                    (true, _) => tr!("正在接上朋友…", "Connecting to your friend…"),
                    (_, true) => tr!("等朋友加入…", "Waiting for your friend…"),
                    _ => tr!("把邀请码发给朋友", "Send the invitation code to your friend"),
                }
                .into(),
                words: tr!("朋友在「复古游戏」里选好游戏，点右下角「…」里的「和朋友联机」，再用邀请码加入。\n你可以先去别的程序发，房间会一直开着。", "Your friend chooses a game in Retro Games, clicks … and Play with a Friend, and joins with the code.\nYou can go to another app to send it. The room stays open.").into(),
                small: Some(match near {
                    true => tr!("没能问到这台电脑的外网地址，现在只有同一个网络里的朋友能加入。", "Couldn’t find this PC’s internet address. For now, only a friend on the same network can join."),
                    false => tr!("如果 Windows 问要不要允许联网，请点允许。\n朋友那边要是出现「回复码」，让朋友发给你，复制后点「粘贴回复码」。", "If Windows asks whether to allow network access, allow it.\nIf your friend gets a reply code, have them send it, then copy it and click Paste Reply Code."),
                }),
                keys: vec![
                    ("copy", parts::copy, copy, Board::copy_code),
                    ("answer", parts::file, tr!("粘贴回复码", "Paste Reply Code"), Board::take_answer),
                    stop,
                ],
            }
        }
        Phase::Waits { .. } if linking.since.elapsed() < TRIES => Says {
            head: tr!("正在找朋友的房间…", "Looking for your friend’s room…").into(),
            words: tr!("一般几秒钟就好。", "This usually takes a few seconds.").into(),
            small: None,
            keys: vec![stop],
        },
        Phase::Waits { .. } => Says {
            head: match linking.copied {
                true => tr!("等朋友粘贴回复码…", "Waiting for your friend to paste the code…"),
                false => tr!("还差一步：把回复码发给朋友", "One more step: send the reply code"),
            }
            .into(),
            words: tr!("直接接不上，要朋友那边帮一下。把回复码发过去，让朋友复制后点「粘贴回复码」。", "Your friend’s network needs some help to let you in. Send the reply code, and have your friend copy it and click Paste Reply Code.").into(),
            small: Some(tr!("也可能是朋友的房间已经关了，问一下再等。", "The room may also be closed already. Check with your friend.")),
            keys: vec![
                (
                    "copy",
                    parts::copy,
                    match linking.copied {
                        true => tr!("再复制一次", "Copy Again"),
                        false => tr!("复制回复码", "Copy Reply Code"),
                    },
                    Board::copy_code,
                ),
                stop,
            ],
        },
        Phase::Swaps(part) => Says {
            head: tr!("接上了", "Connected").into(),
            words: trf!(
                "正在交换两边的存档 {part}%。朋友的存档只在一起玩时用，不会留在这台电脑上。",
                "Exchanging saves, {part}%. Your friend’s save is only used while you play and doesn’t stay on this PC."
            ),
            small: None,
            keys: vec![stop],
        },
        Phase::Ready => Says {
            head: tr!("接上了", "Connected").into(),
            words: tr!("马上开始。", "Starting now.").into(),
            small: None,
            keys: vec![stop],
        },
    }
}

#[cfg(test)]
impl Board {
    /// For a picture of it, or to have another board come to it.
    pub fn code(&self) -> Option<String> {
        match &self.linking.as_ref()?.phase {
            Phase::Waits { code, .. } => Some(code.clone()),
            _ => None,
        }
    }

    /// All that is to be read on the page.
    pub fn link_words(&self) -> String {
        let says = says(self.linking.as_ref().unwrap());
        let keys: Vec<_> = says.keys.iter().map(|k| k.2).collect();
        let small = says.small.unwrap_or_default();
        format!("{} {} {small} {}", says.head, says.words, keys.join(" "))
    }

    pub fn has_failed(&self) -> bool {
        let phase = self.linking.as_ref().map(|l| &l.phase);
        matches!(phase, Some(Phase::Ends(_)))
    }

    /// For a picture of it: nothing is asked of the network.
    pub fn pretends_to_wait(&mut self, guest: bool, phase: Phase, cx: &mut Context<Self>) {
        let offer = self.offer().unwrap();
        self.links_by(guest, Ok(Link::open(offer)), cx);
        self.link_looks = gpui::Task::ready(());
        if let Some(linking) = &mut self.linking {
            linking.phase = phase;
            linking.still = true;
            linking.since = Instant::now().checked_sub(TRIES).unwrap();
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_that_cannot_be_sent_is_not_the_networks_fault() {
        let offer = Offer {
            game: "0".repeat(24),
            save: vec![0; 1 << 20],
            files: BTreeMap::new(),
            make: Make::default(),
            clock: 0,
            late: 0,
        };
        let why = Link::open(offer).err().unwrap().kind();
        assert_ne!(
            not_opened(why).s(),
            not_opened(ErrorKind::PermissionDenied).s()
        );
    }

    #[test]
    fn a_code_that_changed_is_to_be_copied_again() {
        let mut linking = Linking {
            game: "".into(),
            name: String::new(),
            make: Make::default(),
            came: false,
            link: None,
            guest: false,
            phase: Phase::Opens,
            since: Instant::now(),
            copied: false,
            answered: false,
            still: false,
        };
        let waits = |code: &str, near| Phase::Waits {
            code: code.into(),
            near,
        };
        assert!(!linking.sees(waits("a", true)));
        // Nobody has the old one.
        assert!(!linking.sees(waits("b", true)));
        linking.copied = true;
        assert!(!linking.sees(waits("b", true)));
        assert!(linking.copied);
        assert!(linking.sees(waits("c", false)));
        assert!(!linking.copied);
        // It is said once, and not when the other one came.
        assert!(!linking.sees(waits("c", false)));
        linking.copied = true;
        assert!(!linking.sees(Phase::Swaps(0)));
    }
}
