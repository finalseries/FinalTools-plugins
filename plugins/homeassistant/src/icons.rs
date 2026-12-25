//! The pictures of the kinds of things: Material Design Icons, which Home Assistant uses too (`LICENSE-material-design-icons`). Each has the
//! colour of its state and goes with a light and a dark theme.

use crate::home::{Entity, Kind};

pub struct Icon {
    pub name: &'static str,
    pub png: &'static [u8],
}

macro_rules! icons {
    ($($name:literal)+) => {
        const ALL: &[Icon] = &[$(Icon {
            name: $name,
            png: include_bytes!(concat!("../icons/", $name, ".png")),
        }),+];
    };
}

icons! {
    "alarm-off" "alarm-on" "assist-off" "automation-off" "automation-on" "battery-off" "binary-off" "binary-on"
    "button-off" "climate-off" "climate-on" "cover-off" "cover-on" "door-off" "door-on" "fan-off" "fan-on"
    "humidity-off" "light-off" "light-on" "lock-off" "lock-on" "media-off" "media-on" "motion-off" "motion-on"
    "other-off" "power-off" "scene-off" "script-off" "script-on" "sensor-off" "star-off" "star-on" "switch-off"
    "switch-on" "temperature-off" "window-off" "window-on"
}

pub const ASSIST: &str = "assist-off";

/// By its name, with its place among all.
pub fn named(name: &str) -> (usize, &'static Icon) {
    let at = ALL.iter().position(|i| i.name == name).unwrap_or(0);
    (at, &ALL[at])
}

pub fn star(on: bool) -> &'static str {
    if on {
        "star-on"
    } else {
        "star-off"
    }
}

pub fn of(entity: &Entity) -> &'static str {
    let (off, on) = match entity.kind() {
        Kind::Light => ("light-off", "light-on"),
        Kind::Switch => ("switch-off", "switch-on"),
        Kind::Fan => ("fan-off", "fan-on"),
        Kind::Climate => ("climate-off", "climate-on"),
        Kind::Cover if entity.is_door() => ("door-off", "door-on"),
        Kind::Cover => ("cover-off", "cover-on"),
        Kind::Media => ("media-off", "media-on"),
        Kind::Lock => ("lock-off", "lock-on"),
        Kind::Alarm => ("alarm-off", "alarm-on"),
        Kind::Scene => return "scene-off",
        Kind::Script => ("script-off", "script-on"),
        Kind::Button => return "button-off",
        Kind::Automation => ("automation-off", "automation-on"),
        Kind::Binary => match entity.class() {
            "door" | "window" | "garage_door" | "opening" => ("window-off", "window-on"),
            "motion" | "occupancy" | "presence" | "moving" => ("motion-off", "motion-on"),
            _ => ("binary-off", "binary-on"),
        },
        Kind::Sensor => match entity.class() {
            "temperature" => return "temperature-off",
            "humidity" | "moisture" => return "humidity-off",
            "battery" => return "battery-off",
            "power" | "energy" | "voltage" | "current" => return "power-off",
            _ => return "sensor-off",
        },
        Kind::Other => return "other-off",
    };
    if entity.is_on() {
        on
    } else {
        off
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_name_is_one_of_a_picture() {
        // One that is none would be the first.
        for name in [ASSIST, star(true), star(false), "sensor-off", "other-off"] {
            assert_eq!(named(name).1.name, name);
        }
        for icon in ALL {
            assert!(icon.png.starts_with(b"\x89PNG"), "{}", icon.name);
        }
        // More than FinalTools keeps for a panel would be refused.
        assert!(ALL.len() <= 64);
    }
}
