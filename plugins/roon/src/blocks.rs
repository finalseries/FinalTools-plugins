//! The strip as FinalTools draws it from blocks: the cover, what plays and how far it is, and beside it three lines of the
//! words. The buttons and the volume are there while the pointer is on it, and a press on where it plays puts every place in
//! the room of the words. A FinalTools from before the blocks gets the fields of [`crate::strip::of`].

use std::collections::HashSet;

use ft_plugin_guest::core::blocks::{
    Align, Click, Icon, Kind, Layout, Line, Node, Progress, Stack, Style, MAX_LINES, STEPS,
};
use ft_plugin_guest::core::strip::{Strip, MAX_ITEMS};
use lang::{tr, trf};

use crate::player::Player;
use crate::strip::{cut, item_id, named, progress, title};
use crate::tube::{Added, Lists, Saving, Went};
use crate::zones::{Output, State, Volume, Zone};

const HEIGHT: u16 = 96;
const COVER: u16 = 72;
/// The half with the cover.
const LEFT: u16 = 316;
/// What a turn of the wheel moves a volume by at the least, of [`STEPS`].
const WHEEL: u16 = 20;
/// Characters of the place beside the title, which is not cut by itself.
const PLACE: usize = 12;
/// The side of the heart and of the button for the lists.
const KEEP: u16 = 28;
/// So many lists of the person's are offered. A strip has room for a thousand parts.
const LISTS: usize = 150;

/// Shown instead of a cover that is not there.
pub const ICON: &[u8] = include_bytes!("../icon.png");

/// The heart as in the panel, and a list that takes one more. FinalTools has none of them: it takes their shape, and the colour is its own. They come after the
/// cover, in this order.
const MASKS: [&[u8]; 3] = [
    include_bytes!("strip/heart.png"),
    include_bytes!("strip/heart_full.png"),
    include_bytes!("strip/lists.png"),
];
const HEART: usize = 1;
const HEART_FULL: usize = 2;
const SAVE: usize = 3;

/// All that is to be sent with it.
pub fn pictures<'a>(cover: &'a [u8], layout: &Layout) -> Vec<&'a [u8]> {
    let mut masked = false;
    layout.root.visit(&mut |n| {
        masked |= matches!(n.kind, Kind::Icon { mask: Some(_), .. });
    });
    let masks = MASKS.into_iter().filter(|_| masked);
    [cover].into_iter().chain(masks).collect()
}

fn text(of: impl Into<String>, style: Style) -> Node {
    Node::text(of, style)
}

fn press(kind: &str, id: &str) -> Click {
    Click::Press(item_id(kind, id))
}

fn icon(icon: Icon, side: u16) -> Node {
    let (mask, strong, disabled) = (None, false, false);
    Node::new(Kind::Icon {
        icon,
        mask,
        strong,
        disabled,
    })
    .fixed(side)
}

fn key(id: &str, icon: Icon, side: u16, strong: bool, enabled: bool) -> Node {
    Node::new(Kind::Icon {
        icon,
        mask: None,
        strong,
        disabled: !enabled,
    })
    .fixed(side)
    .click(Click::Press(id.into()))
}

/// One of [`MASKS`], with [`KEEP`] around it. A FinalTools that cannot draw it shows a dot.
fn drawn(id: &str, mask: usize) -> Node {
    let (mask, strong, disabled) = (Some(mask), false, false);
    Node::new(Kind::Icon {
        icon: Icon::Dot,
        mask,
        strong,
        disabled,
    })
    .fixed(KEEP)
    .high(KEEP)
    .click(Click::Press(id.into()))
}

fn capsule(says: &str, click: Click) -> Node {
    Node::new(Kind::Capsule { text: says.into() }).click(click)
}

/// These at the right end of what is left of a row.
fn at_the_end(gap: u16, children: Vec<Node>) -> Node {
    Node::new(Kind::Row(Stack {
        children,
        gap,
        justify: Align::End,
        ..Stack::default()
    }))
    .fill()
}

fn short(name: &str, most: usize) -> String {
    match name.chars().count() > most {
        true => format!("{}…", cut(name, most - 1)),
        false => name.into(),
    }
}

/// A turn of the wheel is one step of the volume at the least.
fn wheel(volume: &Volume) -> u16 {
    let step = volume.step_part().unwrap_or_default() * f64::from(STEPS);
    WHEEL.max(step.ceil().min(f64::from(STEPS)) as u16)
}

/// None when there is no telling how loud it is.
fn slider(id: String, volume: &Volume, wheel: u16) -> Option<Node> {
    let part = volume.part()?;
    let slider = Kind::Slider {
        id,
        value: (part * f64::from(STEPS)).round() as u16,
        muted: volume.muted == Some(true),
        neutral: true,
        wheel,
    };
    Some(Node::new(slider).fill())
}

/// Quieter and louder by a step: several are not one number, and some do not say what they are at.
fn steps(outputs: &[Output], side: u16, id: impl Fn(&str) -> String) -> Vec<Node> {
    let may = |up| {
        let may = |o: &Output| o.volume.as_ref().is_some_and(|v| v.may(up));
        outputs.iter().any(may)
    };
    if outputs.iter().all(|o| o.volume.is_none()) {
        return vec![];
    }
    vec![
        key(&id("down"), Icon::Minus, side, false, may(false)),
        key(&id("up"), Icon::Add, side, false, may(true)),
    ]
}

