//! A Home Assistant for the tests, on this computer: it signs people in, tells its states and does what it is asked.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};

use homeassistant::address::Address;
use homeassistant::http::{asked, head, value};
use homeassistant::kept::{Account, Key};
use homeassistant::socket::{accept, frame, url_base64};
use lang::tr;
use serde_json::{json, Value};

pub const CODE: &str = "the code";
pub const REFRESH: &str = "the refresh token";
pub const ACCESS: &str = "the access token";
pub const MADE: &str = "a token the person made";

#[derive(Default)]
pub struct State {
    /// Knows PKCE, as versions from 2026 on do.
    pub modern: bool,
    /// The sum of the secret that is to come with the code.
    pub challenge: Option<String>,
    pub signed_out: bool,
    /// Another token the person made.
    pub made: Option<String>,
    /// Answers every question that is no WebSocket with this.
    pub broken: Option<u16>,
    /// Each entity as `get_states` has it.
    pub states: BTreeMap<String, Value>,
    pub entities: Value,
    pub devices: Value,
    pub areas: Value,
    /// Every `call_service`, and every sentence for Assist.
    pub calls: Vec<Value>,
    /// What the next calls are answered with instead of being done.
    pub refuses: Option<String>,
    /// Calls get no answer.
    pub mute: bool,
    /// Refuses to tell its states.
    pub secretive: bool,
    /// Says nothing more on the connections there are, as one whose cable was pulled.
    pub deaf: bool,
    /// The connections that listen, with the number of their subscription.
    listeners: Vec<(TcpStream, u64)>,
    pub connections: usize,
}

#[derive(Clone)]
pub struct House {
    pub address: Address,
    state: Arc<Mutex<State>>,
}

