//! The playback zones as the server tells them: all of them once, then what changed. A zone is one output or a group of
//! them; the transport belongs to the zone, the volume to each output.

use serde::Deserialize;
use serde_json::Value;

use crate::keys::Press;

/// Numbers this near to each other are one step of a volume.
const NEAR: f64 = 1e-6;
/// Characters of a name or a title that are kept: nobody reads more, and it is laid out each time.
const LONGEST: usize = 300;

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Zone {
    /// Another one after the outputs were grouped anew.
    #[serde(rename = "zone_id")]
    pub id: String,
    #[serde(rename = "display_name", default)]
    pub name: String,
    #[serde(default)]
    pub state: State,
    #[serde(default)]
    pub outputs: Vec<Output>,
    #[serde(rename = "is_previous_allowed", default)]
    pub previous: bool,
    #[serde(rename = "is_next_allowed", default)]
    pub next: bool,
    #[serde(rename = "is_pause_allowed", default)]
    pub pause: bool,
    #[serde(rename = "is_play_allowed", default)]
    pub play: bool,
    #[serde(rename = "is_seek_allowed", default)]
    pub seek: bool,
    /// How many items are to be played, this one counted.
    #[serde(rename = "queue_items_remaining", default)]
    pub queue: Option<u64>,
    /// And how long they take from here on, in seconds.
    #[serde(rename = "queue_time_remaining", default)]
    pub left: Option<f64>,
    #[serde(rename = "now_playing", default)]
    pub playing: Option<Playing>,
    /// None when the server tells none.
    #[serde(default)]
    pub settings: Option<Settings>,
}

/// How the queue goes on.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub shuffle: bool,
    #[serde(rename = "loop")]
    pub again: Again,
    /// Music like it when the queue is over.
    #[serde(rename = "auto_radio")]
    pub radio: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Again {
    Loop,
    LoopOne,
    #[default]
    #[serde(other)]
    Disabled,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Playing,
    Paused,
    Loading,
    #[default]
    #[serde(other)]
    Stopped,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Output {
    #[serde(rename = "output_id")]
    pub id: String,
    #[serde(rename = "display_name", default)]
    pub name: String,
    /// None when it cannot be set from here.
    #[serde(default)]
    pub volume: Option<Volume>,
    /// The outputs that can play the same together with this one.
    #[serde(rename = "can_group_with_output_ids", default)]
    pub fitting: Vec<String>,
    #[serde(rename = "source_controls", default)]
    pub sources: Vec<Source>,
}

/// What an output's device is switched with.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Source {
    pub supports_standby: bool,
    pub status: String,
}

impl Output {
    /// Whether it sleeps; None for one that cannot be put to sleep from here.
    pub fn sleeps(&self) -> Option<bool> {
        let mut able = self
            .sources
            .iter()
            .filter(|s| s.supports_standby)
            .peekable();
        able.peek()?;
        Some(able.all(|s| s.status == "standby"))
    }
}

/// All numbers may have fractions and be under zero.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Volume {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub max: Option<f64>,
    pub min: Option<f64>,
    pub value: Option<f64>,
    pub step: Option<f64>,
    #[serde(rename = "is_muted")]
    pub muted: Option<bool>,
    /// What the person set as comfortable, and as safe, in Roon.
    pub soft_limit: Option<f64>,
    pub hard_limit_min: Option<f64>,
    pub hard_limit_max: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Playing {
    #[serde(rename = "three_line")]
    pub lines: Lines,
    pub length: Option<f64>,
    #[serde(rename = "seek_position")]
    pub position: Option<f64>,
    #[serde(rename = "image_key")]
    pub image: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Lines {
    pub line1: Option<String>,
    pub line2: Option<String>,
    pub line3: Option<String>,
}

pub fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < NEAR
}

impl Lines {
    pub fn cleaned(self) -> Lines {
        let line = |l: Option<String>| l.map(|l| clean(&l)).filter(|l| !l.is_empty());
        Lines {
            line1: line(self.line1),
            line2: line(self.line2),
            line3: line(self.line3),
        }
    }
}

impl Volume {
    /// Only louder and quieter, with nothing told of where it is.
    pub fn blind(&self) -> bool {
        self.kind.as_deref() == Some("incremental")
    }

    /// Where one step from `value` leads, `up` or down. None when that is over a limit.
    pub fn stepped(&self, value: f64, up: bool) -> Option<f64> {
        let step = self.step.filter(|s| *s > 0.0).unwrap_or(1.0);
        let (to, limits) = if up {
            let limits = [self.max, self.soft_limit, self.hard_limit_max];
            (value + step, limits)
        } else {
            (value - step, [self.min, self.hard_limit_min, None])
        };
        let over = |limit: f64| {
            if up {
                to > limit + NEAR
            } else {
                to < limit - NEAR
            }
        };
        (!limits.into_iter().flatten().any(over)).then_some(to)
    }

