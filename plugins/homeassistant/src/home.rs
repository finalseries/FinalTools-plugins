//! What is in the house: the entities Home Assistant has, what they are, how they are, and what can be done with them.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use lang::{tr, trf, Text};
use serde_json::{json, Map, Value};

use crate::win::simplified;

/// The attributes something here looks at. A camera or a forecast has many more, and long ones.
const WANTED: [&str; 28] = [
    "friendly_name",
    "device_class",
    "unit_of_measurement",
    "supported_features",
    "brightness",
    "supported_color_modes",
    "color_temp_kelvin",
    "min_color_temp_kelvin",
    "max_color_temp_kelvin",
    "current_position",
    "temperature",
    "current_temperature",
    "target_temp_step",
    "min_temp",
    "max_temp",
    "hvac_modes",
    "hvac_action",
    "percentage",
    "percentage_step",
    "volume_level",
    "is_volume_muted",
    "media_title",
    "media_artist",
    "code_format",
    "code_arm_required",
    "options",
    "last_triggered",
    "current_humidity",
];

pub const UNAVAILABLE: &str = "unavailable";
const UNKNOWN: &str = "unknown";

const TURN_ON: Text = Text::new("开", "Turn On");
const TURN_OFF: Text = Text::new("关", "Turn Off");

/// What an entity is to a person. In the order in which they are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Light,
    Switch,
    Fan,
    Climate,
    Cover,
    Media,
    Lock,
    Alarm,
    Scene,
    Script,
    Button,
    Automation,
    /// On or off, and only to look at.
    Binary,
    Sensor,
    Other,
}

impl Kind {
    pub const ALL: [Kind; 15] = [
        Kind::Light,
        Kind::Switch,
        Kind::Fan,
        Kind::Climate,
        Kind::Cover,
        Kind::Media,
        Kind::Lock,
        Kind::Alarm,
        Kind::Scene,
        Kind::Script,
        Kind::Button,
        Kind::Automation,
        Kind::Binary,
        Kind::Sensor,
        Kind::Other,
    ];

    fn of(domain: &str) -> Kind {
        match domain {
            "light" => Kind::Light,
            "switch" | "input_boolean" | "siren" | "humidifier" => Kind::Switch,
            "fan" => Kind::Fan,
            "climate" => Kind::Climate,
            "cover" => Kind::Cover,
            "media_player" => Kind::Media,
            "lock" => Kind::Lock,
            "alarm_control_panel" => Kind::Alarm,
            "scene" => Kind::Scene,
            "script" => Kind::Script,
            "button" | "input_button" => Kind::Button,
            "automation" => Kind::Automation,
            "binary_sensor" => Kind::Binary,
            "sensor" => Kind::Sensor,
            _ => Kind::Other,
        }
    }

    /// The id, the name, and the name of more than one.
    fn labels(self) -> (&'static str, Text, &'static str) {
        match self {
            Kind::Light => ("light", Text::new("灯", "Light"), "Lights"),
            Kind::Switch => ("switch", Text::new("开关", "Switch"), "Switches"),
            Kind::Fan => ("fan", Text::new("风扇", "Fan"), "Fans"),
            Kind::Climate => ("climate", Text::new("空调", "Climate"), "Climate"),
            Kind::Cover => ("cover", Text::new("窗帘和门", "Cover"), "Covers"),
            Kind::Media => (
                "media",
                Text::new("播放器", "Media player"),
                "Media players",
            ),
            Kind::Lock => ("lock", Text::new("锁", "Lock"), "Locks"),
            Kind::Alarm => ("alarm", Text::new("警报", "Alarm"), "Alarms"),
            Kind::Scene => ("scene", Text::new("场景", "Scene"), "Scenes"),
            Kind::Script => ("script", Text::new("脚本", "Script"), "Scripts"),
            Kind::Button => ("button", Text::new("按钮", "Button"), "Buttons"),
            Kind::Automation => (
                "automation",
                Text::new("自动化", "Automation"),
                "Automations",
            ),
            Kind::Binary => (
                "binary",
                Text::new("门窗和感应", "Binary sensor"),
                "Binary sensors",
            ),
            Kind::Sensor => ("sensor", Text::new("传感器", "Sensor"), "Sensors"),
            Kind::Other => ("other", Text::new("其他", "Other"), "Other"),
        }
    }

    pub fn id(self) -> &'static str {
        self.labels().0
    }

    pub fn name(self) -> &'static str {
        self.labels().1.s()
    }

    /// The name of more than one.
    pub fn names(self) -> &'static str {
        let (_, name, names) = self.labels();
        Text::new(name.both()[0], names).s()
    }

    pub fn of_id(id: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.id() == id)
    }

    /// Something that is started, and has no state to speak of.
    pub fn is_started(self) -> bool {
        matches!(
            self,
            Kind::Scene | Kind::Script | Kind::Button | Kind::Automation
        )
    }

    /// Something in a room that does something.
    pub fn is_device(self) -> bool {
        self <= Kind::Alarm
    }
}

/// Something Home Assistant is asked to do.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub entity: String,
    pub domain: String,
    pub service: &'static str,
    pub data: Value,
    /// What it does, as a button says it.
    pub label: Text,
    /// It lets somebody in: the person is asked once more.
    pub careful: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entity {
    pub id: String,
    pub state: String,
    attributes: Map<String, Value>,
    /// Its own area, or that of its device.
    pub area: Option<String>,
    /// Hidden by the person, or for setting up and for finding faults: not to be seen unless it is looked for.
    pub aside: bool,
    /// Digits after the point.
    precision: Option<usize>,
}

impl Entity {
    fn domain(&self) -> &str {
        self.id.split('.').next().unwrap_or_default()
    }

    pub fn kind(&self) -> Kind {
        Kind::of(self.domain())
    }

    pub fn name(&self) -> &str {
        let name = self.text("friendly_name").trim();
        if name.is_empty() {
            &self.id
        } else {
            name
        }
    }

    pub fn class(&self) -> &str {
        self.text("device_class")
    }

    fn text(&self, name: &str) -> &str {
        self.attributes
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        self.attributes.get(name)?.as_f64()
    }

    fn list(&self, name: &str) -> impl Iterator<Item = &str> {
        let list = self.attributes.get(name).and_then(Value::as_array);
        list.into_iter().flatten().filter_map(Value::as_str)
    }

    fn can(&self, feature: u64) -> bool {
        let all = self.attributes.get("supported_features");
        all.and_then(Value::as_u64).unwrap_or(0) & feature != 0
    }

    pub fn is_there(&self) -> bool {
        self.state != UNAVAILABLE && !self.state.is_empty()
    }

    /// Something that is on, open, playing or unlocked: what stands out in a room.
    pub fn is_on(&self) -> bool {
        match self.kind() {
            Kind::Light | Kind::Switch | Kind::Fan | Kind::Automation | Kind::Binary => {
                self.state == "on"
            }
            Kind::Climate => self.is_there() && !["off", UNKNOWN].contains(&&*self.state),
            Kind::Cover => ["open", "opening", "closing"].contains(&&*self.state),
            Kind::Media => ["playing", "buffering"].contains(&&*self.state),
            Kind::Lock => {
                ["unlocked", "unlocking", "open", "opening", "jammed"].contains(&&*self.state)
            }
            Kind::Alarm => ["triggered", "pending"].contains(&&*self.state),
            Kind::Script => self.state == "on",
            _ => false,
        }
    }

    /// Whether what goes through it is a person or a car, not light.
    pub fn is_door(&self) -> bool {
        ["garage", "gate", "door"].contains(&self.text("device_class"))
    }

    fn call(&self, service: &'static str, label: Text, data: Value) -> Call {
        Call {
            entity: self.id.clone(),
            domain: self.domain().into(),
            service,
            data,
            label,
            careful: false,
        }
    }

    fn plain(&self, service: &'static str, label: Text) -> Call {
        self.call(service, label, json!({}))
    }

    /// What a press on it does. None for what is only looked at, or needs more than a press.
    pub fn press(&self) -> Option<Call> {
        if !self.is_there() {
            return None;
        }
        let on = self.state == "on";
        match self.kind() {
            Kind::Light | Kind::Switch | Kind::Fan if on => Some(self.plain("turn_off", TURN_OFF)),
            Kind::Light | Kind::Switch | Kind::Fan => Some(self.plain("turn_on", TURN_ON)),
            Kind::Climate => match self.state.as_str() {
                "off" if self.can(256) => Some(self.plain("turn_on", TURN_ON)),
                "off" => None,
                _ if self.can(128) => Some(self.plain("turn_off", TURN_OFF)),
                _ => None,
            },
            Kind::Cover => match self.state.as_str() {
                "opening" | "closing" => self.stop(),
                "closed" => self.open(),
                _ => self.close(),
            },
            Kind::Media => match self.state.as_str() {
                "playing" | "buffering" if self.can(1) => {
                    Some(self.plain("media_pause", Text::new("暂停", "Pause")))
                }
                "playing" | "buffering" if self.can(4096) => {
                    Some(self.plain("media_stop", Text::new("停止", "Stop")))
                }
                "off" | "standby" if self.can(128) => Some(self.plain("turn_on", TURN_ON)),
                "paused" | "idle" | "on" if self.can(16384) => {
                    Some(self.plain("media_play", Text::new("播放", "Play")))
                }
                _ => None,
            },
            Kind::Lock if !self.text("code_format").is_empty() => None,
            Kind::Lock => match self.state.as_str() {
                "locked" => Some(Call {
                    careful: true,
                    ..self.plain("unlock", Text::new("开锁", "Unlock"))
                }),
                "unlocked" | "open" | "jammed" => {
                    Some(self.plain("lock", Text::new("上锁", "Lock")))
                }
                _ => None,
            },
            Kind::Scene => Some(self.plain("turn_on", Text::new("启用", "Activate"))),
            Kind::Script => Some(self.plain("turn_on", Text::new("执行", "Run"))),
            Kind::Button => Some(self.plain("press", Text::new("按下", "Press"))),
            Kind::Automation => Some(self.plain("trigger", Text::new("执行", "Run"))),
            Kind::Alarm | Kind::Binary | Kind::Sensor | Kind::Other => None,
        }
    }

