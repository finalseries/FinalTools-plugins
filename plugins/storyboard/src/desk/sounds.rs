//! What is heard: the film while it runs, one sound that is tried, and what somebody says into the microphone.

use std::path::Path;

use super::*;
use crate::audio::{Devices, Ear, Ears, Speaker, LONGEST_LINE};
use crate::board::Place;
use crate::cues::{self, Span};
use crate::film;
use crate::mix::Mix;
use crate::noise;
use crate::sound::{self, Cue, Sound, Source, Tag, Till, RATE};

/// While the film runs the hand is so much behind the ear.
const BEHIND: f32 = 0.12;
/// How long the picture waits for the sound to begin.
const WAITS: Duration = Duration::from_millis(500);
/// Farther apart than this the picture jumps to where the sound is. Nearer, it goes there little by little.
const APART: f32 = 0.12;
const NEARER: f32 = 0.15;
/// How long before a sound that is tried in the film it begins.
const BEFORE: f32 = 0.6;
/// Files with sound in them, by how their names end.
const ENDS: [&str; 10] = [
    "mp3", "wav", "m4a", "aac", "wma", "flac", "ogg", "oga", "opus", "weba",
];

/// Whether a file is one with sound in it.
pub(super) fn is_sound(path: &Path) -> bool {
    let end = path.extension().unwrap_or_default();
    ENDS.iter().any(|e| end.eq_ignore_ascii_case(e))
}

/// What a sound is for.
#[derive(Clone, Debug)]
pub(super) enum For {
    /// It is said in this shot.
    Line(usize),
    /// A noise in this second. Where there is none, where the film is.
    Noise(Option<f32>),
    Music,
    /// It comes in place of the sound of this one, if that is still there.
    Swap(Tag),
    /// Nobody has said it yet: it was let go here, on this shot.
    Ask(Point<Pixels>, usize),
}

/// What can only have one sound: the last one that somebody asked for.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Only {
    /// What is said in the shot with this [`id`](crate::board::Shot::id).
    Line(u32),
    Music,
    Swap(u64),
    Ask,
}

/// What is written down now.
pub(super) struct Taking {
    ear: Ear,
    pub of: Taken,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Taken {
    Line(usize),
    /// A noise is made to the running film, which is silent meanwhile. It began here, once the microphone was open.
    Noise(Option<f32>),
}

/// One sound alone.
pub(super) struct Solo {
    sound: Arc<Sound>,
    since: Instant,
    pub speaker: Speaker,
}

#[derive(Default)]
pub(super) struct Sounds {
    /// The row shows all sounds, to be put where they belong.
    pub mixes: bool,
    pub speaker: Option<Speaker>,
    /// Only a part of the film is heard: until when, and where the film goes back to.
    part: Option<(f32, f32)>,
    pub solo: Option<Solo>,
    pub take: Option<Taking>,
    made: HashMap<&'static str, Arc<Sound>>,
    /// Noises from files and from the microphone, for the pads.
    pub own: Vec<Arc<Sound>>,
    /// The one of which nobody has said what it is, and the [`id`](crate::board::Shot::id) of the shot it was let go on.
    pub dropped: Option<(Arc<Sound>, u32)>,
    /// How often somebody has asked for a sound. One that was read for an earlier time is not wanted any more.
    turns: HashMap<Only, u64>,
    pub grab: Option<lanes::Grab>,
    pub louder: Option<lanes::Louder>,
    /// How loud all of it is, while that is dragged.
    pub all: Option<out::Loudness>,
    /// What there was the last time somebody looked, and who looks.
    pub devices: Option<Devices>,
    pub asks: Option<Task<()>>,
    /// The outputs or the microphones are shown, to choose one.
    pub lists: Option<out::Which>,
    /// Where the block was tapped of which the card is open.
    pub tapped: Pixels,
    /// The pad that was pressed last.
    pub hit: Option<(usize, Instant)>,
}

impl Sounds {
    /// Something of them is dragged.
    pub fn holds(&self) -> bool {
        self.grab.is_some() || self.louder.is_some() || self.all.is_some()
    }
}

impl Desk {
    // The film.

