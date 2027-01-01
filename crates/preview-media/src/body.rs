//! What a window shows of what plays: its picture, or the one that goes with a song and who that is by, and all it can be told.
//! It plays from the first moment on, but beside the results of FinalTools only once the person says so. How it goes is asked of [`Play`]; nothing here waits for it.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use lang::{tr, trf, Text};
use preview_image::held::Held;
use preview_window::body::{self, Area, Did, Menu, Motion, New, Own, Scroll, Slide, Slider};
use preview_window::desk::Likings;
use preview_window::look::Color;
use preview_window::place::{filled, Size};
use preview_window::{sentences, Painter, Style};
use safe_read::location::visible;
use safe_read::play::{clock, Command, Going, Track};
use safe_read::{Content, Play};

/// Under which names it is kept how the person likes it.
const VOLUME: &str = "media.volume";
const MUTE: &str = "media.mute";
const LOOP: &str = "media.loop";
/// In percent: the first time, and how much a key does.
const FIRST: u32 = 60;
const STEP: u32 = 5;
/// In percent of how fast it was made.
const SPEEDS: [(u32, Text, &str); 6] = [
    (50, Text::new("0.5 倍", "0.5x"), "0.5x"),
    (80, Text::new("0.8 倍", "0.8x"), "0.8x"),
    (100, Text::new("1 倍", "1x"), "1x"),
    (120, Text::new("1.2 倍", "1.2x"), "1.2x"),
    (150, Text::new("1.5 倍", "1.5x"), "1.5x"),
    (200, Text::new("2 倍", "2x"), "2x"),
];
const NORMAL: usize = 2;
/// In microseconds: how far a key goes.
const TEN: u64 = 10_000_000;
/// How often where it is is looked at.
const LOOK: Duration = Duration::from_millis(200);

const EDGE: f32 = 24.0;
const BETWEEN: f32 = 8.0;
/// The side of the picture of a song: when the window is made, and the least and the most there is.
const COVER: f32 = 200.0;
const COVERS: (f32, f32) = (96.0, 360.0);

const STOPPED: Text = Text::new(
    "已经停下，重新加载后才能继续播放（F5）",
    "Playback stopped. Reload to play it again (F5)",
);
const SHORT: Text = Text::new(
    "这个文件不完整，缺少后面的内容，只能播放到断开的地方",
    "This file is incomplete and plays only up to where it breaks off.",
);
const SILENT_FILM: Text = Text::new("没有可用的声音输出设备，只播放画面；接上后会恢复声音", "No sound output device is available, so only the video plays. Sound comes back when you connect one.");
const LOST: Text = Text::new("声音输出设备中断过，这个文件无法跳转，按播放会从头开始", "The sound output device was interrupted. You can’t skip in this file, so it plays from the beginning.");
const SILENT_SONG: Text = Text::new(
    "没有可用的声音输出设备，已暂停；接上后可以继续播放",
    "Paused because no sound output device is available. Connect one to continue.",
);

pub fn is_media(content: &Content) -> bool {
    content.play.is_some()
}

/// Of a content that plays ([`is_media`]).
pub fn make(new: &New) -> Box<dyn body::Body> {
    match &new.content.play {
        Some(play) => {
            let cover = new.content.parts.first().and_then(Held::new);
            let name = visible(&new.name.to_string_lossy());
            let mut body = Body::new(play.clone(), cover, name, new.likings);
            if !new.beside {
                body.tell(Command::Play);
            }
            Box::new(body)
        }
        None => Box::new(body::Words::default()),
    }
}

/// What may become of it while it plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trouble {
    Short,
    SilentFilm,
    SilentSong,
    Lost,
}

impl Trouble {
    fn text(self) -> Text {
        match self {
            Trouble::Short => SHORT,
            Trouble::SilentFilm => SILENT_FILM,
            Trouble::SilentSong => SILENT_SONG,
            Trouble::Lost => LOST,
        }
    }
}

/// The buttons there may be, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Play,
    Mute,
    Speed,
    Loop,
}

/// And the sliders.
const PLACE: usize = 0;
const LOUD: usize = 1;

struct Body {
    play: Play,
    cover: Option<Held>,
    /// What it is called: by itself, or else by its file.
    title: String,
    volume: u32,
    mutes: bool,
    loops: bool,
    /// Which of [`SPEEDS`].
    speed: usize,
    /// How it will be, and where, once it has done all it was told.
    plays: bool,
    to: Option<u64>,
    /// Which slider the mouse holds, and where.
    held: Option<(usize, u32)>,
    /// When to look next.
    next: Instant,
    /// When it was looked at last it still played, or it was not known yet what came of what it was told: what became of
    /// that is to be seen too.
    waits: bool,
    /// Whether it was told to go somewhere, and nobody was told yet where it came to.
    goes: bool,
    /// What of [`Body::troubles`] was said.
    said: Vec<Trouble>,
    scroll: Scroll,
    /// What is written of a song, and where it was seen last.
    rows: RefCell<Vec<(String, Area)>>,
}