    pub fn open(&self) -> Option<Call> {
        let all = self.number("current_position") == Some(100.);
        let can = self.kind() == Kind::Cover && self.is_there() && self.can(1) && !all;
        can.then(|| Call {
            careful: self.is_door(),
            ..self.plain("open_cover", Text::new("打开", "Open"))
        })
    }

    pub fn close(&self) -> Option<Call> {
        let can = self.kind() == Kind::Cover && self.is_there() && self.can(2);
        (can && self.state != "closed")
            .then(|| self.plain("close_cover", Text::new("关上", "Close")))
    }

    pub fn stop(&self) -> Option<Call> {
        let can = self.kind() == Kind::Cover && self.is_there() && self.can(8);
        can.then(|| self.plain("stop_cover", Text::new("停", "Stop")))
    }

    /// An automation that runs by itself, or no longer does.
    pub fn enable(&self) -> Option<Call> {
        let can = self.kind() == Kind::Automation && self.is_there();
        can.then(|| match self.state == "on" {
            true => self.plain("turn_off", Text::new("停用", "Disable")),
            false => self.plain("turn_on", Text::new("启用", "Enable")),
        })
    }

    pub fn previous(&self) -> Option<Call> {
        self.skips(16)
            .then(|| self.plain("media_previous_track", Text::new("上一首", "Previous")))
    }

    pub fn next(&self) -> Option<Call> {
        self.skips(32)
            .then(|| self.plain("media_next_track", Text::new("下一首", "Next")))
    }

    fn skips(&self, feature: u64) -> bool {
        let can = self.kind() == Kind::Media && self.can(feature);
        can && ["playing", "paused", "buffering"].contains(&&*self.state)
    }

    /// What can be set to a number: how bright, how far, how warm, how loud.
    pub fn dials(&self) -> Vec<Dial> {
        if !self.is_there() {
            return Vec::new();
        }
        let whole = |n: f64| n.round() as i32;
        let on = self.state == "on";
        let mut dials = Vec::new();
        match self.kind() {
            Kind::Light => {
                let modes: Vec<&str> = self.list("supported_color_modes").collect();
                if modes.iter().any(|m| !["onoff", UNKNOWN].contains(m)) {
                    let bright = self.number("brightness").filter(|_| on).unwrap_or(0.);
                    // The least there is, is still on.
                    let least = i32::from(bright > 0.);
                    let value = whole(bright / 2.55).max(least);
                    dials.push(Dial::new(What::Brightness, value, 0..=100, 1));
                }
                let range = (
                    self.number("min_color_temp_kelvin"),
                    self.number("max_color_temp_kelvin"),
                );
                if let (true, true, (Some(min), Some(max))) =
                    (on, modes.contains(&"color_temp"), range)
                {
                    // Of a light that shows a colour there is no warmth to tell.
                    let value = self.number("color_temp_kelvin").unwrap_or(min);
                    if min < max {
                        let range = whole(min)..=whole(max);
                        dials.push(Dial::new(What::Warmth, whole(value), range, 50));
                    }
                }
            }
            Kind::Fan if self.can(1) => {
                let value = self.number("percentage").filter(|_| on).unwrap_or(0.);
                let step = self.number("percentage_step").unwrap_or(1.);
                let step = whole(step).clamp(1, 50);
                dials.push(Dial::new(What::Speed, whole(value), 0..=100, step));
            }
            Kind::Cover if self.can(4) && !self.is_door() => {
                if let Some(value) = self.number("current_position") {
                    dials.push(Dial::new(What::Position, whole(value), 0..=100, 1));
                }
            }
            Kind::Media if self.can(4) => {
                if let Some(value) = self.number("volume_level") {
                    dials.push(Dial::new(What::Volume, whole(value * 100.), 0..=100, 1));
                }
            }
            _ => {}
        }
        dials
    }

    pub fn dial(&self, what: What, value: i32) -> Option<Call> {
        let mut dials = self.dials().into_iter();
        let dial = dials.find(|d| d.what == what)?;
        let value = value.clamp(dial.min, dial.max);
        Some(match what {
            What::Brightness if value == 0 => self.plain("turn_off", TURN_OFF),
            What::Brightness => self.call(
                "turn_on",
                Text::new("亮度", "Brightness"),
                json!({"brightness_pct": value}),
            ),
            What::Warmth => self.call(
                "turn_on",
                Text::new("色温", "Color temperature"),
                json!({"color_temp_kelvin": value}),
            ),
            What::Speed => self.call(
                "set_percentage",
                Text::new("风速", "Speed"),
                json!({"percentage": value}),
            ),
            What::Position => self.call(
                "set_cover_position",
                Text::new("位置", "Position"),
                json!({"position": value}),
            ),
            What::Volume => {
                let level = f64::from(value) / 100.;
                self.call(
                    "volume_set",
                    Text::new("音量", "Volume"),
                    json!({"volume_level": level}),
                )
            }
        })
    }

    /// The temperature it is to make, when it is one and not a range.
    pub fn target(&self) -> Option<f64> {
        let can = self.kind() == Kind::Climate && self.is_there() && self.can(1);
        self.number("temperature").filter(|_| can)
    }

    /// The target `steps` warmer, or colder.
    pub fn warmer(&self, steps: i32) -> Option<Call> {
        let step = self.number("target_temp_step").filter(|s| *s > 0.);
        let step = step.unwrap_or(0.5);
        self.heat_to(self.target()? + f64::from(steps) * step)
    }

    fn heat_to(&self, target: f64) -> Option<Call> {
        let now = self.target()?;
        let min = self.number("min_temp").unwrap_or(f64::MIN);
        let max = self.number("max_temp").unwrap_or(f64::MAX);
        // Without what a sum of tenths leaves behind.
        let target = (target.max(min).min(max) * 100.).round() / 100.;
        let data = json!({"temperature": target});
        (target != now)
            .then(|| self.call("set_temperature", Text::new("温度", "Temperature"), data))
    }

    /// The ways it can work, each with its name and whether it is the one.
    pub fn modes(&self) -> Vec<(String, &'static str, bool)> {
        if self.kind() != Kind::Climate || !self.is_there() {
            return Vec::new();
        }
        let modes = self.list("hvac_modes");
        let known = modes.filter_map(|m| Some((m.to_owned(), mode(m)?, m == self.state)));
        known.collect()
    }

    pub fn set_mode(&self, wanted: &str) -> Option<Call> {
        let has = self.modes().iter().any(|(m, _, on)| m == wanted && !on);
        has.then(|| {
            self.call(
                "set_hvac_mode",
                Text::new("模式", "Mode"),
                json!({"hvac_mode": wanted}),
            )
        })
    }

    /// Whether a word in small letters is for what it is, in either language.
    fn is_called(&self, word: &str) -> bool {
        let (_, name, names) = self.kind().labels();
        // What people call those with a technical name, as far as it is known to be one.
        let more = match (self.kind(), self.class()) {
            (Kind::Climate, _) if self.list("hvac_modes").any(|m| m == "cool") => {
                "thermostats air conditioners"
            }
            (Kind::Climate, _) => "thermostats",
            (Kind::Cover, "curtain") => "curtains",
            (Kind::Cover, "blind" | "shade") => "blinds shades",
            (Kind::Cover | Kind::Binary, "door") => "doors",
            (Kind::Cover, "garage") | (Kind::Binary, "garage_door") => "garage doors",
            (Kind::Cover, "gate") => "gates",
            (Kind::Binary, "window") => "windows",
            (Kind::Binary, "motion" | "moving") => "motion",
            _ => "",
        };
        let begins = |own: &str| {
            let first = own.get(..word.len());
            first.is_some_and(|f| f.eq_ignore_ascii_case(word))
        };
        let [zh, _] = name.both();
        zh.contains(word) || names.split(' ').chain(more.split(' ')).any(begins)
    }