fn transport(zone: &Zone) -> Node {
    let (main, icon) = match zone.main() {
        Some("pause") => ("pause", Icon::Pause),
        Some("stop") => ("stop", Icon::Stop),
        _ => ("play", Icon::Play),
    };
    Node::row(
        8,
        vec![
            key("previous", Icon::Previous, 18, false, zone.previous),
            key(main, icon, 28, true, zone.main().is_some()),
            key("next", Icon::Next, 18, false, zone.next),
        ],
    )
}

/// What is there in the place of the artist while the pointer is on it.
fn buttons(zone: &Zone) -> Node {
    let mut all = vec![transport(zone)];
    let mute = zone.muted().map(|muted| {
        let icon = if muted { Icon::Mute } else { Icon::Volume };
        key("mute", icon, 20, false, true)
    });
    let one = match &zone.outputs[..] {
        [one] => one.volume.as_ref().zip(Some(one)),
        _ => None,
    };
    let slider =
        one.and_then(|(volume, one)| slider(item_id("main", &one.id), volume, wheel(volume)));
    match slider {
        Some(slider) => all.extend(mute.into_iter().chain([slider])),
        None => {
            let steps = steps(&zone.outputs, 26, |what| what.into());
            all.push(at_the_end(5, mute.into_iter().chain(steps).collect()));
        }
    }
    Node::row(9, all).high(33)
}

/// What the places are shown and hidden by. With another name while the lists are there, FinalTools shows those even where the
/// places were just now.
fn rooms_key(saves: bool) -> &'static str {
    if saves {
        "rooms-beside"
    } else {
        "rooms"
    }
}

fn left(zone: &Zone, progress: Option<Progress>, saves: bool) -> Option<Node> {
    let playing = zone.playing.as_ref()?;
    let place = short(&named(&zone.name, tr!("未命名区域", "Unnamed Zone")), PLACE);
    let toggle = || Click::Toggle(rooms_key(saves).into());
    let rooms = Node::row(
        3,
        vec![
            text(place.clone(), Style::Secondary),
            icon(Icon::Down, 11).click(toggle()),
        ],
    )
    .click(toggle());
    let name = text(title(playing), Style::Title).fill().click(Click::Open);
    let head = Node::row(4, vec![name, Node::hover(Node::default(), rooms)]).high(22);

    let by = playing.lines.line2.as_deref().unwrap_or_default();
    let mut idle = vec![];
    if !by.is_empty() {
        idle.push(text(cut(by, 200), Style::Secondary));
    }
    // In a row of its own it is not cut: a long artist is.
    let dot = if by.is_empty() { "" } else { "· " };
    idle.push(Node::row(
        0,
        vec![text(format!("{dot}{place}"), Style::Secondary)],
    ));
    if zone.muted() == Some(true) {
        idle.push(icon(Icon::Mute, 18));
    }
    let idle = Node::new(Kind::Row(Stack {
        children: idle,
        gap: 4,
        align: Align::Start,
        justify: Align::Start,
        ..Stack::default()
    }))
    .high(33);

    let foot = match progress {
        Some(_) => Node::new(Kind::Progress {
            times: false,
            remaining: true,
        }),
        None if zone.state == State::Playing => Node::new(Kind::Row(Stack {
            children: vec![text(tr!("直播", "Live"), Style::Badge)],
            justify: Align::Start,
            ..Stack::default()
        })),
        None => Node::row(0, vec![]),
    };
    let column = vec![head, Node::hover(idle, buttons(zone)), foot.high(17)];
    let cover = Node::new(Kind::Image { index: 0 }).fixed(COVER).high(COVER);
    let half = Kind::Row(Stack {
        children: vec![
            cover.click(Click::Open),
            Node::column(0, column).fill().high(COVER),
        ],
        gap: 13,
        pad: [0, 14, 0, 12],
        ..Stack::default()
    });
    Some(Node::new(half).fixed(LEFT).high(HEIGHT))
}

/// What a row of a place starts with: a dot where it plays now, and the name.
fn place(name: String, on: bool) -> [Node; 2] {
    let dot = text(if on { "•" } else { "" }, Style::Strong).fixed(8);
    let style = if on { Style::Strong } else { Style::Body };
    [dot, text(name, style).fixed(80)]
}

/// How loud it is, as wide in every row.
fn loud(volume: &Volume) -> Node {
    let says = match volume.muted {
        Some(true) => tr!("静音", "Muted").into(),
        _ => volume.shown().unwrap_or_default().replace(" dB", ""),
    };
    text(cut(&says, 8), Style::Small).fixed(30)
}

/// The volume of an output, in its row. The wheel goes through the list there, and leaves how loud it is alone.
fn volume(output: &Output, slides: String, id: impl Fn(&str) -> String) -> Vec<Node> {
    let volume = output.volume.as_ref();
    match volume.and_then(|v| Some((slider(slides, v, 0)?, loud(v)))) {
        Some((slider, loud)) => vec![slider, loud],
        None => vec![at_the_end(5, steps(std::slice::from_ref(output), 23, id))],
    }
}