    /// From where to where it goes: not further than is comfortable, unless it is there already.
    fn range(&self) -> Option<(f64, f64)> {
        let least = [self.min, self.hard_limit_min].into_iter().flatten();
        let most = [self.max, self.soft_limit, self.hard_limit_max];
        let least = least.reduce(f64::max)?;
        let most = most.into_iter().flatten().reduce(f64::min)?;
        (most > least).then_some((least, most))
    }

    /// Where it is, as a part of that.
    pub fn part(&self) -> Option<f64> {
        let (least, most) = self.range().filter(|_| !self.blind())?;
        Some(((self.value? - least) / (most - least)).clamp(0.0, 1.0))
    }

    /// How much of that one step is.
    pub fn step_part(&self) -> Option<f64> {
        let (least, most) = self.range()?;
        Some(self.step.filter(|s| *s > 0.0).unwrap_or(1.0) / (most - least))
    }

    /// The step at a part of it.
    pub fn at(&self, part: f64) -> Option<f64> {
        let (least, most) = self.range().filter(|_| !self.blind())?;
        let step = self.step.filter(|s| *s > 0.0).unwrap_or(1.0);
        let all = (most - least) / step;
        let steps = part.clamp(0.0, 1.0) * all;
        // The pointer's place has the few digits of an `f32`.
        let steps = steps + NEAR + steps * 4.0 * f64::from(f32::EPSILON);
        Some(least + steps.min(all + NEAR).floor() * step)
    }

    /// Louder, towards `to`, and by no more than `most` of all there is; by one step at the least. None when that is over a
    /// limit.
    pub fn towards(&self, to: f64, most: f64) -> Option<f64> {
        let (value, (least, end)) = (self.value?, self.range()?);
        let step = self.step.filter(|s| *s > 0.0).unwrap_or(1.0);
        let steps = ((end - least) * most / step + NEAR).floor().max(1.0);
        let to = to.min(value + steps * step);
        self.stepped(value, true).map(|one| to.max(one).min(end))
    }

    pub fn may(&self, up: bool) -> bool {
        self.blind() || self.value.is_some_and(|v| self.stepped(v, up).is_some())
    }

    /// The number as Roon writes it.
    pub fn shown(&self) -> Option<String> {
        let value = (self.value? * 10.0).round() / 10.0;
        let unit = if self.kind.as_deref() == Some("db") {
            " dB"
        } else {
            ""
        };
        // Not "-0".
        Some(format!("{}{unit}", value + 0.0))
    }
}

impl Zone {
    /// What the large button does, as the server calls it; None when it can do nothing.
    pub fn main(&self) -> Option<&'static str> {
        match self.state {
            State::Playing | State::Loading if self.pause => Some("pause"),
            State::Playing | State::Loading => Some("stop"),
            _ => self.play.then_some("play"),
        }
    }

    /// Whether all outputs that can be muted are; None when none can.
    pub fn muted(&self) -> Option<bool> {
        let muted = |o: &Output| o.volume.as_ref()?.muted;
        let mut all = self.outputs.iter().filter_map(muted).peekable();
        all.peek()?;
        Some(all.all(|m| m))
    }

    /// What the server calls that which a hotkey is for, or why it cannot be done now. The server itself decides between
    /// playing and pausing: pressed twice quickly, the second time is the other way.
    pub fn pressed(&self, press: Press) -> Result<&'static str, &'static str> {
        let plays = matches!(self.state, State::Playing | State::Loading);
        match press {
            Press::Play if plays && !self.pause => Ok("stop"),
            Press::Play if plays || self.play => Ok("playpause"),
            Press::Play => Err("没有可以播放的音乐"),
            Press::Previous if self.previous => Ok("previous"),
            Press::Previous => Err("没有上一首"),
            Press::Next if self.next => Ok("next"),
            Press::Next => Err("没有下一首"),
        }
    }
}

/// Every zone there is, in the order the server told them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zones {
    pub all: Vec<Zone>,
}