    pub(super) fn spans(&self) -> Vec<Span> {
        cues::spans(&self.board, &self.takes())
    }

    fn mix(&self) -> Arc<Mix> {
        let whole = film::whole(&self.takes());
        Arc::new(Mix::new(&self.spans(), whole))
    }

    /// The film is heard from where it is.
    pub(super) fn begin_sound(&mut self) {
        (self.sounds.speaker, self.sounds.solo) = (None, None);
        if !self.player.runs() || self.sounds.take.is_some() {
            return;
        }
        let mix = self.mix();
        if !mix.is_quiet() {
            self.sounds.speaker = Some(Speaker::new(mix, self.clock().0, self.store.out()));
        }
    }

    pub(super) fn end_sound(&mut self) {
        (self.sounds.speaker, self.sounds.part) = (None, None);
    }

    /// The board is another now. What is heard is, too, and goes on.
    pub(super) fn remix(&mut self) {
        match &self.sounds.speaker {
            Some(speaker) => speaker.change(self.mix()),
            None if self.player.runs() => self.begin_sound(),
            // One that is tried goes on.
            None => {}
        }
    }

    /// Where the film is after so many seconds, if it goes with a sound. An output begins a little late, and has a clock of
    /// its own.
    pub(super) fn in_step(&self, seconds: f32) -> Option<f32> {
        let speaker = self.sounds.speaker.as_ref()?;
        let (now, next) = (self.clock().0, self.clock().0 + seconds);
        Some(match speaker.second() {
            Some(heard) if (heard - next).abs() > APART => heard,
            Some(heard) => now.max(next + (heard - next) * NEARER),
            None if speaker.began() < WAITS => now,
            None => next,
        })
    }

    /// Where the film goes back to, when only a part of it was to be heard and that is over.
    pub(super) fn part_over(&self) -> Option<f32> {
        let (until, back) = self.sounds.part?;
        (self.clock().0 >= until).then_some(back)
    }

    pub(super) fn hears_part(&self) -> bool {
        self.sounds.part.is_some()
    }

    /// A part of the film is heard, with its picture.
    pub(super) fn hear(&mut self, from: f32, to: f32, cx: &mut Context<Self>) {
        let whole = film::whole(&self.takes());
        if self.sounds.take.is_some() || whole == 0. {
            return;
        }
        self.run_from((from - BEFORE).max(0.), cx);
        self.sounds.part = Some((to.min(whole - 0.02), from));
    }

    /// The beginning of a sound in the film.
    pub(super) fn hear_cue(&mut self, place: Place, cx: &mut Context<Self>) {
        let span = self.spans().into_iter().find(|s| s.place == place);
        if let Some(span) = span {
            let long = if place == Place::Music { 4. } else { 3. };
            self.hear(span.from, (span.to + 0.3).min(span.from + long), cx);
        }
    }

    // One alone.

    pub(super) fn try_sound(&mut self, sound: &Arc<Sound>, loud: f32, cx: &mut Context<Self>) {
        let cue = Cue {
            loud,
            ..Cue::line(sound.clone())
        };
        let span = Span {
            place: Place::Line(0),
            cue,
            from: 0.,
            to: sound.seconds(),
            rings: false,
            row: 0,
            more: 0,
        };
        let mix = Arc::new(Mix::new(&[span], sound.seconds()));
        self.sounds.solo = Some(Solo {
            sound: sound.clone(),
            since: Instant::now(),
            speaker: Speaker::new(mix, 0., self.store.out()),
        });
        cx.notify();
    }

    /// How much of the sound is over, if it is tried now.
    pub(super) fn tries(&self, sound: &Arc<Sound>) -> Option<f32> {
        let solo = self.sounds.solo.as_ref()?;
        let over = solo.since.elapsed().as_secs_f32() / sound.seconds().max(0.1);
        (Arc::ptr_eq(&solo.sound, sound) && over < 1.).then_some(over)
    }

    /// Something else than this one is tried now.
    pub(super) fn tries_other(&self, than: &Arc<Sound>) -> bool {
        let solo = self.sounds.solo.as_ref();
        solo.is_some_and(|s| !Arc::ptr_eq(&s.sound, than) && self.tries(&s.sound).is_some())
    }

