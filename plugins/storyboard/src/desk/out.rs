//! How loud all is that is heard here, from which output it comes, and which microphone listens.

use gpui::{AnyElement, FontWeight, MouseButton, MouseDownEvent, SharedString, Stateful};

use super::bars::{icon, tip};
use super::cards::{heading, line};
use super::voice::track;
use super::*;
use crate::audio::{self, Kind};
use crate::store::Device;
use crate::theme;

/// The spot of the track on which it is dragged.
const TRACK: &str = "loudness";
const WIDE: f32 = 176.;
/// While the card is open it is seen this soon what was plugged in.
const LOOK: Duration = Duration::from_secs(2);
/// What is heard when it is louder, or comes from elsewhere.
// One language: one of `noise::ALL`.
const TRIED: &str = "短信声";

/// The volume of it all, while it is dragged.
pub(super) struct Loudness {
    at: Bounds<Pixels>,
    /// How loud it was, and whether it was silent.
    was: (f32, bool),
}

/// Which of the two is chosen.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Which {
    Output,
    Mic,
}

/// How high one of the devices is, and all else on the card.
const ROW: f32 = 36.;
const REST: f32 = 178.;

/// What the chosen one is called. It may be called something else than when it was chosen.
fn named(chosen: Option<&Device>, there: &[Device]) -> String {
    let Some(chosen) = chosen else {
        return tr!("跟随系统", "System Default").into();
    };
    let now = there.iter().find(|d| d.id == chosen.id);
    now.unwrap_or(chosen).name.clone()
}

/// How high a list is that has so much room. One that is cut off shows half of the next one, so that somebody scrolls.
fn high(rows: usize, room: f32) -> f32 {
    let all = rows as f32 * ROW;
    if all <= room {
        return all;
    }
    ((room / ROW - 0.5).floor().max(2.) + 0.5) * ROW
}

impl Desk {
    /// Whether anything is heard.
    fn loud_or_not(&self) -> gpui::Svg {
        let (data, color) = if self.store.heard() == 0. {
            (icons::OFF, theme::accent())
        } else {
            (icons::LOUD, theme::text())
        };
        icon(data, color).size(px(20.))
    }

    /// The button behind which all this is. The film goes on, for somebody may want to hear it louder.
    pub(super) fn speakers(&self, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let on = self.card == Some(Card::Out);
        let says = tr!("总音量、喇叭和麦克风", "Volume, speaker, and microphone");
        self.button("out", cx, |desk, _, _, cx| {
            desk.unskim(cx);
            if desk.shut != Some(Card::Out) {
                desk.card = Some(Card::Out);
                desk.sounds.lists = None;
                desk.ask_devices(cx);
            }
        })
        .size(px(36.))
        .rounded(px(12.))
        .when(on, |d| d.bg(theme::well()))
        .when(!on, |d| d.tooltip(tip(says)))
        .hover(|d| d.bg(theme::hover()))
        .child(self.tell(Card::Out.spot()))
        .child(self.loud_or_not())
    }

    /// Looks what is there, and again and again as long as the card is open.
    fn ask_devices(&mut self, cx: &mut Context<Self>) {
        self.sounds.asks = Some(cx.spawn(async move |this, cx| loop {
            let found = cx.background_spawn(async { audio::devices() }).await;
            let goes = this.update(cx, |desk, cx| {
                if desk.sounds.devices.as_ref() != Some(&found) {
                    desk.sounds.devices = Some(found);
                    cx.notify();
                }
                desk.card == Some(Card::Out)
            });
            if !matches!(goes, Ok(true)) {
                return;
            }
            cx.background_executor().timer(LOOK).await;
        }));
    }