    /// How it is, in a word or two.
    pub fn says(&self) -> String {
        match self.state.as_str() {
            UNAVAILABLE => return tr!("离线", "Unavailable").into(),
            UNKNOWN if !self.kind().is_started() => return tr!("未知", "Unknown").into(),
            _ => {}
        }
        let state = self.state.as_str();
        let percent = |name, of: f64| self.number(name).map(|n| format!("{:.0}%", n / of * 100.));
        match self.kind() {
            Kind::Light if state == "on" => {
                let bright = self.number("brightness").filter(|b| *b > 0.);
                let bright = bright.map(|b| format!("{:.0}%", (b / 2.55).max(1.)));
                bright.unwrap_or(tr!("开", "On").into())
            }
            Kind::Fan if state == "on" => {
                percent("percentage", 100.).unwrap_or(tr!("开", "On").into())
            }
            Kind::Light | Kind::Switch | Kind::Fan => {
                on_off(state, tr!("开", "On"), tr!("关", "Off"))
            }
            Kind::Automation => on_off(state, tr!("已启用", "Enabled"), tr!("已停用", "Disabled")),
            Kind::Script if state == "on" => tr!("执行中", "Running").into(),
            Kind::Scene | Kind::Script | Kind::Button => String::new(),
            Kind::Climate => {
                let mode = mode(state).unwrap_or(state).to_owned();
                match self.target().filter(|_| state != "off") {
                    Some(target) => format!("{mode} {}°", short(target)),
                    None => mode,
                }
            }
            Kind::Cover => match (state, percent("current_position", 100.)) {
                ("open", Some(at)) if at != "100%" => trf!("开 {at}", "Open {at}"),
                ("open", _) => tr!("开着", "Open").into(),
                ("closed", _) => tr!("关着", "Closed").into(),
                ("opening", _) => tr!("正在打开", "Opening").into(),
                ("closing", _) => tr!("正在关上", "Closing").into(),
                _ => state.into(),
            },
            Kind::Media => match state {
                "playing" => tr!("播放中", "Playing"),
                "paused" => tr!("已暂停", "Paused"),
                "buffering" => tr!("缓冲中", "Buffering"),
                "idle" | "on" => tr!("空闲", "Idle"),
                "off" | "standby" => tr!("关", "Off"),
                other => other,
            }
            .into(),
            Kind::Lock => match state {
                "locked" => tr!("已上锁", "Locked"),
                "unlocked" => tr!("没锁", "Unlocked"),
                "locking" => tr!("正在上锁", "Locking"),
                "unlocking" => tr!("正在开锁", "Unlocking"),
                "jammed" => tr!("卡住了", "Jammed"),
                "open" => tr!("开着", "Open"),
                "opening" => tr!("正在打开", "Opening"),
                other => other,
            }
            .into(),
            Kind::Alarm => match state {
                "disarmed" => tr!("未布防", "Disarmed"),
                "armed_home" => tr!("在家布防", "Armed home"),
                "armed_away" => tr!("离家布防", "Armed away"),
                "armed_night" => tr!("夜间布防", "Armed night"),
                "armed_vacation" => tr!("度假布防", "Armed vacation"),
                "armed_custom_bypass" => tr!("已布防", "Armed"),
                "arming" => tr!("正在布防", "Arming"),
                "pending" => tr!("等待撤防", "Pending"),
                "disarming" => tr!("正在撤防", "Disarming"),
                "triggered" => tr!("警报响了", "Triggered"),
                other => other,
            }
            .into(),
            Kind::Binary => {
                let (on, off) = match self.text("device_class") {
                    "door" | "window" | "garage_door" | "opening" => {
                        (tr!("开着", "Open"), tr!("关着", "Closed"))
                    }
                    "motion" | "occupancy" | "presence" | "moving" => {
                        (tr!("有动静", "Detected"), tr!("没动静", "Clear"))
                    }
                    "moisture" => (tr!("有水", "Wet"), tr!("没有水", "Dry")),
                    "smoke" | "gas" | "carbon_monoxide" | "tamper" => {
                        (tr!("警报", "Detected"), tr!("正常", "Clear"))
                    }
                    "safety" => (tr!("警报", "Unsafe"), tr!("正常", "Safe")),
                    "problem" => (tr!("有问题", "Problem"), tr!("正常", "OK")),
                    "battery" => (tr!("电量低", "Low"), tr!("正常", "Normal")),
                    "battery_charging" => {
                        (tr!("充电中", "Charging"), tr!("没在充电", "Not charging"))
                    }
                    "connectivity" => (tr!("已连接", "Connected"), tr!("已断开", "Disconnected")),
                    "plug" => (tr!("有电", "Plugged in"), tr!("没电", "Unplugged")),
                    "power" => (tr!("有电", "Power detected"), tr!("没电", "No power")),
                    "lock" => (tr!("没锁", "Unlocked"), tr!("已上锁", "Locked")),
                    "running" => (tr!("运行中", "Running"), tr!("没在运行", "Not running")),
                    "vibration" | "sound" => (tr!("有", "Detected"), tr!("没有", "Clear")),
                    "update" => (
                        tr!("有更新", "Update available"),
                        tr!("已是最新", "Up-to-date"),
                    ),
                    _ => (tr!("是", "On"), tr!("否", "Off")),
                };
                on_off(state, on, off)
            }
            Kind::Sensor | Kind::Other => {
                let unit = self.text("unit_of_measurement");
                let value = match (state.parse::<f64>(), self.precision) {
                    (Ok(value), Some(digits)) => format!("{value:.digits$}"),
                    (Ok(value), None) if !unit.is_empty() => read(value, state),
                    _ => match state {
                        "on" => tr!("开", "On").into(),
                        "off" => tr!("关", "Off").into(),
                        "home" => tr!("在家", "Home").into(),
                        "not_home" => tr!("外出", "Away").into(),
                        other => time(other).unwrap_or(other.into()),
                    },
                };
                match unit {
                    "" => value,
                    "%" | "°" => format!("{value}{unit}"),
                    unit => format!("{value} {unit}"),
                }
            }
        }
    }

    /// What more there is to say: the song, or how warm it is.
    pub fn more(&self) -> Option<String> {
        let here = self.is_there();
        match self.kind() {
            Kind::Media if here && !["off", "standby"].contains(&&*self.state) => {
                let (title, artist) = (self.text("media_title"), self.text("media_artist"));
                match (title, artist) {
                    ("", _) => None,
                    (title, "") => Some(title.into()),
                    (title, artist) => Some(format!("{title} · {artist}")),
                }
            }
            Kind::Climate if here => {
                let now = self.number("current_temperature")?;
                Some(trf!("现在 {}°", "Now {}°", short(now)))
            }
            Kind::Lock if !self.text("code_format").is_empty() => Some(
                tr!(
                    "要密码，请在 Home Assistant 里操作",
                    "Needs a code, so use Home Assistant"
                )
                .into(),
            ),
            _ => None,
        }
    }
}

fn on_off(state: &str, on: &str, off: &str) -> String {
    match state {
        "on" => on,
        "off" => off,
        other => other,
    }
    .into()
}

fn mode(mode: &str) -> Option<&'static str> {
    Some(match mode {
        "off" => tr!("关", "Off"),
        "heat" => tr!("制热", "Heat"),
        "cool" => tr!("制冷", "Cool"),
        "heat_cool" => tr!("冷暖", "Heat/Cool"),
        "auto" => tr!("自动", "Auto"),
        "dry" => tr!("除湿", "Dry"),
        "fan_only" => tr!("送风", "Fan only"),
        _ => return None,
    })
}