    /// Tries it, or stops that.
    pub(super) fn try_or_stop(&mut self, sound: &Arc<Sound>, cx: &mut Context<Self>) {
        if self.tries(sound).is_some() {
            self.sounds.solo = None;
        } else {
            self.try_sound(sound, 1., cx);
        }
    }

    // The microphone.

    /// Writes down what is said in the shot that is worked on.
    pub(super) fn record_line(&mut self, cx: &mut Context<Self>) {
        if self.sounds.take.is_some() {
            self.end_take(true, cx);
            return;
        }
        self.settle(cx);
        self.pause(cx);
        self.unskim(cx);
        self.card = Some(Card::Voice);
        let id = self.board.id(self.slot.shot);
        self.asks(Only::Line(id));
        self.record(Taken::Line(self.slot.shot), cx);
    }

    pub(super) fn record_noise(&mut self, cx: &mut Context<Self>) {
        self.pause(cx);
        self.card = None;
        self.record(Taken::Noise(None), cx);
    }

    fn record(&mut self, of: Taken, cx: &mut Context<Self>) {
        self.sounds.solo = None;
        self.sounds.take = Some(Taking {
            ear: Ear::new(self.store.mic.as_ref().map(|d| d.id.clone())),
            of,
        });
        cx.notify();
    }

    /// How many seconds were written down, and how loud it is. None as long as the microphone is not open.
    pub(super) fn taken(&self) -> Option<(f32, f32)> {
        let ear = &self.sounds.take.as_ref()?.ear;
        (ear.is() == Ears::Hears).then(|| ear.so_far())
    }

    /// Before anything is drawn: what the microphone has done since.
    pub(super) fn lay_sound(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let over = |s: &Solo| s.since.elapsed().as_secs_f32() > s.sound.seconds() + 0.3;
        if self.sounds.solo.as_ref().is_some_and(over) {
            self.sounds.solo = None;
        }
        if self.sounds.hit.is_some_and(|h| h.1.elapsed() > lanes::HIT) {
            self.sounds.hit = None;
        }
        if self.sounds.solo.is_some() || self.sounds.hit.is_some() || self.sounds.take.is_some() {
            window.request_animation_frame();
        }
        self.listen(cx);
    }

    pub(super) fn listen(&mut self, cx: &mut Context<Self>) {
        let Some(take) = &self.sounds.take else {
            return;
        };
        let other = take.ear.is_other();
        match take.ear.is() {
            Ears::Opens => {}
            Ears::Deaf(why) => {
                // What it heard before is kept.
                if take.ear.so_far().0 > 0. {
                    self.end_take(true, cx);
                }
                self.sounds.take = None;
                self.warn(why.s(), cx);
            }
            Ears::Hears => {
                let (seconds, _) = take.ear.so_far();
                if take.of == Taken::Noise(None) {
                    let whole = film::whole(&self.takes());
                    let at = self.clock().0;
                    let at = if at >= whole - 0.05 { 0. } else { at };
                    // What came before the film did is of the time before.
                    if let Some(take) = &mut self.sounds.take {
                        take.of = Taken::Noise(Some(at - seconds));
                    }
                    self.run_from(at, cx);
                } else if seconds >= LONGEST_LINE as f32 - 0.01 {
                    self.end_take(true, cx);
                }
            }
        }
        if other {
            self.warn(
                tr!(
                    "选的麦克风没有接上，这次用系统默认的",
                    "The chosen microphone isn’t connected. The system default is used this time."
                ),
                cx,
            );
        }
    }

