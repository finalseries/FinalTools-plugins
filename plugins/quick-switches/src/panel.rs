//! The panel: what is on, drawn as switches, and what Enter does with the one it is for.

use ft_plugin_guest::core::protocol::PictureId;
use ft_plugin_guest::core::ui::{
    Action, Kind, Node, Picture, Switch as Card, SwitchChoice, SwitchLook, Tree,
};
use lang::{tr, trf};

use crate::kept::Awake;
use crate::typed::Typed;
use crate::words::{length, long, time, until, Clock};
use crate::Switch;

/// The ids of the panel.
pub const ALL: &str = "switches";
pub const ACTIONS: &str = "actions";
pub const ENTER: &str = "enter";
/// How long the PC can be kept awake with one press, in minutes; 0 is without an end.
pub const LENGTHS: [u32; 4] = [30, 60, 120, 0];

const CUP: PictureId = PictureId(1);
const HALF: PictureId = PictureId(2);
const MIC: PictureId = PictureId(3);
const MIC_OFF: PictureId = PictureId(4);
/// The signs. FinalTools gives them their colour.
pub const SIGNS: [(PictureId, &[u8]); 4] = [
    (CUP, include_bytes!("../signs/cup.png")),
    (HALF, include_bytes!("../signs/half.png")),
    (MIC, include_bytes!("../signs/mic.png")),
    (MIC_OFF, include_bytes!("../signs/mic-off.png")),
];

/// The microphones there are, together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mics {
    #[default]
    None,
    /// One at least can be heard.
    Heard,
    /// Every one of them.
    Muted,
    /// None is known to be heard, and not all are known to be muted.
    Unknown,
}

/// Everything the panel shows.
#[derive(Clone, Debug)]
pub struct Look {
    pub awake: Option<Awake>,
    /// How long it is kept awake when nothing else is said, in minutes.
    pub last: u32,
    pub dark: bool,
    pub mics: Mics,
    pub typed: Typed,
    /// The switch Enter is for, and whether it is marked: once the person went there with the keyboard.
    pub at: Switch,
    pub marked: bool,
    /// Now, in seconds since 1970.
    pub now: u64,
}

/// What a press or Enter does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    /// For so many minutes, or without an end for 0.
    Awake(u32),
    Sleep,
    Dark(bool),
    Mute(bool),
}

impl Deed {
    pub fn switch(self) -> Switch {
        match self {
            Deed::Awake(_) | Deed::Sleep => Switch::Awake,
            Deed::Dark(_) => Switch::Dark,
            Deed::Mute(_) => Switch::Mic,
        }
    }
}

impl Look {
    /// What a press on `switch` does. None where there is nothing to turn on or off.
    pub fn press(&self, switch: Switch) -> Option<Deed> {
        Some(match switch {
            Switch::Awake if self.awake.is_some() => Deed::Sleep,
            Switch::Awake => Deed::Awake(self.last),
            Switch::Dark => Deed::Dark(!self.dark),
            Switch::Mic => Deed::Mute(match self.mics {
                Mics::None => return None,
                Mics::Heard | Mics::Unknown => true,
                Mics::Muted => false,
            }),
        })
    }

    /// What a press on a length does: that long from now, or off where it is that already.
    pub fn choose(&self, minutes: u32) -> Deed {
        if self.awake.is_some_and(|a| a.minutes == minutes) {
            Deed::Sleep
        } else {
            Deed::Awake(minutes)
        }
    }

    /// Which switch Enter is for.
    fn meant(&self) -> Switch {
        match self.typed {
            Typed::Awake(_) => Switch::Awake,
            Typed::Name(switch) => switch,
            Typed::Nothing | Typed::Unclear => self.at,
        }
    }

    /// What Enter does now.
    pub fn enter(&self) -> Option<Deed> {
        match self.typed {
            Typed::Awake(minutes) => Some(Deed::Awake(minutes)),
            Typed::Unclear => None,
            Typed::Nothing | Typed::Name(_) => self.press(self.meant()),
        }
    }

