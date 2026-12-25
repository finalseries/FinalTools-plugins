//! What the panel shows. What plays is on top, then what is done to it all the time; a page that is asked for takes the
//! place of all that. The rest is in the menu of actions, whose first is what Enter does: search for what is in the input
//! box, or play and pause. While there is nothing to do but wait, Enter does nothing, and least of all leaves the server.

use ft_plugin_guest::core::ui::{Action, Kind, ListRow, Node, Picture, RowButton, TextStyle, Tree};

use super::*;
use crate::browse::Item;
use crate::zones::{Again, Output, Settings, State, Volume};

/// Characters of a song's name, and of each line about it.
pub(super) const LINE: usize = 80;
/// Characters of what is searched for, in the button that does it.
const ASKED: usize = 12;
/// Zones that are all to be seen beside each other. More are in a list that opens.
const FEW: usize = 4;

impl Panel {
    pub(super) fn tree(&mut self) -> Tree {
        let mut names = std::mem::take(&mut self.names);
        let mut number = |name: &str| match names.iter().position(|n| n == name) {
            Some(known) => known,
            None => {
                names.push(name.into());
                names.len() - 1
            }
        };
        let mut lines = Vec::new();
        let mut actions = Vec::new();
        let hotkeys = self
            .side
            .as_ref()
            .and_then(|s| s.hotkeys(self.keys.as_ref()));
        if let Some(page) = hotkeys {
            lines = page;
            actions.push(Action {
                enabled: self.keys.is_some(),
                ..action("save-keys", "保存快捷键", "")
            });
            actions.push(action("close-side", "返回", "ctrl+w"));
        } else {
            match (&self.view, self.shown()) {
                (View::Zones(zones), Some(zone)) => {
                    self.zone(&mut lines, &mut actions, zones, zone, &mut number);
                }
                (view, _) => before(view, &mut lines, &mut actions, &mut number),
            }
            actions.push(action("keys", "全局快捷键", "ctrl+h"));
            // Not where it is what the server is chosen from, or not known yet whether there is one.
            let there = !matches!(self.view, View::Looking | View::Found { .. });
            if there && actions.iter().all(|a| a.id != "leave") {
                actions.push(action("leave", "更换 Roon Server", ""));
            }
        }
        self.names = names;
        lines.push(node("actions", Kind::Actions { actions }));
        Tree {
            root: node("all", Kind::Column { children: lines }),
        }
    }

    /// The zone that is shown, or the page that was asked for in its place.
    fn zone(
        &self,
        lines: &mut Vec<Node>,
        actions: &mut Vec<Action>,
        zones: &Zones,
        zone: &Zone,
        number: &mut impl FnMut(&str) -> usize,
    ) {
        let typed = &self.search.typed;
        let search = || action("search", &format!("搜索「{}」", cut(typed, ASKED)), "");
        if let Some(found) = &self.search.found {
            found.draw(lines, &self.thumbs);
            // Enter once more is not to throw away what it just found.
            if found.open {
                let label = match found.page {
                    None => "正在搜索…",
                    Some(_) => "正在读取…",
                };
                actions.push(waiting(label));
            } else if !typed.is_empty() && *typed != found.text {
                actions.push(search());
            } else if !typed.is_empty() && !found.deeper() {
                actions.push(action("search", "重新搜索", ""));
            }
            let close = if found.deeper() {
                actions.push(action(&found.id("back"), "返回上一层", "ctrl+w"));
                ""
            } else {
                "ctrl+w"
            };
            if found.has_more() {
                actions.push(action(&found.id("more"), "列出更多", "ctrl+e"));
            }
            actions.push(action("close", "返回播放", close));
        } else {
            if !typed.is_empty() {
                actions.push(search());
            }
            if let Some(side) = &self.side {
                side.draw(lines, zones, zone, &self.thumbs, number);
                actions.push(action("close-side", "返回播放", "ctrl+w"));
            } else {
                self.playing(lines, zones, zone, number);
            }
        }
        does(actions, zone, number(&zone.id), self.side.as_ref());
    }