    /// Nothing more is written down. It is kept, unless nothing was heard. Says where the noise is, if it is one.
    pub(super) fn end_take(&mut self, keep: bool, cx: &mut Context<Self>) -> Option<Place> {
        let take = self.sounds.take.take()?;
        cx.notify();
        let (of, samples) = (take.of, take.ear.take());
        if matches!(of, Taken::Noise(_)) {
            self.pause(cx);
        }
        if !keep {
            self.say(tr!("这次没有留下", "This recording wasn’t kept"), cx);
            return None;
        }
        let Some((samples, skip)) = sound::trimmed(&samples) else {
            self.warn(tr!("没有录到声音。点右下角的喇叭，看看麦克风有没有选对", "Nothing was heard. Click the speaker at the bottom right to check which microphone is chosen."), cx);
            return None;
        };
        match of {
            Taken::Line(shot) => {
                let sound = Arc::new(Sound::heard(sound::HEARD.into(), samples));
                self.set_line(shot, sound, cx);
                None
            }
            Taken::Noise(from) => {
                let recorded = |s: &&Arc<Sound>| s.name.starts_with(sound::HEARD);
                let n = self.sounds.own.iter().filter(recorded).count() + 1;
                let at = from.unwrap_or(self.clock().0) + skip;
                // What was heard before the film began is not in it.
                let early = ((-at).max(0.) * RATE as f32) as usize;
                let samples = samples.get(early..).filter(|s| !s.is_empty())?;
                let name = format!("{} {n}", sound::HEARD);
                let sound = Arc::new(Sound::heard(name, samples));
                self.own(&sound);
                self.add_noise(&sound, Some(at), cx)
            }
        }
    }

    // What comes to the board.

    /// Whether there is room for one more, which comes where another one may have been.
    fn has_room(&mut self, sound: &Arc<Sound>, at: Option<Place>, cx: &mut Context<Self>) -> bool {
        // What is being recorded comes to the board first.
        self.end_take(true, cx);
        let mut then = self.board.clone();
        if let Some(place) = at {
            then.remove_cue(place);
        }
        let size = match &sound.from {
            Source::Made => 0,
            // It is saved once, however often it is heard.
            Source::File { .. } if then.sounds().iter().any(|s| Arc::ptr_eq(s, sound)) => 0,
            Source::File { bytes, .. } => bytes.len(),
        };
        let has = file::has_room(&then, size);
        if !has {
            self.say(
                tr!("分镜里放的东西太多了，再放就存不下来。先拿掉几张图或几个声音", "The board can’t be saved with any more in it. Remove some images or sounds first."),
                cx,
            );
        }
        has
    }

    pub(super) fn set_line(&mut self, shot: usize, sound: Arc<Sound>, cx: &mut Context<Self>) {
        if !self.has_room(&sound, Some(Place::Line(shot)), cx) {
            return;
        }
        self.keep(cx);
        let id = self.board.id(shot);
        self.asks(Only::Line(id));
        let shot = self.board.shot_mut(shot);
        // Nobody has said how long it is: as long as what is said.
        if shot.time == 0 {
            shot.time = cues::need(sound.seconds());
        }
        shot.line = Some(Cue::line(sound));
        self.changed(cx);
    }

    fn set_music(&mut self, sound: Arc<Sound>, cx: &mut Context<Self>) {
        if self.has_room(&sound, Some(Place::Music), cx) {
            self.keep(cx);
            self.asks(Only::Music);
            self.board.music = Some(Cue::music(sound));
            self.changed(cx);
        }
    }

    /// A noise lands in a second of the film, or where the film is.
    pub(super) fn add_noise(
        &mut self,
        sound: &Arc<Sound>,
        second: Option<f32>,
        cx: &mut Context<Self>,
    ) -> Option<Place> {
        let runs = self.player.runs();
        let second = second.unwrap_or_else(|| {
            let at = self.clock().0;
            (at - if runs { BEHIND } else { 0. }).max(0.)
        });
        // What is being recorded may land in the same shot.
        self.end_take(true, cx);
        let (shot, into) = cues::shot_at(&self.takes(), second.max(0.))?;
        let at = (into * 20.).round() / 20.;
        let is = self.board.shot(shot);
        let begins = |at: f32| cues::begins(at, film::long(is) as f32 / 10.);
        let same = |c: &Cue| c.sound == *sound && (begins(c.at) - begins(at)).abs() < 0.05;
        let noises = &is.noises;
        // Tapped twice where the film stands still, it is only heard again.
        if !runs && noises.iter().any(same) {
            return None;
        }
        if noises.len() >= file::NOISES {
            self.say(
                trf!(
                    "一格里最多 {} 个音效",
                    "The limit is {} sound effects in a shot",
                    file::NOISES
                ),
                cx,
            );
            return None;
        }
        if !self.has_room(sound, None, cx) {
            return None;
        }
        self.keep(cx);
        let noises = &mut self.board.shot_mut(shot).noises;
        noises.push(Cue::noise(sound.clone(), at));
        let place = Place::Noise(shot, noises.len() - 1);
        self.changed(cx);
        Some(place)
    }

