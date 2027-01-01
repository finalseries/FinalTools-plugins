//! The cards for the sounds: what is said in a shot, what can be done with a sound, and what one is that was dropped.

use gpui::{
    canvas, fill, AnyElement, Div, FontWeight, MouseButton, MouseDownEvent, SharedString, Stateful,
};

use super::bars::{icon, tip};
use super::lanes::{minutes, Louder};
use super::sounds::For;
use super::*;
use crate::board::{seconds, Place};
use crate::cues;
use crate::film;
use crate::sound::Sound;
use crate::theme;

/// The spot of the track on which the volume is dragged.
const TRACK: &str = "volume";

/// The wave of a sound, as wide as there is room.
fn wave(sound: &Sound, over: Option<f32>) -> impl IntoElement {
    let wave = sound.wave();
    canvas(
        |_, _, _| (),
        move |at, (), window, _| {
            let count = (f32::from(at.size.width) / 4.) as usize;
            let (bars, high) = (wave.bars(), f32::from(at.size.height));
            for n in 0..count {
                let part = |n: usize| n * bars.len() / count.max(1);
                let there = &bars[part(n)..part(n + 1).max(part(n) + 1).min(bars.len())];
                let loud = there.iter().copied().fold(0f32, f32::max);
                let tall = (loud * (high - 4.)).max(2.);
                let from = at.origin + point(px(n as f32 * 4.), px((high - tall) / 2.));
                let bar = Bounds {
                    origin: from,
                    size: gpui::size(px(2.5), px(tall)),
                };
                let past = over.is_some_and(|over| (n as f32) < over * count as f32);
                let color = if past { theme::accent() } else { theme::text() };
                window.paint_quad(fill(bar, color));
            }
        },
    )
    .size_full()
}

/// A track so wide on which something is so loud.
pub(super) fn track(wide: f32, loud: f32) -> Div {
    const KNOB: f32 = 16.;
    div()
        .relative()
        .w(px(wide))
        .h(px(6.))
        .rounded_full()
        .bg(theme::line())
        .child(
            div()
                .h_full()
                .w(px(wide * loud))
                .rounded_full()
                .bg(theme::text()),
        )
        .child(
            div()
                .absolute()
                .left(px(wide * loud - KNOB / 2.))
                .top(px((6. - KNOB) / 2.))
                .size(px(KNOB))
                .rounded_full()
                .bg(gpui::white())
                .border_1()
                .border_color(theme::line())
                .shadow_md(),
        )
}

impl Desk {
    /// A button in one of these cards. The one that is meant most is in the program's own colour.
    fn act(
        &self,
        says: impl Into<SharedString>,
        main: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        let says = says.into();
        let id = gpui::ElementId::Name(says.clone());
        self.button(id, cx, move |desk, _, _, cx| act(desk, cx))
            .h(px(40.))
            .px(px(13.))
            .rounded(px(12.))
            .bg(theme::well())
            .whitespace_nowrap()
            .child(says)
            .hover(move |d| match main {
                true => d.opacity(0.88),
                false => d.bg(theme::line()),
            })
            .when(main, |d| d.bg(theme::accent()).text_color(gpui::white()))
    }