    /// `clock` says what time of the day it is at a second since 1970.
    pub fn tree(&self, clock: impl Fn(u64) -> Clock) -> Tree {
        let can = |switch| self.press(switch).is_some();
        let marked = self.marked || matches!(self.typed, Typed::Awake(_) | Typed::Name(_));
        let at = Some(self.meant())
            .filter(|s| marked && can(*s))
            .map_or(String::new(), |s| s.id().into());
        let switches = vec![self.awake(clock), self.dark(), self.mic()];
        // What Enter would do is also said while it does nothing: the bar does not come and go as the person types.
        let deed = self
            .enter()
            .or_else(|| self.press(self.at))
            .unwrap_or(Deed::Mute(true));
        let action = Action {
            id: ENTER.into(),
            label: says(deed),
            shortcut: String::new(),
            enabled: self.enter().is_some(),
            danger: false,
        };
        let node = |id: &str, kind| Node {
            id: id.into(),
            kind,
        };
        let children = vec![
            node(
                ALL,
                Kind::Switches {
                    switches,
                    at,
                    hint: tr!("输入 45，保持 45 分钟", "Type 45 for 45 minutes").into(),
                },
            ),
            node(
                ACTIONS,
                Kind::Actions {
                    actions: vec![action],
                },
            ),
        ];
        Tree {
            root: node("root", Kind::Column { children }),
        }
    }

    fn awake(&self, clock: impl Fn(u64) -> Clock) -> Card {
        let typed = match self.typed {
            Typed::Awake(minutes) => Some(minutes),
            _ => None,
        };
        let left = self.awake.map(|a| a.until.saturating_sub(self.now));
        let ((value, unit), note) = match (typed, self.awake) {
            (Some(minutes), _) => {
                let at = self.now + u64::from(minutes) * 60;
                (length(minutes), until(clock(at)))
            }
            (None, None) => (
                (tr!("关", "Off").into(), ""),
                tr!("电脑照常睡眠", "Your PC sleeps as usual").into(),
            ),
            (None, Some(Awake { minutes: 0, .. })) => (
                (tr!("一直", "On").into(), ""),
                tr!("直到你关闭", "Until you turn it off").into(),
            ),
            (None, Some(a)) => {
                let time = time(clock(a.until));
                let minutes = left.unwrap_or_default().div_ceil(60).max(1);
                (
                    length(minutes as u32),
                    trf!("{time} 自动关闭", "Turns off at {time}"),
                )
            }
        };
        let choice = |minutes: u32| SwitchChoice {
            id: minutes.to_string(),
            label: if minutes == 0 {
                tr!("一直", "Always").into()
            } else {
                long(minutes)
            },
            on: typed.is_none() && self.awake.is_some_and(|a| a.minutes == minutes),
        };
        Card {
            title: tr!("保持唤醒", "Keep Awake").into(),
            icon: Some(Picture::Sent { picture: CUP }),
            on: self.awake.is_some(),
            look: SwitchLook::Works,
            note,
            value,
            unit: unit.into(),
            left: self.awake.filter(|a| a.minutes > 0).map(|a| {
                let all = u64::from(a.minutes) * 60;
                (left.unwrap_or_default() * 100).div_ceil(all).min(100) as u8
            }),
            choices: LENGTHS.map(choice).to_vec(),
            ..card(Switch::Awake)
        }
    }

    fn dark(&self) -> Card {
        Card {
            title: tr!("深色外观", "Dark Appearance").into(),
            icon: Some(Picture::Sent { picture: HALF }),
            on: self.dark,
            look: SwitchLook::Plain,
            note: if self.dark {
                tr!("深色", "Dark")
            } else {
                tr!("浅色", "Light")
            }
            .into(),
            ..card(Switch::Dark)
        }
    }

