//! The board as a film. The big picture shows it, and the row of shots below becomes a line of time meanwhile.

use gpui::{size, RenderImage};

use lang::Lang;

use super::shots::pulled;
use super::*;
use crate::film::{self, Take};

/// The widest a picture is made, in pixels.
const WIDEST: u32 = 2400;
/// When the window is not drawn for longer than this, the film waits for it.
const LATE: f32 = 0.2;
/// The end of the film is still in the last shot.
const END: f32 = 0.001;
/// How long a camera is tried, in seconds.
const TRIED: f32 = 1.9;
/// How long the mouse rests on a shot before it is seen.
const LOOK: Duration = Duration::from_millis(140);
/// No more small pictures than this are kept that nobody sees.
const KEPT: usize = 200;

#[derive(Default)]
pub(super) struct Player {
    /// Which second is seen.
    at: f32,
    /// When it was seen last, as long as the film runs.
    runs: Option<Instant>,
    /// The row is a line of time. It still is when the film stands still.
    timed: bool,
    /// How much of the row is out of sight to the left.
    pub scroll: f32,
    /// The shot that the row was moved to, to have it in sight.
    pub follows: Option<(usize, bool)>,
    grab: Option<Grab>,
    /// The shot on which the mouse rests, and how much of it is over.
    skim: Option<(usize, f32)>,
    wait: Option<Task<()>>,
    /// A way of the camera that is tried, and since when.
    way: Option<(&'static str, Instant)>,
}

/// What the mouse holds on the line of time.
#[derive(Clone, Copy, PartialEq)]
enum Grab {
    /// Where the film is.
    Place,
    /// The end of a shot, where it was taken, and how long the shot was and is. A second stays as wide as it was.
    End {
        shot: usize,
        from: Pixels,
        was: u32,
        is: u32,
        wide: f32,
    },
}

impl Player {
    pub fn runs(&self) -> bool {
        self.runs.is_some()
    }

    pub fn timed(&self) -> bool {
        self.timed
    }

    pub fn holds(&self) -> bool {
        self.grab.is_some()
    }

    /// What is held is as it was.
    pub fn let_go(&mut self) {
        self.grab = None;
    }

    /// The shot whose end is held, how long it is, and how wide a second.
    pub fn held(&self) -> Option<(usize, u32, f32)> {
        match self.grab {
            Some(Grab::End { shot, is, wide, .. }) => Some((shot, is, wide)),
            _ => None,
        }
    }

    pub fn skims(&self) -> Option<usize> {
        self.skim.map(|s| s.0)
    }
}

/// What a picture is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Print {
    /// The film.
    Large,
    /// The row and the list.
    Small,
    /// A page.
    Page,
    /// The list of what a program gets.
    Plain,
    /// The first picture under the last one.
    Ghost,
}

/// A picture as one image.
pub(super) struct Printed {
    of: Arc<Picture>,
    show: Show,
    width: u32,
    /// Of the words in it.
    lang: Lang,
    pub image: Option<Arc<RenderImage>>,
    job: Option<Task<()>>,
}

impl Printed {
    pub fn is(&self, picture: &Arc<Picture>) -> bool {
        // One that is being made is asked for under its old number.
        Arc::ptr_eq(&self.of, picture) && self.job.is_none()
    }
}

/// What is seen in place of the picture that is worked on.
pub(super) struct Sight {
    pub slot: Slot,
    area: Area,
}

impl Desk {
    pub(super) fn takes(&self) -> Vec<Take> {
        let held = self.player.held().map(|(shot, is, _)| (shot, is));
        film::takes(&self.board, held)
    }

    pub(super) fn play_or_pause(&mut self, cx: &mut Context<Self>) {
        if self.player.runs() {
            self.pause(cx);
        } else {
            self.play(cx);
        }
    }

    /// The board is seen as a film, from the shot that is worked on, or from where it was stopped.
    fn play(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        self.end_typing(cx);
        (self.picked, self.card) = (None, None);
        self.unskim(cx);
        self.player.way = None;
        let takes = self.takes();
        let whole = film::whole(&takes);
        if whole == 0. {
            return self.say(
                tr!(
                    "还没有画东西，先画一格再播放",
                    "Nothing is drawn yet. Draw a shot first, then play."
                ),
                cx,
            );
        }
        self.land();
        self.see_time(cx);
        let at = self.player.at;
        if self.wall {
            (self.wall, self.gone) = (false, true);
        }
        self.run_from(if at >= whole - END * 2. { 0. } else { at }, cx);
        self.fly_home();
    }