impl Body {
    fn new(play: Play, cover: Option<Held>, name: String, likings: &Likings) -> Body {
        let likes = |what| likings.get(what).copied();
        let mut body = Body {
            title: play.media().title.clone().unwrap_or(name),
            play,
            cover,
            volume: likes(VOLUME).map_or(FIRST, |n| n.clamp(0, 100) as u32),
            mutes: likes(MUTE).is_some_and(|n| n != 0),
            loops: likes(LOOP).is_some_and(|n| n != 0),
            speed: NORMAL,
            plays: false,
            to: None,
            held: None,
            next: Instant::now(),
            waits: false,
            goes: false,
            said: Vec::new(),
            scroll: Scroll::default(),
            rows: RefCell::default(),
        };
        // Nothing is heard before it is known how loud.
        for command in [
            Command::Volume(body.volume),
            Command::Mute(body.mutes),
            Command::Repeat(body.loops),
        ] {
            body.tell(command);
        }
        body
    }

    fn tell(&mut self, command: Command) {
        let (plays, to) = (self.is_on(), self.asked());
        (self.plays, self.to) = (plays, to);
        match command {
            Command::Play => {
                self.plays = true;
                if self.to.is_none() && self.play.now().going == Going::Ended {
                    self.to = Some(0);
                }
            }
            Command::Pause => self.plays = false,
            Command::Seek(to) => {
                self.to = Some(to);
                self.goes = true;
            }
            _ => {}
        }
        self.waits = true;
        self.play.tell(command);
    }

    /// Whether it plays, or will as soon as it can.
    fn is_on(&self) -> bool {
        if self.play.is_over() {
            false
        } else if self.play.is_waited_for() {
            self.plays
        } else {
            matches!(self.play.now().going, Going::Plays | Going::Loads)
        }
    }

    /// Where it is on its way to.
    fn asked(&self) -> Option<u64> {
        self.to.filter(|_| self.play.is_waited_for())
    }

    /// Where it is, or will be at once.
    fn at(&self) -> u64 {
        self.asked().unwrap_or_else(|| self.play.now().at)
    }

    fn can_go(&self) -> bool {
        let media = self.play.media();
        media.seeks && media.length.is_some() && !self.play.is_over()
    }

    fn is_heard(&self) -> bool {
        self.play.media().sound == Track::Plays
    }

    fn total(&self) -> String {
        let length = self.play.media().length;
        length.map_or_else(|| tr!("总长未知", "unknown length").into(), clock)
    }

    fn own(&self) -> Vec<Button> {
        let mut all = vec![Button::Play, Button::Mute, Button::Speed, Button::Loop];
        all.retain(|button| *button != Button::Mute || self.is_heard());
        all
    }

    /// What became of it since it began.
    fn troubles(&self) -> Vec<Trouble> {
        let now = self.play.now();
        let silent = match self.play.media().size {
            Some(_) => Trouble::SilentFilm,
            None => Trouble::SilentSong,
        };
        // That it is lost says more: it does not go on.
        let all = [
            (now.short, Trouble::Short),
            (now.unheard && !now.lost, silent),
            (now.lost, Trouble::Lost),
        ];
        let all = all.into_iter().filter(|(is, _)| *is);
        all.map(|(_, trouble)| trouble).collect()
    }

    // ---- what it is told ----

    fn turn(&mut self) -> Did {
        if self.play.is_over() {
            return Did::Say(STOPPED.into());
        }
        let is_on = self.is_on();
        if !is_on && self.play.now().unheard && self.play.media().size.is_none() {
            return Did::Say(SILENT_SONG.into());
        }
        self.tell(if is_on { Command::Pause } else { Command::Play });
        Did::Aloud(
            if is_on {
                tr!("已暂停", "Paused")
            } else {
                tr!("正在播放", "Playing")
            }
            .into(),
        )
    }

    fn go(&mut self, to: u64) -> Did {
        if !self.can_go() {
            return Did::Nothing;
        }
        let to = to.min(self.play.media().length.unwrap_or(0));
        self.tell(Command::Seek(to));
        Did::Aloud(clock(to))
    }

    fn step(&mut self, motion: Motion) -> Did {
        let at = self.at();
        match motion {
            Motion::Left | Motion::Down => self.go(at.saturating_sub(TEN)),
            Motion::Right | Motion::Up => self.go(at.saturating_add(TEN)),
            Motion::Home => self.go(0),
            Motion::End => self.go(u64::MAX),
            Motion::PageUp | Motion::PageDown => Did::Nothing,
        }
    }

    /// So loud, and heard: also when it was mute.
    fn loud(&mut self, volume: u32) {
        self.volume = volume.min(100);
        self.tell(Command::Volume(self.volume));
        if std::mem::take(&mut self.mutes) {
            self.tell(Command::Mute(false));
        }
    }

    fn likes_loud(&self) -> Did {
        let all = vec![
            (VOLUME.into(), self.volume.into()),
            (MUTE.into(), self.mutes.into()),
        ];
        Did::Likes(all, trf!("音量 {}%", "Volume {}%", self.volume))
    }

    fn louder(&mut self, volume: u32) -> Did {
        if !self.is_heard() || self.play.is_over() {
            return Did::Nothing;
        }
        self.loud(volume);
        self.likes_loud()
    }

    fn mute(&mut self) -> Did {
        if !self.is_heard() || self.play.is_over() {
            return Did::Nothing;
        }
        self.mutes = !self.mutes;
        self.tell(Command::Mute(self.mutes));
        let says = if self.mutes {
            tr!("已静音", "Muted").into()
        } else {
            trf!("已取消静音，音量 {}%", "Unmuted, volume {}%", self.volume)
        };
        Did::Likes(vec![(MUTE.into(), self.mutes.into())], says)
    }