fn row(children: impl IntoIterator<Item = Node>) -> Node {
    Node::row(6, children.into_iter().collect()).high(28)
}

/// Every output that plays it, and every other zone, with what can be done there.
fn rooms(player: &Player, zone: &Zone) -> Node {
    let mut rows = vec![];
    let mut ids = HashSet::new();
    let alone = zone.outputs.len() < 2;
    for output in zone.outputs.iter().filter(|o| ids.insert(&o.id)) {
        let id = &output.id;
        let name = place(
            named(&output.name, tr!("未命名设备", "Unnamed Device")),
            true,
        );
        let volume = volume(output, item_id("o", id), |what| item_id(what, id));
        let part = (!alone).then(|| capsule(tr!("移出", "Ungroup"), press("part", id)));
        rows.push(row(name.into_iter().chain(volume).chain(part)));
    }
    let joinable = player.joinable();
    let zones = player.view().zones();
    let others = zones
        .iter()
        .flat_map(|z| &z.all)
        .filter(|z| z.id != zone.id);
    ids.clear();
    for other in others.filter(|z| ids.insert(&z.id)).take(MAX_ITEMS) {
        let id = &other.id;
        let plays = other.state == State::Playing;
        let mut children = Vec::from(place(
            named(&other.name, tr!("未命名区域", "Unnamed Zone")),
            false,
        ));
        let moves = !plays && zone.queue != Some(0);
        let mut joins = false;
        match &other.outputs[..] {
            [one] => {
                joins = joinable.iter().any(|j| j.1.id == one.id);
                children.extend(volume(one, item_id("z", id), |what| {
                    item_id(&format!("z{what}"), id)
                }));
                // With two buttons there is no room for the number as well.
                if joins && moves && one.volume.as_ref().is_some_and(|v| v.part().is_some()) {
                    children.pop();
                }
            }
            _ => children.push(text("", Style::Small).fill()),
        }
        // Taking the music elsewhere is never a press on a name, which is easily made by mistake.
        children.extend(joins.then(|| capsule(tr!("一起播放", "Group"), press("join", id))));
        children.extend(moves.then(|| capsule(tr!("转到这里", "Move Here"), press("move", id))));
        rows.push(row(children));
        if plays {
            let song = other.playing.as_ref().and_then(|p| p.lines.line1.as_ref());
            let says = match song {
                Some(song) => cut(&trf!("正在播放「{song}」", "Playing “{song}”"), 200),
                None => tr!("正在播放", "Playing").into(),
            };
            let says = text(says, Style::Small).fill();
            let blank = text("", Style::Small).fixed(8);
            let show = capsule(tr!("切换", "Switch"), press("show", id));
            rows.push(Node::row(6, vec![blank, says, show]).high(24));
        }
    }
    let id = "rooms-list".into();
    Node::new(Kind::Scroll { id, children: rows }).high(84)
}

/// The person's lists, in the place of the words: what plays goes into one. A new one is made in the panel, since what is
/// typed here is for FinalTools.
fn lists(saving: &Saving) -> Node {
    let title = match &saving.went {
        Went::Goes(name) => text(
            cut(&trf!("正在加到「{name}」…", "Adding to “{name}”…"), 200),
            Style::Secondary,
        ),
        Went::In(name, Added::Yes) => text(
            cut(&trf!("✓ 已加入「{name}」", "✓ Added to “{name}”"), 200),
            Style::Strong,
        ),
        Went::In(name, Added::There) => text(
            cut(&trf!("✓ 已经在「{name}」里", "✓ Already in “{name}”"), 200),
            Style::Strong,
        ),
        Went::No | Went::Not => text(tr!("加到歌单", "Add to Playlist"), Style::Secondary),
    };
    let close = key("save", Icon::Close, 24, false, true);
    let head = Node::row(6, vec![title.fill(), close]).high(24);
    let says = |says: &str| row([text(says, Style::Body)]);
    let rows = match &saving.lists {
        Lists::Asked => vec![says(tr!("正在取你的歌单…", "Loading your playlists…"))],
        Lists::Failed => vec![says(tr!(
            "没能取到你的歌单，请再试一次",
            "Couldn’t load your playlists. Try again."
        ))],
        Lists::There(all) if all.is_empty() => {
            vec![says(tr!(
                "你还没有歌单，打开面板可以新建",
                "No playlists yet. Create one in the panel."
            ))]
        }
        Lists::There(all) => {
            let mut ids = HashSet::new();
            let own = all.iter().filter(|l| ids.insert(&l.id)).take(LISTS);
            let own = own.map(|l| {
                let name = text(cut(&l.title, 200), Style::Body).fill();
                let state = |state: &str| text(state, Style::Small);
                // One at a time: after that it is asked anew which of them have the song.
                match (l.has, &saving.went) {
                    (true, _) => row([name, state(tr!("✓ 已在里面", "✓ Added"))]),
                    (false, Went::No) => {
                        row([name, state(tr!("+ 加入", "+ Add"))]).click(press("into", &l.id))
                    }
                    (false, _) => row([name]),
                }
            });
            let more = (all.len() > LISTS)
                .then(|| says(tr!("其他的歌单在面板里", "More playlists are in the panel")));
            own.chain(more).collect()
        }
    };
    let id = "save-lists".into();
    let rows = Node::new(Kind::Scroll { id, children: rows }).high(60);
    Node::column(0, vec![head, rows]).high(84)
}