    fn mic(&self) -> Card {
        let muted = self.mics == Mics::Muted;
        let note = match self.mics {
            Mics::None => tr!("没有找到麦克风", "No microphone found"),
            Mics::Heard => tr!("可以收音", "Apps can hear you"),
            Mics::Muted => tr!("已静音", "Muted"),
            Mics::Unknown => tr!("无法确认是否静音", "Can’t tell if it’s muted"),
        };
        Card {
            title: tr!("麦克风", "Microphone").into(),
            icon: Some(Picture::Sent {
                picture: if muted { MIC_OFF } else { MIC },
            }),
            on: muted,
            look: SwitchLook::Stops,
            note: note.into(),
            enabled: self.mics != Mics::None,
            ..card(Switch::Mic)
        }
    }
}

fn card(switch: Switch) -> Card {
    Card {
        id: switch.id().into(),
        ..Card::default()
    }
}

/// What Enter does, for the bar.
fn says(deed: Deed) -> String {
    match deed {
        Deed::Awake(0) => tr!("一直保持唤醒", "Keep Awake").into(),
        Deed::Awake(minutes) => {
            let long = long(minutes);
            trf!("保持唤醒 {long}", "Keep Awake for {long}")
        }
        Deed::Sleep => tr!("关闭保持唤醒", "Turn Off Keep Awake").into(),
        Deed::Dark(true) => tr!("换成深色", "Switch to Dark").into(),
        Deed::Dark(false) => tr!("换成浅色", "Switch to Light").into(),
        Deed::Mute(true) => tr!("静音麦克风", "Mute Microphone").into(),
        Deed::Mute(false) => tr!("打开麦克风", "Unmute Microphone").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lang::Lang;

    const NOW: u64 = 1_000_000;

    fn look() -> Look {
        Look {
            awake: None,
            last: 60,
            dark: false,
            mics: Mics::Heard,
            typed: Typed::Nothing,
            at: Switch::Awake,
            marked: false,
            now: NOW,
        }
    }

    /// 20:46 is now.
    fn clock(at: u64) -> Clock {
        let minutes = 20 * 60 + 46 + (at - NOW) / 60;
        Clock {
            hour: (minutes / 60 % 24) as u32,
            minute: (minutes % 60) as u32,
            days: (minutes / (24 * 60)) as u32,
            twelve: false,
        }
    }

    fn seen(look: &Look) -> (Vec<Card>, String, String, bool) {
        let tree = look.tree(clock);
        assert_eq!(tree.check(), Ok(()));
        let Kind::Column { children } = tree.root.kind else {
            panic!("a column")
        };
        let [Node {
            kind: Kind::Switches { switches, at, .. },
            ..
        }, Node {
            kind: Kind::Actions { actions },
            ..
        }] = &children[..]
        else {
            panic!("{children:?}")
        };
        (
            switches.clone(),
            at.clone(),
            actions[0].label.clone(),
            actions[0].enabled,
        )
    }

    fn awake(look: &Look) -> (String, String, Option<u8>, Option<String>) {
        let card = seen(look).0.remove(0);
        (
            format!("{} {}", card.value, card.unit).trim().into(),
            card.note,
            card.left,
            card.choices.iter().find(|c| c.on).map(|c| c.id.clone()),
        )
    }

    #[test]
    fn how_long_it_stays_awake_is_said() {
        let on = |minutes, left: u64| Look {
            awake: Some(Awake {
                minutes,
                until: NOW + left,
            }),
            ..look()
        };
        assert_eq!(
            awake(&look()),
            ("关".into(), "电脑照常睡眠".into(), None, None)
        );
        assert_eq!(
            awake(&on(60, 42 * 60 - 20)),
            (
                "42 分钟".into(),
                "21:27 自动关闭".into(),
                Some(70),
                Some("60".into())
            )
        );
        assert_eq!(
            awake(&on(120, 72 * 60)),
            (
                "1:12 小时".into(),
                "21:58 自动关闭".into(),
                Some(60),
                Some("120".into())
            )
        );
        assert_eq!(
            awake(&on(45, 3)),
            ("1 分钟".into(), "20:46 自动关闭".into(), Some(1), None),
            "of no length there is a button for"
        );
        assert_eq!(
            awake(&on(0, 0)),
            ("一直".into(), "直到你关闭".into(), None, Some("0".into()))
        );
        let typed = Look {
            typed: Typed::Awake(240),
            ..on(60, 42 * 60)
        };
        assert_eq!(
            awake(&typed),
            ("4 小时".into(), "到明天 0:46 为止".into(), Some(70), None),
            "what Enter would make of it"
        );
    }

    #[test]
    fn enter_is_for_what_was_typed_or_else_for_the_marked_one() {
        let of = |typed, at, marked| Look {
            typed,
            at,
            marked,
            ..look()
        };
        let said = |look: &Look| {
            let (_, at, label, enabled) = seen(look);
            (at, label, enabled)
        };
        assert_eq!(said(&look()), ("".into(), "保持唤醒 1 小时".into(), true));
        assert_eq!(
            said(&of(Typed::Nothing, Switch::Mic, true)),
            ("mic".into(), "静音麦克风".into(), true)
        );
        assert_eq!(
            said(&of(Typed::Awake(45), Switch::Mic, true)),
            ("awake".into(), "保持唤醒 45 分钟".into(), true)
        );
        assert_eq!(
            said(&of(Typed::Name(Switch::Dark), Switch::Mic, false)),
            ("dark".into(), "换成深色".into(), true)
        );
        assert_eq!(
            said(&of(Typed::Unclear, Switch::Dark, false)),
            ("".into(), "换成深色".into(), false)
        );
        let none = Look {
            mics: Mics::None,
            ..of(Typed::Name(Switch::Mic), Switch::Awake, true)
        };
        assert_eq!(
            said(&none),
            ("".into(), "保持唤醒 1 小时".into(), false),
            "there is no microphone to mute"
        );
    }

    #[test]
    fn a_press_turns_it_the_other_way() {
        let on = Look {
            awake: Some(Awake {
                minutes: 60,
                until: NOW + 9,
            }),
            dark: true,
            mics: Mics::Muted,
            ..look()
        };
        let all = [Switch::Awake, Switch::Dark, Switch::Mic];
        assert_eq!(
            all.map(|s| look().press(s)),
            [
                Some(Deed::Awake(60)),
                Some(Deed::Dark(true)),
                Some(Deed::Mute(true))
            ]
        );
        assert_eq!(
            all.map(|s| on.press(s)),
            [
                Some(Deed::Sleep),
                Some(Deed::Dark(false)),
                Some(Deed::Mute(false))
            ]
        );
        assert_eq!(
            (on.choose(60), on.choose(30), look().choose(0)),
            (Deed::Sleep, Deed::Awake(30), Deed::Awake(0))
        );
    }

    #[test]
    fn in_english_nothing_is_in_chinese() {
        lang::with(Lang::En, || {
            for awake in [
                None,
                Some(Awake {
                    minutes: 0,
                    until: 0,
                }),
                Some(Awake {
                    minutes: 60,
                    until: NOW + 60,
                }),
            ] {
                for (dark, mics, typed) in [
                    (true, Mics::Muted, Typed::Nothing),
                    (false, Mics::Heard, Typed::Awake(300)),
                    (false, Mics::None, Typed::Name(Switch::Dark)),
                    (false, Mics::Unknown, Typed::Nothing),
                ] {
                    let tree = Look {
                        awake,
                        dark,
                        mics,
                        typed,
                        ..look()
                    }
                    .tree(clock);
                    assert!(!lang::has_chinese(&format!("{tree:?}")), "{tree:?}");
                }
            }
            let one = Look {
                awake: Some(Awake {
                    minutes: 60,
                    until: NOW + 60,
                }),
                ..look()
            };
            assert_eq!(
                self::awake(&one),
                (
                    "1 minute".into(),
                    "Turns off at 20:47".into(),
                    Some(2),
                    Some("60".into())
                )
            );
        });
    }
}
