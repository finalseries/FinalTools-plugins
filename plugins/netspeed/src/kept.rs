//! The results before, as they are remembered from one opening to the next.

use serde::{Deserialize, Serialize};

/// How many are remembered.
const MOST: usize = 10;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Past {
    /// As the clock of the computer said: `12-24 17:30`.
    pub at: String,
    /// The server and its data centre: `Cloudflare TPE`. Until 0.2.0 the Chinese name of its city stood there.
    pub server: String,
    /// Megabits in a second.
    pub down: f64,
    pub up: Option<f64>,
    /// Milliseconds.
    pub latency: Option<f64>,
    pub jitter: Option<f64>,
}

/// The newest first.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Kept {
    pub past: Vec<Past>,
}

impl Kept {
    /// Nothing for a record that does not read.
    pub fn read(record: &[u8]) -> Kept {
        serde_json::from_slice(record).unwrap_or_default()
    }

    pub fn write(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn add(&mut self, past: Past) {
        self.past.insert(0, past);
        self.past.truncate(MOST);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_are_kept_and_read_again() {
        let mut kept = Kept::default();
        for n in 0..15 {
            kept.add(Past {
                at: format!("12-24 17:{n:02}"),
                server: "Cloudflare（TPE）".into(),
                down: f64::from(n),
                up: (n % 2 == 0).then_some(1.5),
                latency: Some(5.0),
                jitter: Some(0.4),
            });
        }
        assert_eq!(kept.past.len(), MOST);
        assert_eq!((kept.past[0].down, kept.past[9].down), (14.0, 5.0));
        assert_eq!(Kept::read(&kept.write()), kept);
        assert_eq!(Kept::read(b"no"), Kept::default());
        let newer = Kept::read(b"{\"past\":[{\"down\":3,\"later\":1}]}");
        assert_eq!(newer.past[0].down, 3.0);
    }
}