/// A number without needless digits: two after the point at most.
pub fn short(number: f64) -> String {
    let text = format!("{number:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.into()
}

/// What a sensor reads, to four digits that count and two after the point at least: a small number is not to be none.
fn read(number: f64, state: &str) -> String {
    let digits = 3. - number.abs().log10().floor();
    let digits = if digits.is_finite() {
        digits.clamp(2., 12.) as usize
    } else {
        2
    };
    let text = format!("{number:.digits$}");
    match text.trim_end_matches('0').trim_end_matches('.') {
        "0" | "-0" if number != 0. => state.into(),
        "-0" => "0".into(),
        text => text.into(),
    }
}

/// A moment as Home Assistant writes it, by the clock of this computer.
fn time(text: &str) -> Option<String> {
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let mark = |at: usize, c: &str| text.get(at..at + 1) == Some(c);
    if !(mark(4, "-") && mark(7, "-") && mark(10, "T") && mark(13, ":")) {
        return None;
    }
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let seconds = number(11, 13)? * 3600 + number(14, 16)? * 60;
    let zone = match text.get(text.len().checked_sub(6)?..)? {
        zone if zone.starts_with(['+', '-']) => {
            let minutes =
                number(text.len() - 5, text.len() - 3)? * 60 + number(text.len() - 2, text.len())?;
            minutes * 60 * if zone.starts_with('-') { -1 } else { 1 }
        }
        _ if text.ends_with('Z') => 0,
        _ => return None,
    };
    // Days since 1970, counted in years that begin in March.
    let year = if month <= 2 { year - 1 } else { year };
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = 365 * year + year / 4 - year / 100 + year / 400 + of_year - 719_468;
    crate::win::clock(days * 86_400 + seconds - zone)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Brightness,
    Warmth,
    Speed,
    Position,
    Volume,
}

impl What {
    pub const ALL: [What; 5] = [
        What::Brightness,
        What::Warmth,
        What::Speed,
        What::Position,
        What::Volume,
    ];

    pub fn name(self) -> &'static str {
        match self {
            What::Brightness => tr!("亮度", "Brightness"),
            What::Warmth => tr!("色温", "Color temperature"),
            What::Speed => tr!("风速", "Speed"),
            What::Position => tr!("打开", "Position"),
            What::Volume => tr!("音量", "Volume"),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            What::Brightness => "brightness",
            What::Warmth => "warmth",
            What::Speed => "speed",
            What::Position => "position",
            What::Volume => "volume",
        }
    }

    pub fn unit(self) -> &'static str {
        if self == What::Warmth {
            "K"
        } else {
            "%"
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dial {
    pub what: What,
    pub value: i32,
    pub min: i32,
    pub max: i32,
    pub step: i32,
}

impl Dial {
    fn new(what: What, value: i32, range: std::ops::RangeInclusive<i32>, step: i32) -> Dial {
        let (min, max) = range.into_inner();
        let value = value.clamp(min, max);
        Dial {
            what,
            value,
            min,
            max,
            step,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Area {
    pub id: String,
    pub name: String,
    /// The sensor the person chose for its temperature.
    temperature: Option<String>,
}

/// What Home Assistant's lists say of an entity.
#[derive(Clone, Debug, Default)]
struct Listed {
    area: Option<String>,
    device: Option<String>,
    aside: bool,
    precision: Option<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Home {
    entities: BTreeMap<String, Entity>,
    listed: HashMap<String, Listed>,
    devices: HashMap<String, String>,
    pub areas: Vec<Area>,
    // The area IDs used to describe every current entity. Callers can edit areas directly.
    settled_ids: Option<Vec<String>>,
    search: Search,
}

// The position is only a hint. Check both inputs on every lookup, even after
// a registry refresh, a change in entity order or a direct edit to areas.
#[derive(Debug, Default)]
struct Search(Mutex<Vec<SearchText>>);

impl Clone for Search {
    fn clone(&self) -> Self {
        Self::default()
    }
}

// One allocation per entry. The five byte lengths delimit six UTF-8 strings.
// On 64-bit Windows the slots and their text together take at most 1.9 MiB.
const SEARCH_SLOTS: usize = 12_288;
const SEARCH_BYTES: u8 = 128;

#[derive(Debug, Default)]
struct SearchText {
    text: Box<str>,
    lengths: [u8; 5],
}

impl SearchText {
    fn new(name: &str, area: &str, keys: &[String; 4]) -> Self {
        let [plain, room, own, full] = keys.each_ref().map(String::as_str);
        let parts = [name, area, plain, room, own];
        let size = parts.iter().map(|s| s.len()).sum::<usize>() + full.len();
        if size > usize::from(SEARCH_BYTES) {
            return Self::default();
        }
        let mut text = String::with_capacity(size);
        text.extend(parts);
        text.push_str(full);
        Self {
            text: text.into_boxed_str(),
            lengths: parts.map(|s| s.len() as u8),
        }
    }

    fn matches(&self, name: &str, area: &str) -> bool {
        let (old_name, rest) = self.text.split_at(usize::from(self.lengths[0]));
        old_name == name && &rest[..usize::from(self.lengths[1])] == area
    }

    fn keys(&self) -> [&str; 4] {
        let mut rest = &*self.text;
        let [_, _, plain, room, own] = self.lengths.map(|len| {
            let (part, tail) = rest.split_at(usize::from(len));
            rest = tail;
            part
        });
        [plain, room, own, rest]
    }
}

impl Home {
    pub fn get(&self, id: &str) -> Option<&Entity> {
        self.entities.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &Entity> {
        self.entities.values()
    }

    /// What an answer to `config/entity_registry/list_for_display` says.
    pub fn list(&mut self, answer: &Value) {
        self.listed.clear();
        for one in answer["entities"].as_array().into_iter().flatten() {
            let text = |name: &str| one[name].as_str().map(str::to_owned);
            let Some(id) = text("ei") else { continue };
            let listed = Listed {
                area: text("ai"),
                device: text("di"),
                aside: one["hb"] == true || !one["ec"].is_null(),
                precision: one["dp"].as_u64().map(|p| p.min(6) as usize),
            };
            self.listed.insert(id, listed);
        }
        self.settle();
    }

    /// Which device is where, from `config/device_registry/list`.
    pub fn place(&mut self, answer: &Value) {
        let devices = answer.as_array().into_iter().flatten();
        let placed = devices.filter_map(|d| {
            let (id, area) = (d["id"].as_str()?, d["area_id"].as_str()?);
            Some((id.into(), area.into()))
        });
        self.devices = placed.collect();
        self.settle();
    }

    /// From `config/area_registry/list`, in the person's order.
    pub fn divide(&mut self, answer: &Value) {
        let areas = answer.as_array().into_iter().flatten();
        let areas = areas.filter_map(|a| {
            Some(Area {
                id: a["area_id"].as_str()?.into(),
                name: a["name"].as_str()?.into(),
                temperature: a["temperature_entity_id"].as_str().map(str::to_owned),
            })
        });
        self.areas = areas.collect();
        // Names and temperature sources are read from areas, never stored on an entity.
        if !self.areas_settled() {
            self.settle();
        }
    }

    fn areas_settled(&self) -> bool {
        self.settled_ids
            .as_ref()
            .is_some_and(|ids| ids.iter().eq(self.areas.iter().map(|area| &area.id)))
    }

    fn settle(&mut self) {
        let mut entities = std::mem::take(&mut self.entities);
        for entity in entities.values_mut() {
            self.describe(entity);
        }
        self.entities = entities;
        // Bound the extra storage even if a caller clears areas. Larger lists always settle.
        let small = self.areas.len() <= 256 && self.areas.iter().all(|a| a.id.len() <= 128);
        self.settled_ids = small.then(|| self.areas.iter().map(|a| a.id.clone()).collect());
    }

    fn describe(&self, entity: &mut Entity) {
        // One that is in the list no more has nothing left of what the list said.
        let empty = Listed::default();
        let listed = self.listed.get(&entity.id).unwrap_or(&empty);
        let device = || self.devices.get(listed.device.as_ref()?).cloned();
        let area = listed.area.clone().or_else(device);
        entity.area = area.filter(|a| self.areas.iter().any(|own| own.id == *a));
        entity.aside = listed.aside;
        entity.precision = listed.precision;
    }

    /// Everything that was there before is gone when the next event has all.
    pub fn clear(&mut self) {
        self.entities.clear();
        self.search = Search::default();
    }

    /// An event of `subscribe_entities`: what is new, what changed and what is gone, all by short names.
    pub fn tell(&mut self, event: &Value) {
        self.apply_event(event);
    }

    /// Whether the event wrote anything we keep. Even a repeated state counts as a write.
    pub(crate) fn apply_event(&mut self, event: &Value) -> bool {
        let mut changed = false;
        let added = event["a"].as_object();
        // A caller could restore the old IDs after we describe an entity with different ones.
        if added.is_some_and(|a| !a.is_empty()) && !self.areas_settled() {
            self.settled_ids = None;
        }
        for (id, new) in added.into_iter().flatten() {
            let mut entity = Entity {
                id: id.clone(),
                state: new["s"].as_str().unwrap_or_default().to_owned(),
                attributes: wanted(&new["a"]).collect(),
                ..Entity::default()
            };
            self.describe(&mut entity);
            self.entities.insert(id.clone(), entity);
            changed = true;
        }
        for (id, change) in event["c"].as_object().into_iter().flatten() {
            let Some(entity) = self.entities.get_mut(id) else {
                continue;
            };
            let new = &change["+"];
            if let Some(state) = new["s"].as_str() {
                state.clone_into(&mut entity.state);
                changed = true;
            }
            for (name, value) in wanted(&new["a"]) {
                entity.attributes.insert(name, value);
                changed = true;
            }
            for gone in change["-"]["a"].as_array().into_iter().flatten() {
                let key = gone.as_str().unwrap_or_default();
                changed |= entity.attributes.remove(key).is_some();
            }
        }
        for id in event["r"].as_array().into_iter().flatten() {
            changed |= self
                .entities
                .remove(id.as_str().unwrap_or_default())
                .is_some();
        }
        changed
    }

    pub fn area(&self, id: &str) -> Option<&Area> {
        self.areas.iter().find(|a| a.id == id)
    }

    /// The name of the area something is in, or nothing.
    pub fn area_of(&self, entity: &Entity) -> &str {
        let area = entity.area.as_ref().and_then(|a| self.area(a));
        area.map_or("", |a| &a.name)
    }

    /// Its name where its area is told beside it: without the area's own.
    pub fn name_in_area<'a>(&self, entity: &'a Entity) -> &'a str {
        let (name, area) = (entity.name(), self.area_of(entity));
        // Either may be in traditional characters.
        let begins = !area.is_empty() && simplified(name).starts_with(&simplified(area));
        Self::without_area(name, area, begins)
    }

    fn without_area<'a>(name: &'a str, area: &str, begins: bool) -> &'a str {
        let end = name.char_indices().nth(area.chars().count());
        let rest = begins.then(|| end.map_or("", |(at, _)| &name[at..]));

        // One language: what may stand between the area and the rest of the name.
        let rest = rest.map(|r| r.trim_start_matches([' ', '-', '的', '·']));

        rest.filter(|r| !r.is_empty()).unwrap_or(name)
    }

    /// What is in an area, or in none, by kind and name; what is offline is last.
    pub fn in_area(&self, area: Option<&str>) -> Vec<&Entity> {
        let own = self.all().filter(|e| !e.aside && e.area.as_deref() == area);
        ordered(own.collect())
    }

    pub fn of_kinds(&self, kinds: &[Kind], aside: bool) -> Vec<&Entity> {
        let own = self.all().filter(|e| aside || !e.aside);
        ordered(own.filter(|e| kinds.contains(&e.kind())).collect())
    }

    /// Everything in the sidebar is drawn together. Count it without sorting each list.
    pub fn overview(&self) -> Overview<'_> {
        let mut overview = Overview::default();
        for entity in self.all().filter(|e| !e.aside) {
            overview.visible += 1;
            let kind = entity.kind();
            overview.started += usize::from(kind.is_started());
            overview.sensors += usize::from(matches!(kind, Kind::Binary | Kind::Sensor));
            let Some(area) = entity.area.as_deref() else {
                overview.nowhere += usize::from(kind.is_device());
                continue;
            };
            match kind {
                Kind::Light if entity.is_on() => {
                    overview.rooms.entry(area).or_default().lights += 1
                }
                Kind::Sensor if entity.text("device_class") == "temperature" => {
                    let room = overview.rooms.entry(area).or_default();
                    // Same first sensor as in ordered(), including entity id order on ties.
                    if room.sensor.is_none_or(|old| order(entity) < order(old)) {
                        room.sensor = Some(entity);
                    }
                }
                _ => {}
            }
        }
        overview
    }

    pub fn count(&self) -> usize {
        self.entities.len()
    }

    fn search_names(&self, entity: &Entity, room: &str) -> [String; 4] {
        let raw = entity.name();
        let lower = raw.to_lowercase();
        let name = simplified(&lower);
        let lower_room = room.to_lowercase();
        let area = simplified(&lower_room);
        // Removing the prefix is case sensitive, even though the search isn't.
        let local = if raw.is_ascii() && room.is_ascii() {
            Self::without_area(raw, room, !room.is_empty() && raw.starts_with(room))
        } else if lower == raw && lower_room == room {
            Self::without_area(raw, room, !room.is_empty() && name.starts_with(&area))
        } else {
            self.name_in_area(entity)
        };
        let own = if local == raw {
            name.clone()
        } else {
            simplified(&local.to_lowercase())
        };
        let full = format!("{area}{own}").replace(' ', "");
        [name, area, own, full]
    }

    /// What `text` may mean, the likeliest first. Every word of it is in the name, the area, the kind or the id.
    pub fn find(&self, text: &str, favorites: &[String], aside: bool) -> Vec<&Entity> {
        let plain = |text: &str| simplified(&text.to_lowercase());
        let text = plain(text.trim());
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        let whole = words.concat();
        let mut found = Vec::new();
        let mut cache = self.search.0.lock().unwrap_or_else(|e| e.into_inner());
        let len = self.count().min(SEARCH_SLOTS);
        let extra = len.saturating_sub(cache.len());
        cache.reserve_exact(extra);
        cache.resize_with(len, SearchText::default);
        let mut slots = cache.iter_mut();
        for entity in self.all() {
            let slot = slots.next();
            if entity.aside && !aside {
                continue;
            }
            let raw = entity.name();
            let room = self.area_of(entity);
            let [name, area, own, full] = match slot {
                Some(entry) if entry.matches(raw, room) => entry.keys().map(Cow::Borrowed),
                slot => {
                    let keys = self.search_names(entity, room);
                    if let Some(slot) = slot {
                        *slot = SearchText::new(raw, room, &keys);
                    }
                    keys.map(Cow::Owned)
                }
            };
            let has = |w: &&str| {
                name.contains(*w)
                    || area.contains(*w)
                    || entity.is_called(w)
                    || entity.id.contains(*w)
            };
            let rank = if name == text || full == whole || own == text {
                0
            } else if name.starts_with(&text) || full.starts_with(&whole) {
                1
            } else if name.contains(&text) || full.contains(&whole) {
                2
            } else if words.iter().all(has) {
                3
            } else {
                continue;
            };
            let idle = entity.press().is_none();
            let other = !favorites.contains(&entity.id);
            found.push(((rank, idle, other, entity.kind(), name), entity));
        }
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found.into_iter().map(|(_, e)| e).collect()
    }

    /// The one that is surely meant, for who has not seen yet what is found: there is no other, or no other of just this name.
    pub fn meant(&self, text: &str, favorites: &[String]) -> Option<&Entity> {
        let found = self.find(text, favorites, false);
        let plain = |text: &str| simplified(&text.trim().to_lowercase());
        let text = plain(text);
        let is_it = |e: &&Entity| plain(e.name()) == text || plain(self.name_in_area(e)) == text;
        match found.as_slice() {
            [only] => Some(*only),
            _ => {
                let mut exact = found.into_iter().filter(is_it);
                exact.next().filter(|_| exact.next().is_none())
            }
        }
    }
}

#[derive(Default)]
struct Room<'a> {
    sensor: Option<&'a Entity>,
    lights: usize,
}

/// Counts and temperatures for one draw. Borrowing the entities keeps this local to one snapshot.
#[derive(Default)]
pub struct Overview<'a> {
    rooms: HashMap<&'a str, Room<'a>>,
    pub visible: usize,
    pub nowhere: usize,
    pub started: usize,
    pub sensors: usize,
}

