//! What FinalTools shows over its input box: what plays, its transport, and where it plays. FinalTools draws it; this says
//! what is on it, and does what the person does there. As blocks it is in [`crate::blocks`], unless the person chose this one,
//! the classic.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::core::strip::{
    Act, Amount, Button, Choice, Icon, Item, ItemButton, Line, Progress, Strip, MAX_ITEMS,
    MAX_LABEL, MAX_LENGTH, MAX_TEXT, STEPS,
};
use ft_plugin_guest::Remote;
use lang::{tr, trf};

use crate::finder::Told;
use crate::link::{Order, Target};
use crate::lock;
use crate::lyrics::sheet::Verse;
use crate::lyrics::Words;
use crate::player::Player;
use crate::rest::{Now, Rest};
use crate::tube::{went_in, Lists, Saving, Went};
use crate::zones::{Output, Playing, State, Zone};

/// While a volume is held or on its way it is followed this often.
const FOLLOWS: Duration = Duration::from_millis(100);
/// The server tells whole seconds, about when they begin. This far from what FinalTools counted, it is told anew.
const OFF: u32 = 400;

/// The lists that a song can go to are there for so long when none is chosen. FinalTools does not tell that the pointer left.
const CHOOSES: Duration = Duration::from_secs(20);
/// And for so long once the song is in one, which is said there.
const DONE: Duration = Duration::from_millis(1500);

/// At most `most` characters of it.
pub(crate) fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

pub(crate) fn item_id(kind: &str, id: &str) -> String {
    let raw = format!("{kind}-{id}");
    if ft_plugin_guest::core::ui::is_id(&raw) {
        return raw;
    }
    // IDs from the server need not fit the host alphabet or size. Resolve these against
    // the current zones on click, so reordering cannot redirect an action.
    let mut hash = DefaultHasher::new();
    id.hash(&mut hash);
    format!("{kind}.{:x}", hash.finish())
}

pub(crate) fn named(name: &str, fallback: &str) -> String {
    if name.trim().is_empty() {
        fallback.into()
    } else {
        cut(name, MAX_TEXT)
    }
}

fn button(id: &str, icon: Icon, label: &str, enabled: bool) -> Button {
    Button {
        id: id.into(),
        icon,
        label: label.into(),
        strong: false,
        enabled,
    }
}

/// One of the outputs that play it.
fn output(o: &Output, alone: bool) -> Item {
    let volume = o.volume.as_ref();
    let part = volume.and_then(|v| Some((v, v.part()?)));
    let amount = part.map(|(v, part)| Amount {
        value: (part * f64::from(STEPS)).round() as u16,
        text: match v.muted {
            Some(true) => tr!("静音", "Muted").into(),
            _ => cut(&v.shown().unwrap_or_default(), MAX_LABEL),
        },
    });
    let parts = ItemButton {
        id: "part".into(),
        label: tr!("移出", "Ungroup").into(),
    };
    Item {
        id: item_id("o", &o.id),
        title: named(&o.name, tr!("未命名设备", "Unnamed Device")),
        on: true,
        amount,
        buttons: if alone { vec![] } else { vec![parts] },
        ..Item::default()
    }
}

/// Another zone: to be shown when it plays something of its own, or to go on in; and to play along.
fn other(z: &Zone, moves: bool, joins: bool) -> Item {
    let button = |id: &str, label: &str| ItemButton {
        id: id.into(),
        label: label.into(),
    };
    let plays = z.state == State::Playing;
    let song = z.playing.as_ref().and_then(|p| p.lines.line1.as_ref());
    let mut buttons = Vec::new();
    if joins {
        buttons.push(button("join", tr!("一起播放", "Group")));
    }
    if plays {
        buttons.push(button("show", tr!("切换", "Switch")));
    } else if moves {
        buttons.push(button("move", tr!("转到这里", "Move Here")));
    }
    Item {
        id: item_id("z", &z.id),
        title: named(&z.name, tr!("未命名区域", "Unnamed Zone")),
        detail: match (plays, song) {
            (true, Some(song)) => cut(&trf!("正在播放「{song}」", "Playing “{song}”"), MAX_TEXT),
            (true, None) => tr!("正在播放", "Playing").into(),
            _ => String::new(),
        },
        buttons,
        ..Item::default()
    }
}

pub(crate) fn title(playing: &Playing) -> String {
    cut(
        playing
            .lines
            .line1
            .as_deref()
            .unwrap_or(tr!("未知曲目", "Unknown Track")),
        MAX_TEXT,
    )
}

