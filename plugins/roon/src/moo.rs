//! The messages a Roon Server and its extensions send each other, one in each WebSocket message: a line that says what it
//! is, header lines, an empty line, and a body that is JSON or a picture.

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    /// Either side asks the other.
    Request,
    /// An answer with more to come.
    Continue,
    /// The last answer.
    Complete,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    None,
    Json(Value),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub verb: Verb,
    /// The service and its method in a request, the outcome in an answer.
    pub name: String,
    /// The number of the request, given by the side that asks. The two sides count each for itself, so a request from
    /// the server may have the number of one of ours.
    pub request: u64,
    pub body: Body,
}

impl Message {
    pub fn new(verb: Verb, name: &str, request: u64, body: Option<Value>) -> Message {
        Message {
            verb,
            name: name.into(),
            request,
            body: body.map_or(Body::None, Body::Json),
        }
    }

    /// The body, or `Null` when it is not JSON.
    pub fn json(&self) -> &Value {
        match &self.body {
            Body::Json(value) => value,
            _ => &Value::Null,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let verb = match self.verb {
            Verb::Request => "REQUEST",
            Verb::Continue => "CONTINUE",
            Verb::Complete => "COMPLETE",
        };
        let mut out = format!("MOO/1 {verb} {}\nRequest-Id: {}\n", self.name, self.request);
        let body = match &self.body {
            Body::None => Vec::new(),
            Body::Json(value) => {
                let body = value.to_string().into_bytes();
                out += &format!(
                    "Content-Length: {}\nContent-Type: application/json\n",
                    body.len()
                );
                body
            }
            Body::Bytes(body) => {
                out += &format!(
                    "Content-Length: {}\nContent-Type: application/octet-stream\n",
                    body.len()
                );
                body.clone()
            }
        };
        out.push('\n');
        [out.into_bytes(), body].concat()
    }

    /// None for what is not such a message.
    pub fn decode(bytes: &[u8]) -> Option<Message> {
        let end = bytes.windows(2).position(|w| w == b"\n\n")?;
        let mut lines = std::str::from_utf8(&bytes[..end]).ok()?.split('\n');
        let mut first = lines.next()?.splitn(3, ' ');
        if first.next() != Some("MOO/1") {
            return None;
        }
        let verb = match first.next()? {
            "REQUEST" => Verb::Request,
            "CONTINUE" => Verb::Continue,
            "COMPLETE" => Verb::Complete,
            _ => return None,
        };
        let name = first.next()?.into();
        let (mut request, mut length, mut json) = (None, 0, false);
        for line in lines {
            let (key, value) = line.split_once(':')?;
            let value = value.trim();
            match key {
                "Request-Id" => request = Some(value.parse().ok()?),
                "Content-Length" => length = value.parse().ok()?,
                "Content-Type" => json = value.starts_with("application/json"),
                _ => {}
            }
        }
        let body = bytes[end + 2..].get(..length)?;
        let body = match (body, json) {
            ([], _) => Body::None,
            (body, true) => Body::Json(serde_json::from_slice(body).ok()?),
            (body, false) => Body::Bytes(body.into()),
        };
        Some(Message {
            verb,
            name,
            request: request?,
            body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_request_is_written_as_the_server_reads_it() {
        let seek = Message::new(
            Verb::Request,
            "com.roonlabs.transport:2/control",
            12,
            Some(json!({"control": "暂停"})),
        );
        let text = "MOO/1 REQUEST com.roonlabs.transport:2/control\nRequest-Id: 12\n\
                    Content-Length: 20\nContent-Type: application/json\n\n{\"control\":\"暂停\"}";
        assert_eq!(String::from_utf8(seek.encode()).unwrap(), text);
        let ping = Message::new(Verb::Complete, "Success", 5, None);
        assert_eq!(ping.encode(), b"MOO/1 COMPLETE Success\nRequest-Id: 5\n\n");
    }

    #[test]
    fn what_was_written_is_read_again() {
        let bodies = [
            Body::None,
            Body::Json(json!([1, "\n\n"])),
            Body::Bytes(b"\xff\n\n\x00".to_vec()),
        ];
        for body in bodies {
            let message = Message {
                verb: Verb::Continue,
                name: "Changed".into(),
                request: 3,
                body,
            };
            assert_eq!(Message::decode(&message.encode()), Some(message));
        }
    }

    #[test]
    fn a_header_that_is_not_known_is_passed_over() {
        let ping =
            b"MOO/1 REQUEST com.roonlabs.ping:1/ping\nLogging: quiet\nRequest-Id: 1\n\n".as_slice();
        let read = Message::decode(ping).unwrap();
        assert_eq!((read.verb, read.request), (Verb::Request, 1));
        assert_eq!(read.name, "com.roonlabs.ping:1/ping");
        assert_eq!(read.json(), &Value::Null);
    }

    #[test]
    fn what_is_broken_is_no_message() {
        let broken = [
            "",
            "\n\n",
            "MOO/2 COMPLETE Success\nRequest-Id: 1\n\n",
            "MOO/1 ANSWER Success\nRequest-Id: 1\n\n",
            "MOO/1 COMPLETE\nRequest-Id: 1\n\n",
            "MOO/1 COMPLETE Success\n\n",
            "MOO/1 COMPLETE Success\nRequest-Id: x\n\n",
            "MOO/1 COMPLETE Success\nRequest-Id: 1\n",
            "MOO/1 COMPLETE Success\nRequest-Id: 1\nContent-Length: 9\n\nshort",
            "MOO/1 COMPLETE Success\nRequest-Id: 1\nContent-Length: 1\nContent-Type: application/json\n\n{",
        ];
        for text in broken {
            assert_eq!(Message::decode(text.as_bytes()), None, "{text}");
        }
    }
}
