//! The words of what plays, in the panel: large, the line that is sung in sight and the others fainter the further they are
//! from it. They go on by themselves until the person scrolls.

use std::ops::Range;
use std::time::Instant;

use gpui::{point, AnyElement, ClickEvent, FontWeight, ScrollEvent};

use super::effects::{self, coloured, dots, moves, Ink, Lights, Pen};
use super::icons::{self, icon};
use super::list::faint;
use super::panel::Tab;
use super::*;
use crate::kept::Look;
use crate::lyrics::sheet::{By, Meant, Sheet, Site, Verse};
use crate::lyrics::translate::Asked;
use crate::lyrics::{listed, Words};
use crate::zones::State;

/// A line is shown a moment before it is sung.
const AHEAD: u32 = 200;
/// From one line to the next.
const GOES: Duration = Duration::from_millis(420);
/// Where the line that is sung is, from the top.
const AT: f32 = 0.36;
/// After the person scrolled, until it goes on by itself.
const RESTS: Duration = Duration::from_secs(6);
/// By then the words are there, or nobody could be asked.
const COMES: Duration = Duration::from_secs(30);
/// While a line is sung word by word it is drawn as often. The colour of a letter needs no more.
const BEAT: u32 = 33;
/// The dots of a rest need even less.
const SLOW: u32 = 100;
/// A line of two who sing comes so far from their side.
const ASIDE: f32 = 9.;

/// How far the song is.
#[derive(Default)]
pub(super) struct Sung {
    /// The song these are of.
    song: Option<u64>,
    /// The position the server told last, and since when it is known: it tells whole seconds.
    told: Option<(f64, Instant)>,
    /// The line, the one before it, and when and from where the one took the other's place.
    line: Option<usize>,
    before: Option<usize>,
    since: Option<(Instant, Pixels)>,
    /// When the person scrolled last.
    by_hand: Option<Instant>,
    /// Since when the words are waited for.
    waits: Option<Instant>,
    lights: Lights,
    place: ScrollHandle,
    /// Draws the next line when it is due.
    next: Option<Task<()>>,
}

impl Sung {
    /// The milliseconds into `song`, which was at `position` when the server told last.
    fn at(&mut self, song: u64, position: f64, moves: bool) -> u32 {
        let now = Instant::now();
        if self.song != Some(song) {
            *self = Sung {
                song: Some(song),
                ..Sung::default()
            };
        }
        let since = match self.told {
            Some((told, since)) if told == position && moves => since,
            _ => now,
        };
        // Since it stood still it was no longer known.
        self.told = moves.then_some((position, since));
        let gone = now.saturating_duration_since(since).as_secs_f64().min(1.);
        ((position + gone).max(0.) * 1000.) as u32
    }

    /// `line` is sung now.
    fn turn(&mut self, line: Option<usize>) {
        if self.line != line {
            (self.before, self.line) = (self.line, line);
            self.since = Some((Instant::now(), self.place.offset().y));
        }
    }

    /// How much of the way from the line before is gone, from 0 to 1.
    fn way(&self) -> f32 {
        let Some((since, _)) = self.since else {
            return 1.;
        };
        let part = since.elapsed().as_secs_f32() / GOES.as_secs_f32();
        1. - (1. - part.min(1.)).powi(3)
    }

    /// Scrolls to where the line is by now. False when that is not known before the lines were drawn.
    fn follow(&mut self) -> bool {
        if let Some(at) = self.by_hand {
            if at.elapsed() < RESTS {
                return true;
            }
            self.by_hand = None;
            self.since = Some((Instant::now(), self.place.offset().y));
        }
        let Some(line) = self.place.bounds_for_item(self.line.unwrap_or(0)) else {
            return false;
        };
        let (seen, most) = (self.place.bounds(), self.place.max_offset().y);
        let to = seen.top() + seen.size.height * AT - line.center().y;
        let to = to.min(px(0.)).max(-most);
        let from = self.since.map_or(to, |s| s.1);
        let now = from + (to - from) * self.way();
        self.place.set_offset(point(px(0.), now));
        true
    }