    fn repeat(&mut self) -> Did {
        self.loops = !self.loops;
        self.tell(Command::Repeat(self.loops));
        let says = if self.loops {
            tr!("循环：已开启", "Repeat: On")
        } else {
            tr!("循环：已关闭", "Repeat: Off")
        };
        Did::Likes(vec![(LOOP.into(), self.loops.into())], says.into())
    }

    fn fast(&mut self, speed: usize) -> Did {
        self.speed = speed.min(SPEEDS.len() - 1);
        let (percent, name, _) = SPEEDS[self.speed];
        self.tell(Command::Speed(percent));
        Did::Say(trf!("速度：{name}", "Speed: {name}"))
    }

    // ---- a song ----

    fn lines(&self) -> impl Iterator<Item = (Style, &str)> {
        let artist = self.play.media().artist.as_deref();
        let title = [(Style::Title, self.title.as_str())];
        title.into_iter().chain(artist.map(|by| (Style::Plain, by)))
    }

    /// How high what is written is, with what is above each line.
    fn written(&self, to: &Painter, width: f32) -> f32 {
        let lines = self.lines();
        lines
            .map(|(style, line)| to.height(line, style, width) + BETWEEN)
            .sum()
    }

    fn draw_song(&self, to: &Painter, area: Area) {
        let w = (area.w - 2.0 * EDGE).max(1.0);
        let written = self.written(to, w);
        let side = (area.h - 2.0 * EDGE - written)
            .clamp(COVERS.0, COVERS.1)
            .min(w);
        let whole = 2.0 * EDGE + side + written;
        let up = self.scroll.room(whole, area.h);
        let mut y = area.y + EDGE + ((area.h - whole) / 2.0).max(0.0) - up;
        let place = Area {
            x: area.x + (area.w - side) / 2.0,
            y,
            w: side,
            h: side,
        };
        match &self.cover {
            Some(cover) => draw_cover(to, cover, place),
            None => {
                to.fill(place, to.look.hot);
                let film = self.play.media().picture == Track::Cannot;
                let sign = if film { "\u{E714}" } else { "\u{E8D6}" };
                let inner = side / 4.0;
                let place = Area {
                    x: place.x + inner,
                    y: place.y + inner,
                    w: side - 2.0 * inner,
                    h: side - 2.0 * inner,
                };
                to.large_sign(sign, to.look.on_hot, place);
            }
        }
        y += side;
        let mut rows = Vec::new();
        for (style, line) in self.lines() {
            y += BETWEEN;
            let h = to.height(line, style, w);
            let x = area.x + EDGE;
            let at = Area { x, y, w, h };
            to.text(line, style, at);
            rows.push((line.to_owned(), at));
            y += h;
        }
        *self.rows.borrow_mut() = rows;
    }
}

/// All of it, in the middle, with the window behind what can be seen through.
fn draw_cover(to: &Painter, cover: &Held, area: Area) {
    let scale = to.scale();
    let dot = |n: f32| (n * scale).round() as i32;
    let of = |(w, h): (u32, u32)| Size {
        w: w as i32,
        h: h as i32,
    };
    let room = Size {
        w: dot(area.w),
        h: dot(area.h),
    };
    let size = filled(of(cover.size()), room);
    let (w, h) = (size.w as u32, size.h as u32);
    let mut dots = vec![0; w as usize * h as usize * 4];
    cover.draw((w, h), (0..w, 0..h), false, &mut dots);
    if cover.is_clear() {
        let Color(r, g, b) = to.look.back;
        for dot in dots.as_chunks_mut::<4>().0 {
            let seen = u32::from(dot[3]);
            for (part, back) in dot.iter_mut().zip([b, g, r]) {
                let sum = u32::from(*part) * seen + u32::from(back) * (255 - seen);
                *part = ((sum + 127) / 255) as u8;
            }
        }
    }
    let at = (
        dot(area.x) + (room.w - size.w) / 2,
        dot(area.y) + (room.h - size.h) / 2,
    );
    to.dots(at, w, &dots);
}

impl body::Body for Body {
    fn natural(&self) -> Option<(u32, u32)> {
        self.play.media().size
    }

    fn height(&self, to: &Painter, width: f32) -> Option<f32> {
        let written = self.written(to, (width - 2.0 * EDGE).max(1.0));
        Some(2.0 * EDGE + COVER + written)
    }

    fn draw(&self, to: &Painter, area: Area) {
        if self.play.media().size.is_some() {
            // Beside the film, which is over it.
            to.fill(area, Color(0, 0, 0));
        } else {
            self.draw_song(to, area);
        }
    }

    fn film(&self) -> Option<&Play> {
        Some(&self.play).filter(|play| play.media().size.is_some())
    }

    fn says(&self) -> String {
        let media = self.play.media();
        let what = match media.size {
            Some((w, h)) => trf!(
                "视频。宽 {w}、高 {h} 像素",
                "Video. {w} pixels wide, {h} pixels high"
            ),
            None => {
                let lines = self.lines().map(|(_, line)| line.to_owned());
                let first = [tr!("音频", "Audio").to_owned()];
                sentences(first.into_iter().chain(lines))
            }
        };
        match media.length {
            Some(length) => sentences([what, trf!("总长 {}", "Length {}", clock(length))]),
            None => sentences([what, tr!("总长未知", "Unknown length").into()]),
        }
    }