/// As the server told it.
pub(crate) fn progress(zone: &Zone) -> Option<Progress> {
    let playing = zone.playing.as_ref()?;
    let ms = |s: f64| (s.max(0.0) * 1000.0).min(f64::from(MAX_LENGTH)) as u32;
    let length = playing.length.filter(|l| *l > 0.0)?;
    Some(Progress {
        at: ms(playing.position.unwrap_or(0.0)),
        of: ms(length),
        moves: zone.state == State::Playing,
        seeks: zone.seek,
    })
}

/// The words of what plays, when it is known when each is sung.
pub(crate) fn sung(player: &Player) -> Vec<Line> {
    let zone = player.live();
    match player.words() {
        Some(Words::Timed(all)) if zone.and_then(progress).is_some() => {
            let means = player.look().meaning;
            let line = |v: &Verse| Line {
                at: v.at,
                text: v.text.clone(),
                sung: v.sung.clone(),
                under: if means {
                    v.under.clone()
                } else {
                    String::new()
                },
            };
            all.verses.iter().map(line).collect()
        }
        _ => vec![],
    }
}

/// What there is to show now on a FinalTools that takes no blocks, or for who likes it better; None while nothing is played, or there is no telling.
pub fn of(player: &Player) -> Option<Strip> {
    let zone = player.live()?;
    let playing = zone.playing.as_ref()?;
    let lines = &playing.lines;
    let line = |l: &Option<String>| cut(l.as_deref().unwrap_or_default(), MAX_TEXT);
    let moves = zone.state == State::Playing;
    let progress = progress(zone);
    let (main, icon, label) = match zone.main() {
        Some("pause") => ("pause", Icon::Pause, tr!("暂停", "Pause")),
        Some("stop") => ("stop", Icon::Stop, tr!("停止", "Stop")),
        _ => ("play", Icon::Play, tr!("播放", "Play")),
    };
    let main = Button {
        strong: true,
        ..button(main, icon, label, zone.main().is_some())
    };
    let joinable = player.joinable();
    let zones = player.view().zones();
    let all = zones.iter().flat_map(|z| &z.all);
    let others = all.filter(|z| z.id != zone.id).map(|z| {
        let joins = matches!(&z.outputs[..], [one] if joinable.iter().any(|j| j.1.id == one.id));
        other(z, zone.queue != Some(0), joins)
    });
    let alone = zone.outputs.len() < 2;
    let items = zone.outputs.iter().map(|o| output(o, alone)).chain(others);
    let mut ids = HashSet::new();
    Some(Strip {
        title: title(playing),
        detail: line(&lines.line2),
        text: line(&lines.line3),
        lines: sung(player),
        note: if progress.is_none() && moves {
            tr!("直播", "Live").into()
        } else {
            String::new()
        },
        progress,
        choice: Some(Choice {
            label: named(&zone.name, tr!("未命名区域", "Unnamed Zone")),
            title: tr!("在哪里播放", "Play On").into(),
            items: items
                .filter(|item| ids.insert(item.id.clone()))
                .take(MAX_ITEMS)
                .collect(),
        }),
        buttons: vec![
            button(
                "previous",
                Icon::Previous,
                tr!("上一首", "Previous"),
                zone.previous,
            ),
            main,
            button("next", Icon::Next, tr!("下一首", "Next"), zone.next),
        ],
        quiet: true,
        ..Strip::default()
    })
}

/// What is asked in the strip about the song that is to go into a list.
pub(crate) fn saving(player: &Player) -> Option<Saving> {
    let (before, _) = player.strip_saves?;
    let saving = player.tube()?.saving?;
    (saving.ask != before).then_some(*saving)
}

/// The person wants what plays in a list, or does not any more.
fn save(player: &mut Player) {
    let Some(tube) = player.tube() else { return };
    if player.strip_saves.is_some() {
        return player.save_in_strip(None);
    }
    // Without an account there are none, which is said.
    if tube.signed {
        let before = tube.saving.map_or(0, |s| s.ask);
        player.save_in_strip(Some((before, Instant::now() + CHOOSES)));
    }
    player.order(Order::Save);
}

/// The song goes into the list with this button, if that is there. Whether it was one of them.
fn save_in(player: &mut Player, button: &str) -> bool {
    let Some(Saving {
        ask,
        lists: Lists::There(lists),
        ..
    }) = saving(player)
    else {
        return false;
    };
    let list = lists.iter().find(|l| item_id("into", &l.id) == button);
    if let Some(list) = list {
        let list = Target::List(list.id.clone(), list.title.clone());
        player.order(Order::SaveIn { ask, list });
    }
    list.is_some()
}

