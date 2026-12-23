//! What is remembered from one opening to the next: the server, the leave it gave, and the output that was shown.

use std::collections::BTreeMap;
use std::net::SocketAddr;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Kept {
    /// The server used last.
    pub server: Option<String>,
    /// Where it was then. Its port may be another one today.
    pub at: Option<SocketAddr>,
    /// By the server's id, what each gave when the person enabled this extension there.
    pub tokens: BTreeMap<String, String>,
    /// An output of the zone that was chosen. Zones get new ids when they are grouped, outputs do not.
    pub output: Option<String>,
}

impl Kept {
    /// Nothing for a record that does not read.
    pub fn read(record: &[u8]) -> Kept {
        serde_json::from_slice(record).unwrap_or_default()
    }

    pub fn write(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_read_as_it_was_written() {
        let kept = Kept {
            server: Some("s".into()),
            at: Some("10.0.0.7:9331".parse().unwrap()),
            tokens: [("s".into(), "t".into())].into(),
            output: Some("o".into()),
        };
        assert_eq!(Kept::read(&kept.write()), kept);
        assert_eq!(Kept::read(b""), Kept::default());
        assert_eq!(
            Kept::read(b"{\"server\":\"s\",\"later\":1}")
                .server
                .unwrap(),
            "s"
        );
    }
}