    fn rows(&self) -> Vec<(String, Area)> {
        self.rows.borrow().clone()
    }

    fn moved(&mut self, motion: Motion) -> Did {
        match motion {
            Motion::Up => self.louder(self.volume + STEP),
            Motion::Down => self.louder(self.volume.saturating_sub(STEP)),
            Motion::PageUp | Motion::PageDown => self.scroll.moved(motion),
            _ => self.step(motion),
        }
    }

    fn scrolled(&mut self, by: f32) -> Did {
        self.scroll.by(by)
    }

    fn typed(&mut self, key: char, ctrl: bool) -> Did {
        match key {
            _ if ctrl => Did::Nothing,
            'P' => self.turn(),
            'M' => self.mute(),
            'L' => self.repeat(),
            '[' => self.fast(self.speed.saturating_sub(1)),
            ']' => self.fast(self.speed + 1),
            _ => Did::Nothing,
        }
    }

    fn buttons(&self) -> Vec<Own> {
        let is = |on| {
            if on {
                tr!("已开启", "On")
            } else {
                tr!("已关闭", "Off")
            }
        };
        let own = |button| {
            let (name, sign, on) = match button {
                Button::Play if self.is_on() => {
                    (tr!("暂停（P）", "Pause (P)").into(), "\u{E769}", false)
                }
                Button::Play => (tr!("播放（P）", "Play (P)").into(), "\u{E768}", false),
                Button::Mute => {
                    let sign = if self.mutes { "\u{E74F}" } else { "\u{E767}" };
                    (
                        trf!("静音（M）：{}", "Mute (M): {}", is(self.mutes)),
                        sign,
                        self.mutes,
                    )
                }
                Button::Speed => {
                    let (_, name, sign) = SPEEDS[self.speed];
                    let on = self.speed != NORMAL;
                    (
                        trf!(
                            "播放速度（[ 和 ]）：{name}",
                            "Playback Speed ([ and ]): {name}"
                        ),
                        sign,
                        on,
                    )
                }
                Button::Loop => {
                    let name = trf!("循环（L）：{}", "Repeat (L): {}", is(self.loops));
                    (name, "\u{E8EE}", self.loops)
                }
            };
            Own { name, sign, on }
        };
        self.own().into_iter().map(own).collect()
    }

    fn press(&mut self, button: usize) -> Did {
        match self.own().get(button) {
            Some(Button::Play) => self.turn(),
            Some(Button::Mute) => self.mute(),
            Some(Button::Speed) => Did::Menu(Menu {
                button,
                choices: SPEEDS.iter().map(|(_, name, _)| (*name).into()).collect(),
                now: Some(self.speed),
            }),
            Some(Button::Loop) => self.repeat(),
            None => Did::Nothing,
        }
    }

    fn chose(&mut self, choice: usize) -> Did {
        self.fast(choice)
    }

    fn sliders(&self) -> Vec<Slider> {
        // Longer than any there is: 49 days.
        let ms = |micros: u64| u32::try_from(micros / 1_000).unwrap_or(u32::MAX);
        let most = ms(self.play.media().length.unwrap_or(0));
        let at = match self.held {
            Some((PLACE, to)) => to,
            _ => ms(self.at()),
        };
        let mut all = vec![Slider {
            name: tr!("播放进度（左右键）", "Playback position (Left and Right)"),
            at: at.min(most),
            most,
            step: ms(TEN),
            says: match self.play.media().length {
                Some(_) => trf!(
                    "{}，总长 {}",
                    "{} of {}",
                    clock(u64::from(at) * 1_000),
                    self.total()
                ),
                None => trf!("{}，{}", "{}, {}", clock(self.at()), self.total()),
            },
            can: self.can_go(),
        }];
        if self.is_heard() {
            let mute = if self.mutes {
                tr!("，已静音", ", muted")
            } else {
                ""
            };
            all.push(Slider {
                name: tr!("音量（上下键）", "Volume (Up and Down)"),
                at: self.volume,
                most: 100,
                step: STEP,
                says: format!("{}%{mute}", self.volume),
                can: !self.play.is_over(),
            });
        }
        all
    }

    fn slid(&mut self, slider: usize, how: Slide) -> Did {
        match (slider, how) {
            (PLACE, Slide::Hold(to)) if self.can_go() => {
                self.held = Some((PLACE, to));
                Did::Around
            }
            (LOUD, Slide::Hold(to)) if self.is_heard() => {
                // It is heard at once, and kept once it is let go of.
                if self.held != Some((LOUD, to)) {
                    self.held = Some((LOUD, to));
                    self.loud(to);
                }
                Did::Around
            }
            (_, Slide::Let) => match self.held.take_if(|(of, _)| *of == slider) {
                Some((PLACE, to)) => self.go(u64::from(to) * 1_000),
                Some(_) => self.likes_loud(),
                None => Did::Nothing,
            },
            (PLACE, Slide::To(to)) => self.go(u64::from(to) * 1_000),
            (PLACE, Slide::By(motion)) => self.step(motion),
            (LOUD, Slide::To(to)) => self.louder(to),
            (LOUD, Slide::By(motion)) => self.louder(match motion {
                Motion::Left | Motion::Down | Motion::PageDown => self.volume.saturating_sub(STEP),
                Motion::Right | Motion::Up | Motion::PageUp => self.volume + STEP,
                Motion::Home => 0,
                Motion::End => 100,
            }),
            _ => Did::Nothing,
        }
    }