/// What is only there while YouTube plays: the heart, and the person's lists. Whether the button was for one of them.
fn keeps(player: &mut Player, button: &str) -> bool {
    match button {
        "heart" => {
            if let Some(tube) = player.tube() {
                player.order(Order::Love(!tube.loved));
            }
        }
        "save" => save(player),
        _ => return save_in(player, button),
    }
    true
}

/// The output of a zone that has only one.
fn only(player: &Player, zone: &str) -> Option<String> {
    let zone = player.view().zones()?.all.iter().find(|z| z.id == zone)?;
    match &zone.outputs[..] {
        [one] => Some(one.id.clone()),
        _ => None,
    }
}

/// The person did this with another zone.
fn elsewhere(player: &mut Player, what: &str, zone: &str) {
    match what {
        "show" => player.choose_zone(zone),
        "move" => player.transfer(zone),
        "join" => {
            if let Some(output) = only(player, zone) {
                player.join(&output);
            }
        }
        _ => {}
    }
}

/// The person did this. What is not there any more is passed over by the player.
pub fn did(player: &mut Player, act: &Act) {
    if let Act::Pressed { button } = act {
        if keeps(player, button) {
            return;
        }
    }
    let own = |item: &str, kind: &str| {
        if let Some(id) = item.strip_prefix(kind).and_then(|s| s.strip_prefix('-')) {
            return Some(id.to_owned());
        }
        let zones = &player.view().zones()?.all;
        if ["z", "zdown", "zup", "show", "move", "join"].contains(&kind) {
            zones
                .iter()
                .find(|z| item_id(kind, &z.id) == item)
                .map(|z| z.id.clone())
        } else {
            player
                .live()?
                .outputs
                .iter()
                .find(|o| item_id(kind, &o.id) == item)
                .map(|o| o.id.clone())
        }
    };
    match act {
        Act::Pressed { button } => {
            let all = ["previous", "play", "pause", "stop", "next"];
            if let Some(what) = all.into_iter().find(|w| w == button) {
                return player.control(what);
            }
            let zone = player.live();
            if button == "mute" {
                let muted = zone.and_then(|z| z.muted());
                return player.mute(muted == Some(false));
            }
            // Of blocks: the volume of all that play it, or what was pressed in the row of one.
            if let Some(up) = ["down", "up"].iter().position(|w| w == button) {
                let outputs = zone.iter().flat_map(|z| &z.outputs);
                let ids: Vec<String> = outputs.map(|o| o.id.clone()).collect();
                return ids.iter().for_each(|id| player.nudge(id, up == 1));
            }
            for (kind, up) in [("down", false), ("up", true)] {
                if let Some(output) = own(button, kind) {
                    return player.nudge(&output, up);
                }
                if let Some(zone) = own(button, &format!("z{kind}")) {
                    if let Some(output) = only(player, &zone) {
                        return player.nudge_in(Some(&zone), &output, up);
                    }
                }
            }
            if let Some(output) = own(button, "part") {
                return player.part(&output);
            }
            for kind in ["show", "move", "join"] {
                if let Some(zone) = own(button, kind) {
                    return elsewhere(player, kind, &zone);
                }
            }
        }
        Act::Sought { at } => {
            if let Some(song) = player.strip_song {
                player.seek(song, (at / 1000) as i32);
            }
        }
        Act::ItemPressed { item, button } => match (button.as_str(), own(item, "z")) {
            (what, Some(zone)) => elsewhere(player, what, &zone),
            ("part", None) => {
                if let Some(output) = own(item, "o") {
                    player.part(&output);
                }
            }
            _ => {}
        },
        Act::ItemSet { item, value, done } => {
            let zone = own(item, "z");
            let output = match &zone {
                Some(zone) => only(player, zone),
                None => own(item, "main").or_else(|| own(item, "o")),
            };
            if let Some(output) = output {
                let part = f64::from(*value) / f64::from(STEPS);
                player.hold_in(zone.as_deref(), &output, part);
                if *done {
                    player.let_go();
                }
            }
        }
    }
}

/// Where the progress is said, in the fields or in the blocks.
fn clock(strip: &mut Strip) -> &mut Option<Progress> {
    match &mut strip.layout {
        Some(layout) => &mut layout.progress,
        None => &mut strip.progress,
    }
}

/// What was sent last, and when: FinalTools counts on from there.
#[derive(Default)]
struct Sent {
    strip: Option<Strip>,
    cover: Option<Arc<Vec<u8>>>,
    at: Option<Instant>,
    /// The position the server told last, and since when it is known.
    told: Option<(u64, u32, Instant)>,
}