    /// The song, the transport, the volumes and the zones.
    fn playing(
        &self,
        lines: &mut Vec<Node>,
        zones: &Zones,
        zone: &Zone,
        number: &mut impl FnMut(&str) -> usize,
    ) {
        if let Some(now) = &zone.playing {
            if self.has_cover && now.image.is_some() {
                let kind = Kind::Picture {
                    picture: Picture::Sent { picture: COVER },
                    caption: String::new(),
                    large: false,
                    spots: Vec::new(),
                };
                lines.push(node("cover", kind));
            }
            let name = now.lines.line1.as_deref().unwrap_or("未知曲目");
            lines.push(title(&short(name)));
            let by = by(&now.lines);
            if !by.is_empty() {
                lines.push(hint("by", &by));
            }
            lines.extend(progress(now, zone.seek.then_some(self.song.1)));
        } else {
            lines.push(title("没有在播放"));
        }
        let of = number(&zone.id);
        let (does, label, enabled) = middle(zone);
        let children = vec![
            button("previous", of, "上一首", zone.previous),
            node(
                &format!("{does}.{of}"),
                Kind::Button {
                    label: label.into(),
                    enabled,
                    strong: enabled,
                },
            ),
            button("next", of, "下一首", zone.next),
            hint("zone", &about(zone)),
            press("queue", &queue_label(zone), true),
        ];
        lines.push(node("transport", Kind::Row { children }));
        for output in zone.outputs.iter().take(MOST) {
            lines.extend(sound(output, number(&output.id)));
        }
        if zones.all.len() > 1 {
            lines.push(self.picker(zones, zone, number));
        }
        lines.push(hint("how", "打字搜索专辑、艺术家和歌曲，按 Enter"));
    }

    /// The zones, one of which is shown.
    fn picker(&self, zones: &Zones, shown: &Zone, number: &mut impl FnMut(&str) -> usize) -> Node {
        let all = zones.all.iter().take(MOST);
        let mut chosen = String::new();
        let option = |z: &Zone| {
            let id = number(&z.id).to_string();
            let plays = z.id != shown.id && z.state == State::Playing;
            if z.id == shown.id {
                chosen.clone_from(&id);
            }
            RowButton {
                id,
                label: format!(
                    "{}{}",
                    short(&z.name),
                    if plays { "（播放中）" } else { "" }
                ),
            }
        };
        let options: Vec<RowButton> = all.map(option).collect();
        let label = "播放区域".into();
        let kind = if options.len() <= FEW {
            Kind::Choice {
                label,
                options,
                chosen,
                enabled: true,
                // With a word in the box they are for going back in it.
                arrows: self.search.typed.is_empty(),
            }
        } else {
            Kind::Select {
                label,
                options,
                chosen,
                placeholder: "选择播放区域".into(),
                enabled: true,
            }
        };
        node("zone-choice", kind)
    }
}

/// What there is before there is a zone to show.
fn before(
    view: &View,
    lines: &mut Vec<Node>,
    actions: &mut Vec<Action>,
    number: &mut impl FnMut(&str) -> usize,
) {
    let coming = || node("coming", Kind::Progress { value: None });
    match view {
        View::Looking => {
            lines.extend([hint("state", "正在连接 Roon Server…"), coming()]);
            actions.push(waiting("正在连接…"));
        }
        View::Lost => {
            let state = "和 Roon Server 的连接断了，正在重连…";
            lines.extend([hint("state", state), coming(), leave()]);
            actions.push(waiting("正在重连…"));
        }
        View::Refused(why) => {
            lines.push(hint("state", &format!("Roon Server 不接受这个扩展：{why}")));
            lines.push(leave());
            actions.push(action("leave", "更换 Roon Server", ""));
        }
        View::Waiting(server) => {
            lines.push(title("还差一步：在 Roon 里启用"));
            let how = format!("打开 Roon 的「设置 → 扩展」，在「FinalTools」旁边按「启用」。这里会自动继续。\n正在等：{server}");
            lines.extend([hint("state", &how), coming(), leave()]);
            actions.push(waiting("正在等待启用…"));
        }
        View::Found { servers, failed } => {
            found(lines, servers, failed.as_deref(), number);
            actions.push(waiting(match servers.is_empty() {
                true => "正在寻找…",
                false => "先选一台",
            }));
        }
        View::Zones(zones) if zones.all.is_empty() => {
            let state = "没有可用的播放区域。请在 Roon 的「设置 → 音频」里启用一个设备。";
            lines.push(hint("state", state));
            actions.push(waiting("没有播放区域"));
        }
        View::Zones(zones) => {
            lines.push(title("选择播放区域"));
            let row = |z: &Zone| row(number(&z.id), &z.name, song(z), state(z));
            let rows = zones.all.iter().take(MOST).map(row).collect();
            lines.push(node("zones", Kind::List { rows }));
            actions.push(waiting("先选播放区域"));
        }
    }
}