    fn line(&self) -> String {
        match self.held {
            Some((PLACE, to)) => {
                return trf!(
                    "跳到 {} / {}",
                    "Go to {} / {}",
                    clock(u64::from(to) * 1_000),
                    self.total()
                )
            }
            Some((_, to)) => return trf!("音量 {to}%", "Volume {to}%"),
            None => {}
        }
        let mut time = format!("{} / {}", clock(self.at()), self.total());
        if self.play.now().going == Going::Loads && self.is_on() {
            time.push_str(tr!(" · 正在载入…", " · Loading…"));
        }
        let media = self.play.media();
        match (media.size, media.picture) {
            (Some((w, h)), _) => format!("{time} · {w} × {h}"),
            (None, Track::Cannot) => trf!("{time} · 宽高未知", "{time} · Unknown size"),
            _ => time,
        }
    }

    fn notes(&self) -> Vec<String> {
        let media = self.play.media();
        let mut notes = Vec::new();
        if media.picture == Track::Cannot {
            notes.push(
                tr!(
                    "这台电脑的系统无法播放它的画面，只播放声音",
                    "Windows can’t play the video in this file, so only the sound plays."
                )
                .into(),
            );
        }
        match media.sound {
            Track::Cannot => notes.push(
                tr!(
                    "这台电脑的系统无法播放它的声音，只播放画面",
                    "Windows can’t play the sound in this file, so only the video plays."
                )
                .into(),
            ),
            Track::Unheard => {
                notes.push(
                    tr!(
                        "这台电脑没有可用的声音输出设备，只播放画面",
                        "This PC has no sound output device, so only the video plays."
                    )
                    .into(),
                );
            }
            Track::Plays if media.sounds > 1 => {
                notes.push(trf!(
                    "共有 {} 条声音，播放的是默认的一条",
                    "This file has {} audio tracks. The default one is playing.",
                    media.sounds
                ));
            }
            _ => {}
        }
        if media.length.is_none() {
            notes.push(
                tr!(
                    "总长未知，无法跳转",
                    "The length is unknown, so you can’t skip to another position."
                )
                .into(),
            );
        } else if !media.seeks {
            notes.push(
                tr!(
                    "这个文件无法跳转，只能从头播放",
                    "You can’t skip in this file. It only plays from the beginning."
                )
                .into(),
            );
        }
        notes.extend(
            self.troubles()
                .into_iter()
                .map(|trouble| trouble.text().into()),
        );
        notes
    }

    fn plays(&self) -> bool {
        self.is_on()
    }

    fn hush(&mut self) -> Did {
        if !self.is_on() {
            return Did::Nothing;
        }
        self.tell(Command::Pause);
        Did::Around
    }

    fn due(&self) -> Option<Instant> {
        // What it is to be heard on may come back also while it is paused.
        let changes = self.waits || self.is_on() || self.play.now().unheard;
        (changes && !self.play.is_over() || self.waits).then_some(self.next)
    }