impl Sent {
    /// Whether `strip` is to be sent at `now`, with its progress counted on to then. `song` tells one from the next.
    fn next(
        &mut self,
        mut strip: Option<Strip>,
        cover: Option<Arc<Vec<u8>>>,
        song: u64,
        now: Instant,
    ) -> Option<Option<Strip>> {
        let since = |then: Instant| now.saturating_duration_since(then).as_millis() as u32;
        if let Some(p) = strip
            .as_mut()
            .and_then(|s| clock(s).as_mut())
            .filter(|p| p.moves)
        {
            // Something else changed within the second.
            match self.told {
                Some((of, at, then)) if of == song && at == p.at => {
                    p.at = (p.at + since(then).min(999)).min(p.of);
                }
                _ => self.told = Some((song, p.at, now)),
            }
        } else {
            self.told = None;
        }
        // Where FinalTools has it by now.
        let counted = |s: &Strip| {
            let gone = self.at.map_or(0, since);
            let p = s.clock()?;
            Some(if p.moves {
                p.at.saturating_add(gone).min(p.of)
            } else {
                p.at
            })
        };
        let same = match (&self.strip, &strip) {
            (Some(was), Some(is)) => {
                let still = |s: &Strip| {
                    let mut s = s.clone();
                    clock(&mut s).iter_mut().for_each(|p| p.at = 0);
                    s
                };
                let near = match (counted(was), is.clock()) {
                    (Some(was), Some(is)) => was.abs_diff(is.at) <= OFF,
                    _ => true,
                };
                near && still(was) == still(is)
            }
            (None, None) => true,
            _ => false,
        };
        let pictured = match (&self.cover, &cover) {
            (Some(was), Some(is)) => Arc::ptr_eq(was, is),
            (None, None) => true,
            _ => false,
        };
        if same && (pictured || strip.is_none()) {
            return None;
        }
        (self.strip, self.cover, self.at) = (strip.clone(), cover, Some(now));
        Some(strip)
    }
}

/// How long to wait for the next ring: while a volume is on its way it is followed, and what does not play any more goes
/// when it is time.
fn wait(moves: bool, left: Option<Duration>, chooses: Option<Duration>) -> Option<Duration> {
    let left = left.filter(|l| !l.is_zero());
    let follows = moves.then_some(FOLLOWS);
    left.into_iter().chain(follows).chain(chooses).min()
}

/// How long the lists are still to be there. They go when it is time, soon after the song is in one, and when there is a
/// window, which has its own.
fn chooses(player: &mut Player, now: Instant) -> Option<Duration> {
    let went = saving(player).map(|s| s.went);
    let watched = player.watched || went == Some(Went::Not);
    if let (Some(Went::In(..)), Some((_, until))) = (went, &mut player.strip_saves) {
        *until = (*until).min(now + DONE);
    }
    player.strip_saves.take_if(|s| watched || s.1 <= now);
    player.strip_saves.map(|s| s.1 - now)
}

/// Whether the strip of blocks says this itself, where the list was chosen.
fn says(player: &Player, told: &Told) -> bool {
    match saving(player).map(|s| s.went) {
        Some(Went::In(name, added)) => *told == went_in(&name, added),
        _ => false,
    }
}