/// What can be done with a zone from each of its pages. An action that is there already is not there twice.
fn does(actions: &mut Vec<Action>, zone: &Zone, of: usize, side: Option<&Side>) {
    let of = |what: &str| format!("{what}.{of}");
    let (what, label, enabled) = middle(zone);
    let mut more = vec![
        Action {
            enabled,
            ..action(&of(what), label, "ctrl+p")
        },
        Action {
            enabled: zone.previous,
            ..action(&of("previous"), "上一首", "ctrl+b")
        },
        Action {
            enabled: zone.next,
            ..action(&of("next"), "下一首", "ctrl+n")
        },
    ];
    let muted: Vec<bool> = zone
        .outputs
        .iter()
        .filter_map(|o| o.volume.as_ref()?.muted)
        .collect();
    if !muted.is_empty() {
        let (what, label) = match muted.iter().all(|m| *m) {
            true => ("unsilence", "取消静音"),
            false => ("silence", "静音"),
        };
        more.push(action(&of(what), label, "ctrl+shift+m"));
    }
    if !matches!(side, Some(Side::Queue { .. })) {
        more.push(action("queue", &queue_label(zone), "ctrl+q"));
    }
    if !matches!(side, Some(Side::Devices)) {
        more.push(action("devices", "设备与分组", "ctrl+d"));
    }
    for (what, label, keys) in zone.settings.into_iter().flat_map(settings) {
        more.push(action(&of(what), label, keys));
    }
    actions.extend(more);
}