/// Beside the words: what can be done with the song. At rest a heart that it has stays where it is.
fn keeps(loved: bool) -> Node {
    let heart = || drawn("heart", if loved { HEART_FULL } else { HEART });
    let rail = |children| {
        let rail = Kind::Column(Stack {
            children,
            gap: 8,
            pad: [0, 0, 0, 8],
            justify: Align::Center,
            ..Stack::default()
        });
        Node::new(rail).fixed(KEEP + 8).high(84)
    };
    let room = Node::row(0, vec![]).fixed(KEEP).high(KEEP);
    let idle = match loved {
        true => rail(vec![heart(), room]),
        false => Node::default(),
    };
    Node::hover(idle, rail(vec![heart(), drawn("save", SAVE)]))
}

/// A pause in the words is told too, so the lines before and after it stay in sight.
fn sung(player: &Player) -> Vec<Line> {
    let mut lines = crate::strip::sung(player);
    let last = lines.len().saturating_sub(1);
    for (n, line) in lines.iter_mut().enumerate() {
        if line.text.trim().is_empty() {
            line.text = match n {
                0 => tr!("前奏", "Intro"),
                n if n == last => tr!("尾奏", "Outro"),
                _ => tr!("间奏", "Interlude"),
            }
            .into();
        }
    }
    if lines.first().is_some_and(|l| l.at > 0) && lines.len() < MAX_LINES {
        let text = tr!("前奏", "Intro").into();
        let line = Line {
            text,
            ..Line::default()
        };
        lines.insert(0, line);
    }
    lines
}

/// In the place of the words when there are none to follow.
fn wordless(player: &Player, zone: &Zone) -> Node {
    use crate::lyrics::Words;
    let album = zone.playing.as_ref().and_then(|p| p.lines.line3.as_deref());
    let says = match player.words() {
        Some(Words::Plain(_)) => tr!(
            "歌词没有时间，打开面板看",
            "These lyrics aren’t synced. Open the panel to read them."
        ),
        Some(Words::None) => tr!("没有歌词", "No lyrics"),
        _ => "",
    };
    let album = album.map(|a| text(cut(a, 200), Style::Strong));
    let says = (!says.is_empty()).then(|| text(says, Style::Secondary));
    Node::column(4, album.into_iter().chain(says).collect())
}