    /// How much line `n` is the one that is sung, from 0 to 1.
    fn is(&self, n: usize) -> f32 {
        let from = |line: Option<usize>| if line == Some(n) { 1. } else { 0. };
        let (was, is) = (from(self.before), from(self.line));
        was + (is - was) * self.way()
    }

    /// How dark line `n` is.
    fn shade(&self, n: usize) -> f32 {
        let from = |line: Option<usize>| match line.map(|l| l.abs_diff(n)) {
            Some(0) => 1.,
            Some(1) | None => 0.42,
            Some(2) => 0.3,
            Some(_) => 0.2,
        };
        let (was, is) = (from(self.before), from(self.line));
        was + (is - was) * self.way()
    }
}

/// The line that is sung after so many milliseconds, and when the next one is.
fn line_at(lines: &[Verse], at: u32) -> (Option<usize>, Option<u32>) {
    let begun = lines.partition_point(|l| l.at <= at);
    (begun.checked_sub(1), lines.get(begun).map(|l| l.at))
}

/// Some letters of a line, and how they are read.
type Part<'a> = (Range<usize>, Option<&'a str>);

/// A line in what stays together when it is broken: a word, or a letter where there are no spaces between them, with the marks
/// that are written close to it, and all the letters that are read as one.
fn blocks<'a>(text: &str, ruby: &'a [(u16, u16, String)]) -> Vec<Vec<Part<'a>>> {
    let spaced = |c: char| {
        c.is_alphanumeric()
            && !matches!(c, '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{ff66}'..='\u{ff9f}' | '\u{20000}'..='\u{3ffff}')
    };
    // One language: brackets in what is sung.
    let opens = |c: char| "([{（［｛「『【〔〈《“‘".contains(c);
    let mut blocks: Vec<Vec<Part>> = Vec::new();
    let mut ruby = ruby.iter().peekable();
    let mut last = None;
    for (n, letter) in text.chars().enumerate() {
        while ruby.next_if(|r| usize::from(r.1) <= n).is_some() {}
        let own = ruby.peek().filter(|r| usize::from(r.0) <= n);
        let first = own.is_none_or(|r| usize::from(r.0) == n);
        let with = match (last, own) {
            (None, _) => false,
            _ if !first => true,
            (Some(last), Some(_)) => opens(last),
            (Some(last), None) => {
                let mark = !letter.is_alphanumeric() && !opens(letter);
                mark || opens(last) || spaced(last) && spaced(letter)
            }
        };
        if !with {
            blocks.push(vec![]);
        }
        let block = blocks.last_mut().expect("the first letter began one");
        match block
            .last_mut()
            .filter(|p| !first || own.is_none() && p.1.is_none())
        {
            Some(part) => part.0.end = n + 1,
            None => block.push((n..n + 1, own.map(|r| r.2.as_str()))),
        }
        last = Some(letter);
    }
    blocks
}

