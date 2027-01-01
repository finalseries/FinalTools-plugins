//! A Roon Server for the tests, on this computer: it says what a test tells it to, and shows what it was asked.
#![allow(dead_code)] // Each of the two that use it uses a part.

pub mod library;
pub mod socket;

use std::net::{SocketAddr, TcpListener};

use roon::moo::{Body, Message, Verb};
use serde_json::{json, Value};

pub const ID: &str = "the-core";
pub const TOKEN: &str = "the-token";

pub struct Core {
    listener: TcpListener,
}

/// One extension that connected.
pub struct Guest {
    client: socket::Client,
}

impl Core {
    pub fn new() -> Core {
        Core {
            listener: TcpListener::bind("127.0.0.1:0").unwrap(),
        }
    }

    pub fn at(&self) -> SocketAddr {
        self.listener.local_addr().unwrap()
    }

    /// The next to connect, once it was told who this is; and its registration.
    pub fn guest(&self) -> (Guest, Message) {
        let mut guest = Guest {
            client: socket::agree(&self.listener),
        };
        let info = guest.asked("com.roonlabs.registry:1/info");
        guest.complete(
            &info,
            "Success",
            Some(json!({"core_id": ID, "display_name": "书房"})),
        );
        let register = guest.asked("com.roonlabs.registry:1/register");
        (guest, register)
    }

    /// The next to connect, registered and told of `zones`; and the number of its subscription.
    pub fn listener(&self, zones: Value) -> (Guest, Message) {
        let (mut guest, register) = self.guest();
        guest.registered(&register);
        let zones_asked = guest.asked("com.roonlabs.transport:2/subscribe_zones");
        guest.go_on(&zones_asked, "Subscribed", json!({"zones": zones}));
        (guest, zones_asked)
    }
}

impl Guest {
    /// The next message; none at the end of the connection.
    pub fn next(&mut self) -> Option<Message> {
        self.client.message().map(|m| Message::decode(&m).unwrap())
    }

    /// The next request, which is to be this one.
    pub fn asked(&mut self, name: &str) -> Message {
        let request = self.next().expect("a request");
        assert_eq!((request.verb, request.name.as_str()), (Verb::Request, name));
        request
    }

    pub fn send(&mut self, message: Message) {
        self.client.send(&message.encode());
    }

    pub fn registered(&mut self, register: &Message) {
        self.go_on(
            register,
            "Registered",
            json!({"core_id": ID, "token": TOKEN}),
        );
    }

    pub fn go_on(&mut self, request: &Message, name: &str, body: Value) {
        self.send(Message::new(
            Verb::Continue,
            name,
            request.request,
            Some(body),
        ));
    }

    pub fn complete(&mut self, request: &Message, name: &str, body: Option<Value>) {
        self.send(Message::new(Verb::Complete, name, request.request, body));
    }

    pub fn picture(&mut self, request: &Message, picture: &[u8]) {
        let (verb, name) = (Verb::Complete, "Success".into());
        let body = Body::Bytes(picture.into());
        self.send(Message {
            verb,
            name,
            request: request.request,
            body,
        });
    }
}

pub fn zone(number: u32, state: &str, song: &str, value: i32) -> Value {
    json!({
        "zone_id": format!("z{number}"), "display_name": format!("区域{number}"), "state": state,
        "is_previous_allowed": true, "is_next_allowed": false, "is_pause_allowed": true, "is_play_allowed": true,
        "outputs": [{
            "output_id": format!("o{number}"), "display_name": format!("音箱{number}"),
            "volume": {"type": "number", "min": 0, "max": 100, "value": value, "step": 1, "is_muted": false},
        }],
        "now_playing": {
            "seek_position": 65, "length": 200, "image_key": format!("cover of {song}"),
            "three_line": {"line1": song, "line2": "歌手", "line3": "专辑"},
        },
    })
}
