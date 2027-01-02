//! How each of them looks in the talk: its sign and its colours.

use ft_plugin_guest::core::protocol::{FromPlugin, PictureId};
use ft_plugin_guest::core::ui::{ChatColours, ChatFace, Picture};
use ft_plugin_guest::Remote;

use ai_line::who::Who;

/// The panel shows all of the signs all the time, so FinalTools keeps them.
pub fn send(remote: &Remote) {
    for who in Who::ALL {
        let picture = FromPlugin::Picture { picture: id(who) };
        remote.send(&picture, sign(who));
    }
}

fn id(who: Who) -> PictureId {
    PictureId(who as u32 + 1)
}

pub fn picture(who: Who) -> Picture {
    Picture::Sent { picture: id(who) }
}

pub fn face(who: Who) -> ChatFace {
    ChatFace {
        option: who.id().into(),
        picture: Some(picture(who)),
        colours: colours(who),
    }
}

/// For a light ground.
fn sign(who: Who) -> &'static [u8] {
    match who {
        Who::Gemini => include_bytes!("../../logos/gemini.png"),
        Who::Claude => include_bytes!("../../logos/claude.png"),
        Who::ChatGpt => include_bytes!("../../logos/openai.png"),
        Who::Grok => include_bytes!("../../logos/grok.png"),
    }
}

fn colours(who: Who) -> ChatColours {
    let (ground, lights, edge) = match who {
        Who::Gemini => (
            [219, 230, 255],
            [
                [120, 168, 255],
                [176, 150, 255],
                [112, 220, 246],
                [255, 176, 222],
            ],
            [
                [66, 133, 244],
                [155, 114, 255],
                [36, 193, 224],
                [255, 110, 180],
            ],
        ),
        Who::Claude => (
            [252, 229, 218],
            [
                [255, 164, 120],
                [255, 206, 130],
                [246, 146, 150],
                [255, 186, 150],
            ],
            [
                [235, 96, 48],
                [255, 170, 50],
                [232, 70, 104],
                [255, 130, 80],
            ],
        ),
        Who::ChatGpt => (
            [211, 244, 232],
            [
                [96, 224, 184],
                [172, 240, 176],
                [116, 212, 238],
                [130, 236, 206],
            ],
            [
                [16, 163, 127],
                [90, 214, 110],
                [30, 170, 220],
                [20, 200, 160],
            ],
        ),
        Who::Grok => (
            [229, 231, 238],
            [
                [172, 181, 200],
                [255, 255, 255],
                [176, 192, 232],
                [196, 188, 230],
            ],
            [
                [70, 78, 98],
                [150, 160, 185],
                [90, 110, 190],
                [130, 110, 190],
            ],
        ),
    };
    ChatColours {
        ground,
        lights,
        edge,
    }
}
