//! What is shown in the place of the song when it is asked for: the queue of the zone, its outputs with those that could
//! join them, and the hotkeys.

use ft_plugin_guest::core::ui::{Kind, ListRow, Node, RowButton, TextStyle};

use super::view::{by, headed, hint, node, press, row, song, state, text_line, time};
use super::*;
use crate::queue::Queued;
use crate::zones::{Output, State};

pub(super) enum Side {
    Queue {
        ask: u64,
        zone: String,
        /// None until they are told.
        items: Option<Vec<Queued>>,
    },
    Devices,
    Keys {
        /// What the fields were given, and what is in them now.
        given: Keys,
        typed: Keys,
        /// What is wrong with what was to be saved.
        wrong: Vec<(Press, &'static str)>,
    },
}

/// The fields of the hotkeys are called this and what they are for.
pub(super) const KEY: &str = "key-";
const FIELDS: [(Press, &str, &str); 3] = [
    (Press::Play, "key-play", "播放 / 暂停"),
    (Press::Previous, "key-previous", "上一首"),
    (Press::Next, "key-next", "下一首"),
];

/// The outputs that can join a zone: they are in another, and fit those that are in it.
fn joinable<'a>(zones: &'a Zones, zone: &'a Zone) -> impl Iterator<Item = (&'a Zone, &'a Output)> {
    let others = zones.all.iter().filter(|z| z.id != zone.id);
    let outputs = others.flat_map(|z| z.outputs.iter().map(move |o| (z, o)));
    outputs.filter(|(_, o)| {
        zone.outputs
            .first()
            .is_some_and(|f| f.fitting.contains(&o.id))
    })
}

impl Panel {
    pub(super) fn open_side(&mut self, which: &str) {
        self.search.found = None;
        // This is something else than waiting for a transfer.
        self.moving = None;
        match which {
            "queue" => self.open_queue(),
            _ => {
                self.close_side();
                self.side = match which {
                    // Also with no server: they are to be had back.
                    "keys" => {
                        let now = self.keys.as_ref().map(|k| k.0.clone());
                        let now = now.unwrap_or_default();
                        Some(Side::Keys {
                            given: now.clone(),
                            typed: now,
                            wrong: Vec::new(),
                        })
                    }
                    _ => self.shown().map(|_| Side::Devices),
                };
            }
        }
    }

    fn open_queue(&mut self) {
        let Some(zone) = self.shown().map(|z| z.id.clone()) else {
            return self.close_side();
        };
        self.asks += 1;
        let ask = self.asks;
        self.side = Some(Side::Queue {
            ask,
            zone: zone.clone(),
            items: None,
        });
        self.order(Order::Queue { zone, ask });
    }

    pub(super) fn close_side(&mut self) {
        if let Some(Side::Queue { .. }) = self.side.take() {
            self.order(Order::Unqueue);
        }
    }

    /// The zones changed: a queue is that of the zone that is shown, which is another one once it is grouped anew.
    pub(super) fn keep_side(&mut self) {
        let shown = self.shown().map(|z| &z.id);
        match &self.side {
            // These are nobody's.
            Some(Side::Keys { .. }) => {}
            Some(_) if shown.is_none() => self.close_side(),
            Some(Side::Queue { zone, .. }) if shown != Some(zone) => self.open_queue(),
            _ => {}
        }
    }

    pub(super) fn queued(&mut self, of: u64, told: Option<Vec<Queued>>) {
        let Some(Side::Queue { ask, items, .. }) = &mut self.side else {
            return;
        };
        if *ask != of {
            return;
        }
        let Some(told) = told else {
            self.side = None;
            self.remote.notify("Roon 没有给出播放队列", Level::Warning);
            return self.draw();
        };
        *items = Some(told.clone());
        self.want_thumbs(told.iter().filter_map(|i| i.image.as_deref()));
        self.draw();
    }

    /// The hotkeys are these now. A field in which nothing was typed shows it.
    pub(super) fn know_keys(&mut self, keys: &Keys) {
        if let Some(Side::Keys { given, typed, .. }) = &mut self.side {
            for press in Press::ALL {
                if typed.of(press) == given.of(press) {
                    given.set(press, keys.of(press).into());
                    typed.set(press, keys.of(press).into());
                }
            }
        }
    }

    pub(super) fn type_keys(&mut self, field: &str, text: String) {
        let field = FIELDS.iter().find(|f| f.1 == field);
        if let (Some((press, ..)), Some(Side::Keys { typed, wrong, .. })) = (field, &mut self.side)
        {
            typed.set(*press, text);
            // It may be another's fault no longer.
            wrong.clear();
        }
    }

