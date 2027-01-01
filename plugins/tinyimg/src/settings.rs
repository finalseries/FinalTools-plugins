//! What the person set. [`Settings`] are theirs and are kept from one opening to the next; the limits typed after the
//! keyword ([`Typed`]) belong to the task at hand and are not.

use lang::tr;
use serde::{Deserialize, Serialize};
use tinyimg_core::{Mode, Options};

use crate::tinify::key_ok;
use crate::typed::Typed;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    #[default]
    Balanced,
    Smaller,
    Lossless,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Balanced, Level::Smaller, Level::Lossless];

    /// The id of its button.
    pub fn id(self) -> &'static str {
        match self {
            Level::Balanced => "balanced",
            Level::Smaller => "smaller",
            Level::Lossless => "lossless",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Level::Balanced => tr!("均衡", "Balanced"),
            Level::Smaller => tr!("更小", "Smaller"),
            Level::Lossless => tr!("无损", "Lossless"),
        }
    }

    pub fn meaning(self) -> &'static str {
        match self {
            Level::Balanced => tr!("几乎看不出差别", "Looks almost the same"),
            Level::Smaller => tr!(
                "体积更小，放大看会有差别",
                "Smaller files, with differences when zoomed in"
            ),
            Level::Lossless => tr!(
                "像素完全不变，JPG 会跳过",
                "Every pixel stays the same. JPGs are skipped."
            ),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub level: Level,
    /// Send to Tinify instead of compressing here. Only with a key.
    pub cloud: bool,
    pub key: String,
    /// The result takes the original's place, and the original goes to the recycle bin. Off until the person asks.
    pub replace: bool,
}

/// What one picture gets, fixed when it is added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Local(Options),
    /// To Tinify, with this key.
    Cloud(String),
}

impl Settings {
    pub fn uses_cloud(&self) -> bool {
        self.cloud && key_ok(&self.key)
    }

    /// What a picture added now gets.
    pub fn job(&self, typed: &Typed) -> Job {
        // Tinify keeps no limits, so a picture that has one stays here.
        if self.uses_cloud() && !typed.limits() {
            return Job::Cloud(self.key.clone());
        }
        let mut options = Options {
            max_side: typed.max_side,
            max_bytes: typed.max_bytes,
            ..Options::default()
        };
        match self.level {
            Level::Balanced => {}
            Level::Smaller => {
                (options.quality, options.colours, options.half_colour) = (60, 128, true)
            }
            Level::Lossless => options.mode = Mode::Lossless,
        }
        if let Some(quality) = typed.quality {
            (options.mode, options.quality) = (Mode::Lossy, quality);
        }
        Job::Local(options)
    }

    /// The bytes the host keeps, encrypted for the person's Windows account; none for the settings there are at first.
    pub fn encode(&self) -> Vec<u8> {
        if *self == Settings::default() {
            return Vec::new();
        }
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Settings nobody could have left there count as none.
    pub fn decode(bytes: &[u8]) -> Settings {
        let read: Settings = serde_json::from_slice(bytes).unwrap_or_default();
        Settings {
            key: Some(read.key).filter(|k| key_ok(k)).unwrap_or_default(),
            ..read
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typed::parse;

    #[test]
    fn what_is_kept_comes_back() {
        let settings = Settings {
            level: Level::Smaller,
            cloud: true,
            key: "abc123".into(),
            replace: true,
        };
        assert_eq!(Settings::decode(&settings.encode()), settings);
        assert_eq!(Settings::default().encode(), b"");
        for damaged in [&b""[..], b"{", b"[1]", br#"{"level":"other"}"#] {
            assert_eq!(Settings::decode(damaged), Settings::default());
        }
        let newer = Settings::decode(r#"{"cloud":true,"key":"密钥","more":1}"#.as_bytes());
        assert!(newer.cloud && newer.key.is_empty());
    }

    #[test]
    fn a_typed_quality_goes_before_the_level() {
        let lossless = Settings {
            level: Level::Lossless,
            ..Settings::default()
        };
        let Job::Local(o) = lossless.job(&parse("1920px")) else {
            panic!()
        };
        assert_eq!((o.mode, o.max_side), (Mode::Lossless, Some(1920)));
        let Job::Local(o) = lossless.job(&parse("70 200k")) else {
            panic!()
        };
        assert_eq!(
            (o.mode, o.quality, o.max_bytes),
            (Mode::Lossy, 70, Some(200_000))
        );
    }
}