/// Some of a line, with how its letters are read over them. `start` of the line's letters are before it.
fn annotated(text: &str, start: usize, ruby: &[(u16, u16, String)], ink: &Ink) -> gpui::Div {
    let letters: Vec<char> = text.chars().collect();
    let part = |(of, how): Part| {
        let own: String = letters[of.clone()].iter().collect();
        let of = start + of.start..start + of.end;
        let own = coloured(&own, of.start, ink);
        let Some(how) = how else {
            return own;
        };
        // It is read as far as they are sung, and goes up with them.
        let count = how.chars().count();
        let gone = |l: f32| (l - of.start as f32) / of.len() as f32 * count as f32;
        let ink_ = Ink {
            letters: ink.letters.map(gone),
            pen: ink.pen.only(of.start, ink.of),
            moves: &[],
            ..*ink
        };
        let lift = ink.lift(&of);
        let how = div()
            .when(lift > 0., |d| d.relative().top(px(-lift)))
            .text_size(px(11.5))
            .line_height(px(14.))
            .mb(px(-4.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(coloured(how, 0, &ink_));
        let both = div().flex().flex_col().items_center();
        both.child(how).child(own).into_any_element()
    };
    let block = |mut parts: Vec<Part>| {
        // Most are one letter, and all of a song are laid out many times a second.
        if parts.len() == 1 {
            return part(parts.remove(0));
        }
        let block = div().flex().flex_none().max_w_full().items_end();
        let parts = parts.into_iter().map(part);
        block.children(parts).into_any_element()
    };
    let blocks = blocks(text, ruby).into_iter().map(block);
    div().flex().flex_wrap().items_end().children(blocks)
}

/// What is sung behind a line, by itself: the letters, the first of them in the line, and how they are read.
type Rest<'a> = (&'a str, usize, Vec<(u16, u16, String)>);

/// A line without what others sing behind it, and that.
fn split(verse: &Verse) -> (&str, Option<Rest<'_>>) {
    let Some(behind) = &verse.behind else {
        return (&verse.text, None);
    };
    let from = usize::from(behind.from);
    let at = verse.text.char_indices().nth(from);
    let (own, rest) = verse.text.split_at(at.map_or(verse.text.len(), |c| c.0));
    let ruby = verse.ruby.iter().filter(|r| r.0 >= behind.from);
    let ruby = ruby.map(|r| (r.0 - behind.from, r.1 - behind.from, r.2.clone()));
    (own.trim_end(), Some((rest, from, ruby.collect())))
}

/// The milliseconds from `at` until the line of `next`, if that comes before the server has to tell the next position.
fn due(next: u32, at: u32, position: f64) -> Option<u32> {
    let reach = ((position + 1.).max(0.) * 1000.) as u32;
    let next = next.saturating_sub(AHEAD);
    (next <= reach).then(|| next.saturating_sub(at))
}

/// Where the words are from, what of them AMLL added, and whether Claude said what they mean.
pub(super) fn credits(from: Site, others: &[&str], claude: bool) -> String {
    let mut told = trf!("歌词来自 {}", "Lyrics from {}", from.name());
    if from == Site::Lrclib && !others.is_empty() {
        told += &trf!(
            zh: ("，{}来自 AMLL", others.join(lang::comma())),
            en: ("; {} from AMLL", listed(others))
        );
    }
    if claude {
        told += tr!("，翻译来自你的 Claude", "; translation by your Claude");
    }
    told
}

/// What is there in place of words.
struct Instead {
    of: &'static str,
    title: &'static str,
    how: String,
    button: Option<(&'static str, bool)>,
}

impl Board {
    pub(super) fn words(
        &mut self,
        live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (look, sites, song, playing, plays, seeks, words, asked) = {
            let player = self.player();
            let zone = player.shown();
            (
                player.look(),
                player.sites(),
                player.song(),
                zone.and_then(|z| z.playing.clone()),
                live && zone.is_some_and(|z| z.state == State::Playing),
                live && zone.is_some_and(|z| z.seek),
                player.words().cloned(),
                player.meaning(),
            )
        };
        let Some(playing) = playing else {
            return self.no_words(
                Instead {
                    of: icons::note,
                    title: tr!("没有在播放", "Nothing is playing"),
                    how: tr!(
                        "直接打字搜索音乐，或在「接下来」里选一首。",
                        "Type to search for music, or choose a song in Queue."
                    )
                    .into(),
                    button: Some((tr!("看接下来放什么", "See What’s Next"), false)),
                },
                cx,
            );
        };
        if !look.lyrics {
            let how = trf!(
                "{}。不发送其他资料，歌词只留在这台电脑，也会显示在输入框上方。",
                "{} Nothing else is sent. Lyrics stay on this PC and also appear above the input box.",
                sites.told()
            );
            return self.no_words(
                Instead {
                    of: icons::words,
                    title: tr!("显示歌词", "Show lyrics"),
                    how,
                    button: Some((tr!("打开歌词", "Turn On Lyrics"), true)),
                },
                cx,
            );
        }
        if !sites.any() {
            let how = match self.player().apart {
                true => tr!(
                    "歌词的来源都关掉了。在「管理中心 › 我的扩展 › 音乐」里打开一个，就会去查歌词。",
                    "All lyrics sources are turned off. Turn one on in Management Center › My Extensions › Music to look up lyrics."
                ),
                false => tr!(
                    "歌词的来源都关掉了。在右上角的「更多」里打开一个，就会去查歌词。",
                    "All lyrics sources are turned off. Turn one on under More in the upper-right corner to look up lyrics."
                ),
            };
            return self.no_words(
                Instead {
                    of: icons::words,
                    title: tr!("没有歌词来源", "No lyrics sources"),
                    how: how.into(),
                    button: None,
                },
                cx,
            );
        }
        if playing.length.filter(|l| *l > 0.).is_none() {
            return self.no_words(
                Instead {
                    of: icons::radio,
                    title: tr!("直播没有歌词", "No lyrics for live streams"),
                    how: tr!("不知道直播里的歌唱到了哪里，所以不去查。", "There’s no way to tell which part of a song a live stream is at, so lyrics aren’t looked up.").into(),
                    button: None,
                },
                cx,
            );
        }
        let (singers, tint) = (self.singers(), self.tint().color);
        let Some(panel) = &mut self.panel else {
            return div().into_any_element();
        };
        let sung = &mut panel.sung;
        let position = playing.position.unwrap_or(0.);
        let at = sung.at(song, position, plays);
        match words {
            None => {
                let since = *sung.waits.get_or_insert_with(Instant::now);
                let (title, how) = match since.elapsed() < COMES {
                    true => (tr!("正在找歌词…", "Looking for lyrics…"), String::new()),
                    false => {
                        let how = trf!(
                            "{} 没有回应，下一首会再试。",
                            "{} didn’t respond. Music tries again with the next song.",
                            sites.names()
                        );
                        (tr!("没能查到歌词", "Couldn’t look up the lyrics"), how)
                    }
                };
                self.no_words(
                    Instead {
                        of: icons::words,
                        title,
                        how,
                        button: None,
                    },
                    cx,
                )
            }
            Some(Words::None) => self.no_words(
                Instead {
                    of: icons::note,
                    title: tr!("没有歌词", "No lyrics"),
                    how: trf!(
                        "{} 上没有这首歌的歌词，也可能是纯音乐。",
                        "This song has no lyrics on {}. It may be instrumental.",
                        sites.names()
                    ),
                    button: Some((tr!("看接下来放什么", "See What’s Next"), false)),
                },
                cx,
            ),
            Some(Words::Plain(lines)) => {
                let line = |text: &String| {
                    let line = div().text_size(px(19.)).line_height(px(35.));
                    let line = line.text_color(theme::text().opacity(0.86));
                    line.min_h(px(18.)).child(text.clone())
                };
                let how = faint(tr!(
                    "歌词来自 lrclib.net，没有时间，不会跟着走",
                    "Lyrics from lrclib.net. They aren’t synced and don’t follow the song."
                ))
                .pb(px(12.));
                div()
                    .id("plain-words")
                    .debug_selector(|| "plain-words".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&sung.place)
                    .pl(px(28.))
                    .pr(px(34.))
                    .pt(px(8.))
                    .pb(px(60.))
                    .child(how)
                    .children(lines.iter().map(line))
                    .into_any_element()
            }
            Some(Words::Timed(sheet)) => {
                let lines = &sheet.verses;
                let (line, next) = line_at(lines, at + AHEAD);
                sung.turn(line);
                let placed = sung.follow();
                if !placed || sung.way() < 1. {
                    window.request_animation_frame();
                }
                // The position comes each second, and all is drawn then.
                let due = next.filter(|_| plays).and_then(|n| due(n, at, position));
                // With the effects all of who sing now are lit, and each has a colour where they are several.
                let effects = look.effects;
                let still = !own_window::hosted::moves();
                let first = line.filter(|_| effects);
                let first = first.map_or(line, |n| Some(effects::first_of(lines, n, at)));
                let is_sung = |n: usize| first.is_some_and(|f| f <= n) && line >= Some(n);
                let left = |n: usize| match line {
                    Some(line) if effects && n < line && n + 2 >= line => {
                        effects::left_of(lines, n, at)
                    }
                    _ => 0.,
                };
                let shared = effects && sheet.is_shared();
                let sides = shared && look.duet && lines.iter().any(|v| v.right);
                let gone = |n: usize| at.saturating_sub(lines[n].at);
                let letters = |n: usize| {
                    let lit = is_sung(n) || left(n) > 0.;
                    lines.get(n).filter(|_| lit)?.letters(gone(n))
                };
                let moved = |n: usize| match effects && !still && is_sung(n) {
                    // What is behind it has times of its own.
                    true => {
                        let verse = &lines[n];
                        let own = verse.behind.as_ref().map_or(u16::MAX, |b| b.from);
                        let own = verse.sung.partition_point(|m| m.1 <= own);
                        let mut all = moves(&verse.text, &verse.sung[..own], gone(n));
                        if let Some(behind) = &verse.behind {
                            all.extend(moves(&verse.text, &behind.sung, gone(n)));
                        }
                        all
                    }
                    false => vec![],
                };
                let lit = first
                    .into_iter()
                    .flat_map(|first| first..=line.unwrap_or(first));
                let more = lit.clone().any(|n| {
                    let all = lines[n].sung.last().map_or(0, |m| m.1);
                    let behind = lines[n].behind.as_ref().filter(|_| effects);
                    let out = behind.and_then(|b| b.time());
                    letters(n).is_some_and(|l| l < all.into())
                        || !moved(n).is_empty()
                        || out.is_some_and(|(_, to)| gone(n) < to + 800)
                        || n < line.unwrap_or(0)
                });
                let more =
                    more || line.is_some_and(|l| (l.saturating_sub(2)..l).any(|n| left(n) > 0.));
                let mut lights = [None; 5];
                for n in lit
                    .clone()
                    .filter(|n| effects && !lines[*n].text.is_empty())
                {
                    let verse = &lines[n];
                    let side = if sides && verse.right { 0.92 } else { 0.08 };
                    match verse.by {
                        _ if !shared => {}
                        By::One(n) => lights[effects::tone(n)] = Some(side),
                        By::All => (lights[0], lights[1]) = (Some(0.05), Some(0.95)),
                    }
                    if verse.chorus {
                        lights[4] = Some(0.5);
                    }
                }
                let changes = sung.lights.go(lights, still);
                let rests = effects && line.is_some_and(|n| lines[n].text.is_empty());
                let beat = match (more && plays || changes, rests && plays && next.is_some()) {
                    (true, _) => Some(BEAT),
                    (false, true) => Some(SLOW),
                    _ => None,
                };
                let due = beat.map_or(due, |beat| Some(due.unwrap_or(beat).min(beat)));
                sung.next = due.map(|due| {
                    cx.spawn(async move |board, cx| {
                        let wait = Duration::from_millis(u64::from(due) + 5);
                        cx.background_executor().timer(wait).await;
                        let _ = board.update(cx, |_, cx| cx.notify());
                    })
                });
                let by_hand = sung.by_hand.is_some();
                let place = sung.place.clone();
                let shade = |n: usize| {
                    let (shade, left) = (sung.shade(n), left(n));
                    match is_sung(n) && line != Some(n) {
                        true => 1.,
                        false => shade.max(shade + (1. - shade) * left),
                    }
                };
                let shades: Vec<f32> = (0..lines.len()).map(shade).collect();
                let aside = |n: usize| match (is_sung(n) && line != Some(n), sides && !still) {
                    (_, false) | (true, _) => 0.,
                    _ => ASIDE * (1. - sung.is(n).max(left(n))),
                };
                let one = |(n, verse): (usize, &Verse)| {
                    let to = (verse.at / 1000) as i32;
                    let go = cx.listener(move |board, _: &ClickEvent, _, cx| {
                        board.player().seek(song, to);
                        if let Some(panel) = &mut board.panel {
                            panel.sung.by_hand = None;
                        }
                        cx.notify();
                    });
                    let moves = moved(n);
                    let ink = Ink {
                        letters: letters(n),
                        full: shades[n],
                        pen: Pen::of(verse.by, shared.then_some(&singers)),
                        moves: &moves,
                        of: verse.text.chars().count(),
                    };
                    let small = |id: &'static str, text: &String, shown: bool, size: f32| {
                        (shown && !text.is_empty()).then(|| {
                            div()
                                .debug_selector(|| format!("{id}-{n}"))
                                .text_size(px(size))
                                .line_height(px(24.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::text().opacity(shades[n] * 0.72))
                                .child(text.clone())
                        })
                    };
                    let right = look.duet && verse.right;
                    let middle = sides && verse.by == By::All;
                    let some = |text: &str, start, ruby: &[(u16, u16, String)], ink: &Ink| {
                        if !look.ruby || ruby.is_empty() {
                            return coloured(text, start, ink);
                        }
                        annotated(text, start, ruby, ink)
                            .debug_selector(|| {
                                format!("{}-{n}", if start == 0 { "ruby" } else { "ruby-behind" })
                            })
                            .when(right, |d| d.justify_end())
                            .when(middle, |d| d.justify_center())
                            .into_any_element()
                    };
                    let (own, behind) = match effects {
                        true => split(verse),
                        false => (verse.text.as_str(), None),
                    };
                    let words = match verse.text.is_empty() {
                        true if effects => {
                            let gone = if line == Some(n) { gone(n) } else { 0 };
                            dots(effects::rest(lines, n, gone), shades[n])
                        }
                        true => coloured("· · ·", 0, &ink),
                        false => some(own, 0, &verse.ruby, &ink),
                    };
                    let behind = behind.map(|(text, start, ruby)| {
                        let own = verse.behind.as_ref();
                        let out = match is_sung(n) {
                            true => effects::out(own.and_then(|b| b.time()), gone(n)),
                            false => 0.,
                        };
                        let faint = shades[n].min(0.42) * 0.8;
                        let ink = Ink {
                            letters: ink.letters.and(own.and_then(|b| b.letters(gone(n)))),
                            full: faint + (shades[n] - faint) * out,
                            ..ink
                        };
                        div()
                            .debug_selector(|| format!("behind-{n}"))
                            .relative()
                            .top(px(if still { 0. } else { -5. * (1. - out) }))
                            .text_size(px(18.))
                            .line_height(px(26.))
                            .child(some(text, start, &ruby, &ink))
                    });
                    let aside = if right { aside(n) } else { -aside(n) };
                    let all = div()
                        .when(sides && !middle, |d| d.relative().left(px(aside)))
                        .child(words)
                        .children(behind)
                        .children(small("roman", &verse.roman, look.roman, 15.))
                        .children(small("under", &verse.under, look.meaning, 16.));
                    div()
                        .id(("line", n))
                        .debug_selector(|| format!("line-{n}"))
                        .flex_none()
                        .ml(px(-12.))
                        .px(px(12.))
                        .py(px(9.))
                        .rounded(px(12.))
                        .text_size(px(25.))
                        .line_height(px(35.))
                        .font_weight(FontWeight::BOLD)
                        .when(seeks, |d| {
                            d.cursor_pointer()
                                .hover(|s| s.bg(theme::fill()))
                                .on_click(go)
                        })
                        .when(right, |d| d.text_right())
                        .when(middle, |d| d.text_center())
                        .child(all)
                };
                let lines: Vec<_> = lines.iter().enumerate().map(one).collect();
                let scrolled = cx.listener(|board, _: &ScrollEvent, _, cx| {
                    if let Some(panel) = &mut board.panel {
                        panel.sung.by_hand = Some(Instant::now());
                    }
                    cx.notify();
                });
                let list = div()
                    .id("timed-words")
                    .debug_selector(|| "timed-words".into())
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&place)
                    .on_scroll(scrolled)
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .pl(px(28.))
                    .pr(px(30.))
                    .pt(px(8.))
                    .pb(px(300.))
                    .children(lines);
                let back = cx.listener(|board, _: &ClickEvent, _, cx| {
                    if let Some(panel) = &mut board.panel {
                        let sung = &mut panel.sung;
                        sung.by_hand = None;
                        sung.since = Some((Instant::now(), sung.place.offset().y));
                    }
                    cx.notify();
                });
                let back = by_hand.then(|| {
                    div()
                        .id("to-line")
                        .debug_selector(|| "to-line".into())
                        // Not also the line under it.
                        .occlude()
                        .absolute()
                        .right(px(24.))
                        .bottom(px(18.))
                        .h(px(30.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .rounded_full()
                        .bg(theme::raised())
                        .border_1()
                        .border_color(theme::line())
                        .shadow(parts::shadow(gpui::black().opacity(0.2), 6., 18.))
                        .text_size(px(12.))
                        .on_click(back)
                        .child(icon(icons::down, 14., theme::text()))
                        .child(tr!("回到正在唱的", "Back to Current Line"))
                });
                let lights = effects.then(|| panel.sung.lights.draw(&singers, tint));
                let list = div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .children(lights)
                    .child(list);
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(list.children(back))
                    .child(self.whose(&sheet, look, asked, cx))
                    .into_any_element()
            }
        }
    }

    /// Under the words: who wrote them down, who says what they mean, and where nobody does, what the person may have done.
    fn whose(
        &self,
        sheet: &Sheet,
        look: Look,
        asked: Option<Asked>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let meant = sheet.meant.filter(|_| look.meaning);
        let any = |is: fn(&Verse) -> bool| sheet.verses.iter().any(is);
        let others = [
            (tr!("翻译", "translation"), meant == Some(Meant::Site)),
            (
                tr!("注音", "phonetic guides"),
                look.ruby && any(|v| !v.ruby.is_empty()),
            ),
            (
                tr!("罗马拼音", "romanization"),
                look.roman && any(|v| !v.roman.is_empty()),
            ),
        ];
        let others: Vec<_> = others.iter().filter(|o| o.1).map(|o| o.0).collect();
        let told = credits(sheet.from, &others, meant == Some(Meant::Claude));
        let may = look.meaning && sheet.meant.is_none() && !sheet.is_chinese();
        let asked = asked.filter(|_| may);
        let how = asked.map(|asked| match asked {
            Asked::Waits => tr!("正在翻译…", "Translating…"),
            Asked::Nobody => tr!(
                "没找到 Claude Code，装好并登录后再试",
                "Claude Code wasn’t found. Install it and sign in, then try again."
            ),
            Asked::Failed => tr!(
                "没能翻译，可以再试一次",
                "Couldn’t translate the lyrics. Try again."
            ),
        });
        let press = cx.listener(|board, _: &ClickEvent, _, cx| {
            board.player().ask_meaning();
            cx.notify();
        });
        let button = (may && asked != Some(Asked::Waits)).then(|| {
            div()
                .id("translate")
                .debug_selector(|| "translate".into())
                .h(px(26.))
                .px(px(10.))
                .flex()
                .flex_none()
                .items_center()
                .rounded(px(7.))
                .bg(theme::fill())
                .text_color(theme::text())
                .hover(|s| s.opacity(0.8))
                .tooltip(parts::tip(
                    tr!("把这首歌词发给你的 Claude Code 翻译，用你的额度。译文只存在这台电脑", "Sends these lyrics to your Claude Code and uses your own usage. The Chinese translation is kept only on this PC"),
                ))
                .on_click(press)
                .child(tr!("用 Claude 翻译这首", "Translate with Claude"))
        });
        div()
            .debug_selector(|| "whose".into())
            .flex_none()
            .h(px(42.))
            .pl(px(28.))
            .pr(px(20.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .text_size(px(12.))
            .text_color(theme::soft())
            .child(div().min_w_0().truncate().child(told))
            .child(div().flex_1())
            .children(how.map(|how| div().truncate().child(how)))
            .children(button)
    }

    fn no_words(&self, instead: Instead, cx: &mut Context<Self>) -> AnyElement {
        let tint = self.tint();
        let button = instead.button.map(|(words, on)| {
            let press = cx.listener(move |board, _: &ClickEvent, _, cx| match on {
                true => board.lyrics(cx),
                false => {
                    if let Some(panel) = &mut board.panel {
                        panel.tab = Tab::Next;
                    }
                    cx.notify();
                }
            });
            let (back, front) = match on {
                true => (tint.color, tint.on),
                false => (theme::fill(), theme::text()),
            };
            div()
                .id("instead")
                .debug_selector(|| "instead".into())
                .mt(px(8.))
                .h(px(32.))
                .px(px(14.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .bg(back)
                .text_color(front)
                .hover(|s| s.opacity(0.88))
                .on_click(press)
                .child(words)
        });
        div()
            .flex_1()
            .min_h_0()
            .pl(px(36.))
            .pb(px(70.))
            .flex()
            .flex_col()
            .items_start()
            .justify_center()
            .gap(px(8.))
            .child(
                div()
                    .size(px(44.))
                    .mb(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(12.))
                    .bg(tint.color.opacity(0.13))
                    .child(icon(instead.of, 24., tint.color)),
            )
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(instead.title),
            )
            .child(
                div()
                    .max_w(px(380.))
                    .line_height(px(22.))
                    .text_color(theme::soft())
                    .child(instead.how),
            )
            .children(button)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::sheet::Behind;

    #[test]
    fn a_line_is_sung_from_its_time_to_the_next_one_s() {
        let line = |at| Verse {
            at,
            ..Verse::default()
        };
        let lines = [1000, 5000, 5000].map(line);
        assert_eq!(line_at(&lines, 999), (None, Some(1000)));
        assert_eq!(line_at(&lines, 1000), (Some(0), Some(5000)));
        assert_eq!(line_at(&lines, 5000), (Some(2), None));
        assert_eq!(line_at(&[], 5), (None, None));
    }

    #[test]
    fn a_line_is_broken_where_it_may_be_and_no_reading_is_torn() {
        let ruby = [(4, 6, "ともしび".to_string()), (9, 10, "うみ".into())];
        let told = |text: &str, ruby| {
            let letters: Vec<char> = text.chars().collect();
            let part = |(of, how): Part| {
                let own: String = letters[of].iter().collect();
                how.map_or(own.clone(), |how| format!("<{own}|{how}>"))
            };
            let blocks = blocks(text, ruby).into_iter();
            let blocks = blocks.map(|b| b.into_iter().map(part).collect::<String>());
            blocks.collect::<Vec<_>>()
        };
        assert_eq!(
            told("the 灯火、と「海」。Oh my", &ruby),
            [
                "the ",
                "<灯火|ともしび>、",
                "と",
                "「<海|うみ>」。",
                "Oh ",
                "my"
            ]
        );
        let near = [(0, 1, "わたし".to_string()), (1, 2, "たち".into())];
        assert_eq!(told("私達", &near), ["<私|わたし>", "<達|たち>"]);
        assert_eq!(told("", &[]), [""; 0]);
    }

    #[test]
    fn what_is_sung_behind_a_line_is_told_apart() {
        let mut verse = Verse {
            text: "海 (海)".into(),
            ruby: vec![(0, 1, "うみ".into()), (3, 4, "うみ".into())],
            ..Verse::default()
        };
        assert_eq!(split(&verse), ("海 (海)", None));
        verse.behind = Some(Behind {
            from: 2,
            sung: vec![],
        });
        let ruby = vec![(1, 2, "うみ".to_string())];
        assert_eq!(split(&verse), ("海", Some(("(海)", 2, ruby))));
    }

    #[test]
    fn a_line_is_waited_for_only_if_it_comes_within_the_second() {
        assert_eq!(due(10_700, 10_100, 10.), Some(400));
        assert_eq!(due(11_200, 10_100, 10.), Some(900));
        // The second is over before: the next position draws it.
        for at in [10_100, 11_000] {
            assert_eq!(due(11_201, at, 10.), None);
        }
    }

    #[test]
    fn it_goes_on_within_the_second_and_no_further() {
        let mut sung = Sung::default();
        assert_eq!(sung.at(1, 10., true), 10_000);
        let back = Duration::from_millis(400);
        sung.told = sung.told.map(|(p, since)| (p, since - back));
        assert!((10_400..10_500).contains(&sung.at(1, 10., true)));
        sung.told = sung.told.map(|(p, since)| (p, since - back * 4));
        assert_eq!(sung.at(1, 10., true), 11_000);
        // It stands still, and goes on from there, however long that was.
        assert_eq!(sung.at(1, 10., false), 10_000);
        assert_eq!(sung.told, None);
        assert!(sung.at(1, 10., true) < 10_100);
        sung.turn(Some(3));
        assert_eq!(sung.at(2, 0., true), 0);
        assert_eq!(sung.line, None);
    }
}