/// What there is to show now, as [`crate::strip::of`] has it; None while nothing is played, or there is no telling.
pub fn of(player: &Player) -> Option<Strip> {
    let zone = player.live()?;
    let progress = progress(zone);
    let lines = Kind::Lines {
        three: true,
        fallback: Box::new(wordless(player, zone)),
    };
    let saving = crate::strip::saving(player);
    // A server knows of no hearts, nor of the person's lists.
    let keeps = player.tube().map(|t| keeps(t.loved));
    let closed = match &saving {
        Some(saving) => lists(saving),
        None => {
            let words = Node::new(lines).fill().high(84);
            Node::row(0, [words].into_iter().chain(keeps).collect())
        }
    };
    let key = rooms_key(saving.is_some());
    let right = Node::view(key, 500, closed, rooms(player, zone));
    let right = Node::new(Kind::Column(Stack {
        children: vec![right],
        pad: [0, 12, 0, 14],
        align: Align::Stretch,
        ..Stack::default()
    }));
    let line = Node::new(Kind::Divider { horizontal: false });
    let left = left(zone, progress, saving.is_some())?;
    let halves = vec![left, line, right.fill().high(HEIGHT)];
    let mut layout = Layout::new(HEIGHT.into(), Node::row(0, halves).fill());
    layout.progress = progress;
    layout.lines = sung(player);
    Some(Strip {
        layout: Some(Box::new(layout)),
        ..Strip::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::zone;
    use crate::kept::Source;
    use crate::link::{Input, News, Order, Target};
    use crate::lyrics::Words;
    use crate::strip::did;
    use crate::tube::{Own, Standing};
    use crate::zones::Zones;
    use ft_plugin_guest::core::strip::Act;
    use serde_json::{json, Value};
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::Arc;

    fn player(zones: Value) -> (Player, Receiver<Input>) {
        let (tx, orders) = channel();
        let mut player = Player::new(tx, Arc::new(|| ()));
        player.choose(Some("o1".into()));
        let mut all = Zones::default();
        all.hear("Subscribed", &json!({"zones": zones}));
        player.news(News::Zones(all));
        (player, orders)
    }

    fn output(id: &str, volume: Value) -> Value {
        json!({"output_id": id, "display_name": format!("音箱{id}"), "volume": volume,
            "can_group_with_output_ids": ["o1", "o2", "o3"]})
    }

    fn percent(value: u32, muted: bool) -> Value {
        json!({"type": "number", "min": 0, "max": 100, "value": value, "step": 1, "is_muted": muted})
    }

    fn with(n: u32, state: &str, outputs: Value) -> Value {
        let mut zone = zone(n, state, "歌", 3);
        zone["outputs"] = outputs;
        zone
    }

    /// As it is sent.
    fn layout(player: &Player) -> Layout {
        let mut strip = of(player).unwrap();
        let layout = strip.layout.as_mut().unwrap();
        let sizes = pictures(&[0; 5], layout).into_iter().map(|p| p.len());
        layout.images = sizes.map(|s| s as u32).collect();
        let all = layout.images.iter().sum::<u32>();
        strip.picture = all;
        assert!(strip.fits(all as usize), "{strip:?}");
        *strip.layout.unwrap()
    }

    fn ordered(orders: &Receiver<Input>) -> Vec<Order> {
        let order = |i| match i {
            Input::Order(order) => Some(order),
            _ => None,
        };
        orders.try_iter().filter_map(order).collect()
    }

    fn texts(layout: &Layout) -> Vec<String> {
        let mut all = vec![];
        layout.root.visit(&mut |n| {
            if let Kind::Text { text, .. } | Kind::Capsule { text } = &n.kind {
                all.push(text.clone());
            }
        });
        all
    }

    /// What is pressed or set has to be there.
    fn does(player: &mut Player, orders: &Receiver<Input>, act: Act) -> Vec<Order> {
        ordered(orders);
        assert!(of(player).unwrap().offers(&act), "{act:?}");
        did(player, &act);
        ordered(orders)
    }

    fn pressed(button: &str) -> Act {
        let button = button.into();
        Act::Pressed { button }
    }

    fn set(item: &str, value: u16) -> Act {
        let (item, done) = (item.into(), true);
        Act::ItemSet { item, value, done }
    }

    /// What plays from YouTube, with somebody signed in or not.
    fn tube(signed: bool) -> (Player, Receiver<Input>) {
        rings(signed, Arc::new(|| ()))
    }

    /// The same, and what it rings.
    fn rings(signed: bool, bell: crate::Bell) -> (Player, Receiver<Input>) {
        let (tx, orders) = channel();
        let mut player = Player::new(tx, bell);
        let (source, output) = (Source::YouTube, Some("o1".into()));
        player.news(News::Source { source, output });
        let mut all = Zones::default();
        let song = with(1, "playing", json!([output_of_all()]));
        all.hear("Subscribed", &json!({"zones": [song]}));
        player.news(News::Zones(all));
        stands(&mut player, signed, false, None);
        (player, orders)
    }

    fn output_of_all() -> Value {
        output("o1", percent(25, false))
    }

    fn stands(player: &mut Player, signed: bool, loved: bool, lists: Option<(u64, Lists)>) {
        let saving = lists.map(|(ask, lists)| {
            let title = String::from("歌").into();
            let went = Went::No;
            Box::new(Saving {
                ask,
                title,
                lists,
                went,
            })
        });
        player.news(News::Tube(Standing {
            signed,
            loved,
            saving,
            ..Standing::default()
        }));
    }

    fn own(id: &str, title: &str, has: bool) -> Own {
        Own {
            id: id.into(),
            title: title.into(),
            image: None,
            has,
        }
    }

    /// The song that is asked about is so far.
    fn goes(player: &mut Player, went: Went) {
        let mut now = player.tube().unwrap();
        now.saving.as_mut().unwrap().went = went;
        player.news(News::Tube(now));
    }

    fn masks(layout: &Layout) -> Vec<usize> {
        let mut all = vec![];
        layout.root.visit(&mut |n| {
            if let Kind::Icon { mask, .. } = n.kind {
                all.extend(mask);
            }
        });
        all
    }

    #[test]
    fn what_plays_from_youtube_is_given_a_heart() {
        let (mut p, orders) = tube(false);
        let all = layout(&p);
        assert_eq!(masks(&all), [HEART, SAVE], "none of them at rest");
        assert_eq!(all.images.len(), 4);
        let done = does(&mut p, &orders, pressed("heart"));
        assert!(matches!(done[..], [Order::Love(true)]), "{done:?}");
        stands(&mut p, false, true, None);
        // It stays at rest.
        assert_eq!(masks(&layout(&p)), [HEART_FULL, HEART_FULL, SAVE]);
        let done = does(&mut p, &orders, pressed("heart"));
        assert!(matches!(done[..], [Order::Love(false)]), "{done:?}");
        // Without an account the lists stay away. That there is none is said by who is asked.
        let done = does(&mut p, &orders, pressed("save"));
        assert!(matches!(done[..], [Order::Save]) && p.strip_saves.is_none());
        // A server knows of neither.
        let (p, _orders) = player(json!([with(1, "playing", json!([output_of_all()]))]));
        let all = layout(&p);
        assert!(!all.offers_press("heart") && !all.offers_press("save"));
        assert!(all.images.len() == 1 && masks(&all).is_empty());
    }

    #[test]
    fn what_plays_from_youtube_goes_into_a_list() {
        let (mut p, orders) = tube(true);
        // Somebody asked in the panel before.
        let before = Lists::There(vec![own("old", "旧的", false)].into());
        stands(&mut p, true, false, Some((3, before)));
        assert!(!layout(&p).offers_press("into-old"));
        let done = does(&mut p, &orders, pressed("save"));
        assert!(matches!(done[..], [Order::Save]), "{done:?}");
        assert!(!layout(&p).offers_press("into-old"));
        stands(&mut p, true, false, Some((4, Lists::Asked)));
        assert!(texts(&layout(&p)).contains(&"正在取你的歌单…".into()));
        let all = vec![own("PL-1", "开车", true), own("PL_2", "睡前", false)];
        stands(&mut p, true, false, Some((4, Lists::There(all.into()))));
        let all = layout(&p);
        assert!(texts(&all).contains(&"✓ 已在里面".into()));
        assert!(masks(&all).is_empty(), "the heart makes room for them");
        assert!(!all.offers_press("into-PL-1"), "once is enough");
        let done = does(&mut p, &orders, pressed("into-PL_2"));
        assert!(
            matches!(&done[..], [Order::SaveIn { ask: 4, list: Target::List(id, name) }]
                if id == "PL_2" && name == "睡前"),
            "{done:?}"
        );
        // It is said how far that is, and no other is chosen meanwhile.
        goes(&mut p, Went::Goes("睡前".into()));
        let all = layout(&p);
        assert!(texts(&all).contains(&"正在加到「睡前」…".into()));
        assert!(!all.offers_press("into-PL_2"));
        goes(&mut p, Went::In("睡前".into(), Added::Yes));
        assert!(texts(&layout(&p)).contains(&"✓ 已加入「睡前」".into()));
        goes(&mut p, Went::In("睡前".into(), Added::There));
        assert!(texts(&layout(&p)).contains(&"✓ 已经在「睡前」里".into()));
        p.save_in_strip(None);
        assert!(!texts(&layout(&p)).contains(&"加到歌单".into()));
        // Pressed once more, they go without a choice, and nothing is asked for that.
        does(&mut p, &orders, pressed("save"));
        let many = (0..400).map(|n| own(&format!("PL{n}"), "很多", false));
        let many: Vec<_> = many.collect();
        stands(&mut p, true, false, Some((5, Lists::There(many.into()))));
        assert!(texts(&layout(&p)).contains(&"其他的歌单在面板里".into()));
        assert!(does(&mut p, &orders, pressed("save")).is_empty());
        assert!(!layout(&p).offers_press("into-PL1"));
    }

    #[test]
    fn the_lists_go_as_soon_as_none_is_wanted() {
        let (ring, rung) = channel();
        let ring = std::sync::Mutex::new(ring);
        let bell = move || {
            let _ = ring.lock().unwrap().send(());
        };
        let (mut p, orders) = rings(true, Arc::new(bell));
        does(&mut p, &orders, pressed("save"));
        let lists = Lists::There(vec![own("PL", "睡前", false)].into());
        stands(&mut p, true, false, Some((1, lists)));
        let _ = rung.try_iter().count();
        does(&mut p, &orders, pressed("save"));
        assert_eq!(rung.try_iter().count(), 1, "it is drawn anew");
        assert!(!layout(&p).offers_press("into-PL"));
    }

    #[test]
    fn one_output_has_a_volume_to_pull_and_to_mute() {
        let (mut p, orders) = player(json!([with(
            1,
            "playing",
            json!([output("o1", percent(25, true))])
        )]));
        let all = layout(&p);
        assert_eq!(all.height, 96);
        assert!(all.progress.is_some_and(|p| p.moves));
        assert!(all.has_slider("main-o1") && all.has_slider("o-o1"));
        assert!(!all.offers_press("up") && !all.offers_press("part-o1"));
        let done = does(&mut p, &orders, pressed("mute"));
        assert!(
            matches!(&done[..], [Order::Mute { output, on: false }] if output == "o1"),
            "{done:?}"
        );
        // To set it is to hear it.
        let done = does(&mut p, &orders, set("main-o1", 200));
        assert!(
            matches!(done[0], Order::Volume { to, .. } if to == 20.0),
            "{done:?}"
        );
        assert!(matches!(done[1], Order::Mute { on: false, .. }), "{done:?}");
    }

    #[test]
    fn several_outputs_go_louder_together_and_one_can_leave() {
        let outputs = json!([
            output("o1", percent(25, false)),
            output("o2", percent(40, false))
        ]);
        let (mut p, orders) = player(json!([with(1, "playing", outputs)]));
        let all = layout(&p);
        assert!(!all.has_slider("main-o1") && all.has_slider("o-o1") && all.has_slider("o-o2"));
        let done = does(&mut p, &orders, pressed("up"));
        let to = |o: &Order| match o {
            Order::Volume { to, .. } => *to,
            _ => panic!("{o:?}"),
        };
        assert_eq!(done.iter().map(to).collect::<Vec<_>>(), [26.0, 41.0]);
        let done = does(&mut p, &orders, pressed("part-o2"));
        assert_eq!(done, [Order::Ungroup("o2".into())]);
    }

    #[test]
    fn an_output_that_does_not_say_how_loud_it_is_goes_by_steps() {
        let blind = json!({"type": "incremental"});
        let zones = json!([
            with(1, "playing", json!([output("o1", blind.clone())])),
            with(2, "paused", json!([output("o2", blind)]))
        ]);
        let (mut p, orders) = player(zones);
        assert!(!layout(&p).has_slider("main-o1") && !layout(&p).has_slider("o-o1"));
        for (button, of, up) in [
            ("down", "o1", false),
            ("up-o1", "o1", true),
            ("zdown-z2", "o2", false),
        ] {
            let done = does(&mut p, &orders, pressed(button));
            let output = of.into();
            assert_eq!(done, [Order::Nudge { output, up }], "{button}");
        }
        // Nothing can be set at all.
        let (p, _orders) = player(json!([with(
            1,
            "playing",
            json!([output("o1", Value::Null)])
        )]));
        let all = layout(&p);
        assert!(!all.offers_press("mute") && !all.offers_press("up"));
    }

    #[test]
    fn the_other_places_are_in_the_list_with_what_can_be_done_there() {
        let one = |n: u32, state| {
            with(
                n,
                state,
                json!([output(&format!("o{n}"), percent(30, false))]),
            )
        };
        let (mut p, orders) = player(json!([
            one(1, "playing"),
            one(2, "paused"),
            one(3, "playing")
        ]));
        let all = layout(&p);
        assert!(all.offers_press("move-z2") && !all.offers_press("show-z2"));
        assert!(all.offers_press("show-z3") && !all.offers_press("move-z3"));
        assert!(texts(&all).contains(&"正在播放「歌」".into()));
        // Only what says so takes the music elsewhere.
        all.root.visit(&mut |n| {
            if matches!(&n.click, Some(Click::Press(id)) if id == "move-z2") {
                assert!(matches!(&n.kind, Kind::Capsule { text } if text == "转到这里"));
            }
        });
        let done = does(&mut p, &orders, set("z-z2", 100));
        assert!(
            matches!(&done[..], [Order::Volume { output, to, .. }] if output == "o2" && *to == 10.0),
            "{done:?}"
        );
        let done = does(&mut p, &orders, pressed("join-z2"));
        assert_eq!(done, [Order::Group(vec!["o1".into(), "o2".into()])]);
        let done = does(&mut p, &orders, pressed("move-z2"));
        assert!(
            matches!(&done[..], [Order::Transfer { to, .. }] if to == "o2"),
            "{done:?}"
        );
        let done = does(&mut p, &orders, pressed("show-z3"));
        assert_eq!(done[0], Order::Keep("o3".into()));
    }

    #[test]
    fn a_turn_of_the_wheel_is_never_less_than_a_step() {
        // Three steps in all, none of them a whole number of thousandths.
        let volume = json!({"type": "number", "min": 0, "max": 3, "value": 1, "step": 1});
        let (mut p, orders) = player(json!([with(1, "playing", json!([output("o1", volume)]))]));
        let mut found = None;
        layout(&p).root.visit(&mut |n| {
            if let Kind::Slider {
                id, value, wheel, ..
            } = &n.kind
            {
                match id.as_str() {
                    "main-o1" => found = Some((*value, *wheel)),
                    _ => assert_eq!(*wheel, 0, "in the list it is for the list"),
                }
            }
        });
        let (value, wheel) = found.unwrap();
        assert!(wheel >= 334, "{wheel}");
        ordered(&orders);
        did(&mut p, &set("main-o1", value.saturating_sub(wheel)));
        assert!(matches!(ordered(&orders)[..], [Order::Volume { to, .. }] if to == 0.0));
        let (mut p, orders) = player(json!([with(
            1,
            "playing",
            json!([output("o1", steps_of(3, 3))])
        )]));
        ordered(&orders);
        did(&mut p, &set("main-o1", STEPS - wheel));
        assert!(matches!(ordered(&orders)[..], [Order::Volume { to, .. }, ..] if to == 2.0));
    }

    fn steps_of(max: u32, value: u32) -> Value {
        json!({"type": "number", "min": 0, "max": max, "value": value, "step": 1, "is_muted": true})
    }

    #[test]
    fn a_place_on_the_slider_is_the_step_next_to_it_from_end_to_end() {
        let all = [
            (1000, 0, 0.0),
            (1000, 1, 1.0),
            (1000, 500, 500.0),
            (1000, 1000, 1000.0),
            (2000, 0, 0.0),
            (2000, 1000, 2000.0),
            (45, 44, 2.0),
            (45, 22, 1.0),
        ];
        for (max, value, to) in all {
            let zone = with(1, "playing", json!([output("o1", steps_of(max, max / 3))]));
            let (mut p, orders) = player(json!([zone]));
            ordered(&orders);
            let is = Act::ItemSet {
                item: "main-o1".into(),
                value,
                done: false,
            };
            did(&mut p, &is);
            let held = p.held_at();
            assert_eq!(held, Some(to), "{value} of {max}");
        }
    }

    #[test]
    fn what_cannot_be_set_stays_muted() {
        // It says neither how loud it is nor how loud it can be.
        let blind = json!({"type": "incremental", "is_muted": true});
        let zone = with(1, "playing", json!([output("o1", blind)]));
        let (mut p, orders) = player(json!([zone]));
        ordered(&orders);
        did(&mut p, &set("main-o1", 300));
        let done = ordered(&orders);
        assert!(done.is_empty(), "{done:?}");
    }

    #[test]
    fn a_pause_in_the_words_is_told_and_without_words_the_album_is_there() {
        let (mut p, _orders) = player(json!([zone(1, "playing", "歌", 1)]));
        let song = p.sung().unwrap();
        let words = [(2_000, "一"), (4_000, " "), (6_000, "二"), (8_000, "")];
        let words: Vec<_> = words.map(|(at, text)| (at, text.to_string())).into();
        p.learn(song.clone(), Words::timed(words));
        let lines = layout(&p).lines;
        let all: Vec<_> = lines.iter().map(|l| (l.at, l.text.as_str())).collect();
        assert_eq!(
            all,
            [
                (0, "前奏"),
                (2_000, "一"),
                (4_000, "间奏"),
                (6_000, "二"),
                (8_000, "尾奏")
            ]
        );
        p.learn(song, Words::None);
        let all = layout(&p);
        assert!(all.lines.is_empty() && texts(&all).contains(&"没有歌词".into()));
    }

    #[test]
    fn a_stream_and_many_zones_with_long_names_still_fit() {
        let mut zones: Vec<_> = (1..=100)
            .map(|n| {
                with(
                    n,
                    "playing",
                    json!([output(&format!("o{n}"), percent(30, false))]),
                )
            })
            .collect();
        for zone in &mut zones {
            zone["display_name"] = json!("很长的名字".repeat(80));
            zone["now_playing"]["length"] = Value::Null;
        }
        let (p, _orders) = player(json!(zones));
        let all = layout(&p);
        assert!(all.progress.is_none() && texts(&all).contains(&"直播".into()));
    }

    #[test]
    fn all_of_it_is_in_english_too() {
        let named = |n: u32, state: &str, outputs: &[u32]| {
            let output = |o: &u32| {
                json!({"output_id": format!("o{o}"), "display_name": format!("Speaker {o}"),
                    "volume": percent(30, *o == 1), "can_group_with_output_ids": ["o1", "o3"]})
            };
            json!({"zone_id": format!("z{n}"), "display_name": "", "state": state,
                "outputs": outputs.iter().map(output).collect::<Vec<_>>(),
                "now_playing": {"three_line": {"line1": "Song"}}})
        };
        let zones = json!([
            named(1, "playing", &[1, 2]),
            named(3, "paused", &[3]),
            named(4, "playing", &[4])
        ]);
        let clean = |player: &Player| {
            let all = format!("{:?}", of(player).unwrap());
            assert!(!lang::has_chinese(&all), "{all}");
            texts(&layout(player))
        };
        lang::with(lang::Lang::En, || {
            let (mut p, _orders) = player(zones);
            let all = clean(&p);
            for text in [
                "Live",
                "Muted",
                "Ungroup",
                "Group",
                "Move Here",
                "Switch",
                "Playing “Song”",
                "Unnamed Zone",
            ] {
                assert!(all.contains(&text.into()), "{text}: {all:?}");
            }
            // Only a song with an end has words.
            let mut song = named(1, "playing", &[1]);
            song["now_playing"]["length"] = json!(200);
            let mut all = Zones::default();
            all.hear("Subscribed", &json!({"zones": [song]}));
            p.news(News::Zones(all));
            let song = p.sung().unwrap();
            p.learn(song, Words::None);
            assert!(clean(&p).contains(&"No lyrics".into()));
            let strip = crate::strip::of(&p).unwrap();
            assert!(strip.fits(0) && !lang::has_chinese(&format!("{strip:?}")));

            let (source, output) = (Source::YouTube, Some("o1".into()));
            p.news(News::Source { source, output });
            let mut all = Zones::default();
            all.hear("Subscribed", &json!({"zones": [named(1, "playing", &[1])]}));
            p.news(News::Zones(all));
            p.strip_saves = Some((1, std::time::Instant::now()));
            stands(&mut p, true, false, Some((2, Lists::Asked)));
            assert!(clean(&p).contains(&"Loading your playlists…".into()));
            let own = vec![own("a", "Mix", true), own("b", "Drive", false)];
            stands(&mut p, true, false, Some((2, Lists::There(own.into()))));
            let all = clean(&p);
            assert!(all.contains(&"✓ Added".into()) && all.contains(&"+ Add".into()));
            goes(&mut p, Went::In("Drive".into(), Added::Yes));
            assert!(clean(&p).contains(&"✓ Added to “Drive”".into()));
        });
    }

    #[test]
    fn there_is_a_picture_even_without_a_cover() {
        assert!(ICON.len() < 1 << 20);
        let side = |at: usize| u32::from_be_bytes(ICON[at..at + 4].try_into().unwrap());
        assert!(side(16) <= 256 && side(20) <= 256);
    }
}