    fn tick(&mut self, now: Instant) -> Did {
        self.next = now + LOOK;
        let is_waited_for = self.play.is_waited_for();
        self.waits = self.is_on() || is_waited_for && !self.play.is_over();
        let troubles = self.troubles();
        let new = troubles.iter().find(|trouble| !self.said.contains(trouble));
        let new = new.map(|trouble| trouble.text().into());
        self.said = troubles;
        if let Some(says) = new {
            return Did::Say(says);
        }
        if !is_waited_for && std::mem::take(&mut self.goes) && self.play.now().near {
            let at = clock(self.play.now().at);
            return Did::Say(trf!(
                "这个文件只能跳到附近，现在是 {at}",
                "This file can only skip to nearby positions. Now at {at}"
            ));
        }
        Did::Around
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use preview_window::body::Body as _;
    use safe_read::play::{Media, Now};

    use super::*;

    const SECOND: u64 = 1_000_000;

    type Told = Arc<Mutex<Vec<Command>>>;

    fn film() -> Media {
        Media {
            size: Some((1_920, 1_080)),
            length: Some(100 * SECOND),
            seeks: true,
            picture: Track::Plays,
            sound: Track::Plays,
            sounds: 1,
            ..Media::default()
        }
    }

    fn song() -> Media {
        Media {
            size: None,
            picture: Track::None,
            ..film()
        }
    }

    fn body(media: Media, likings: &[(&str, i64)]) -> (Body, Told) {
        let told = Told::default();
        let to = told.clone();
        let play = Play::by_hand(media, move |c| to.lock().unwrap().push(c));
        let likings = likings.iter().map(|(k, n)| ((*k).to_owned(), *n)).collect();
        let mut body = Body::new(play, None, "歌.mp3".into(), &likings);
        body.tell(Command::Play);
        (body, told)
    }

    /// All it was told is done, and it is there.
    fn done(body: &Body, told: &Told, at: u64, going: Going) -> Vec<Command> {
        let all = std::mem::take(&mut *told.lock().unwrap());
        let now = Now {
            at: at * SECOND,
            going,
            ..Now::default()
        };
        assert!(body.play.heard(now, all.len() as u32));
        all
    }

    #[test]
    fn it_plays_at_once_as_it_is_liked() {
        let (new, told) = body(film(), &[]);
        assert!(new.plays());
        let all = done(&new, &told, 0, Going::Plays);
        let (volume, repeat) = (Command::Volume(60), Command::Repeat(false));
        assert_eq!(all, [volume, Command::Mute(false), repeat, Command::Play]);
        // Whatever stands there, it is no louder than it can be.
        let odd = [
            (VOLUME, i64::MAX),
            (MUTE, 1),
            (LOOP, 1),
            ("media.speed", 200),
        ];
        let (new, told) = body(song(), &odd);
        let all = done(&new, &told, 0, Going::Plays);
        let (volume, repeat) = (Command::Volume(100), Command::Repeat(true));
        assert_eq!(all, [volume, Command::Mute(true), repeat, Command::Play]);
        assert_eq!(body(song(), &[(VOLUME, i64::MIN)]).0.volume, 0);
    }

    #[test]
    fn beside_the_results_it_waits_for_the_person() {
        for beside in [true, false] {
            for again in [true, false] {
                let told = Told::default();
                let to = told.clone();
                let play = Play::by_hand(film(), move |c| to.lock().unwrap().push(c));
                let content = Content {
                    play: Some(play.clone()),
                    ..Content::default()
                };
                let mut body = make(&New {
                    content: &content,
                    name: "a.mp4".as_ref(),
                    likings: &Likings::default(),
                    kept: None,
                    again,
                    beside,
                });
                assert_eq!(body.plays(), !beside);
                let all = std::mem::take(&mut *told.lock().unwrap());
                assert_eq!(all.contains(&Command::Play), !beside);
                assert!(all.contains(&Command::Volume(FIRST)));
                if beside {
                    // As the player has it once it is loaded.
                    assert!(play.heard(Now::default(), all.len() as u32));
                    assert!(!body.plays() && body.buttons()[0].name.starts_with("播放"));
                    assert_eq!(body.hush(), Did::Nothing);
                    body.press(0);
                    assert!(body.plays());
                    assert_eq!(*told.lock().unwrap(), [Command::Play]);
                }
            }
        }
    }

    #[test]
    fn it_pauses_goes_on_and_begins_again() {
        let (mut new, told) = body(film(), &[]);
        done(&new, &told, 5, Going::Plays);
        assert!(new.buttons()[0].name.starts_with("暂停"));
        assert_eq!(new.typed('P', false), Did::Aloud("已暂停".into()));
        // At once, not only when it is done.
        assert!(!new.plays() && new.buttons()[0].name.starts_with("播放"));
        assert_eq!(done(&new, &told, 5, Going::Paused), [Command::Pause]);
        new.press(0);
        assert_eq!(done(&new, &told, 5, Going::Ended), [Command::Play]);
        assert!(!new.plays());
        new.typed('P', false);
        assert!(new.plays() && new.at() == 0);
        // Another one plays: this one pauses, and stays so.
        assert_eq!((new.hush(), new.hush()), (Did::Around, Did::Nothing));
        assert_eq!(new.typed('P', true), Did::Nothing);
        assert!(!new.plays());
    }

    #[test]
    fn a_key_that_is_held_goes_on_from_where_it_will_be() {
        let (mut new, told) = body(film(), &[]);
        done(&new, &told, 5, Going::Paused);
        for _ in 0..3 {
            new.moved(Motion::Right);
        }
        assert_eq!(new.at() / SECOND, 35);
        let to = |seconds: u64| Command::Seek(seconds * SECOND);
        assert_eq!(
            done(&new, &told, 35, Going::Paused),
            [to(15), to(25), to(35)]
        );
        assert!(!new.plays());
        new.moved(Motion::End);
        new.moved(Motion::Right);
        assert_eq!(
            new.slid(PLACE, Slide::By(Motion::Left)),
            Did::Aloud("1:30".into())
        );
        new.moved(Motion::Home);
        new.moved(Motion::Left);
        let all = [to(100), to(100), to(90), to(0), to(0)];
        assert_eq!(done(&new, &told, 0, Going::Paused), all);
        // What it was told after that does not bring it back there.
        new.typed('L', false);
        assert!(new.play.heard(
            Now {
                at: 7 * SECOND,
                ..Now::default()
            },
            1
        ));
        new.typed('L', false);
        assert_eq!(new.at(), 7 * SECOND);
    }

    #[test]
    fn it_goes_where_it_is_dragged_when_that_is_let_go_of() {
        let (mut new, told) = body(film(), &[]);
        done(&new, &told, 5, Going::Plays);
        assert_eq!(new.slid(PLACE, Slide::Let), Did::Nothing);
        assert_eq!(new.slid(PLACE, Slide::Hold(62_500)), Did::Around);
        assert_eq!(new.line(), "跳到 1:02 / 1:40");
        assert_eq!(new.sliders()[PLACE].at, 62_500);
        assert!(told.lock().unwrap().is_empty());
        new.slid(PLACE, Slide::Let);
        assert_eq!(*told.lock().unwrap(), [Command::Seek(62_500_000)]);
        assert!(new.plays() && new.line().starts_with("1:02 / 1:40 · 1920 × 1080"));
        // It stopped while it was held.
        new.slid(PLACE, Slide::Hold(9));
        new.play.end();
        assert_eq!(new.slid(PLACE, Slide::Let), Did::Nothing);
        assert!(new.sliders().iter().all(|slider| !slider.can));
        assert_eq!(new.typed('P', false), Did::Say(STOPPED.into()));
        assert_eq!(new.moved(Motion::Up), Did::Nothing);
        // That is seen once, and then nothing changes any more.
        assert!(new.due().is_some());
        new.tick(Instant::now());
        assert_eq!(new.due(), None);
    }

    #[test]
    fn to_make_it_louder_is_to_hear_it() {
        let (mut new, told) = body(song(), &[(VOLUME, 98), (MUTE, 1)]);
        done(&new, &told, 0, Going::Plays);
        let likes = |volume: i64| {
            let all = vec![(VOLUME.into(), volume), (MUTE.into(), 0)];
            Did::Likes(all, format!("音量 {volume}%"))
        };
        assert_eq!(new.moved(Motion::Up), likes(100));
        let all = done(&new, &told, 0, Going::Plays);
        assert_eq!(all, [Command::Volume(100), Command::Mute(false)]);
        // Of itself it is kept as loud as it was.
        assert_eq!(
            new.press(1),
            Did::Likes(vec![(MUTE.into(), 1)], "已静音".into())
        );
        assert_eq!(new.sliders()[LOUD].says, "100%，已静音");
        assert_eq!(new.moved(Motion::Down), likes(95));
        assert_eq!(new.slid(LOUD, Slide::By(Motion::Home)), likes(0));
        assert_eq!(new.moved(Motion::Down), likes(0));
        assert_eq!(new.slid(LOUD, Slide::To(300)), likes(100));
        done(&new, &told, 0, Going::Plays);
        // Held it is heard at once, and liked once it is let go of.
        assert_eq!(new.slid(LOUD, Slide::Hold(40)), Did::Around);
        assert_eq!(new.slid(LOUD, Slide::Hold(40)), Did::Around);
        assert_eq!(done(&new, &told, 0, Going::Plays), [Command::Volume(40)]);
        assert_eq!(new.line(), "音量 40%");
        assert_eq!(new.slid(LOUD, Slide::Let), likes(40));
        // Made mute while it is held it stays so, and is kept so.
        new.slid(LOUD, Slide::Hold(30));
        new.typed('M', false);
        new.slid(LOUD, Slide::Hold(30));
        let all = vec![(VOLUME.into(), 30), (MUTE.into(), 1)];
        assert_eq!(
            new.slid(LOUD, Slide::Let),
            Did::Likes(all, "音量 30%".into())
        );
        assert!(new.mutes);
    }

    #[test]
    fn it_is_as_fast_as_is_picked_and_nobody_is_told_to_keep_that() {
        let (mut new, told) = body(film(), &[]);
        done(&new, &told, 0, Going::Plays);
        for _ in 0..4 {
            new.typed(']', false);
        }
        let speeds = [120, 150, 200, 200].map(Command::Speed);
        assert_eq!(done(&new, &told, 0, Going::Plays), speeds);
        let Did::Menu(menu) = new.press(2) else {
            panic!("no menu");
        };
        assert_eq!((menu.button, menu.now, menu.choices.len()), (2, Some(5), 6));
        assert_eq!(new.chose(0), Did::Say("速度：0.5 倍".into()));
        assert_eq!(new.typed('[', false), Did::Say("速度：0.5 倍".into()));
        assert_eq!(new.buttons()[2].sign, "0.5x");
    }

    #[test]
    fn what_there_is_not_is_said() {
        let of = |media: Media| {
            let (body, _) = body(media, &[]);
            (body.notes(), body.sliders().len(), body.buttons().len())
        };
        assert_eq!(of(film()), (vec![], 2, 4));
        let (notes, sliders, buttons) = of(Media {
            sound: Track::Unheard,
            ..film()
        });
        assert!(notes[0].contains("没有可用的声音输出设备"));
        assert_eq!((sliders, buttons), (1, 3));
        let (notes, ..) = of(Media {
            picture: Track::Cannot,
            sounds: 3,
            seeks: false,
            ..song()
        });
        assert_eq!(notes.len(), 3);
        assert!(
            notes[0].contains("画面") && notes[1].contains("3 条") && notes[2].contains("跳转")
        );

        // Without its length nobody goes anywhere in it.
        let (mut new, told) = body(
            Media {
                length: None,
                seeks: false,
                ..film()
            },
            &[],
        );
        done(&new, &told, 3_700, Going::Plays);
        assert_eq!(new.notes(), ["总长未知，无法跳转"]);
        assert!(
            new.line().starts_with("1:01:40 / 总长未知"),
            "{}",
            new.line()
        );
        assert!(!new.sliders()[PLACE].can);
        for motion in [Motion::Left, Motion::Right, Motion::Home, Motion::End] {
            assert_eq!(new.moved(motion), Did::Nothing);
        }
        assert!(told.lock().unwrap().is_empty());
    }

    #[test]
    fn what_becomes_of_it_is_said_once() {
        let hear = |new: &mut Body, told: &Told, now: Now| {
            let all = std::mem::take(&mut *told.lock().unwrap());
            assert!(new.play.heard(now, all.len() as u32));
            new.tick(Instant::now())
        };
        let (mut new, told) = body(film(), &[]);
        let plays = Now {
            at: 9 * SECOND,
            going: Going::Plays,
            ..Now::default()
        };
        assert_eq!(hear(&mut new, &told, plays), Did::Around);
        let going = Going::Loads;
        assert_eq!(hear(&mut new, &told, Now { going, ..plays }), Did::Around);
        assert_eq!(new.line(), "0:09 / 1:40 · 正在载入… · 1920 × 1080");
        // Only as near as it gets, and only once it is there.
        new.moved(Motion::Right);
        assert_eq!(new.tick(Instant::now()), Did::Around);
        let near = Now {
            near: true,
            at: 21 * SECOND,
            ..plays
        };
        assert!(matches!(hear(&mut new, &told, near), Did::Say(says) if says.ends_with("0:21")));
        assert_eq!(new.tick(Instant::now()), Did::Around);
        // It ends before its end.
        let short = Now {
            short: true,
            going: Going::Ended,
            ..plays
        };
        assert_eq!(hear(&mut new, &told, short), Did::Say(SHORT.into()));
        assert_eq!(new.tick(Instant::now()), Did::Around);
        assert_eq!((new.notes(), new.due()), (vec![SHORT.to_string()], None));

        // A song that nobody can hear waits until they can.
        let (mut new, told) = body(song(), &[]);
        hear(&mut new, &told, plays);
        let unheard = Now {
            unheard: true,
            going: Going::Paused,
            ..plays
        };
        let says = Did::Say(SILENT_SONG.into());
        assert_eq!(hear(&mut new, &told, unheard), says);
        assert_eq!(new.typed('P', false), says);
        assert!(told.lock().unwrap().is_empty() && new.due().is_some());
        let lost = Now {
            lost: true,
            going: Going::Ended,
            ..unheard
        };
        assert_eq!(hear(&mut new, &told, lost), Did::Say(LOST.into()));
        assert_eq!(new.notes(), [LOST]);
        let going = Going::Paused;
        assert_eq!(hear(&mut new, &told, Now { going, ..plays }), Did::Around);
        assert_eq!((new.notes().len(), new.due()), (0, None));
        new.typed('P', false);
        assert_eq!(*told.lock().unwrap(), [Command::Play]);
    }

    #[test]
    fn it_says_what_it_is_but_not_where_all_the_time() {
        let (new, told) = body(film(), &[]);
        let says = new.says();
        assert_eq!(says, "视频。宽 1920、高 1080 像素。总长 1:40");
        done(&new, &told, 50, Going::Plays);
        assert_eq!(new.says(), says);
        let (new, _) = body(song(), &[]);
        assert_eq!(new.says(), "音频。歌.mp3。总长 1:40");
        assert!(new.film().is_none() && new.natural().is_none());
        let (new, _) = body(
            Media {
                title: Some("歌".into()),
                artist: Some("某人".into()),
                ..song()
            },
            &[],
        );
        assert_eq!(new.says(), "音频。歌。某人。总长 1:40");
    }

    #[test]
    fn it_is_looked_at_as_long_as_something_changes() {
        let (mut new, told) = body(film(), &[]);
        done(&new, &told, 0, Going::Plays);
        let now = Instant::now() + LOOK;
        assert_eq!(new.tick(now), Did::Around);
        assert_eq!(new.due(), Some(now + LOOK));
        new.typed('P', false);
        done(&new, &told, 1, Going::Paused);
        // Once more: where it came to be.
        assert!(new.due().is_some());
        new.tick(now);
        assert_eq!(new.due(), None);
        // The same when it ends by itself between two looks.
        new.typed('P', false);
        done(&new, &told, 1, Going::Plays);
        new.tick(now);
        done(&new, &told, 100, Going::Ended);
        assert!(!new.plays() && new.due().is_some());
        new.tick(now);
        assert_eq!(new.due(), None);
    }

    /// All that is written of it and around it.
    fn written(body: &Body) -> Vec<String> {
        let mut all = vec![body.says(), body.line()];
        all.extend(body.notes());
        all.extend(body.buttons().into_iter().map(|own| own.name));
        all.extend(
            body.sliders()
                .into_iter()
                .flat_map(|slider| [slider.name.to_string(), slider.says]),
        );
        all
    }

    #[track_caller]
    fn is_english(body: &Body) {
        for text in written(body) {
            assert!(!lang::has_chinese(&text), "{text}");
        }
    }

    #[test]
    fn it_is_in_english_too() {
        lang::with(lang::Lang::En, || {
            let (mut body, told) = body(film(), &[]);
            done(&body, &told, 62, Going::Plays);
            is_english(&body);
            assert!(body
                .says()
                .starts_with("Video. 1920 pixels wide, 1080 pixels high"));
            assert_eq!(body.sliders()[0].says, "1:02 of 1:40");
            assert_eq!(body.buttons()[2].name, "Playback Speed ([ and ]): 1x");
            body.mute();
            is_english(&body);
            assert!(body.sliders()[1].says.ends_with("%, muted"));

            let long = Media {
                length: None,
                picture: Track::Cannot,
                sounds: 2,
                title: Some("A song".into()),
                ..song()
            };
            let (body, told) = self::body(long, &[]);
            done(&body, &told, 1, Going::Plays);
            is_english(&body);
            assert_eq!(body.says(), "Audio. A song. Unknown length");
            assert_eq!(body.notes().len(), 3);
            for trouble in [
                Trouble::Short,
                Trouble::SilentFilm,
                Trouble::SilentSong,
                Trouble::Lost,
            ] {
                assert!(!lang::has_chinese(&trouble.text()));
            }
        });
    }
}
