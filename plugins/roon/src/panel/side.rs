//! What is shown in the place of the song when it is asked for: the queue of the zone, and its outputs with those that
//! could join them.

use super::*;
use crate::queue::Queued;

pub(super) enum Side {
    Queue {
        ask: u64,
        zone: String,
        /// None until they are told.
        items: Option<Vec<Queued>>,
    },
    Devices,
}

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
        match which {
            "queue" => self.open_queue(),
            _ => {
                self.close_side();
                self.side = self.shown().map(|_| Side::Devices);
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

    pub(super) fn play_from(&mut self, row: &str) {
        if let Some(Side::Queue { zone, items, .. }) = &self.side {
            let mut items = items.iter().flatten();
            if let Some(item) = items.find(|i| i.id.to_string() == row) {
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
            Side::Queue { items, .. } => queue(lines, zone, items.as_deref(), thumbs),
            Side::Devices => devices(lines, zones, zone, number),
        }
        lines.push(press("close-side", "返回", true));
    }
}

fn queue(lines: &mut Vec<Node>, zone: &Zone, items: Option<&[Queued]>, thumbs: &Thumbs) {
    lines.push(title("播放队列"));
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
    let row = |(n, item): (usize, &Queued)| ListRow {
        id: item.id.to_string(),
        icon: thumbs.of(item.image.as_ref()),
        title: short(item.lines.line1.as_deref().unwrap_or("未知曲目")),
        subtitle: by(&item.lines),
        right: match item.length {
            _ if n == 0 && zone.state == State::Playing => "正在播放".into(),
            Some(length) if length > 0.0 => time(length),
            _ => String::new(),
        },
        buttons: vec![],
    };
    let rows = items.iter().enumerate().map(row).collect();
    lines.push(node("queued", Kind::List { rows }));
}

fn devices(
    lines: &mut Vec<Node>,
    zones: &Zones,
    zone: &Zone,
    number: &mut impl FnMut(&str) -> usize,
) {
    lines.push(title(&format!("「{}」的设备", zone.name)));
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