impl Zones {
    /// Takes in what an answer to the subscription says. A zone that does not read as one is passed over.
    pub fn hear(&mut self, outcome: &str, body: &Value) {
        let list = |key: &str| body[key].as_array().into_iter().flatten();
        if outcome == "Subscribed" {
            self.all = list("zones").filter_map(zone).collect();
        }
        for gone in list("zones_removed").filter_map(Value::as_str) {
            self.all.retain(|z| z.id != gone);
        }
        for new in ["zones_added", "zones_changed"].into_iter().flat_map(list) {
            let Some(new) = zone(new) else { continue };
            match self.all.iter_mut().find(|z| z.id == new.id) {
                Some(old) => *old = new,
                None => self.all.push(new),
            }
        }
        for moved in list("zones_seek_changed") {
            let zone = self.all.iter_mut().find(|z| moved["zone_id"] == *z.id);
            let Some(zone) = zone else { continue };
            zone.left = moved["queue_time_remaining"].as_f64().or(zone.left);
            if let Some(playing) = &mut zone.playing {
                playing.position = moved["seek_position"].as_f64();
            }
        }
    }

    /// The zone an output is in now.
    pub fn with(&self, output: &str) -> Option<&Zone> {
        let has = |z: &&Zone| z.outputs.iter().any(|o| o.id == output);
        self.all.iter().find(has)
    }

    /// The one to take when none was chosen: there is no other, or no other plays.
    pub fn only(&self) -> Option<&Zone> {
        let playing = || self.all.iter().filter(|z| z.state == State::Playing);
        match (self.all.as_slice(), playing().count()) {
            ([zone], _) => Some(zone),
            (_, 1) => playing().next(),
            _ => None,
        }
    }

    pub fn output(&self, id: &str) -> Option<&Output> {
        self.all
            .iter()
            .flat_map(|z| &z.outputs)
            .find(|o| o.id == id)
    }
}

fn zone(value: &Value) -> Option<Zone> {
    let mut zone = Zone::deserialize(value).ok()?;
    zone.name = clean(&zone.name);
    for output in &mut zone.outputs {
        output.name = clean(&output.name);
    }
    if let Some(playing) = &mut zone.playing {
        playing.lines = std::mem::take(&mut playing.lines).cleaned();
    }
    Some(zone)
}