    /// All of them or none; and none before those there are were told, which this would take away.
    pub(super) fn save_keys(&mut self) {
        if self.keys.is_none() {
            return;
        }
        let Some(Side::Keys {
            given,
            typed,
            wrong,
        }) = &mut self.side
        else {
            return;
        };
        wrong.clear();
        let mut keys = Keys::default();
        for press in Press::ALL {
            let text = clean(typed.of(press));
            if text.is_empty() {
                continue;
            }
            let written = Combo::read(&text).map(|c| c.to_string());
            match written {
                None => wrong.push((press, "看不懂，要像 Ctrl+Alt+P")),
                Some(w) if Press::ALL.iter().any(|p| *keys.of(*p) == w) => {
                    wrong.push((press, "和上面的重复了"));
                }
                Some(w) => keys.set(press, w),
            }
        }
        if wrong.is_empty() {
            (*given, *typed) = (keys.clone(), keys.clone());
            self.order(Order::Keys(keys));
        }
    }

    pub(super) fn play_from(&mut self, row: &str) {
        if let Some(Side::Queue { ask, zone, items }) = &self.side {
            let mut items = items.iter().flatten();
            if let Some(item) = items.find(|i| queue_row(*ask, i) == row) {
                let (zone, item) = (zone.clone(), item.id);
                self.order(Order::PlayFrom { zone, item });
            }
        }
    }

    /// A press on a row or a row's button of the outputs. What it names has to be there still, and fit still.
    pub(super) fn device(&mut self, list: &str, row: &str, button: &str) {
        let name = row.parse().ok().and_then(|n: usize| self.names.get(n));
        let (View::Zones(zones), Some(name), Some(Side::Devices)) = (&self.view, name, &self.side)
        else {
            return;
        };
        let Some(zone) = self.shown() else { return };
        let order = match (list, button) {
            ("members", "ungroup" | "sleep" | "wake") => {
                let Some(output) = zone.outputs.iter().find(|o| o.id == *name) else {
                    return;
                };
                let output = output.id.clone();
                match button {
                    "ungroup" => Order::Ungroup(output),
                    _ => Order::Sleep {
                        output,
                        on: button == "sleep",
                    },
                }
            }
            ("joinable", "") if joinable(zones, zone).any(|(_, o)| o.id == *name) => {
                // The first one's queue is the one that stays.
                let outputs = zone.outputs.iter().map(|o| &o.id).chain([name]);
                Order::Group(outputs.cloned().collect())
            }
            ("targets", "") => {
                let to = zones.all.iter().find(|z| z.id == *name && z.id != zone.id);
                let to = to.and_then(|z| z.outputs.first());
                let (Some(from), Some(to)) = (&self.chosen, to) else {
                    return;
                };
                let (from, to) = (from.clone(), to.id.clone());
                self.asks += 1;
                let ask = self.asks;
                self.moving = Some((ask, to.clone()));
                Order::Transfer { from, to, ask }
            }
            _ => return,
        };
        self.order(order);
    }
}

impl Side {
    pub(super) fn draw(
        &self,
        lines: &mut Vec<Node>,
        zones: &Zones,
        zone: &Zone,
        thumbs: &Thumbs,
        number: &mut impl FnMut(&str) -> usize,
    ) {
        match self {
            Side::Queue { ask, items, .. } => queue(lines, zone, *ask, items.as_deref(), thumbs),
            Side::Devices => devices(lines, zones, zone, number),
            Side::Keys { .. } => {}
        }
    }

    /// The page of the hotkeys, whatever there is of a server; none for the others.
    pub(super) fn hotkeys(&self, keys: Option<&(Keys, Vec<Press>)>) -> Option<Vec<Node>> {
        let Side::Keys {
            given,
            typed,
            wrong,
        } = self
        else {
            return None;
        };
        let mut lines = Vec::new();
        hotkeys(&mut lines, given, typed, wrong, keys);
        Some(lines)
    }
}

fn close(label: &str) -> Node {
    press("close-side", label, true)
}

/// A row has the number of the queue's request too: another zone's queue has items of the same numbers.
fn queue_row(ask: u64, item: &Queued) -> String {
    format!("{ask}.{}", item.id)
}