    /// The row becomes a line of time, and the film is where the shot that is worked on begins.
    pub(super) fn see_time(&mut self, cx: &mut Context<Self>) {
        if !self.player.timed {
            // Those without anything in them are not in it.
            let takes = self.takes();
            let from = takes.iter().find(|t| t.shot >= self.slot.shot);
            self.player.at = from.map_or(0., |t| t.from as f32 / 10.);
            self.player.timed = true;
            self.follow_film(cx);
        }
    }

    pub(super) fn run_from(&mut self, second: f32, cx: &mut Context<Self>) {
        self.end_sound();
        self.player.at = second;
        (self.player.runs, self.player.timed) = (Some(Instant::now()), true);
        self.begin_sound();
        self.follow_film(cx);
    }

    /// The film stands still.
    pub(super) fn pause(&mut self, cx: &mut Context<Self>) {
        if self.player.runs.take().is_some() {
            self.end_sound();
            // A noise that is made to the film ends with it.
            if matches!(
                self.sounds.take.as_ref().map(|t| t.of),
                Some(Taken::Noise(_))
            ) {
                self.end_take(true, cx);
            }
            self.fly_home();
            cx.notify();
        }
    }

    /// The picture is there to be drawn on again.
    pub(super) fn end_film(&mut self, cx: &mut Context<Self>) {
        self.pause(cx);
        self.unskim(cx);
        self.player.grab = None;
        if std::mem::take(&mut self.sounds.mixes) {
            self.fly_home();
        }
        if std::mem::take(&mut self.player.timed) {
            cx.notify();
        }
    }

    /// The film may be shorter than it was, or gone.
    pub(super) fn within_film(&mut self) {
        let whole = film::whole(&self.takes());
        self.player.at = self.player.at.min(whole - END).max(0.);
        if whole == 0. {
            (self.player.runs, self.player.timed) = (None, false);
            self.sounds.mixes = false;
            self.end_sound();
        }
    }

    pub(super) fn seek(&mut self, second: f32, cx: &mut Context<Self>) {
        self.see(second, cx);
        if self.player.runs() {
            self.end_sound();
            self.begin_sound();
        }
    }

    fn see(&mut self, second: f32, cx: &mut Context<Self>) {
        self.player.at = second;
        self.within_film();
        self.follow_film(cx);
    }

    /// The shot that is seen is the one that is worked on.
    fn follow_film(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let takes = self.takes();
        let Some((take, over)) = film::at(&takes, self.player.at) else {
            return;
        };
        let slot = film::picture(&self.board, take.shot, over);
        if self.player.timed && slot != self.slot {
            self.work_on(slot, cx);
        }
    }

    /// The next shot or the one before. In the film this one begins again first.
    pub(super) fn skip(&mut self, back: bool, cx: &mut Context<Self>) {
        if !self.player.timed {
            return self.go_by(if back { -1 } else { 1 }, cx);
        }
        let takes = self.takes();
        let at = self.player.at;
        let starts = || takes.iter().map(|t| t.from as f32 / 10.);
        let to = if back {
            starts().rfind(|s| *s < at - 0.4).unwrap_or(0.)
        } else {
            let next = starts().find(|s| *s > at + 0.001);
            next.unwrap_or(film::whole(&takes))
        };
        self.seek(to, cx);
    }

    pub(super) fn skip_to(&mut self, shot: usize, cx: &mut Context<Self>) {
        if !self.film_to(shot, cx) {
            self.go(Slot { shot, last: false }, cx);
        }
    }

    /// The film goes to where the shot begins, if it is seen and the shot is in it.
    pub(super) fn film_to(&mut self, shot: usize, cx: &mut Context<Self>) -> bool {
        let begins = self.takes().iter().find(|t| t.shot == shot).map(|t| t.from);
        let begins = begins.filter(|_| self.player.timed);
        if let Some(from) = begins {
            self.seek(from as f32 / 10., cx);
        }
        begins.is_some()
    }

    /// So many seconds have gone by.
    pub(super) fn pass(&mut self, seconds: f32, cx: &mut Context<Self>) {
        let whole = film::whole(&self.takes());
        // A sound does not wait for its picture, but without one the film does.
        let there = |sight: Sight| self.printed(sight.slot, Print::Large).is_some();
        let at = match self.in_step(seconds) {
            Some(at) => at,
            None if !self.film_seen().is_some_and(there) => return,
            None => self.player.at + seconds.min(LATE),
        };
        self.see(at, cx);
        if let Some(back) = self.part_over() {
            self.pause(cx);
            self.see(back, cx);
        } else if at >= whole {
            self.pause(cx);
        }
    }