/// Each says what a press makes of it; what is on is said beside the song.
fn settings(now: Settings) -> [(&'static str, &'static str, &'static str); 3] {
    let shuffle = match now.shuffle {
        true => ("shuffle-off", "关闭随机播放"),
        false => ("shuffle-on", "随机播放"),
    };
    let again = match now.again {
        Again::Disabled => ("loop-all", "循环播放全部"),
        Again::Loop => ("loop-one", "只循环这一首"),
        Again::LoopOne => ("loop-off", "关闭循环"),
    };
    let radio = match now.radio {
        true => ("radio-off", "关闭 Roon Radio"),
        false => ("radio-on", "打开 Roon Radio"),
    };
    let with = |(what, label), keys| (what, label, keys);
    [
        with(shuffle, "ctrl+s"),
        with(again, "ctrl+l"),
        with(radio, "ctrl+r"),
    ]
}

/// The button between the one before and the next: what it does, its label, and whether it can be done.
fn middle(zone: &Zone) -> (&'static str, &'static str, bool) {
    match zone.state {
        // Radio may have no pause.
        State::Playing | State::Loading if zone.pause => ("pause", "暂停", true),
        State::Playing | State::Loading => ("stop", "停止", true),
        _ => ("play", "播放", zone.play),
    }
}

/// How far the song is, where it plays, and what makes the next one another than expected.
fn about(zone: &Zone) -> String {
    let mut all = Vec::new();
    if let Some((now, length)) = zone.playing.as_ref().and_then(|p| Some((p, length(p)?))) {
        all.push(format!(
            "{} / {}",
            time(position(now, length)),
            time(length)
        ));
    }
    all.push(zone.name.clone());
    if zone.state != State::Playing {
        all.push(state(zone).into());
    }
    if let Some(now) = zone.settings {
        all.extend(now.shuffle.then(|| "随机".into()));
        match now.again {
            Again::Disabled => {}
            Again::Loop => all.push("循环全部".into()),
            Again::LoopOne => all.push("单曲循环".into()),
        }
    }
    all.join(" · ")
}

fn queue_label(zone: &Zone) -> String {
    // The one that plays is counted, too.
    match zone.queue.unwrap_or(0) {
        0 | 1 => "播放队列".into(),
        n => format!("播放队列（还有 {} 首）", n - 1),
    }
}

impl Found {
    fn id(&self, what: &str) -> String {
        format!("{what}.{}", self.number)
    }

    fn has_more(&self) -> bool {
        let page = self.page.as_ref();
        page.is_some_and(|p| p.loaded < p.count && p.loaded < MOST_FOUND)
    }

    fn draw(&self, lines: &mut Vec<Node>, thumbs: &Thumbs) {
        let Some(page) = &self.page else {
            let title = format!("正在搜索「{}」…", short(&self.text));
            lines.push(headed(&title, vec![press("close", "返回播放", true)]));
            return lines.push(node("coming", Kind::Progress { value: None }));
        };
        let title = match page.level == self.top {
            true => format!("「{}」的搜索结果", short(&self.text)),
            false => short(&page.title),
        };
        let mut buttons = Vec::new();
        if self.has_more() {
            buttons.push(press(&self.id("more"), "更多", true));
        }
        if self.deeper() {
            buttons.push(press(&self.id("back"), "返回上一层", true));
        }
        buttons.push(press("close", "返回播放", true));
        lines.push(headed(&title, buttons));
        if page.items.is_empty() {
            return lines.push(hint("state", "没有找到"));
        }
        let row = |(n, item): (usize, &Item)| ListRow {
            id: format!("{}.{n}", self.number),
            icon: thumbs.of(item.image.as_ref()),
            title: short(&item.title),
            subtitle: short(&item.subtitle),
            right: String::new(),
            buttons: vec![],
        };
        let rows = page.items.iter().take(MOST_FOUND).enumerate().map(row);
        let rows = rows.collect();
        lines.push(node("found", Kind::List { rows }));
    }
}

fn found(
    lines: &mut Vec<Node>,
    servers: &[Server],
    failed: Option<&str>,
    number: &mut impl FnMut(&str) -> usize,
) {
    if let Some(address) = failed {
        lines.push(hint("failed", &format!("连接不到 {address}，正在重试…")));
    }
    if servers.is_empty() {
        lines.push(title("没有找到 Roon Server"));
        lines.push(hint(
            "state",
            "请确认它已经开着，而且和这台电脑在同一个局域网。会一直自动寻找；也可以填它的地址，按 Enter。",
        ));
    } else {
        lines.push(hint("state", "选择要控制的 Roon Server"));
        let rows = servers.iter().take(MOST);
        let rows = rows.map(|s| row(number(&s.id), &clean(&s.name), &s.at.ip().to_string(), ""));
        let rows = rows.collect();
        lines.push(node("servers", Kind::List { rows }));
    }
    let field = Kind::TextField {
        value: String::new(),
        placeholder: "地址或 地址:端口，例如 192.168.1.10:9330".into(),
        masked: false,
    };
    lines.push(node("address", field));
}

/// Classical music and musicals name everybody who sings.
pub(super) fn short(text: &str) -> String {
    cut(text, LINE)
}

fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.into(),
    }
}

/// Whose a song is, and what it is from.
pub(super) fn by(lines: &Lines) -> String {
    let lines = [&lines.line2, &lines.line3];
    let lines = lines.into_iter().filter_map(|l| l.as_deref()).map(short);
    lines.collect::<Vec<_>>().join(" · ")
}

pub(super) fn time(seconds: f64) -> String {
    format!("{}:{:02}", seconds as u64 / 60, seconds as u64 % 60)
}

/// None for one without an end.
fn length(now: &Playing) -> Option<f64> {
    now.length.filter(|l| *l > 0.0)
}

fn position(now: &Playing, length: f64) -> f64 {
    now.position.unwrap_or(0.0).clamp(0.0, length)
}

/// How far the song is, and with `slider` the number of the one to set it with. It has a line of its own: beside a text
/// it would have half of one.
fn progress(now: &Playing, slider: Option<u64>) -> Option<Node> {
    let length = length(now)?;
    let position = position(now, length);
    Some(match slider {
        // Whole seconds, and at least one.
        // Every FinalTools that takes this plug-in has sliders: 0.7.0, the last one without, speaks API 1 and refuses
        // a plug-in of API 2.
        Some(slider) if length >= 1.0 => {
            let kind = Kind::Slider {
                value: position as i32,
                min: 0,
                max: length as i32,
                step: 1,
                shown: false,
                unit: String::new(),
                enabled: true,
            };
            node(&format!("seek.{slider}"), kind)
        }
        _ => {
            let value = Some((position / length) as f32);
            node("bar", Kind::Progress { value })
        }
    })
}