#[allow(clippy::new_without_default)]
impl House {
    pub fn new() -> House {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = State {
            modern: true,
            entities: json!([]),
            devices: json!([]),
            areas: json!([]),
            ..State::default()
        };
        let house = House {
            address: Address::read(&format!("127.0.0.1:{port}")).unwrap(),
            state: Arc::new(Mutex::new(state)),
        };
        let own = house.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let own = own.clone();
                std::thread::spawn(move || own.serve(stream));
            }
        });
        house
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub fn account(&self) -> Account {
        let client = "http://127.0.0.1:1/".into();
        let token = REFRESH.into();
        Account {
            address: self.address.clone(),
            key: Key::Refresh { token, client },
        }
    }

    /// Puts an entity there, or changes it, and tells everybody who listens.
    pub fn set(&self, id: &str, state: &str, attributes: Value) {
        let new = json!({"entity_id": id, "state": state, "attributes": attributes});
        self.state().states.insert(id.into(), new);
        self.tell(json!({"a": {id: {"s": state, "a": attributes, "c": "x", "lc": 1.5}}}));
    }

    /// An event of the subscription to all who have one.
    pub fn tell(&self, event: Value) {
        let mut state = self.state();
        state.listeners.retain_mut(|(stream, id)| {
            let message = json!({"id": id, "type": "event", "event": event});
            say(stream, &message).is_ok()
        });
    }

    /// The sign of life of the WebSocket itself, as Home Assistant sends it every minute.
    pub fn ping(&self) {
        for (stream, _) in &mut self.state().listeners {
            stream.write_all(&frame(9, b"", None)).unwrap();
        }
    }

    /// Ends every connection, as a restart does.
    pub fn hang_up(&self) {
        for (stream, _) in std::mem::take(&mut self.state().listeners) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn serve(&self, stream: TcpStream) {
        let mut from = BufReader::new(stream.try_clone().unwrap());
        let Ok(head) = head(&mut from) else { return };
        let path = head[0].split(' ').nth(1).unwrap().to_owned();
        if path == "/api/websocket" {
            return self.socket(stream, from, &head);
        }
        let length = value(&head, "content-length").map_or(0, |l| l.parse().unwrap());
        let mut body = vec![0; length];
        from.read_exact(&mut body).unwrap();
        let body = String::from_utf8(body).unwrap();
        let (status, answer) = self.answer(&path, &body);
        // In pieces, as a server before it may send it.
        let mut stream = stream;
        let answer = answer.to_string();
        let _ = write!(
            stream,
            "HTTP/1.1 {status} X\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{answer}\r\n0\r\n\r\n",
            answer.len()
        );
    }

    fn answer(&self, path: &str, body: &str) -> (u16, Value) {
        let mut state = self.state();
        if let Some(status) = state.broken {
            return (status, json!({}));
        }
        let form = |name: &str| asked(body, name);
        match path {
            "/.well-known/oauth-authorization-server" if state.modern => {
                (200, json!({"code_challenge_methods_supported": ["S256"]}))
            }
            "/auth/token" if form("action").as_deref() == Some("revoke") => {
                state.signed_out |= form("token").as_deref() == Some(REFRESH);
                (200, json!({}))
            }
            "/auth/token" => match form("grant_type").as_deref() {
                Some("authorization_code") => {
                    let sum = form("code_verifier").map(|s| {
                        let sum = ring::digest::digest(&ring::digest::SHA256, s.as_bytes());
                        url_base64(sum.as_ref())
                    });
                    // Home Assistant refuses a secret nobody asked for, too.
                    if form("code").as_deref() != Some(CODE) || sum != state.challenge {
                        return (400, json!({"error": "invalid_request"}));
                    }
                    (
                        200,
                        json!({"access_token": ACCESS, "refresh_token": REFRESH}),
                    )
                }
                Some("refresh_token")
                    if form("refresh_token").as_deref() == Some(REFRESH) && !state.signed_out =>
                {
                    (200, json!({"access_token": ACCESS, "expires_in": 1800}))
                }
                _ => (400, json!({"error": "invalid_grant"})),
            },
            _ => (404, json!({})),
        }
    }

    fn socket(&self, mut stream: TcpStream, mut from: impl BufRead, head: &[String]) {
        let accept = accept(value(head, "sec-websocket-key").unwrap());
        let _ = write!(
            stream,
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: upgrade\r\n\
             Sec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        self.state().connections += 1;
        let _ = say(
            &mut stream,
            &json!({"type": "auth_required", "ha_version": "2026.11.1"}),
        );
        let Some(auth) = hear(&mut from) else { return };
        let token = auth["access_token"].as_str().unwrap_or_default();
        if auth["type"] != "auth"
            || self.state().signed_out
            || !([ACCESS, MADE].contains(&token) || self.state().made.as_deref() == Some(token))
        {
            let _ = say(
                &mut stream,
                &json!({"type": "auth_invalid", "message": "no"}),
            );
            return;
        }
        let _ = say(
            &mut stream,
            &json!({"type": "auth_ok", "ha_version": "2026.11.1"}),
        );
        while let Some(message) = hear(&mut from) {
            let id = message["id"].as_u64().unwrap();
            if self.state().deaf {
                // A new connection hears again.
                continue;
            }
            if message["type"] == "ping" {
                let _ = say(&mut stream, &json!({"id": id, "type": "pong"}));
                continue;
            }
            let mut state = self.state();
            let mut good = |result: Value| {
                let _ = say(
                    &mut stream,
                    &json!({"id": id, "type": "result", "success": true, "result": result}),
                );
            };
            match message["type"].as_str().unwrap() {
                "config/entity_registry/list_for_display" => {
                    good(
                        json!({"entity_categories": {"0": "config", "1": "diagnostic"}, "entities": state.entities}),
                    );
                }
                "config/device_registry/list" => good(state.devices.clone()),
                "config/area_registry/list" => good(state.areas.clone()),
                "subscribe_events" => good(Value::Null),
                "subscribe_entities" if !state.secretive => {
                    good(Value::Null);
                    let all = state.states.iter().map(|(id, s)| {
                        (
                            id.clone(),
                            json!({"s": s["state"], "a": s["attributes"], "c": "x", "lc": 1.5}),
                        )
                    });
                    let all: serde_json::Map<String, Value> = all.collect();
                    let _ = say(
                        &mut stream,
                        &json!({"id": id, "type": "event", "event": {"a": all}}),
                    );
                    state.listeners.push((stream.try_clone().unwrap(), id));
                }
                "conversation/process" => {
                    state.calls.push(message.clone());
                    good(json!({"response": {"response_type": "action_done",
                        "speech": {"plain": {"speech": "已打开客厅灯"}}}, "conversation_id": "c"}));
                }
                "call_service" => {
                    state.calls.push(message.clone());
                    if state.mute {
                        continue;
                    }
                    if let Some(why) = state.refuses.take() {
                        let _ = say(
                            &mut stream,
                            &json!({"id": id, "type": "result", "success": false,
                            "error": {"code": "home_assistant_error", "message": why}}),
                        );
                        continue;
                    }
                    good(json!({"context": {}, "response": null}));
                }
                other => {
                    let _ = say(
                        &mut stream,
                        &json!({"id": id, "type": "result", "success": false,
                        "error": {"code": "unknown_command", "message": other}}),
                    );
                }
            }
        }
    }
}

/// A house as people have them, with names in the language in use: the store's pictures are of it.
pub fn furnished() -> House {
    let house = House::new();
    let areas = [
        ("living", tr!("客厅", "Living Room")),
        ("bed", tr!("卧室", "Bedroom")),
        ("kitchen", tr!("厨房", "Kitchen")),
        ("hall", tr!("玄关", "Hallway")),
    ];
    let areas = areas.map(|(id, name)| json!({"area_id": id, "name": name}));
    let light = |name: &str, bright: u8| {
        json!({"friendly_name": name, "brightness": bright, "supported_color_modes": ["color_temp"],
            "color_temp_kelvin": 3200, "min_color_temp_kelvin": 2200, "max_color_temp_kelvin": 6500})
    };
    let sensor = |name: &str, class: &str, unit: &str| json!({"friendly_name": name, "device_class": class, "unit_of_measurement": unit});
    let all = [
        (
            "light.main",
            "living",
            "on",
            light(tr!("客厅主灯", "Living Room Main Light"), 178),
        ),
        (
            "light.floor",
            "living",
            "on",
            light(tr!("客厅落地灯", "Living Room Floor Lamp"), 77),
        ),
        (
            "light.tv",
            "living",
            "off",
            json!({"friendly_name": tr!("客厅电视灯带", "Living Room TV Light Strip")}),
        ),
        (
            "climate.living",
            "living",
            "cool",
            json!({"friendly_name": tr!("客厅空调", "Living Room Air Conditioner"), "supported_features": 385, "temperature": 24, "current_temperature": 24.5,
                "hvac_modes": ["off", "cool", "heat", "dry", "fan_only"], "min_temp": 16, "max_temp": 30, "target_temp_step": 1}),
        ),
        (
            "cover.curtain",
            "living",
            "open",
            json!({"friendly_name": tr!("客厅窗帘", "Living Room Curtains"), "device_class": "curtain", "supported_features": 15, "current_position": 60}),
        ),
        (
            "media_player.speaker",
            "living",
            "playing",
            json!({"friendly_name": tr!("客厅音箱", "Living Room Speaker"), "supported_features": 16437, "volume_level": 0.35,
                "media_title": tr!("月光", "Mars"), "media_artist": tr!("德彪西", "Holst")}),
        ),
        (
            "sensor.living_t",
            "living",
            "24.5",
            sensor(
                tr!("客厅温度", "Living Room Temperature"),
                "temperature",
                "°C",
            ),
        ),
        (
            "sensor.living_h",
            "living",
            "52",
            sensor(tr!("客厅湿度", "Living Room Humidity"), "humidity", "%"),
        ),
        (
            "binary_sensor.balcony",
            "living",
            "off",
            json!({"friendly_name": tr!("客厅阳台门", "Living Room Balcony Door"), "device_class": "door"}),
        ),
        (
            "light.bed",
            "bed",
            "off",
            light(tr!("卧室灯", "Bedroom Light"), 0),
        ),
        (
            "fan.bed",
            "bed",
            "on",
            json!({"friendly_name": tr!("卧室风扇", "Bedroom Fan"), "supported_features": 1, "percentage": 33, "percentage_step": 33.3}),
        ),
        (
            "sensor.bed_t",
            "bed",
            "23.1",
            sensor(tr!("卧室温度", "Bedroom Temperature"), "temperature", "°C"),
        ),
        (
            "light.kitchen",
            "kitchen",
            "on",
            light(tr!("厨房灯", "Kitchen Light"), 255),
        ),
        (
            "switch.kettle",
            "kitchen",
            "off",
            json!({"friendly_name": tr!("厨房热水壶", "Kitchen Kettle")}),
        ),
        (
            "lock.door",
            "hall",
            "locked",
            json!({"friendly_name": tr!("玄关大门", "Hallway Front Door")}),
        ),
        (
            "binary_sensor.hall",
            "hall",
            "on",
            json!({"friendly_name": tr!("玄关有人", "Hallway Motion"), "device_class": "motion"}),
        ),
        (
            "switch.printer",
            "",
            "unavailable",
            json!({"friendly_name": tr!("打印机插座", "Printer Plug")}),
        ),
        (
            "scene.film",
            "",
            "2026-12-24T20:00:00+00:00",
            json!({"friendly_name": tr!("看电影", "Movie Time")}),
        ),
        (
            "scene.night",
            "",
            "unknown",
            json!({"friendly_name": tr!("晚安", "Good Night")}),
        ),
        (
            "script.leave",
            "",
            "off",
            json!({"friendly_name": tr!("出门", "Leave Home")}),
        ),
        (
            "automation.sunset",
            "",
            "on",
            json!({"friendly_name": tr!("日落开灯", "Lights On at Sunset")}),
        ),
        (
            "sensor.power",
            "",
            "412",
            sensor(tr!("全屋用电", "Home Power Use"), "power", "W"),
        ),
    ];
    let listed = all.each_ref().map(|(id, area, ..)| match *area {
        "" => json!({"ei": id}),
        area => json!({"ei": id, "ai": area}),
    });
    house.state().areas = json!(areas);
    house.state().entities = json!(listed);
    for (id, _, state, attributes) in all {
        house.set(id, state, attributes);
    }
    house
}

fn say(to: &mut TcpStream, message: &Value) -> std::io::Result<()> {
    to.write_all(&frame(1, message.to_string().as_bytes(), None))
}

/// The next message, which a client sends masked and, being short, in one frame.
fn hear(from: &mut impl BufRead) -> Option<Value> {
    loop {
        let mut two = [0; 2];
        from.read_exact(&mut two).ok()?;
        assert!(two[1] & 0x80 != 0, "a client masks");
        let length = match two[1] & 0x7f {
            126 => {
                let mut length = [0; 2];
                from.read_exact(&mut length).ok()?;
                u16::from_be_bytes(length).into()
            }
            length => usize::from(length),
        };
        let mut mask = [0; 4];
        from.read_exact(&mut mask).ok()?;
        let mut data = vec![0; length];
        from.read_exact(&mut data).ok()?;
        for (d, m) in data.iter_mut().zip(mask.iter().cycle()) {
            *d ^= m;
        }
        match two[0] & 0x0f {
            1 => return serde_json::from_slice(&data).ok(),
            8 => return None,
            _ => {}
        }
    }
}