    pub(super) fn out_card(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let out = self.store.heard();
        let mute = self
            .button("silent", cx, |desk, _, _, cx| desk.silence(cx))
            .w(px(36.))
            .h(px(40.))
            .rounded(px(10.))
            .hover(|d| d.bg(theme::hover()))
            .tooltip(tip(tr!("静音", "Mute")))
            .child(self.loud_or_not());
        let slider = div()
            .id("loudness")
            .flex_none()
            .h(px(40.))
            .px(px(12.))
            .flex()
            .items_center()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|desk, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.focus(&desk.focus, cx);
                    let at = desk.spots.borrow().get(TRACK).copied();
                    if let Some(at) = at {
                        let was = (desk.store.loud, desk.store.silent);
                        desk.sounds.all = Some(Loudness { at, was });
                        desk.move_loudness(event.position, cx);
                    }
                }),
            )
            .child(track(WIDE, out).child(self.tell(TRACK)));
        let says = div()
            .flex_1()
            .pr(px(8.))
            .text_right()
            .font_weight(FontWeight::SEMIBOLD)
            .child(format!("{:.0}%", out * 100.));
        let loud = div().flex().items_center().child(mute).child(slider);
        let kinds = self.sounds.devices.as_ref();
        let outputs = kinds.map(|d| &d.outputs);
        let mics = kinds.map(|d| &d.mics);
        let mut all = vec![
            heading(tr!("总音量", "Volume")).into_any_element(),
            loud.child(says).into_any_element(),
            line().into_any_element(),
        ];
        all.extend(self.devices(Which::Output, tr!("喇叭", "Speaker"), outputs, cx));
        all.extend(self.devices(Which::Mic, tr!("麦克风", "Microphone"), mics, cx));
        all
    }

    /// Which one it is, and when that is pressed, all that are there.
    fn devices(
        &self,
        which: Which,
        called: &'static str,
        kind: Option<&Kind>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let chosen = match which {
            Which::Output => &self.store.output,
            Which::Mic => &self.store.mic,
        };
        let there = kind.map_or(&[][..], |k| &k.all);
        // It is taken again as soon as it is there.
        let gone = chosen.as_ref().filter(|c| {
            let missing = there.iter().all(|d| d.id != c.id);
            kind.is_some() && missing
        });
        let opens = self.sounds.lists == Some(which);
        let faint = |says: String| {
            let says = div().min_w_0().truncate().child(SharedString::from(says));
            says.text_size(px(12.))
                .font_weight(FontWeight::NORMAL)
                .text_color(theme::faint())
        };
        let now = named(chosen.as_ref(), there);
        let sign = if opens {
            icons::CHEVRON_UP
        } else {
            icons::DOWN
        };
        let head = self
            .button(called, cx, move |desk, _, _, _| {
                desk.sounds.lists = (!opens).then_some(which);
            })
            .justify_start()
            .h(px(40.))
            .px(px(8.))
            .gap(px(10.))
            .rounded(px(10.))
            .hover(|d| d.bg(theme::hover()))
            .child(div().flex_none().child(called))
            .child(faint(now).flex_1().text_right())
            .when(gone.is_some(), |d| {
                let says = div()
                    .flex_none()
                    .text_size(px(12.))
                    .child(tr!("没接上", "Not connected"));
                d.child(says.text_color(theme::accent()))
            })
            .child(icon(sign, theme::faint()).size(px(14.)));
        let mut all = vec![head.into_any_element()];
        if !opens {
            return all;
        }

        let usual = kind.and_then(|k| k.usual.clone());
        let mut rows = vec![(None, usual.unwrap_or_default())];
        rows.extend(there.iter().map(|d| (Some(d.clone()), String::new())));
        rows.extend(gone.map(|d| (Some(d.clone()), tr!("没接上", "Not connected").into())));
        let is = chosen.as_ref().map(|d| &d.id);
        let button = self.spots.borrow().get(Card::Out.spot()).copied();
        let room = f32::from(button.unwrap_or_default().top()) - 26. - REST;
        let high = high(rows.len(), room);
        let rows = rows.into_iter().enumerate().map(|(n, (device, beside))| {
            let on = device.as_ref().map(|d| &d.id) == is;
            let name = match &device {
                Some(device) => device.name.clone(),
                None => tr!("跟随系统", "System Default").into(),
            };
            let named = div().min_w_0().truncate().child(SharedString::from(name));
            // A long name leaves room for what is beside it.
            let (named, beside) = match device {
                Some(_) => (named.flex_1(), faint(beside).flex_none()),
                None => (named.flex_none(), faint(beside).flex_1()),
            };
            self.button((called, n), cx, move |desk, _, _, cx| {
                desk.choose_device(which, device.clone(), cx)
            })
            .justify_start()
            .w_full()
            .h(px(ROW))
            .px(px(8.))
            .gap(px(10.))
            .rounded(px(10.))
            .hover(|d| d.bg(theme::hover()))
            .when(on, |d| d.font_weight(FontWeight::SEMIBOLD))
            .child(named)
            .child(beside)
            .when(on, |d| {
                d.child(icon(icons::CHECK, theme::accent()).size(px(16.)))
            })
        });
        let list = div()
            .id(SharedString::from(format!("{called} list")))
            .h(px(high))
            .flex_none()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(rows);
        all.push(list.into_any_element());
        all
    }

    /// What is being recorded goes on with the microphone that it began with.
    fn choose_device(&mut self, which: Which, device: Option<Device>, cx: &mut Context<Self>) {
        match which {
            Which::Output => self.store.output = device,
            Which::Mic => self.store.mic = device,
        }
        self.store.keep();
        if which == Which::Output {
            self.turn_out();
            self.try_out(cx);
        }
        cx.notify();
    }

    fn silence(&mut self, cx: &mut Context<Self>) {
        let store = &mut self.store;
        if store.heard() > 0. {
            store.silent = true;
        } else {
            store.silent = false;
            if store.loud == 0. {
                store.loud = 1.;
            }
        }
        self.store.keep();
        self.turn_out();
        cx.notify();
    }

    /// What is heard now comes out as it was set.
    fn turn_out(&self) {
        let solo = self.sounds.solo.as_ref().map(|s| &s.speaker);
        for speaker in self.sounds.speaker.iter().chain(solo) {
            speaker.turn(self.store.out());
        }
    }

    /// Something short, to hear how loud it is and where. The film says so itself, or a sound that is tried, and a
    /// microphone would hear it.
    fn try_out(&mut self, cx: &mut Context<Self>) {
        if !self.player.runs() && self.sounds.take.is_none() {
            let sound = self.made(TRIED);
            if !self.tries_other(&sound) {
                self.try_sound(&sound, 0.7, cx);
            }
        }
    }

    pub(super) fn move_loudness(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(Loudness { at: track, .. }) = &self.sounds.all else {
            return;
        };
        let wide = f32::from(track.size.width).max(1.);
        let loud = (f32::from(at.x - track.origin.x) / wide).clamp(0., 1.);
        self.store.loud = (loud * 100.).round() / 100.;
        self.store.silent = false;
        self.turn_out();
        cx.notify();
    }

    pub(super) fn drop_loudness(&mut self, cx: &mut Context<Self>) {
        if self.sounds.all.take().is_some() {
            self.store.keep();
            self.try_out(cx);
        }
    }

    /// As loud as before it was taken. False when it was not.
    pub(super) fn undo_loudness(&mut self) -> bool {
        let Some(all) = self.sounds.all.take() else {
            return false;
        };
        (self.store.loud, self.store.silent) = all.was;
        self.turn_out();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_one_is_called_as_it_is_now() {
        let device = |id: &str, name: &str| Device {
            id: id.into(),
            name: name.into(),
        };
        let chosen = device("a", "耳机");
        let there = [device("b", "音箱"), device("a", "新耳机")];
        assert_eq!(named(Some(&chosen), &there), "新耳机");
        assert_eq!(named(Some(&chosen), &there[..1]), "耳机");
        assert_eq!(named(None, &there), "跟随系统");
    }

    #[test]
    fn a_list_that_is_cut_off_looks_so() {
        assert_eq!(high(3, 200.), 3. * ROW);
        assert_eq!(high(9, 200.), 5.5 * ROW);
        assert_eq!(high(9, 10.), 2.5 * ROW);
    }
}