impl Overview<'_> {
    pub fn lights(&self, area: &str) -> usize {
        self.rooms.get(area).map_or(0, |r| r.lights)
    }

    pub fn glance(&self, home: &Home, area: &Area) -> (Option<String>, usize) {
        let chosen = area.temperature.as_ref().and_then(|t| home.get(t));
        let warm = chosen.or_else(|| self.rooms.get(area.id.as_str())?.sensor);
        let warm = warm.and_then(|e| e.state.parse::<f64>().ok());
        let warm = warm.map(|t| format!("{}°", short((t * 10.).round() / 10.)));
        (warm, self.lights(&area.id))
    }
}

fn order(e: &Entity) -> (bool, Kind, String) {
    (!e.is_there(), e.kind(), e.name().to_lowercase())
}

fn ordered(mut all: Vec<&Entity>) -> Vec<&Entity> {
    // Lowercase each name once. Equal keys keep the entity ID order from Home::all.
    all.sort_by_cached_key(|e| order(e));
    all
}

fn wanted(attributes: &Value) -> impl Iterator<Item = (String, Value)> + '_ {
    let all = attributes.as_object().into_iter().flatten();
    all.filter(|(name, _)| WANTED.contains(&name.as_str()))
        .map(|(name, value)| (name.clone(), value.clone()))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn entity_events_report_writes_to_the_home() {
        let mut home = Home::default();
        assert!(home.apply_event(&json!({"a":{"light.a":{"s":"on"}}})));
        let update = |change| json!({"c":{"light.a":change}});
        assert!(!home.apply_event(&update(json!({"+":{"lu":2,"a":{"signal_strength":-41}}}))));
        assert!(home.apply_event(&update(json!({"+":{"a":{"brightness":42}}}))));
        let remove = update(json!({"-":{"a":["brightness","signal_strength"]}}));
        assert!(home.apply_event(&remove));
        assert!(!home.apply_event(&remove));
        assert!(home.apply_event(&json!({"r":["light.a","light.missing"]})));
        assert_eq!(home.count(), 0);
    }

    pub fn entity(id: &str, state: &str, attributes: Value) -> Entity {
        Entity {
            id: id.into(),
            state: state.into(),
            attributes: attributes.as_object().unwrap().clone(),
            ..Entity::default()
        }
    }

    #[test]
    fn overview_tracks_visible_entities_and_the_first_temperature() {
        let mut home = Home::default();
        home.divide(&json!([
            {"area_id":"a","name":"A"},
            {"area_id":"b","name":"B","temperature_entity_id":"sensor.hidden"}
        ]));
        home.list(&json!({"entities":[
            {"ei":"sensor.a","ai":"a"}, {"ei":"sensor.b","ai":"a"},
            {"ei":"sensor.off","ai":"a"}, {"ei":"sensor.hidden","ai":"a","hb":true},
            {"ei":"light.on","ai":"a"}, {"ei":"light.hidden","ai":"a","hb":true},
            {"ei":"script.hidden","hb":true}
        ]}));
        let sensor = |state: &str, name: &str| {
            json!({"s":state, "a":{
                "friendly_name":name, "device_class":"temperature"
            }})
        };
        home.tell(&json!({"a":{
            "sensor.a":sensor("22","Warm"), "sensor.b":sensor("23","warm"),
            "sensor.off":sensor("unavailable","A"), "sensor.hidden":sensor("24","A"),
            "light.on":{"s":"on"}, "light.hidden":{"s":"on"}, "switch.none":{"s":"off"},
            "scene.go":{"s":"on"}, "script.hidden":{"s":"off"}, "binary_sensor.none":{"s":"on"}
        }}));
        let summary = home.overview();
        assert_eq!(
            (
                summary.visible,
                summary.nowhere,
                summary.started,
                summary.sensors
            ),
            (7, 1, 1, 4)
        );
        assert_eq!(
            summary.glance(&home, &home.areas[0]),
            (Some("22°".into()), 1)
        );
        assert_eq!(
            summary.glance(&home, &home.areas[1]),
            (Some("24°".into()), 0)
        );
        // An explicit sensor wins even if its reading cannot be parsed.
        home.divide(&json!([
            {"area_id":"a","name":"A","temperature_entity_id":"sensor.off"},
            {"area_id":"b","name":"B","temperature_entity_id":"sensor.hidden"}
        ]));
        assert_eq!(home.overview().glance(&home, &home.areas[0]), (None, 1));
        home.tell(&json!({"r":["sensor.off"],"c":{
            "sensor.b":{"+":{"a":{"friendly_name":"Cool"}}}
        }}));
        assert_eq!(
            home.overview().glance(&home, &home.areas[0]),
            (Some("23°".into()), 1)
        );
        home.tell(&json!({"r":["sensor.b"],"c":{"light.on":{"+":{"s":"off"}}}}));
        assert_eq!(
            home.overview().glance(&home, &home.areas[0]),
            (Some("22°".into()), 0)
        );
        home.clear();
        assert_eq!(home.overview().glance(&home, &home.areas[1]), (None, 0));
        home.tell(&json!({"a":{"light.on":{"s":"on"}}}));
        assert_eq!(home.overview().glance(&home, &home.areas[0]), (None, 1));
    }

    #[test]
    fn overview_counts_match_the_lists_even_when_devices_move() {
        let mut home = Home::default();
        home.divide(&json!([{"area_id":"a","name":"A"}]));
        let mut listed = Vec::new();
        for domain in [
            "light",
            "switch",
            "fan",
            "climate",
            "cover",
            "media_player",
            "lock",
            "alarm_control_panel",
            "scene",
            "script",
            "button",
            "automation",
            "binary_sensor",
            "sensor",
            "other",
        ] {
            for i in 0..3 {
                let id = format!("{domain}.{i}");
                listed.push(json!({"ei":id,"di":"device","hb":i == 2}));
                home.tell(&json!({"a":{id:{"s":"on"}}}));
            }
        }
        home.list(&json!({"entities":listed}));
        for devices in [json!([{"id":"device","area_id":"a"}]), json!([])] {
            home.place(&devices);
            let overview = home.overview();
            let visible = home.of_kinds(&Kind::ALL, false);
            assert_eq!(overview.visible, visible.len());
            assert_eq!(home.count(), home.of_kinds(&Kind::ALL, true).len());
            assert_eq!(
                overview.started,
                visible.iter().filter(|e| e.kind().is_started()).count()
            );
            assert_eq!(
                overview.sensors,
                home.of_kinds(&[Kind::Binary, Kind::Sensor], false).len()
            );
            assert_eq!(
                overview.nowhere,
                home.in_area(None)
                    .iter()
                    .filter(|e| e.kind().is_device())
                    .count()
            );
            assert_eq!(
                overview.lights("a"),
                home.in_area(Some("a"))
                    .iter()
                    .filter(|e| e.kind() == Kind::Light && e.is_on())
                    .count()
            );
        }
    }

    fn pressed(id: &str, state: &str, attributes: Value) -> Option<(String, bool)> {
        let call = entity(id, state, attributes).press()?;
        Some((format!("{}.{}", call.domain, call.service), call.careful))
    }

    #[test]
    fn a_press_does_the_opposite_of_what_is() {
        for (id, state, attributes, does) in [
            ("light.a", "on", json!({}), Some("light.turn_off")),
            ("light.a", "off", json!({}), Some("light.turn_on")),
            (
                "input_boolean.a",
                "on",
                json!({}),
                Some("input_boolean.turn_off"),
            ),
            ("light.a", "unavailable", json!({}), None),
            (
                "cover.a",
                "closed",
                json!({"supported_features": 15}),
                Some("cover.open_cover"),
            ),
            (
                "cover.a",
                "open",
                json!({"supported_features": 15}),
                Some("cover.close_cover"),
            ),
            (
                "cover.a",
                "opening",
                json!({"supported_features": 15}),
                Some("cover.stop_cover"),
            ),
            (
                "climate.a",
                "cool",
                json!({"supported_features": 385}),
                Some("climate.turn_off"),
            ),
            ("climate.a", "cool", json!({"supported_features": 1}), None),
            (
                "media_player.a",
                "playing",
                json!({"supported_features": 1}),
                Some("media_player.media_pause"),
            ),
            (
                "media_player.a",
                "paused",
                json!({"supported_features": 16384}),
                Some("media_player.media_play"),
            ),
            ("scene.a", "unknown", json!({}), Some("scene.turn_on")),
            ("button.a", "unknown", json!({}), Some("button.press")),
            ("automation.a", "on", json!({}), Some("automation.trigger")),
            ("sensor.a", "on", json!({}), None),
            ("alarm_control_panel.a", "armed_away", json!({}), None),
        ] {
            let does = does.map(|d| (d.to_owned(), false));
            assert_eq!(pressed(id, state, attributes), does, "{id} {state}");
        }
    }

    #[test]
    fn what_lets_somebody_in_is_asked_about_and_what_shuts_is_not() {
        let door = |class| json!({"supported_features": 3, "device_class": class});
        for (id, state, attributes, careful) in [
            ("lock.a", "locked", json!({}), true),
            ("lock.a", "unlocked", json!({}), false),
            ("cover.a", "closed", door("garage"), true),
            ("cover.a", "closed", door("gate"), true),
            ("cover.a", "open", door("garage"), false),
            ("cover.a", "closed", door("curtain"), false),
        ] {
            let (_, is) = pressed(id, state, attributes).unwrap();
            assert_eq!(is, careful, "{id} {state}");
        }
        // A slider has nobody to ask.
        let garage =
            json!({"supported_features": 15, "device_class": "garage", "current_position": 0});
        assert_eq!(entity("cover.a", "closed", garage).dials(), []);
        assert_eq!(
            pressed("lock.a", "locked", json!({"code_format": "^\\d+$"})),
            None
        );
    }

    #[test]
    fn a_light_is_set_by_what_it_can() {
        let can = json!({"supported_color_modes": ["color_temp"], "brightness": 128,
            "min_color_temp_kelvin": 2000, "max_color_temp_kelvin": 6500, "color_temp_kelvin": 3000});
        let light = entity("light.a", "on", can.clone());
        let dials: Vec<_> = light.dials().iter().map(|d| (d.what, d.value)).collect();
        assert_eq!(dials, [(What::Brightness, 50), (What::Warmth, 3000)]);
        let data = |call: Option<Call>| call.map(|c| (c.service, c.data));
        let half = light.dial(What::Brightness, 30);
        assert_eq!(data(half), Some(("turn_on", json!({"brightness_pct": 30}))));
        assert_eq!(
            data(light.dial(What::Brightness, 0)),
            Some(("turn_off", json!({})))
        );
        let most = light.dial(What::Warmth, 99_999).unwrap();
        assert_eq!(most.data, json!({"color_temp_kelvin": 6500}));
        // One that is off can be set, and shines then; its warmth waits until it does.
        assert_eq!(entity("light.a", "off", can).dials().len(), 1);
        let plain = json!({"supported_color_modes": ["onoff"]});
        assert_eq!(entity("light.a", "on", plain).dials(), []);
        assert_eq!(light.says(), "50%");
    }

    #[test]
    fn a_climate_is_set_within_its_limits() {
        let has = json!({"supported_features": 385, "temperature": 24, "target_temp_step": 0.5,
            "min_temp": 16, "max_temp": 24.5, "current_temperature": 26.3,
            "hvac_modes": ["off", "cool", "heat", "strange"]});
        let climate = entity("climate.a", "cool", has);
        assert_eq!(
            (climate.says(), climate.more()),
            ("制冷 24°".into(), Some("现在 26.3°".into()))
        );
        assert_eq!(
            climate.warmer(1).unwrap().data,
            json!({"temperature": 24.5})
        );
        assert_eq!(
            climate.warmer(5).unwrap().data,
            json!({"temperature": 24.5})
        );
        assert_eq!(
            climate.warmer(-1).unwrap().data,
            json!({"temperature": 23.5})
        );
        let modes: Vec<_> = climate.modes().into_iter().map(|m| (m.1, m.2)).collect();
        assert_eq!(
            modes,
            [
                (tr!("关", "Off"), false),
                (tr!("制冷", "Cool"), true),
                (tr!("制热", "Heat"), false)
            ]
        );
        assert!(climate.set_mode("cool").is_none() && climate.set_mode("dry").is_none());
        assert_eq!(
            climate.set_mode("heat").unwrap().data,
            json!({"hvac_mode": "heat"})
        );
    }

    #[test]
    fn a_state_is_said_in_words() {
        for (id, state, attributes, says) in [
            (
                "sensor.a",
                "24.50",
                json!({"unit_of_measurement": "°C"}),
                "24.5 °C",
            ),
            (
                "sensor.a",
                "0.001",
                json!({"unit_of_measurement": "A"}),
                "0.001 A",
            ),
            (
                "sensor.a",
                "-0.012345",
                json!({"unit_of_measurement": "A"}),
                "-0.01235 A",
            ),
            (
                "sensor.a",
                "1e-20",
                json!({"unit_of_measurement": "A"}),
                "1e-20 A",
            ),
            (
                "sensor.a",
                "0.0",
                json!({"unit_of_measurement": "A"}),
                "0 A",
            ),
            (
                "sensor.a",
                "21.400000000000002",
                json!({"unit_of_measurement": "°C"}),
                "21.4 °C",
            ),
            (
                "sensor.a",
                "1234.5678",
                json!({"unit_of_measurement": "kWh"}),
                "1234.57 kWh",
            ),
            ("sensor.a", "52", json!({"unit_of_measurement": "%"}), "52%"),
            ("sensor.a", "007", json!({}), "007"),
            ("sensor.a", "unknown", json!({}), tr!("未知", "Unknown")),
            (
                "binary_sensor.a",
                "on",
                json!({"device_class": "door"}),
                tr!("开着", "Open"),
            ),
            (
                "binary_sensor.a",
                "off",
                json!({"device_class": "moisture"}),
                "没有水",
            ),
            ("cover.a", "open", json!({"current_position": 60}), "开 60%"),
            (
                "cover.a",
                "open",
                json!({"current_position": 100}),
                tr!("开着", "Open"),
            ),
            ("scene.a", "2026-12-25T00:00:00+00:00", json!({}), ""),
            ("person.a", "not_home", json!({}), tr!("外出", "Away")),
            (
                "lock.a",
                "unavailable",
                json!({}),
                tr!("离线", "Unavailable"),
            ),
        ] {
            assert_eq!(entity(id, state, attributes).says(), says, "{id} {state}");
        }
        let mut exact = entity("sensor.a", "3.14159", json!({"unit_of_measurement": "V"}));
        exact.precision = Some(1);
        assert_eq!(exact.says(), "3.1 V");
    }

    #[test]
    fn every_state_and_every_button_is_in_english_too() {
        let states = [
            "on",
            "off",
            "unavailable",
            "unknown",
            "open",
            "closed",
            "opening",
            "closing",
            "playing",
            "paused",
            "buffering",
            "idle",
            "standby",
            "locked",
            "unlocked",
            "locking",
            "unlocking",
            "jammed",
            "disarmed",
            "armed_home",
            "armed_away",
            "armed_night",
            "armed_vacation",
            "armed_custom_bypass",
            "arming",
            "pending",
            "disarming",
            "triggered",
            "heat",
            "cool",
            "heat_cool",
            "auto",
            "dry",
            "fan_only",
            "home",
            "not_home",
            "2026-12-25T08:30:00+00:00",
        ];
        let classes = [
            "",
            "door",
            "motion",
            "moisture",
            "smoke",
            "safety",
            "problem",
            "battery",
            "battery_charging",
            "connectivity",
            "plug",
            "power",
            "lock",
            "running",
            "sound",
            "update",
        ];
        let domains = [
            "light",
            "switch",
            "fan",
            "climate",
            "cover",
            "media_player",
            "lock",
            "alarm_control_panel",
            "scene",
            "script",
            "button",
            "automation",
            "binary_sensor",
            "sensor",
            "weather",
        ];
        lang::with(lang::Lang::En, || {
            for (domain, state) in domains.iter().flat_map(|d| states.map(|s| (*d, s))) {
                for class in classes {
                    let has = json!({"supported_features": 0xffff, "device_class": class,
                        "temperature": 20, "current_temperature": 21.5, "percentage": 40,
                        "current_position": 30, "volume_level": 0.5, "brightness": 100,
                        "supported_color_modes": ["brightness"], "friendly_name": "x",
                        "hvac_modes": ["off", "heat", "cool", "heat_cool", "auto", "dry", "fan_only"]});
                    let one = entity(&format!("{domain}.a"), state, has);
                    let acts = [
                        one.press(),
                        one.open(),
                        one.close(),
                        one.stop(),
                        one.enable(),
                        one.next(),
                        one.previous(),
                    ];
                    let mut all = vec![one.says(), one.more().unwrap_or_default()];
                    all.extend(acts.into_iter().flatten().map(|c| c.label.to_string()));
                    all.extend(one.dials().iter().map(|d| d.what.name().to_string()));
                    all.extend(one.modes().iter().map(|m| m.1.to_string()));
                    all.extend([one.kind().name().into(), one.kind().names().into()]);
                    for text in all {
                        assert!(
                            !lang::has_chinese(&text),
                            "{domain} {state} {class}: {text}"
                        );
                    }
                }
            }
            let code = entity("lock.a", "locked", json!({"code_format": "x"}));
            assert!(!lang::has_chinese(&code.more().unwrap()));
            let cool = json!({"supported_features": 1, "temperature": 24});
            assert_eq!(entity("climate.a", "cool", cool).says(), "Cool 24°");
            let at = crate::win::clock(1_709_164_800).unwrap();
            assert!(at.starts_with("Feb 2"), "{at}");
        });
    }

    #[test]
    fn a_kind_is_found_by_its_name_in_either_language() {
        let mut home = Home::default();
        home.tell(&json!({"a": {
            "light.a": {"s": "on", "a": {"friendly_name": "Ada"}},
            "cover.b": {"s": "open", "a": {"friendly_name": "Bea", "device_class": "curtain"}},
            "cover.c": {"s": "open", "a": {"friendly_name": "Cy", "device_class": "garage"}},
            "binary_sensor.d": {"s": "on", "a": {"friendly_name": "Dot", "device_class": "motion"}},
            "binary_sensor.e": {"s": "on", "a": {"friendly_name": "Eve", "device_class": "battery"}},
            "binary_sensor.f": {"s": "on", "a": {"friendly_name": "Fay", "device_class": "window"}},
            "climate.g": {"s": "off", "a": {"friendly_name": "Gus", "hvac_modes": ["off", "heat"]}},
        }}));
        for lang in [lang::Lang::Zh, lang::Lang::En] {
            lang::with(lang, || {
                for (text, found) in [
                    ("灯", &["light.a"][..]),
                    ("lights", &["light.a"]),
                    ("Lights ada", &["light.a"]),
                    ("窗帘", &["cover.b", "cover.c"]),
                    ("covers", &["cover.b", "cover.c"]),
                    ("curtains", &["cover.b"]),
                    ("doors", &["cover.c"]),
                    // Only what it is for, not every sensor that is on or off.
                    ("motion", &["binary_sensor.d"]),
                    ("windows", &["binary_sensor.f"]),
                    ("thermostat", &["climate.g"]),
                    ("conditioner", &[]),
                ] {
                    assert_eq!(ids(home.find(text, &[], false)), found, "{text}");
                }
            });
        }
    }

    #[test]
    fn a_moment_is_told_by_this_computers_clock() {
        let at = |text| time(text);
        let local = crate::win::clock(1_798_187_400).unwrap();
        assert_eq!(at("2026-12-25T08:30:00+00:00").unwrap(), local);
        assert_eq!(at("2026-12-25T16:30:00.123+08:00").unwrap(), local);
        assert_eq!(
            at("2024-02-29T00:00:00Z").unwrap(),
            crate::win::clock(1_709_164_800).unwrap()
        );
        for no in [
            "",
            "2026-12-25",
            "2026-12-25T08:30",
            "hello, this is a text",
        ] {
            assert_eq!(at(no), None);
        }
    }

    pub fn house() -> Home {
        let mut home = Home::default();
        home.tell(&json!({"a": {
            "light.main": {"s": "on", "a": {"friendly_name": "客厅主灯", "brightness": 255,
                "supported_color_modes": ["brightness"], "effect_list": ["x"]}},
            "light.bed": {"s": "off", "a": {"friendly_name": "床头灯"}},
            "sensor.warm": {"s": "24.46", "a": {"friendly_name": "客厅 温度", "device_class": "temperature",
                "unit_of_measurement": "°C"}},
            "sensor.signal": {"s": "-60", "a": {"friendly_name": "客厅主灯 信号"}},
            "scene.film": {"s": "unknown", "a": {"friendly_name": "看电影"}},
        }}));
        home.list(&json!({"entities": [
            {"ei": "light.main", "di": "d1"},
            {"ei": "light.bed", "ai": "bedroom", "di": "d1"},
            {"ei": "sensor.warm", "ai": "living", "dp": 1},
            {"ei": "sensor.signal", "di": "d1", "ec": 1},
            {"ei": "scene.film", "ai": "gone"},
        ]}));
        home.place(&json!([{"id": "d1", "area_id": "living"}, {"id": "d2", "area_id": null}]));
        home.divide(
            &json!([{"area_id": "living", "name": "客厅"}, {"area_id": "bedroom", "name": "卧室"}]),
        );
        home
    }

    fn ids(all: Vec<&Entity>) -> Vec<&str> {
        all.into_iter().map(|e| e.id.as_str()).collect()
    }

    #[test]
    fn each_is_in_its_own_area_or_its_devices() {
        let home = house();
        assert_eq!(
            ids(home.in_area(Some("living"))),
            ["light.main", "sensor.warm"]
        );
        assert_eq!(ids(home.in_area(Some("bedroom"))), ["light.bed"]);
        assert_eq!(ids(home.in_area(None)), ["scene.film"]);
        assert_eq!(
            home.overview().glance(&home, &home.areas[0]),
            (Some("24.5°".into()), 1)
        );
        assert_eq!(home.overview().glance(&home, &home.areas[1]), (None, 0));
        let warm = home.get("sensor.warm").unwrap();
        assert_eq!(
            (home.name_in_area(warm), warm.says()),
            ("温度", "24.5 °C".into())
        );
        assert!(!home
            .get("light.main")
            .unwrap()
            .attributes
            .contains_key("effect_list"));
    }

    #[test]
    fn area_replies_repair_membership_after_direct_edits() {
        let mut home = house();
        home.areas[0].id = "gone".into();
        home.divide(&json!([
            {"area_id":"gone","name":"New"}, {"area_id":"bedroom","name":"Bed"}
        ]));
        assert_eq!(home.get("light.main").unwrap().area, None);
        assert_eq!(ids(home.in_area(Some("gone"))), ["scene.film"]);

        home.areas.clear();
        home.divide(&json!([]));
        assert_eq!(home.get("scene.film").unwrap().area, None);
    }

    #[test]
    fn restoring_area_ids_cannot_hide_an_intervening_insertion() {
        let mut home = Home::default();
        let rooms = json!([{"area_id":"a","name":"Room"}]);
        home.list(&json!({"entities":[{"ei":"light.a","ai":"a"},{"ei":"light.b","ai":"b"}]}));
        home.divide(&rooms);
        home.tell(&json!({"a":{"light.a":{"s":"on"}}}));
        home.areas[0].id = "b".into();
        home.tell(&json!({"a":{"light.b":{"s":"on"}}}));
        assert_eq!(ids(home.in_area(Some("b"))), ["light.b"]);
        home.areas[0].id = "a".into();
        let mut copy = home.clone();
        copy.divide(&rooms);
        assert_eq!(copy.get("light.b").unwrap().area, None);
        assert_eq!(ids(copy.in_area(Some("a"))), ["light.a"]);
        assert_eq!(ids(home.in_area(Some("b"))), ["light.b"]);
    }

    #[test]
    fn registry_updates_use_the_current_area_ids() {
        let mut home = house();
        let rooms = json!([{"area_id":"living","name":"Hall"},{"area_id":"bedroom","name":"Bed"}]);
        home.areas[0].id = "other".into();
        home.place(&json!([{"id":"d1","area_id":"other"}]));
        assert_eq!(
            home.get("light.main").unwrap().area.as_deref(),
            Some("other")
        );
        home.divide(&rooms);
        assert_eq!(home.get("light.main").unwrap().area, None);

        home.areas.clear();
        home.list(&json!({"entities":[{"ei":"light.main","ai":"living"}]}));
        assert_eq!(home.get("light.main").unwrap().area, None);
        home.divide(&rooms);
        assert_eq!(home.area_of(home.get("light.main").unwrap()), "Hall");
    }

    #[test]
    fn area_replies_replace_metadata_and_skip_caching_oversized_ids() {
        let mut home = house();
        home.divide(&json!([
            {"area_id":"living","name":"Hall","temperature_entity_id":"sensor.warm"},
            {"area_id":"bedroom","name":"Bed"}
        ]));
        assert_eq!(home.area_of(home.get("light.main").unwrap()), "Hall");
        assert_eq!(home.areas[0].temperature.as_deref(), Some("sensor.warm"));
        assert!(home.areas_settled());

        let long = "a".repeat(129);
        home.list(&json!({"entities":[{"ei":"light.main","ai":long}]}));
        home.divide(&json!([{"area_id":long,"name":"Large"}]));
        assert_eq!(home.area_of(home.get("light.main").unwrap()), "Large");
        assert!(home.settled_ids.is_none());
    }

    #[test]
    fn what_the_list_names_no_more_is_in_no_area_and_not_aside() {
        let mut home = house();
        home.list(&json!({"entities": []}));
        for id in ["sensor.warm", "sensor.signal"] {
            let one = home.get(id).unwrap();
            assert_eq!(
                (home.area_of(one), one.aside, one.precision),
                ("", false, None)
            );
        }
    }

    #[test]
    fn a_change_changes_only_what_it_says() {
        let mut home = house();
        home.tell(
            &json!({"c": {"light.main": {"+": {"s": "off", "lc": 2.0}, "-": {"a": ["brightness"]}},
            "light.none": {"+": {"s": "on"}}}, "r": ["scene.film"]}),
        );
        let main = home.get("light.main").unwrap();
        assert_eq!(
            (main.says(), main.name()),
            (tr!("关", "Off").into(), "客厅主灯")
        );
        assert_eq!(main.number("brightness"), None);
        assert_eq!(home.all().count(), 4);
        home.tell(&json!({"c": {"light.main": {"+": {"a": {"brightness": 26}}}}}));
        assert_eq!(
            home.get("light.main").unwrap().number("brightness"),
            Some(26.)
        );
    }

    #[test]
    fn the_likeliest_is_found_first() {
        let home = house();
        let find = |text| ids(home.find(text, &[], false));
        assert_eq!(find("客厅"), ["light.main", "sensor.warm"]);
        assert_eq!(
            find("卧室床头灯"),
            ["light.bed"],
            "though its name has no area"
        );
        assert_eq!(find("温度 客厅"), ["sensor.warm"]);
        assert_eq!(find("灯"), ["light.main", "light.bed"]);
        assert_eq!(
            ids(home.find("灯", &["light.bed".into()], false))[0],
            "light.bed"
        );
        assert_eq!(find("信号"), [""; 0]);
        assert_eq!(ids(home.find("信号", &[], true)), ["sensor.signal"]);
        assert_eq!(find("  "), [""; 0]);
    }

    #[test]
    fn search_rechecks_the_name_and_room_at_each_position() {
        let mut home = house();
        assert_eq!(ids(home.find("卧室床头灯", &[], false)), ["light.bed"]);
        home.areas[1].name = "書房".into();
        assert!(home.find("卧室床头灯", &[], false).is_empty());
        assert_eq!(ids(home.find("书房床头灯", &[], false)), ["light.bed"]);
        home.tell(&json!({"c":{"light.bed":{"+":{"a":{"friendly_name":"書房 · 的-燈"}}}}}));
        assert_eq!(ids(home.find("书房灯", &[], false)), ["light.bed"]);
        assert!(home.find("床头", &[], false).is_empty());
        home.tell(&json!({"c":{"light.bed":{"-":{"a":["friendly_name"]}}}}));
        assert_eq!(ids(home.find("书房light.bed", &[], false)), ["light.bed"]);
        home.list(&json!({"entities":[{"ei":"light.bed","di":"d1"}]}));
        assert_eq!(ids(home.find("客厅light.bed", &[], false)), ["light.bed"]);
        home.place(&json!([{"id":"d1","area_id":"bedroom"}]));
        assert!(home.find("客厅light.bed", &[], false).is_empty());
        home.tell(
            &json!({"a":{"light.a":{"s":"on","a":{"friendly_name":"新燈"}}},"r":["light.bed"]}),
        );
        assert_eq!(ids(home.find("新灯", &[], false)), ["light.a"]);
        assert!(home.find("书房light.bed", &[], false).is_empty());
        home.clear();
        assert!(home.search.0.lock().unwrap().is_empty());
        home.tell(&json!({"a":{"light.a":{"s":"off","a":{"friendly_name":"門口"}}}}));
        assert!(home.meant("新灯", &[]).is_none());
        assert_eq!(home.meant("门口", &[]).unwrap().id, "light.a");
    }

    #[test]
    fn search_ranks_current_actions_and_keeps_prefix_case() {
        let mut home = Home::default();
        home.divide(&json!([{"area_id":"a","name":"Room"}]));
        home.list(&json!({"entities":[{"ei":"light.a","ai":"a"},{"ei":"light.b","ai":"a"}]}));
        home.tell(&json!({"a":{
            "light.a":{"s":"on","a":{"friendly_name":"room Lamp"}},
            "light.b":{"s":"unavailable","a":{"friendly_name":"room Lamp"}}
        }}));
        let fav = ["light.b".to_owned()];
        assert_eq!(
            ids(home.find("roomroomlamp", &fav, false)),
            ["light.a", "light.b"]
        );
        home.tell(&json!({"c":{"light.b":{"+":{"s":"on"}}}}));
        assert_eq!(
            ids(home.find("roomroomlamp", &fav, false)),
            ["light.b", "light.a"]
        );
        assert_eq!(
            ids(home.find("roomroomlamp", &[], false)),
            ["light.a", "light.b"]
        );
        home.divide(&json!([{"area_id":"a","name":"room"}]));
        assert!(home.find("roomroomlamp", &[], false).is_empty());
    }

    #[test]
    fn search_limits_storage_without_limiting_matches() {
        let mut home = Home::default();
        let long = "燈".repeat(usize::from(SEARCH_BYTES));
        for i in 0..=SEARCH_SLOTS {
            let id = format!("sensor.{i:05}");
            let name = if i == 0 { long.as_str() } else { "燈" };
            home.entities
                .insert(id.clone(), entity(&id, "1", json!({"friendly_name":name})));
        }
        assert!(home.find(" ", &[], true).is_empty());
        assert_eq!(home.search.0.lock().unwrap().capacity(), 0);
        for _ in 0..2 {
            assert_eq!(home.find("灯", &[], true).len(), SEARCH_SLOTS + 1);
            assert_eq!(ids(home.find(&long, &[], true)), ["sensor.00000"]);
        }
        let cache = home.search.0.lock().unwrap();
        assert_eq!(cache.len(), SEARCH_SLOTS);
        assert!(cache[0].text.is_empty());
        assert!(!cache[1].text.is_empty());
        assert!(
            cache.capacity() * (std::mem::size_of::<SearchText>() + usize::from(SEARCH_BYTES))
                <= 2 * 1024 * 1024
        );
    }

    #[test]
    fn a_room_in_simplified_characters_has_its_things_in_traditional_ones() {
        let mut home = Home::default();
        home.divide(&json!([{"area_id": "l", "name": "客厅"}]));
        home.list(
            &json!({"entities": [{"ei": "light.a", "ai": "l"}, {"ei": "light.b", "ai": "l"}]}),
        );
        home.tell(&json!({"a": {
            "light.a": {"s": "unavailable", "a": {"friendly_name": "客廳 A"}},
            "light.b": {"s": "on", "a": {"friendly_name": "客廳燈"}},
        }}));
        let name = |e: &Entity| home.name_in_area(e).to_owned();
        assert_eq!(name(home.get("light.b").unwrap()), "燈");
        for text in ["客厅灯", "客廳燈", "客厅 灯", "燈"] {
            assert_eq!(home.find(text, &[], false)[0].id, "light.b", "{text}");
        }
        let all = home.in_area(Some("l"));
        assert_eq!(all[1].id, "light.a", "which is offline");
    }
}