/// Shows what `player` has, each time it `rings`, until it is closed. Without a window it says what went wrong as well.
pub fn show(player: Arc<Mutex<Player>>, remote: Remote, rings: Receiver<()>) {
    std::thread::spawn(move || {
        let blocks = remote.takes_blocks();
        let (mut sent, mut rest) = (Sent::default(), Rest::default());
        loop {
            let (strip, cover, song, told, wait) = {
                let mut player = lock(&player);
                if player.is_closed() {
                    break;
                }
                player.follow();
                let mut told = match player.watched {
                    true => vec![],
                    false => player.take_told(),
                };
                let cover = player.cover();
                let left = rest.left(Now::of(&player), Instant::now());
                let chooses = chooses(&mut player, Instant::now());
                let strip = match blocks && !player.look().classic {
                    true => crate::blocks::of(&player),
                    false => of(&player),
                };
                let strip = strip.filter(|_| left != Some(Duration::ZERO));
                if strip.as_ref().is_some_and(|s| s.layout.is_some()) {
                    told.retain(|t| !says(&player, t));
                }
                let wait = wait(player.waits(), left, chooses);
                (strip, cover, player.song(), told, wait)
            };
            for told in told {
                let level = if told.wrong {
                    Level::Warning
                } else {
                    Level::Info
                };
                remote.notify(&told.text, level);
            }
            let shown = strip
                .as_ref()
                .and_then(|s| s.clock())
                .filter(|p| p.seeks)
                .map(|_| song);
            if let Some(strip) = sent.next(strip, cover, song, Instant::now()) {
                let cover = sent.cover.as_ref().map(|c| c.as_slice());
                match strip {
                    Some(Strip {
                        layout: Some(layout),
                        ..
                    }) => {
                        let pictures =
                            crate::blocks::pictures(cover.unwrap_or(crate::blocks::ICON), &layout);
                        remote.blocks(*layout, &pictures);
                    }
                    strip => remote.strip(strip.map(|s| (cover.unwrap_or_default(), s))),
                }
            }
            lock(&player).strip_song = shown;
            let rung = match wait {
                Some(wait) => rings.recv_timeout(wait),
                None => rings.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match rung {
                Err(RecvTimeoutError::Disconnected) => break,
                _ => while rings.try_recv().is_ok() {},
            }
        }
        remote.strip(None);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::zone;
    use crate::link::{Input, News, Order, Side};
    use crate::tube::Added;
    use crate::zones::Zones;
    use lang::Lang;
    use serde_json::{json, Value};
    use std::sync::mpsc::channel;

    fn player(zones: Value) -> (Player, Receiver<Input>) {
        let (tx, orders) = channel();
        let mut player = Player::new(tx, Arc::new(|| ()));
        player.choose(Some("o1".into()));
        tell(&mut player, zones);
        (player, orders)
    }

    fn tell(player: &mut Player, zones: Value) {
        let mut all = Zones::default();
        all.hear("Subscribed", &json!({"zones": zones}));
        player.news(News::Zones(all));
    }

    fn ordered(orders: &Receiver<Input>) -> Vec<Order> {
        let order = |i| match i {
            Input::Order(order) => Some(order),
            _ => None,
        };
        orders.try_iter().filter_map(order).collect()
    }

    /// Zone 1 with this instead.
    fn with(state: &str, more: Value) -> Value {
        let mut zone = zone(1, state, "歌", 30);
        for (key, value) in more.as_object().unwrap() {
            zone[key] = value.clone();
        }
        zone
    }

    #[test]
    fn it_shows_what_plays_and_where() {
        let volume = json!({"type": "number", "min": 0, "max": 100, "value": 25, "step": 1, "is_muted": false});
        let zone1 = json!({"outputs": [{"output_id": "o1", "display_name": "书房", "volume": volume,
            "can_group_with_output_ids": ["o1", "o2"]}]});
        let (mut p, orders) = player(json!([
            with("playing", zone1),
            zone(2, "paused", "B", 3),
            zone(3, "playing", "C", 3)
        ]));
        let s = of(&p).unwrap();
        assert!(s.fits(0), "{s:?}");
        assert_eq!(s.title, "歌");
        assert!(s.quiet, "the buttons come with the pointer");
        let progress = s.progress.unwrap();
        assert!(progress.moves && progress.of > 0);
        let choice = s.choice.unwrap();
        let of_items: Vec<_> = choice
            .items
            .iter()
            .map(|i| {
                let buttons: Vec<_> = i.buttons.iter().map(|b| b.id.as_str()).collect();
                (
                    i.id.as_str(),
                    i.on,
                    i.amount.as_ref().map(|a| a.value),
                    buttons,
                )
            })
            .collect();
        assert_eq!(
            of_items,
            [
                ("o-o1", true, Some(250), vec![]),
                ("z-z2", false, None, vec!["join", "move"]),
                ("z-z3", false, None, vec!["show"]),
            ]
        );
        ordered(&orders);
        let press = |item: &str, button: &str| Act::ItemPressed {
            item: item.into(),
            button: button.into(),
        };
        did(
            &mut p,
            &Act::Pressed {
                button: "pause".into(),
            },
        );
        did(
            &mut p,
            &Act::Pressed {
                button: "eject".into(),
            },
        );
        did(&mut p, &press("z-z2", "join"));
        did(&mut p, &press("z-z3", "show"));
        let done = ordered(&orders);
        assert!(
            matches!(&done[0], Order::Control { zone, what: "pause" } if zone == "z1"),
            "{done:?}"
        );
        assert_eq!(done[1], Order::Group(vec!["o1".into(), "o2".into()]));
        assert_eq!(done[2], Order::Keep("o3".into()));
    }

    #[test]
    fn the_words_are_there_when_they_are_wanted_and_are_of_this_song() {
        let (mut p, _orders) = player(json!([zone(1, "playing", "歌", 1)]));
        let song = p.sung().unwrap();
        assert_eq!(song.title, "歌");
        p.learn(song.clone(), Words::timed(vec![(1_000, "一".into())]));
        let s = of(&p).unwrap();
        assert!(s.fits(0));
        assert_eq!((s.lines.len(), s.lines[0].at), (1, 1_000));
        tell(&mut p, json!([zone(1, "playing", "下一首", 1)]));
        assert!(of(&p).unwrap().lines.is_empty());
        p.learn(p.sung().unwrap(), Words::Plain(vec!["一".into()].into()));
        assert!(p.words().is_some() && of(&p).unwrap().lines.is_empty());
        let look = p.look();
        p.set_look(crate::kept::Look {
            lyrics: false,
            ..look
        });
        assert_eq!((p.sung(), p.words()), (None, None));
    }

    #[test]
    fn there_is_none_without_music_or_a_server() {
        let (mut p, _orders) = player(json!([with("stopped", json!({"now_playing": null}))]));
        assert_eq!(of(&p), None);
        tell(&mut p, json!([zone(1, "playing", "歌", 1)]));
        assert!(of(&p).is_some());
        p.news(News::Lost);
        assert_eq!(of(&p), None);
    }

    #[test]
    fn the_lists_go_when_none_is_chosen_and_when_there_is_a_window() {
        let (tx, _orders) = channel();
        let mut player = Player::new(tx, Arc::new(|| ()));
        let now = Instant::now();
        assert_eq!(chooses(&mut player, now), None);
        player.strip_saves = Some((0, now + CHOOSES));
        assert_eq!(chooses(&mut player, now), Some(CHOOSES));
        assert_eq!(chooses(&mut player, now + CHOOSES), None);
        assert!(player.strip_saves.is_none());
        player.strip_saves = Some((0, now + CHOOSES));
        player.watched = true;
        assert_eq!(chooses(&mut player, now), None);
        assert!(player.strip_saves.is_none());
    }

    #[test]
    fn the_lists_go_soon_after_the_song_is_in_one_and_at_once_when_it_is_not() {
        let (tx, _orders) = channel();
        let mut player = Player::new(tx, Arc::new(|| ()));
        let output = None;
        let source = crate::kept::Source::YouTube;
        player.news(News::Source { source, output });
        let went = |player: &mut Player, went| {
            let saving = Some(Box::new(Saving {
                ask: 1,
                title: String::from("歌").into(),
                lists: Lists::Asked,
                went,
            }));
            player.news(News::Tube(crate::tube::Standing {
                saving,
                ..Default::default()
            }));
        };
        let now = Instant::now();
        player.strip_saves = Some((0, now + CHOOSES));
        went(&mut player, Went::Goes("睡前".into()));
        assert_eq!(chooses(&mut player, now), Some(CHOOSES));
        went(&mut player, Went::In("睡前".into(), Added::Yes));
        assert_eq!(chooses(&mut player, now), Some(DONE));
        // It is not put off by looking again.
        let later = now + DONE / 2;
        assert_eq!(chooses(&mut player, later), Some(DONE / 2));
        // Told there, it is not told a second time. Once the lists are gone it is.
        let done = went_in("睡前", Added::Yes);
        assert_eq!(&*done.text, "已加到歌单「睡前」");
        assert!(says(&player, &done));
        assert!(!says(&player, &went_in("开车", Added::Yes)));
        // A TV that is called the same is something else, and so is what went wrong.
        for (text, wrong) in [
            ("已连接电视「睡前」", false),
            ("Connected to “睡前”", false),
            ("没能加到歌单「睡前」", true),
        ] {
            let text = String::from(text).into();
            assert!(!says(&player, &Told { text, wrong }));
        }
        // It was said in the language from before.
        assert!(lang::with(Lang::En, || says(&player, &done)));
        assert_eq!(chooses(&mut player, now + DONE), None);
        assert!(!says(&player, &done));
        player.strip_saves = Some((0, now + CHOOSES));
        went(&mut player, Went::Not);
        assert_eq!(chooses(&mut player, now), None);
    }

    #[test]
    fn a_volume_that_is_dragged_ends_where_it_is_let_go() {
        let volume = json!({"type": "number", "min": 0, "max": 100, "value": 50, "step": 1, "is_muted": false});
        let zone1 =
            json!({"outputs": [{"output_id": "o1", "display_name": "书房", "volume": volume}]});
        let (mut p, orders) = player(json!([with("playing", zone1)]));
        ordered(&orders);
        did(
            &mut p,
            &Act::ItemSet {
                item: "o-o1".into(),
                value: 200,
                done: true,
            },
        );
        let done = ordered(&orders);
        assert!(
            matches!(&done[..], [Order::Volume { to, .. }] if *to == 20.0),
            "{done:?}"
        );
        assert!(!p.holds());
    }

    #[test]
    fn a_cover_is_asked_for_once_and_stays_until_the_next_is_there() {
        let (tx, orders) = channel();
        let mut p = Player::new(tx, Arc::new(|| ()));
        p.choose(Some("o1".into()));
        p.want_covers();
        let song = |image: &str| {
            json!([with(
                "playing",
                json!({"now_playing": {"image_key": image, "length": 9, "three_line": {"line1": image}}})
            )])
        };
        let asked = || {
            ordered(&orders).into_iter().find_map(|o| match o {
                Order::Picture {
                    key,
                    side: Side::Small,
                    ask,
                } => Some((key, ask)),
                _ => None,
            })
        };
        tell(&mut p, song("a"));
        let (key, ask) = asked().unwrap();
        tell(&mut p, song("a"));
        assert_eq!((key.as_str(), asked()), ("a", None));
        let came = |p: &mut Player, key: &str, ask, of: &[u8]| {
            p.news(News::Picture {
                key: key.into(),
                side: Side::Small,
                ask,
                picture: Some(of.to_vec()),
            })
        };
        came(&mut p, "a", ask, b"A");
        assert_eq!(p.cover().unwrap().as_slice(), b"A");
        assert!(p.take_pictures().is_empty(), "it is not the window's");
        tell(&mut p, song("b"));
        let (_, later) = asked().unwrap();
        came(&mut p, "a", ask, b"late");
        assert_eq!(p.cover().unwrap().as_slice(), b"A");
        came(&mut p, "b", later, b"B");
        assert_eq!(p.cover().unwrap().as_slice(), b"B");
        // One that was on its way when the server went is asked for again.
        tell(&mut p, song("c"));
        assert!(asked().is_some());
        p.news(News::Lost);
        tell(&mut p, song("c"));
        assert!(asked().is_some());
        p.news(News::Lost);
        let bare = json!({"now_playing": {"three_line": {"line1": "D"}}});
        tell(&mut p, json!([with("playing", bare)]));
        assert!(p.cover().is_none());
    }

    #[test]
    fn seeking_a_song_after_it_has_ended_is_ignored() {
        let mut a = zone(1, "playing", "A", 3);
        a["is_seek_allowed"] = json!(true);
        let (mut p, orders) = player(json!([a]));
        p.strip_song = Some(p.song());
        tell(
            &mut p,
            json!([with("playing", json!({"is_seek_allowed": true}))]),
        );
        ordered(&orders);
        let seek = Act::Sought { at: 20_000 };
        did(&mut p, &seek);
        assert!(ordered(&orders).is_empty());
        p.strip_song = Some(p.song());
        did(&mut p, &seek);
        assert!(matches!(
            &ordered(&orders)[..],
            [Order::Seek { to: 20, .. }]
        ));
    }

    #[test]
    fn incomplete_names_and_unusual_ids_still_give_a_working_strip() {
        let mut other = zone(2, "playing", "B", 1);
        other["zone_id"] = json!("房间 / 2");
        other["display_name"] = json!(" ");
        let first =
            json!({"display_name": "", "outputs": [{"output_id": "o1"}, {"output_id": "a/b"}]});
        let (mut p, orders) = player(json!([with("playing", first), other]));
        let strip = of(&p).unwrap();
        assert!(strip.fits(0), "{strip:?}");
        let item = strip.choice.unwrap().items[2].id.clone();
        ordered(&orders);
        did(
            &mut p,
            &Act::ItemPressed {
                item,
                button: "show".into(),
            },
        );
        assert!(ordered(&orders).contains(&Order::Keep("o2".into())));
    }

    #[test]
    fn another_zone_brings_its_own_cover_at_once() {
        let (tx, orders) = channel();
        let mut p = Player::new(tx, Arc::new(|| ()));
        p.choose(Some("o1".into()));
        p.want_covers();
        let bare = json!({"now_playing": {"three_line": {"line1": "C"}}});
        let mut third = zone(3, "paused", "C", 1);
        third["now_playing"] = bare["now_playing"].clone();
        let zones = json!([zone(1, "playing", "A", 1), zone(2, "paused", "B", 1), third]);
        tell(&mut p, zones);
        let show = |p: &mut Player, zone: &str| {
            let (item, button) = (format!("z-{zone}"), "show".into());
            did(p, &Act::ItemPressed { item, button });
        };
        // No news from the server in between: these zones say nothing by themselves.
        ordered(&orders);
        show(&mut p, "z2");
        let asked = ordered(&orders).into_iter().find_map(|o| match o {
            Order::Picture { key, ask, .. } => Some((key, ask)),
            _ => None,
        });
        let (key, ask) = asked.unwrap();
        assert_eq!(key, "cover of B");
        p.news(News::Picture {
            key,
            side: Side::Small,
            ask,
            picture: Some(b"B".to_vec()),
        });
        assert_eq!(p.cover().unwrap().as_slice(), b"B");
        show(&mut p, "z3");
        assert_eq!(p.cover(), None, "it has none");
    }

    #[test]
    fn it_is_sent_only_when_finaltools_would_have_it_wrong() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let strip = |at: u32, title: &str| {
            Some(Strip {
                title: title.into(),
                progress: Some(Progress {
                    at,
                    of: 100_000,
                    moves: true,
                    seeks: true,
                }),
                ..Strip::default()
            })
        };
        let mut sent = Sent::default();
        let at = |s: Option<Option<Strip>>| s.map(|s| s.unwrap().progress.unwrap().at);
        assert_eq!(
            at(sent.next(strip(5_000, "a"), None, 1, start)),
            Some(5_000)
        );
        // The first came in the middle of a second.
        assert_eq!(
            at(sent.next(strip(6_000, "a"), None, 1, after(300))),
            Some(6_000)
        );
        assert_eq!(sent.next(strip(7_000, "a"), None, 1, after(1_290)), None);
        assert_eq!(sent.next(strip(8_000, "a"), None, 1, after(2_400)), None);
        // Another thing changed half a second later.
        assert_eq!(
            at(sent.next(strip(8_000, "b"), None, 1, after(2_900))),
            Some(8_500)
        );
        // The person put it elsewhere.
        assert_eq!(
            at(sent.next(strip(60_000, "b"), None, 1, after(3_000))),
            Some(60_000)
        );
        let mut paused = strip(5_000, "b").unwrap();
        paused.progress.as_mut().unwrap().moves = false;
        sent.next(Some(paused), None, 1, after(3_000));
        assert_eq!(
            at(sent.next(strip(5_000, "b"), None, 1, after(5_000))),
            Some(5_000)
        );
        let cover = Some(Arc::new(vec![1]));
        assert!(sent
            .next(strip(60_000, "b"), cover.clone(), 1, after(3_001))
            .is_some());
        assert_eq!(sent.next(None, cover.clone(), 1, after(3_002)), Some(None));
        assert_eq!(sent.next(None, None, 1, after(3_003)), None);
    }

    #[test]
    fn it_waits_no_longer_than_there_is_something_to_do() {
        let secs = Duration::from_secs;
        assert_eq!(wait(false, None, None), None);
        assert_eq!(wait(false, Some(secs(5)), Some(secs(2))), Some(secs(2)));
        assert_eq!(wait(true, None, None), Some(FOLLOWS));
        assert_eq!(wait(false, Some(secs(5)), None), Some(secs(5)));
        assert_eq!(wait(true, Some(secs(5)), None), Some(FOLLOWS));
        // It is gone, and only the server can bring it back.
        assert_eq!(wait(false, Some(Duration::ZERO), None), None);
    }

    #[test]
    fn it_goes_by_itself_after_the_music_stopped_and_comes_back_with_it() {
        let (ring, rings) = channel();
        let (tx, _orders) = channel();
        let bell = move || {
            let _ = ring.send(());
        };
        let mut player = Player::new(tx, Arc::new(bell));
        player.choose(Some("o1".into()));
        let player = Arc::new(Mutex::new(player));
        let remote = ft_plugin_guest::Host::default().remote();
        show(player.clone(), remote, rings);
        // The next one that was sent, and after how long.
        let next = || {
            let start = Instant::now();
            loop {
                for (message, _) in ft_plugin_guest::sent() {
                    if let ft_plugin_guest::core::protocol::FromPlugin::Strip { strip } = message {
                        return (strip.is_some(), start.elapsed());
                    }
                }
                assert!(start.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let state = |state: &str| tell(&mut lock(&player), json!([with(state, json!({}))]));
        state("playing");
        assert!(next().0);
        state("stopped");
        assert!(next().0, "as it is now");
        let (there, after) = next();
        assert!(!there && after > Duration::from_secs(4), "{after:?}");
        state("playing");
        assert!(next().0);
        lock(&player).close();
        assert!(!next().0);
    }
}