    // What the mouse does to it.

    pub(super) fn take_place(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.pause(cx);
        self.player.grab = Some(Grab::Place);
        self.move_grab(at, cx);
    }

    pub(super) fn take_end(&mut self, shot: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.pause(cx);
        let long = film::long(self.board.shot(shot));
        self.player.grab = Some(Grab::End {
            shot,
            from: at.x,
            was: long,
            is: long,
            wide: self.second_wide(),
        });
    }

    pub(super) fn move_grab(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        match &mut self.player.grab {
            None => {}
            Some(Grab::Place) => {
                let second = self.second_at(at.x);
                self.seek(second, cx);
            }
            Some(Grab::End {
                from,
                was,
                is,
                wide,
                ..
            }) => {
                let x = f32::from(at.x - *from);
                if x.abs() > 2. || is != was {
                    *is = pulled(*was, x / *wide);
                }
                cx.notify();
            }
        }
    }

    pub(super) fn drop_grab(&mut self, cx: &mut Context<Self>) {
        if let Some(Grab::End { shot, was, is, .. }) = self.player.grab.take() {
            // Only pressed, it stays one that nobody has said the length of.
            if was != is {
                self.keep(cx);
                self.board.shot_mut(shot).time = is;
                self.changed(cx);
            }
            self.within_film();
            self.follow_film(cx);
        }
    }