    /// The round button that lets something be heard, or stops it.
    fn listen_to(
        &self,
        on: bool,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Desk, &mut Context<Desk>) + 'static,
    ) -> Stateful<Div> {
        let data = if on { icons::STOP } else { icons::PLAY };
        self.button("listen", cx, move |desk, _, _, cx| act(desk, cx))
            .size(px(40.))
            .rounded_full()
            .bg(theme::text())
            .hover(|d| d.opacity(0.86))
            .child(icon(data, theme::bar()).size(px(16.)))
    }

    /// The button at which what is said is recorded.
    pub(super) fn mic(&self, shot: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let records = self.sounds.take.as_ref().map(|t| t.of);
        let records = matches!(records, Some(Taken::Line(_)));
        let has = self.board.shot(shot).line.is_some();
        let color = match (records, has) {
            (true, _) => gpui::white(),
            (_, true) => theme::accent(),
            _ => theme::pale(),
        };
        let says = if records {
            tr!("录好了（M）", "Done (M)")
        } else {
            tr!(
                "这一格的对白（M 直接录）",
                "Dialogue for this shot (M to record)"
            )
        };
        let mic = self.button("voice", cx, |desk, _, _, cx| {
            if desk.sounds.take.is_some() {
                desk.end_take(true, cx);
                return desk.card = Some(Card::Voice);
            }
            desk.pause(cx);
            desk.unskim(cx);
            let shut = desk.shut == Some(Card::Voice);
            desk.card = (!shut).then_some(Card::Voice);
        });
        mic.h(px(34.))
            .w(px(36.))
            .rounded(px(10.))
            .when(self.card == Some(Card::Voice), |d| d.bg(theme::well()))
            .hover(|d| d.bg(theme::hover()))
            .when(records, |d| d.bg(gpui::rgb(0xd9372c)))
            .when(self.card != Some(Card::Voice), |d| d.tooltip(tip(says)))
            .child(self.tell("voice"))
            .child(icon(icons::MIC, color).size(px(19.)))
    }

    /// The button behind which the noises and the music are.
    pub(super) fn tune(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let noises = self.board.shots.iter().any(|s| !s.noises.is_empty());
        let color = match (self.board.music.is_some(), noises) {
            (true, _) => gpui::rgb(0x6d82cf).into(),
            (_, true) => gpui::rgb(0x2f9e7a).into(),
            _ => theme::text(),
        };
        self.button("tune", cx, |desk, _, _, cx| desk.mix_or_not(cx))
            .size(px(36.))
            .rounded(px(12.))
            .when(self.sounds.mixes, |d| d.bg(theme::well()))
            .hover(|d| d.bg(theme::hover()))
            .tooltip(tip(tr!("音效和配乐（N）", "Sound effects and music (N)")))
            .child(icon(icons::NOTE, color).size(px(20.)))
    }

    /// What is said in the shot.
    pub(super) fn voice_card(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let shot = self.slot.shot;
        let is = self.board.shot(shot);
        let long = film::long(is) as f32 / 10.;
        let text = is.say.trim();
        let text = (!text.is_empty()).then(|| {
            div()
                .px(px(4.))
                .pb(px(10.))
                .text_size(px(17.))
                .line_height(px(25.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(SharedString::from(text.to_string()))
                .into_any_element()
        });
        let mut all: Vec<AnyElement> = Vec::new();
        if let Some(take) = &self.sounds.take {
            all.extend(text);
            let most = match take.of {
                Taken::Line(shot) => film::long(self.board.shot(shot)) as f32 / 10.,
                Taken::Noise(_) => long,
            };
            let done = self.act(tr!("录好了", "Done"), true, cx, |desk, cx| {
                desk.end_take(true, cx);
                desk.card = Some(Card::Voice);
            });
            let now = div().flex().items_center().gap(px(10.));
            let now = now.child(self.level(Some(most)));
            all.push(now.child(done).into_any_element());
            return all;
        }
        let Some(cue) = &is.line else {
            all.extend(text);
            let record = self
                .act(
                    tr!("录这一格的对白", "Record Dialogue for This Shot"),
                    true,
                    cx,
                    |desk, cx| desk.record_line(cx),
                )
                .gap(px(8.))
                .child(icon(icons::MIC, gpui::white()).size(px(18.)));
            let file = self.act(
                tr!("选声音文件…", "Choose a Sound File…"),
                false,
                cx,
                move |desk, cx| desk.ask_sound(For::Line(shot), cx),
            );
            let says =
                tr!("台词自己念一遍，就知道要几秒。也可以把声音文件拖进来。音效和配乐在右边的音符里。", "Read the lines aloud to hear how many seconds they need. You can also drag a sound file here. Sound effects and music are under the note on the right.");
            let says = cards::heading(says).px(px(4.)).line_height(px(18.));
            all.push(record.into_any_element());
            all.push(file.mt(px(8.)).into_any_element());
            all.push(says.mt(px(4.)).into_any_element());
            return all;
        };
        let sound = cue.sound.clone();
        let over = self.tries(&sound);
        let listen = {
            let sound = sound.clone();
            self.listen_to(over.is_some(), cx, move |desk, cx| {
                desk.try_or_stop(&sound, cx)
            })
        };
        let have = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(listen)
            .child(div().flex_1().h(px(40.)).child(wave(&sound, over)))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::faint())
                    .child(minutes(sound.seconds())),
            );
        all.push(have.into_any_element());
        if let Some(over) = cues::over(&self.board, shot) {
            let to = seconds(cues::need(long + over));
            let fit = self
                .button("fit", cx, move |desk, _, _, cx| desk.fit_line(shot, cx))
                .justify_start()
                .mt(px(10.))
                .px(px(10.))
                .h(px(38.))
                .gap(px(12.))
                .rounded(px(12.))
                .bg(theme::accent().opacity(0.13))
                .text_color(theme::accent())
                .hover(|d| d.bg(theme::accent().opacity(0.2)))
                .child(trf!("比画面长 {over:.1} 秒", "{over:.1} sec too long"))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .underline()
                        .child(trf!("把这一格改成 {to} 秒", "Make Shot {to} sec")),
                );
            all.push(fit.into_any_element());
        }
        let place = Place::Line(shot);
        let again = self.act(tr!("重录", "Re-record"), false, cx, |desk, cx| {
            desk.record_line(cx)
        });
        let file = self.act(tr!("换文件", "Replace"), false, cx, move |desk, cx| {
            desk.ask_sound(For::Line(shot), cx)
        });
        let away = self.act(tr!("删掉", "Delete"), false, cx, move |desk, cx| {
            desk.remove_cue(place, cx)
        });
        let acts = [again, file, away].map(|a| a.flex_1());
        let acts = div().mt(px(10.)).flex().gap(px(6.)).children(acts);
        all.push(acts.into_any_element());
        all
    }

    /// What can be done with a sound of the film.
    pub(super) fn sound_card(
        &self,
        place: Place,
        cx: &mut Context<Self>,
    ) -> Option<Vec<AnyElement>> {
        let cue = self.board.cue(place)?;
        let runs = self.player.runs();
        let listen = self.listen_to(runs, cx, move |desk, cx| {
            if desk.player.runs() {
                desk.pause(cx);
            } else {
                desk.hear_cue(place, cx);
            }
        });
        let name = div()
            .max_w(px(150.))
            .truncate()
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.called(place));
        let (data, color) = if cue.off {
            (icons::OFF, theme::accent())
        } else {
            (icons::LOUD, theme::faint())
        };
        let mute = self
            .button("mute", cx, move |desk, _, _, cx| {
                desk.edit_cue(place, cx, |cue| cue.off ^= true);
            })
            .w(px(36.))
            .h(px(40.))
            .rounded(px(10.))
            .hover(|d| d.bg(theme::hover()))
            .tooltip(tip(tr!("静音", "Mute")))
            .child(icon(data, color).size(px(20.)));
        let mut all = vec![
            listen.into_any_element(),
            name.into_any_element(),
            mute.into_any_element(),
            self.volume(place, if cue.off { 0. } else { cue.loud }, cx)
                .into_any_element(),
        ];
        match place {
            Place::Line(shot) => {
                if let Some(over) = cues::over(&self.board, shot) {
                    let long = film::long(self.board.shot(shot)) as f32 / 10.;
                    let to = seconds(cues::need(long + over));
                    let fit = self.act(
                        trf!("这一格改成 {to} 秒", "Make Shot {to} sec"),
                        false,
                        cx,
                        move |desk, cx| desk.fit_line(shot, cx),
                    );
                    let fit = fit.bg(theme::accent().opacity(0.14));
                    all.push(fit.text_color(theme::accent()).into_any_element());
                }
                let again = self.act(tr!("重录", "Re-record"), false, cx, move |desk, cx| {
                    desk.film_to(shot, cx);
                    desk.record_line(cx);
                });
                all.push(again.into_any_element());
            }
            _ => {
                if place == Place::Music {
                    let on = cue.ducks;
                    let ducks = self.act(
                        tr!("对白时变小", "Duck Under Dialogue"),
                        false,
                        cx,
                        move |desk, cx| {
                            desk.edit_cue(place, cx, |cue| cue.ducks = !on);
                        },
                    );
                    let blue = gpui::Hsla::from(gpui::rgb(0x7b8fd6)).opacity(0.28);
                    all.push(ducks.when(on, |d| d.bg(blue)).into_any_element());
                }
                let tag = cue.tag;
                let swap = self.act(tr!("换一个", "Replace"), false, cx, move |desk, cx| {
                    desk.ask_sound(For::Swap(tag), cx)
                });
                all.push(swap.into_any_element());
            }
        }
        let away = self.act(tr!("删掉", "Delete"), false, cx, move |desk, cx| {
            desk.remove_cue(place, cx)
        });
        all.push(away.into_any_element());
        Some(all)
    }

    /// How loud it is, on a track.
    fn volume(&self, place: Place, loud: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let track = track(120., loud).child(self.tell(TRACK));
        div()
            .id("volume")
            .flex_none()
            .h(px(40.))
            .px(px(10.))
            .flex()
            .items_center()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |desk, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.focus(&desk.focus, cx);
                    let at = desk.spots.borrow().get(TRACK).copied();
                    if let Some(at) = at {
                        desk.take_volume(Louder { place, at }, event.position, cx);
                    }
                }),
            )
            .child(track)
    }

    /// What a sound is that was dropped. A long one is music, and a short one is said.
    pub(super) fn dropped_card(&self, cx: &mut Context<Self>) -> Option<Vec<AnyElement>> {
        let (sound, id) = self.sounds.dropped.clone()?;
        let shot = self.board.shots.iter().position(|s| s.id == id)?;
        let listen = {
            let sound = sound.clone();
            let on = self.tries(&sound).is_some();
            self.listen_to(on, cx, move |desk, cx| desk.try_or_stop(&sound, cx))
        };
        let name = div()
            .min_w_0()
            .truncate()
            .child(sound.called().into_owned());
        let head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(6.))
            .pb(px(6.))
            .child(listen)
            .child(name.font_weight(FontWeight::SEMIBOLD))
            .child(
                div()
                    .text_color(theme::faint())
                    .child(minutes(sound.seconds())),
            );
        let n = self.board.number(shot);
        let first = film::takes(&self.board, None)
            .into_iter()
            .find(|t| t.shot == shot);
        let first = first.map(|t| t.from as f32 / 10.);
        let mut items = vec![
            (
                trf!("第 {n} 格的对白", "Dialogue for Shot {n}"),
                For::Line(shot),
            ),
            (
                trf!("第 {n} 格的音效", "Sound Effect in Shot {n}"),
                For::Noise(first),
            ),
            (
                tr!("整部片的配乐", "Music for the Whole Film").to_string(),
                For::Music,
            ),
        ];
        if first.is_none() {
            // A noise needs a shot that is there already.
            items.remove(1);
        }
        if sound.seconds() > 20. {
            items.rotate_right(1);
        }
        let items = items.into_iter().map(|(says, what)| {
            let sound = sound.clone();
            self.act(says, false, cx, move |desk, cx| {
                desk.card = None;
                (desk.sounds.dropped, desk.sounds.solo) = (None, None);
                if matches!(what, For::Noise(_)) {
                    desk.begin_mix(cx);
                }
                desk.got_sound(sound.clone(), what.clone(), cx);
            })
            .justify_start()
            .bg(gpui::transparent_black())
            .into_any_element()
        });
        let items: Vec<_> = items.collect();
        let mut all = vec![head.into_any_element()];
        all.extend(items);
        Some(all)
    }
}