    pub(super) fn remove_cue(&mut self, place: Place, cx: &mut Context<Self>) {
        self.card = None;
        self.keep(cx);
        match place {
            Place::Line(shot) => {
                let id = self.board.id(shot);
                self.asks(Only::Line(id));
            }
            Place::Music => {
                self.asks(Only::Music);
            }
            Place::Noise(..) => {}
        }
        self.board.remove_cue(place);
        self.changed(cx);
    }

    /// One step that can be taken back, in a sound.
    pub(super) fn edit_cue(
        &mut self,
        place: Place,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Cue),
    ) {
        self.keep(cx);
        if let Some(cue) = self.board.cue_mut(place) {
            f(cue);
        }
        self.changed(cx);
    }

    /// The shot is as long as what is said in it.
    pub(super) fn fit_line(&mut self, shot: usize, cx: &mut Context<Self>) {
        self.end_take(true, cx);
        let is = self.board.shot(shot);
        let Some(over) = cues::over(&self.board, shot) else {
            return;
        };
        let time = cues::need(film::long(is) as f32 / 10. + over);
        self.settle(cx);
        self.keep(cx);
        let long = film::long(self.board.shot(shot)) as f32 / 10.;
        let shot_ = self.board.shot_mut(shot);
        shot_.time = time;
        if let Some(line) = &mut shot_.line {
            // It began earlier in a shot that was too short, and stays there.
            line.at = cues::begins(line.at, long);
        }
        self.changed(cx);
        let said = crate::board::seconds(time);
        self.say(
            trf!(
                "第 {} 格改成 {said} 秒",
                "Shot {} is now {said} sec long",
                self.board.number(shot)
            ),
            cx,
        );
    }

    // The pads.

    /// It has a pad from now on. Says which one is on it, for it may have been there before.
    pub(super) fn own(&mut self, sound: &Arc<Sound>) -> Arc<Sound> {
        let own = &mut self.sounds.own;
        if let Some(there) = own.iter().find(|s| *s == sound) {
            return there.clone();
        }
        own.push(sound.clone());
        sound.clone()
    }

    /// What is on them: the noises that are made here, and all others that the film has.
    pub(super) fn pads(&mut self) -> Vec<String> {
        let noises = self.board.shots.iter().flat_map(|s| &s.noises);
        let own = noises.filter(|c| c.sound.from != Source::Made);
        let own: Vec<_> = own.map(|c| c.sound.clone()).collect();
        for sound in &own {
            self.own(sound);
        }
        let made = noise::ALL
            .iter()
            .map(|n| noise::called(n).unwrap_or(n).to_string());
        made.chain(self.sounds.own.iter().map(|s| s.called().into_owned()))
            .collect()
    }

    /// One of [`noise::ALL`].
    pub(super) fn made(&mut self, name: &'static str) -> Arc<Sound> {
        let made = self.sounds.made.entry(name);
        let made = made.or_insert_with(|| {
            // The board may have it already.
            let all = self.board.sounds().into_iter();
            let mut all = all.filter(|s| s.from == Source::Made);
            let there = all.find(|s| s.name == *name);
            // One of a board that was just opened may not be read yet.
            there.iter().for_each(|s| s.read());
            there.unwrap_or_else(|| Arc::new(Sound::made(name).expect("one of ALL")))
        });
        made.clone()
    }

    /// The pad is pressed: its noise is heard, and stays where the film is.
    pub(super) fn press_pad(&mut self, n: usize, cx: &mut Context<Self>) {
        let sound = match noise::ALL.get(n) {
            Some(name) => self.made(name),
            None => match self.sounds.own.get(n - noise::ALL.len()) {
                Some(sound) => sound.clone(),
                None => return,
            },
        };
        self.card = None;
        self.sounds.hit = Some((n, Instant::now()));
        if !self.player.runs() {
            self.try_sound(&sound, 0.7, cx);
        }
        self.add_noise(&sound, None, cx);
        cx.notify();
    }