    /// The mouse is on a shot of the row, so far from where it begins. After a moment the big picture shows it.
    pub(super) fn skim(&mut self, shot: usize, over: f32, cx: &mut Context<Self>) {
        if self.player.runs() || self.wall || self.card.is_some() || self.carried.is_some() {
            return self.unskim(cx);
        }
        let to = Some((shot, over));
        if self.player.skim.is_some() {
            self.player.skim = to;
            return cx.notify();
        }
        self.player.wait = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOOK).await;
            let _ = this.update(cx, |desk, cx| {
                desk.player.skim = to;
                cx.notify();
            });
        }));
    }

    pub(super) fn unskim(&mut self, cx: &mut Context<Self>) {
        self.player.wait = None;
        if self.player.skim.take().is_some() {
            cx.notify();
        }
    }

    /// The picture moves as the camera would.
    pub(super) fn try_way(&mut self, way: Option<&'static str>, cx: &mut Context<Self>) {
        if self.player.way.map(|w| w.0) != way {
            self.player.way = way.map(|w| (w, Instant::now()));
            cx.notify();
        }
    }

    // The pictures.

    pub(super) fn printed(&self, slot: Slot, kind: Print) -> Option<Arc<RenderImage>> {
        self.prints.get(&(slot, kind))?.image.clone()
    }

    /// Sees to it that a picture is there, or will be soon.
    pub(super) fn print(&mut self, slot: Slot, kind: Print, width: u32, cx: &mut Context<Self>) {
        let show = match kind {
            Print::Large => Show {
                marks: false,
                ..self.show
            },
            Print::Small | Print::Page => self.show,
            Print::Plain | Print::Ghost => Show::PLAIN,
        };
        let width = width.clamp(1, WIDEST);
        let lang = lang::current();
        let picture = self.board.picture(slot);
        let print = self.prints.entry((slot, kind)).or_insert_with(|| Printed {
            of: picture.clone(),
            show,
            width: 0,
            lang,
            image: None,
            job: None,
        });
        let same = Arc::ptr_eq(&print.of, picture) && print.show == show;
        // A light has its name beside it.
        let same = same && (print.lang == lang || !show.marks);
        // The small ones are asked for in more than one size, and the largest of them does for all.
        let fits = print.width == width || kind == Print::Small && print.width > width;
        if print.job.is_some() || same && fits {
            return;
        }
        // Until the new one is there the old one is seen, for a line more or less.
        (print.of, print.show, print.width) = (picture.clone(), show, width);
        print.lang = lang;
        let (picture, ratio) = (picture.clone(), self.board.ratio());
        print.job = Some(cx.spawn(async move |this, cx| {
            let made = cx.background_spawn(async move {
                // The language may be another one by the time this runs.
                lang::with(lang, || match kind {
                    Print::Ghost => export::ghost(&picture, width, ratio),
                    _ => export::still(&picture, width, ratio, show),
                })
            });
            let made = made.await;
            let _ = this.update(cx, |desk, cx| {
                if let Some(print) = desk.prints.get_mut(&(slot, kind)) {
                    print.job = None;
                    desk.old.extend(print.image.replace(made));
                    cx.notify();
                }
            });
        }));
    }

    /// Only those stay of a kind that are still wanted.
    pub(super) fn forget_prints(&mut self, stays: impl Fn(Slot, Print) -> bool) {
        let gone = self
            .prints
            .extract_if(|(slot, kind), _| !stays(*slot, *kind));
        self.old.extend(gone.filter_map(|p| p.1.image));
    }

    /// Of a long board only some of the small pictures are kept.
    pub(super) fn forget_small(&mut self, seen: &[Slot]) {
        if self.prints.len() > seen.len() + KEPT {
            self.forget_prints(|slot, kind| kind != Print::Small || seen.contains(&slot));
        }
    }

    /// Before anything is drawn: the time that has gone by is over, and the pictures that are seen now and next are made in
    /// the size they have there.
    pub(super) fn lay_film(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        if let Some(last) = &mut self.player.runs {
            let gone = now - std::mem::replace(last, now);
            self.pass(gone.as_secs_f32(), cx);
            window.request_animation_frame();
        }
        if self.card != Some(Card::Way) {
            self.player.way = None;
        }
        if self.player.way.is_some() {
            window.request_animation_frame();
        }
        let mut needs = Vec::new();
        if let Some(seen) = self.film_seen() {
            let wide = self.frame().stage().w * window.scale_factor();
            let takes = self.takes();
            let place = takes.iter().position(|t| t.shot == seen.slot.shot);
            needs.push((seen.slot, wide * (WIDE / seen.area.w).min(2.)));
            let next = place.filter(|_| self.player.timed).unwrap_or(takes.len());
            for take in takes.iter().skip(next).take(3) {
                let near = film::nearest(&self.board, take.shot, take.long as f32 / 10.);
                for over in [0., 1.] {
                    let slot = film::picture(&self.board, take.shot, over);
                    needs.retain(|n| n.0 != slot);
                    needs.push((slot, wide * near.min(2.)));
                }
            }
            needs.sort_by_key(|n| n.0 != seen.slot);
        }
        self.forget_prints(|slot, kind| kind != Print::Large || needs.iter().any(|n| n.0 == slot));
        for (slot, wide) in needs {
            self.print(slot, Print::Large, wide.round() as u32, cx);
        }
    }

    // What it looks like.

    /// What is seen of the film now, or of a shot that is only looked at.
    pub(super) fn film_seen(&self) -> Option<Sight> {
        let sight = |shot: usize, over: f32| {
            let long = film::long(self.board.shot(shot)) as f32 / 10.;
            Some(Sight {
                slot: film::picture(&self.board, shot, over),
                area: film::seen(&self.board, shot, over, long),
            })
        };
        if let Some((shot, over)) = self.player.skim {
            return sight(shot, over);
        }
        if self.player.timed {
            let (take, over) = film::at(&self.takes(), self.player.at)?;
            return sight(take.shot, over);
        }
        let (way, since) = self.player.way?;
        let slot = Slot {
            last: false,
            ..self.slot
        };
        let over = (since.elapsed().as_secs_f32() / TRIED).fract();
        let (picture, ratio) = (self.board.picture(slot), self.board.ratio());
        Some(Sight {
            slot,
            area: film::moves(way, picture, ratio, over, TRIED),
        })
    }

    /// The picture as the camera sees it.
    pub(super) fn paint_film(&self, at: Bounds<Pixels>, window: &mut Window) {
        let Some(Sight { slot, area }) = self.film_seen() else {
            return;
        };
        let large = self.printed(slot, Print::Large);
        let Some(image) = large.or_else(|| self.printed(slot, Print::Small)) else {
            return;
        };
        let k = f32::from(at.size.width) / area.w;
        let high = WIDE / self.board.ratio();
        let whole = Bounds {
            origin: at.origin - point(px(area.x * k), px((area.y + high / 2.) * k)),
            size: size(px(WIDE * k), px(high * k)),
        };
        let _ = window.paint_image(whole, whole, Default::default(), image, 0, false);
    }

    /// The second that is seen, and how many there are.
    pub(super) fn clock(&self) -> (f32, f32) {
        (self.player.at, film::whole(&self.takes()))
    }
}

#[cfg(test)]
impl Desk {
    /// Which shot is seen, and which second it is.
    pub(super) fn now(&self) -> (usize, f32) {
        let at = self.player.at;
        let take = film::at(&self.takes(), at).unwrap().0;
        (take.shot, (at * 1000.).round() / 1000.)
    }
}