/// A text from elsewhere as one the host draws: one line, no control characters, not endless.
pub fn clean(text: &str) -> String {
    let one_line = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    let short: String = one_line.take(LONGEST).collect();
    short.trim().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn told(id: &str, state: &str) -> Value {
        json!({"zone_id": id, "display_name": format!("Zone {id}"), "state": state, "outputs": [{"output_id": format!("o{id}")}]})
    }

    fn states(zones: &Zones) -> Vec<(&str, State)> {
        zones.all.iter().map(|z| (z.id.as_str(), z.state)).collect()
    }

    #[test]
    fn what_changed_is_taken_in() {
        let mut zones = Zones::default();
        let all = [
            told("1", "playing"),
            told("2", "paused"),
            json!({"no": "id"}),
        ];
        zones.hear("Subscribed", &json!({"zones": all}));
        assert_eq!(
            states(&zones),
            [("1", State::Playing), ("2", State::Paused)]
        );
        let change = json!({
            "zones_removed": ["1"],
            "zones_added": [told("3", "loading")],
            "zones_changed": [told("2", "something new")],
        });
        zones.hear("Changed", &change);
        assert_eq!(
            states(&zones),
            [("2", State::Stopped), ("3", State::Loading)]
        );
        assert_eq!(zones.with("o3").unwrap().id, "3");
        assert_eq!(zones.with("o1"), None);
        zones.hear("Subscribed", &json!({"zones": []}));
        assert_eq!(zones, Zones::default());
    }

    #[test]
    fn what_plays_and_where_it_is() {
        let mut zones = Zones::default();
        let mut zone = told("1", "playing");
        zone["is_pause_allowed"] = json!(true);
        zone["now_playing"] = json!({
            "seek_position": 3, "length": 200, "image_key": "k",
            "three_line": {"line1": " A\u{0}\nB ", "line2": "", "line3": "x".repeat(5000)},
        });
        zones.hear("Subscribed", &json!({"zones": [zone]}));
        let playing = |zones: &Zones| zones.all[0].playing.clone().unwrap();
        let now = playing(&zones);
        assert_eq!((now.position, now.length), (Some(3.0), Some(200.0)));
        assert_eq!(now.lines.line1.unwrap(), "A  B");
        assert_eq!(now.lines.line2, None);
        assert_eq!(now.lines.line3.unwrap().len(), LONGEST);
        assert!(zones.all[0].pause && !zones.all[0].next);
        let moved = |to: Value| json!({"zones_seek_changed": [{"zone_id": "1", "seek_position": to, "queue_time_remaining": 196}, {"zone_id": "9"}]});
        zones.hear("Changed", &moved(json!(4)));
        assert_eq!(playing(&zones).position, Some(4.0));
        assert_eq!(zones.all[0].left, Some(196.0));
        zones.hear("Changed", &moved(Value::Null));
        assert_eq!(playing(&zones).position, None);
    }

    fn volume(kind: &str, min: f64, max: f64, value: f64, step: f64) -> Volume {
        Volume {
            kind: Some(kind.into()),
            min: Some(min),
            max: Some(max),
            value: Some(value),
            step: Some(step),
            ..Volume::default()
        }
    }

    #[test]
    fn a_step_stays_inside_every_limit() {
        let db = volume("db", -80.0, 0.0, -0.5, 0.5);
        assert_eq!(
            (db.stepped(-0.5, true), db.stepped(-0.5, false)),
            (Some(0.0), Some(-1.0))
        );
        assert_eq!(db.shown().unwrap(), "-0.5 dB");
        let top = Volume {
            value: Some(0.0),
            ..db.clone()
        };
        assert!(!top.may(true) && top.may(false));
        for limit in [
            Volume {
                soft_limit: Some(-0.4),
                ..db.clone()
            },
            Volume {
                hard_limit_max: Some(-0.4),
                ..db.clone()
            },
        ] {
            assert!(!limit.may(true) && limit.may(false));
        }
        // Louder than is comfortable already: only down.
        let loud = Volume {
            soft_limit: Some(-20.0),
            ..db.clone()
        };
        assert!(!loud.may(true) && loud.may(false));
        let low = Volume {
            hard_limit_min: Some(-0.9),
            ..db
        };
        assert!(!low.may(false));
        let number = volume("number", 0.0, 100.0, 45.0, 1.0);
        assert_eq!(number.shown().unwrap(), "45");
        assert_eq!(volume("number", 0.0, 9.0, -0.01, 1.0).shown().unwrap(), "0");
    }

    #[test]
    fn a_bar_ends_where_it_is_comfortable() {
        let db = Volume {
            soft_limit: Some(-20.0),
            ..volume("db", -80.0, 0.0, -50.0, 0.5)
        };
        assert_eq!(db.part(), Some(0.5));
        assert_eq!((db.at(1.0), db.at(0.0)), (Some(-20.0), Some(-80.0)));
        assert_eq!(db.at(0.504), Some(-50.0));
        assert_eq!(db.towards(-20.0, 0.05), Some(-47.0));
        assert_eq!(db.towards(-49.5, 0.05), Some(-49.5));
        let value = Some(-21.0);
        let near = Volume {
            value,
            ..db.clone()
        };
        assert_eq!(near.towards(-20.0, 0.05), Some(-20.0));
        // Over it already: the bar is full, and it does not get louder.
        let value = Some(-10.0);
        let over = Volume { value, ..db };
        assert_eq!((over.part(), over.towards(0.0, 0.05)), (Some(1.0), None));
        // Where the pointer is on a bar is not told as exactly.
        for most in [100.0, 1000.0] {
            let volume = volume("number", 0.0, most, 0.0, 1.0);
            for n in 0..=most as u32 {
                let part = f64::from(n as f32 / most as f32);
                assert_eq!(volume.at(part), Some(f64::from(n)));
            }
        }
        // Steps larger than what is allowed at once.
        let coarse = volume("number", 0.0, 10.0, 3.0, 1.0);
        assert_eq!(coarse.towards(9.0, 0.05), Some(4.0));
        assert_eq!(volume("number", 5.0, 5.0, 5.0, 1.0).part(), None);
        assert_eq!(volume("incremental", 0.0, 9.0, 5.0, 1.0).part(), None);
    }

    #[test]
    fn an_output_sleeps_when_all_that_can_sleep_do() {
        let output = |sources: Value| -> Output {
            serde_json::from_value(json!({"output_id": "o", "source_controls": sources})).unwrap()
        };
        let source = |able: bool, status: &str| json!({"supports_standby": able, "status": status});
        assert_eq!(output(json!([])).sleeps(), None);
        assert_eq!(output(json!([source(false, "standby")])).sleeps(), None);
        assert_eq!(
            output(json!([source(true, "indeterminate"), source(false, "x")])).sleeps(),
            Some(false)
        );
        assert_eq!(
            output(json!([source(true, "standby"), source(false, "x")])).sleeps(),
            Some(true)
        );
        assert_eq!(
            output(json!([source(true, "standby"), source(true, "selected")])).sleeps(),
            Some(false)
        );
    }

    #[test]
    fn a_volume_without_numbers_goes_both_ways() {
        let blind: Volume = serde_json::from_value(json!({"type": "incremental"})).unwrap();
        assert!(blind.may(true) && blind.may(false));
        assert_eq!(blind.shown(), None);
        // Any other that does not say where it is stays as it is.
        let unknown: Volume = serde_json::from_value(json!({"type": "number"})).unwrap();
        assert!(!unknown.may(true) && !unknown.may(false));
    }
}