    // Files.

    pub(super) fn ask_sound(&mut self, what: For, cx: &mut Context<Self>) {
        self.pause(cx);
        let whose = self.whose(&what);
        let place = self.place.clone();
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = asked.await {
                let _ = this.update(cx, |desk, cx| {
                    // Another board may be open by now.
                    if !Arc::ptr_eq(&place.0, &desk.place.0) {
                        return;
                    }
                    if let (Some(path), Some(what)) = (paths.first(), desk.still(what, whose)) {
                        desk.load_sound(path, what, cx);
                    }
                });
            }
        })
        .detach();
    }

    /// What the shot is known by that a sound is for, and how many seconds after its start: others may come before it until the
    /// sound is there.
    fn whose(&mut self, what: &For) -> Option<(u32, f32)> {
        let (shot, into) = match what {
            For::Line(shot) | For::Ask(_, shot) => (*shot, 0.),
            For::Noise(second) => cues::shot_at(&self.takes(), (*second)?)?,
            _ => return None,
        };
        Some((self.board.id(shot), into))
    }

    /// Somebody asks for a sound once more. What was asked for earlier is not wanted any more.
    fn asks(&mut self, only: Only) -> u64 {
        let turn = self.sounds.turns.entry(only).or_default();
        *turn += 1;
        *turn
    }

    /// The same for where that shot is now. None when it is gone.
    fn still(&self, what: For, whose: Option<(u32, f32)>) -> Option<For> {
        let shot = || {
            let id = whose?.0;
            self.board.shots.iter().position(|s| s.id == id)
        };
        Some(match what {
            For::Line(_) => For::Line(shot()?),
            For::Noise(Some(_)) => {
                let (shot, into) = (shot()?, whose?.1);
                let take = self.takes().into_iter().find(|t| t.shot == shot)?;
                let into = cues::begins(into, take.long as f32 / 10.);
                For::Noise(Some(take.from as f32 / 10. + into))
            }
            For::Ask(at, _) => For::Ask(at, shot()?),
            other => other,
        })
    }

    pub(super) fn load_sound(&mut self, path: &Path, what: For, cx: &mut Context<Self>) {
        let whose = self.whose(&what);
        let only = match (&what, whose) {
            (For::Line(_), Some((id, _))) => Some(Only::Line(id)),
            (For::Music, _) => Some(Only::Music),
            (For::Swap(tag), _) => {
                if self.board.place(*tag) == Some(Place::Music) {
                    self.asks(Only::Music);
                }
                Some(Only::Swap(tag.number()))
            }
            (For::Ask(..), _) => Some(Only::Ask),
            _ => None,
        };
        let turn = only.map(|only| (only, self.asks(only)));
        self.say(trf!("正在读「{}」…", "Reading “{}”…", name(path)), cx);
        let from = path.to_path_buf();
        let read = cx.background_spawn(async move {
            let end = from.extension().unwrap_or_default().to_string_lossy();
            // How it ends is how it is called in the board's file, too.
            let plain = end.len() <= 5 && end.chars().all(|c| c.is_ascii_alphanumeric());
            let end = if plain && !end.is_empty() {
                &*end
            } else {
                "bin"
            };
            let bytes = file::read(&from, file::LARGEST_SOUND)?;
            sound::chosen(&name(&from), end, bytes).map(Arc::new)
        });
        let place = self.place.clone();
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |desk, cx| {
                // Another board is open, or another sound was wanted since.
                let last = |(only, turn)| desk.sounds.turns.get(&only) == Some(&turn);
                if !Arc::ptr_eq(&place.0, &desk.place.0) || !turn.is_none_or(last) {
                    return;
                }
                (desk.said, desk.hush) = (SharedString::default(), None);
                match read {
                    Ok(sound) => match desk.still(what, whose) {
                        Some(what) => desk.got_sound(sound, what, cx),
                        None => desk.say(
                            tr!(
                                "那一格已经不在了，声音没有放进去",
                                "That shot is gone, so the sound wasn’t added"
                            ),
                            cx,
                        ),
                    },
                    Err(e) => desk.warn(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The same one that is there already, if it is: it is saved once.
    fn known(&self, sound: Arc<Sound>) -> Arc<Sound> {
        let own = self.sounds.own.iter().cloned();
        let mut all = self.board.sounds().into_iter().chain(own);
        all.find(|s| *s == sound).unwrap_or(sound)
    }

    pub(super) fn got_sound(&mut self, sound: Arc<Sound>, what: For, cx: &mut Context<Self>) {
        self.settle(cx);
        let sound = self.known(sound);
        match what {
            For::Line(shot) => {
                self.set_line(shot, sound, cx);
                if shot == self.slot.shot && !self.sounds.mixes {
                    self.card = Some(Card::Voice);
                }
            }
            For::Noise(at) => {
                let sound = self.own(&sound);
                if let Some(place) = self.add_noise(&sound, at, cx) {
                    self.hear_cue(place, cx);
                }
            }
            For::Music => {
                self.set_music(sound, cx);
                self.begin_mix(cx);
            }
            For::Swap(tag) => {
                // It may have been moved since, or others were removed before it.
                let Some(place) = self.board.place(tag) else {
                    return self.say(
                        tr!(
                            "那个声音已经不在了，没有换",
                            "That sound is gone, so nothing was replaced"
                        ),
                        cx,
                    );
                };
                if !self.has_room(&sound, Some(place), cx) {
                    return;
                }
                let sound = match place {
                    Place::Noise(..) => self.own(&sound),
                    _ => sound,
                };
                self.edit_cue(place, cx, |cue| {
                    if cue.till == Till::Long {
                        cue.long = sound.seconds();
                    }
                    if cue.skip >= sound.seconds() {
                        cue.skip = 0.;
                    }
                    cue.sound = sound;
                });
                self.hear_cue(place, cx);
            }
            For::Ask(at, shot) => {
                self.sounds.dropped = Some((sound, self.board.id(shot)));
                self.card = Some(Card::Dropped(at));
            }
        }
    }

    /// The sounds of a board that was opened are read meanwhile.
    pub(super) fn read_sounds(&mut self, cx: &mut Context<Self>) {
        let mut all = self.board.sounds();
        all.retain(|s| !s.is_read());
        if all.is_empty() {
            return;
        }
        let read = cx.background_spawn(async move { all.iter().for_each(|s| s.read()) });
        cx.spawn(async move |this, cx| {
            read.await;
            let _ = this.update(cx, |desk, cx| {
                desk.remix();
                cx.notify();
            });
        })
        .detach();
    }

    // The mode in which they are put where they belong.

    pub(super) fn begin_mix(&mut self, cx: &mut Context<Self>) {
        if self.sounds.mixes {
            return;
        }
        self.settle(cx);
        if film::whole(&self.takes()) == 0. {
            return self.say(
                tr!("先画一格，再放声音", "Draw a shot first, then add sound"),
                cx,
            );
        }
        (self.picked, self.card) = (None, None);
        self.release(cx);
        self.unskim(cx);
        self.land();
        if self.wall {
            (self.wall, self.gone) = (false, true);
        }
        self.sounds.mixes = true;
        self.see_time(cx);
        self.fly_home();
        cx.notify();
    }

    pub(super) fn mix_or_not(&mut self, cx: &mut Context<Self>) {
        if self.sounds.mixes {
            self.end_take(true, cx);
            self.card = None;
            self.end_film(cx);
        } else {
            self.begin_mix(cx);
        }
    }
}

#[cfg(test)]
impl Desk {
    pub(super) fn speaker(&self) -> Option<&Speaker> {
        self.sounds.speaker.as_ref()
    }

    pub(super) fn ear(&self) -> &Ear {
        &self.sounds.take.as_ref().expect("somebody listens").ear
    }
}

/// So many samples as there are in some seconds.
#[cfg(test)]
pub(super) fn samples(seconds: f32) -> Vec<f32> {
    let count = (seconds * sound::RATE as f32) as usize;
    (0..count).map(|n| (n as f32 * 0.05).sin() * 0.5).collect()
}