/// An output's volume. Nothing for one whose volume is not Roon's to set. Where it is can be seen and not dragged: one
/// press beside the thumb of a slider would make it as loud as that all at once.
fn sound(output: &Output, of: usize) -> Option<Node> {
    let volume = output.volume.as_ref()?;
    let text = match volume.shown() {
        Some(shown) if volume.muted == Some(true) => format!("{}  {shown}（已静音）", output.name),
        Some(shown) => format!("{}  {shown}", output.name),
        None => output.name.clone(),
    };
    let mut children = vec![text_line(&format!("volume.{of}"), &text, TextStyle::Body)];
    children.extend(level(volume).map(|part| {
        let value = Some(part);
        node(&format!("level.{of}"), Kind::Progress { value })
    }));
    children.push(button("down", of, "−", volume.may(false)));
    children.push(button("up", of, "+", volume.may(true)));
    children.extend(volume.muted.map(|muted| {
        if muted {
            button("unmute", of, "取消静音", true)
        } else {
            button("mute", of, "静音", true)
        }
    }));
    Some(node(&format!("sound.{of}"), Kind::Row { children }))
}

/// How far a volume is, from 0 to 1, between the quietest and the loudest that it is let be. None when that is not told.
fn level(volume: &Volume) -> Option<f32> {
    let limits = [volume.max, volume.soft_limit, volume.hard_limit_max];
    let most = limits.into_iter().flatten().reduce(f64::min)?;
    let limits = [volume.min, volume.hard_limit_min];
    let least = limits.into_iter().flatten().reduce(f64::max)?;
    let part = (volume.value? - least) / (most - least);
    (!volume.blind() && most > least).then_some(part.clamp(0.0, 1.0) as f32)
}

pub(super) fn state(zone: &Zone) -> &'static str {
    match zone.state {
        State::Playing => "正在播放",
        State::Paused => "已暂停",
        State::Loading => "正在载入",
        State::Stopped => "已停止",
    }
}

pub(super) fn song(zone: &Zone) -> &str {
    let playing = zone.playing.as_ref();
    playing
        .and_then(|p| p.lines.line1.as_deref())
        .unwrap_or_default()
}

pub(super) fn node(id: &str, kind: Kind) -> Node {
    Node {
        id: id.into(),
        kind,
    }
}

pub(super) fn text_line(id: &str, text: &str, style: TextStyle) -> Node {
    let text = text.into();
    node(id, Kind::Text { text, style })
}

fn title(text: &str) -> Node {
    text_line("title", text, TextStyle::Title)
}

/// The top of a page: what it is, and the ways on and back at its right, where they take no line of their own.
pub(super) fn headed(text: &str, buttons: Vec<Node>) -> Node {
    let children = [vec![title(text)], buttons].concat();
    node("head", Kind::Row { children })
}

pub(super) fn hint(id: &str, text: &str) -> Node {
    text_line(id, text, TextStyle::Hint)
}

fn button(does: &str, of: usize, label: &str, enabled: bool) -> Node {
    press(&format!("{does}.{of}"), label, enabled)
}

pub(super) fn press(id: &str, label: &str, enabled: bool) -> Node {
    let label = label.into();
    node(
        id,
        Kind::Button {
            label,
            enabled,
            strong: false,
        },
    )
}

/// In a row, or it would be as wide as the panel.
fn leave() -> Node {
    let children = vec![press("leave", "更换 Roon Server", true)];
    node("leave-row", Kind::Row { children })
}

fn action(id: &str, label: &str, shortcut: &str) -> Action {
    Action {
        id: id.into(),
        label: label.into(),
        shortcut: shortcut.into(),
        enabled: true,
        danger: false,
    }
}

/// In the first place while there is nothing for Enter to do.
fn waiting(label: &str) -> Action {
    Action {
        enabled: false,
        ..action("wait", label, "")
    }
}

pub(super) fn row(number: usize, title: &str, subtitle: &str, right: &str) -> ListRow {
    ListRow {
        id: number.to_string(),
        icon: None,
        title: title.into(),
        subtitle: subtitle.into(),
        right: right.into(),
        buttons: Vec::new(),
    }
}