fn queue(lines: &mut Vec<Node>, zone: &Zone, ask: u64, items: Option<&[Queued]>, thumbs: &Thumbs) {
    lines.push(headed("播放队列", vec![close("返回播放")]));
    let Some(items) = items else {
        return lines.push(hint("state", "正在读取…"));
    };
    let all = zone.queue.unwrap_or(0).max(items.len() as u64);
    lines.push(hint(
        "state",
        &match items.len() {
            0 => "队列是空的".to_string(),
            some if all > some as u64 => format!("{all} 首，列出前 {some} 首。按一首从它开始播放"),
            _ => format!("{all} 首。按一首从它开始播放"),
        },
    ));
    if items.is_empty() {
        return;
    }
    let row = |item: &Queued| ListRow {
        id: queue_row(ask, item),
        icon: thumbs.of(item.image.as_ref()),
        title: short(item.lines.line1.as_deref().unwrap_or("未知曲目")),
        subtitle: by(&item.lines),
        right: match item.length {
            _ if item.first && zone.state == State::Playing => "正在播放".into(),
            Some(length) if length > 0.0 => time(length),
            _ => String::new(),
        },
        buttons: vec![],
    };
    let rows = items.iter().map(row).collect();
    lines.push(node("queued", Kind::List { rows }));
}

fn hotkeys(
    lines: &mut Vec<Node>,
    given: &Keys,
    typed: &Keys,
    wrong: &[(Press, &'static str)],
    known: Option<&(Keys, Vec<Press>)>,
) {
    let save = press("save-keys", "保存快捷键", known.is_some());
    lines.push(headed("全局快捷键", vec![save, close("返回")]));
    lines.push(hint(
        "state",
        "在别的程序里也能按，控制最后显示的播放区域。要有 Ctrl、Alt、Shift、Win 里的至少两个，留空就是不用。\n关掉「已安装」里的「在后台运行」后，只在面板开着时有效。",
    ));
    for (press, id, label) in FIELDS {
        let wrong = wrong.iter().find(|w| w.0 == press);
        let state = match (wrong, known) {
            (Some((_, why)), _) => why,
            (None, Some((now, taken))) => match now.of(press) {
                set if set.is_empty() || set != typed.of(press) => "",
                _ if taken.contains(&press) => "被别的程序占用了，换一个",
                _ => "已生效",
            },
            _ => "",
        };
        let field = Kind::TextField {
            value: given.of(press).into(),
            placeholder: "例如 Ctrl+Alt+P".into(),
            masked: false,
        };
        let mut children = vec![
            text_line(&format!("{id}-label"), label, TextStyle::Body),
            node(id, field),
        ];
        if !state.is_empty() {
            children.push(hint(&format!("{id}-state"), state));
        }
        lines.push(node(&format!("{id}-row"), Kind::Row { children }));
    }
}

fn devices(
    lines: &mut Vec<Node>,
    zones: &Zones,
    zone: &Zone,
    number: &mut impl FnMut(&str) -> usize,
) {
    let title = format!("「{}」的设备", zone.name);
    lines.push(headed(&title, vec![close("返回播放")]));
    let button = |id: &str, label: &str| RowButton {
        id: id.into(),
        label: label.into(),
    };
    let members = zone.outputs.iter().take(MOST).map(|output| {
        let sleeps = output.sleeps();
        let right = if sleeps == Some(true) {
            "待机中"
        } else {
            ""
        };
        let mut row = row(number(&output.id), &output.name, "", right);
        if zone.outputs.len() > 1 {
            row.buttons.push(button("ungroup", "移出分组"));
        }
        row.buttons.extend(sleeps.map(|sleeps| match sleeps {
            true => button("wake", "唤醒"),
            false => button("sleep", "待机"),
        }));
        row
    });
    let rows = members.collect();
    lines.push(node("members", Kind::List { rows }));
    let joinable = joinable(zones, zone).take(MOST);
    let rows: Vec<ListRow> = joinable
        .map(|(z, o)| row(number(&o.id), &o.name, song(z), state(z)))
        .collect();
    let mut alone = rows.is_empty();
    if !alone {
        lines.push(hint("join", "加入分组，一起播放同样的音乐"));
        lines.push(node("joinable", Kind::List { rows }));
    }
    let others = zones.all.iter().filter(|z| z.id != zone.id).take(MOST);
    let rows: Vec<ListRow> = others
        .map(|z| row(number(&z.id), &z.name, song(z), state(z)))
        .collect();
    if !rows.is_empty() && zone.queue != Some(0) {
        alone = false;
        lines.push(hint("move", "把音乐转到别的区域"));
        lines.push(node("targets", Kind::List { rows }));
    }
    if alone {
        lines.push(hint("state", "没有可以分组或转移的设备"));
    }
}
