//! What the computer does as a whole, above the processes: one press on each has those in order that do the most of it.

use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    div, linear_color_stop, linear_gradient, rems, white, AnyElement, Context, FontWeight, Role,
    SharedString,
};

use super::super::controls::Region;
use super::super::performance::curves::small;
use super::super::Shell;
use crate::metrics::hub::Hub;
use crate::performance::items::Key;
use crate::performance::series::{Point, Series, Stretch, Why};
use crate::performance::Axis;
use crate::processes::field::{a_second, bytes, card_name, Field, State};
use crate::processes::{is_separate, Snapshot};
use crate::source::Shown;
use crate::theme::{color, display, Measured};
use crate::words;

/// How long the curves are.
const RANGE: Duration = Duration::from_secs(60);

pub struct Tile {
    pub field: Field,
    name: SharedString,
    /// What kind of thing that is.
    kind: Option<SharedString>,
    /// The number, and what it is counted in or out of. The state in its place when there is none.
    pub value: Result<(SharedString, SharedString), State>,
    beside: Option<SharedString>,
    curve: Vec<Stretch>,
    at: Instant,
    top: f64,
}

#[derive(Default)]
pub struct Tiles {
    pub all: Vec<Tile>,
    /// What all processes read and write together, which nothing else keeps.
    moved: Option<Series>,
}

/// The number, and what is behind it.
fn apart(text: &str) -> (SharedString, SharedString) {
    let at = text.rfind([' ', '%']).unwrap_or(text.len());
    let (number, unit) = text.split_at(at);
    (number.to_owned().into(), unit.trim().to_owned().into())
}

fn state<T>(of: &Shown<T>) -> State {
    match of {
        Shown::Unavailable(lack) => State::Unavailable(*lack),
        _ => State::Reading,
    }
}

fn number<T>(
    of: Shown<T>,
    text: impl FnOnce(T) -> (SharedString, SharedString),
) -> Result<(SharedString, SharedString), State> {
    let state = state(&of);
    of.value().map(text).ok_or(state)
}

/// Both directions as one.
fn both(a: Vec<Stretch>, b: &[Stretch]) -> Vec<Stretch> {
    let with = |mut one: Stretch| {
        let other = b.iter().find(|b| (b.from, b.to) == (one.from, one.to));
        if let (Ok(value), Some(Ok(more))) = (&mut one.what, other.map(|o| o.what)) {
            value.value += more.value;
        }
        one
    };
    a.into_iter().map(with).collect()
}

fn whole(share: f64) -> (SharedString, SharedString) {
    apart(&crate::performance::units::percent(share))
}

impl Tiles {
    /// Takes down what the processes of one snapshot do.
    pub fn note(&mut self, snapshot: &Snapshot, every: Duration) {
        let moved = crate::metrics::rate::sum(snapshot.all.iter().map(|e| e.of.moved));
        let series = self.moved.get_or_insert_with(|| Series::new(snapshot.at));
        if series.last().is_some_and(|last| snapshot.at <= last) {
            return;
        }
        let point: Point = match moved.sum {
            Shown::Value(value) => Ok(value),
            Shown::Unavailable(lack) => Err(Why::Lack(lack)),
            Shown::Reading => Err(Why::Reading),
        };
        let read = crate::source::Read {
            at: snapshot.at,
            slept: 0,
            gap: every * 3,
        };
        series.push(read, vec![point], 0);
    }
}

impl Shell {
    /// Puts together what the tiles say until the next time.
    pub(in super::super) fn make_tiles(&mut self, now: Instant) {
        let Some(hub) = &self.reader.hub else { return };
        let mut all = vec![self.processor_tile(hub, now), self.memory_tile(hub, now)];
        all.extend([self.moved_tile(now), self.network_tile(hub, now)]);
        all.extend(self.card_tile(hub, now));
        self.processes.tiles.all = all;
    }

    fn curve_of(&self, key: &Key, line: usize, now: Instant) -> Vec<Stretch> {
        let model = &self.performance.model;
        model.stretches_of(key, line, RANGE, now)
    }

    fn processor_tile(&self, hub: &Hub, now: Instant) -> Tile {
        let share = hub.processors.shown(now).and_then(|p| p.all);
        Tile {
            field: Field::Processor,
            name: words::PROCESSOR.text(),
            kind: None,
            value: number(share, whole),
            beside: None,
            curve: self.curve_of(&Key::Processors, 0, now),
            at: now,
            top: 1.,
        }
    }

    fn memory_tile(&self, hub: &Hub, now: Instant) -> Tile {
        let of = hub.memory.shown(now);
        let text = |(used, total): (u64, u64)| {
            let (number, unit) = apart(&bytes(used as f64));
            let total = bytes(total as f64);
            let of = match total.ends_with(&*unit) {
                true => words::OUT_OF.with(&[&total]),
                false => words::UNIT_OUT_OF.with(&[&unit, &total]),
            };
            (number, of)
        };
        Tile {
            field: Field::Private,
            name: words::MEMORY.text(),
            kind: None,
            value: number(of.map(|m| (m.used(), m.total)), text),
            beside: None,
            curve: self.curve_of(&Key::Memory, 0, now),
            at: now,
            top: 1.,
        }
    }

    fn moved_tile(&self, now: Instant) -> Tile {
        let series = self.processes.tiles.moved.as_ref();
        let curve = series.map_or(Vec::new(), |s| s.stretches(0, RANGE, now, None));
        let last = curve.last().map(|s| s.what);
        Tile {
            field: Field::Moved,
            name: words::MOVED.text(),
            kind: None,
            value: match last {
                Some(Ok(value)) => Ok(apart(&a_second(value.value))),
                Some(Err(Why::Lack(lack))) => Err(State::Unavailable(lack)),
                _ => Err(State::Reading),
            },
            beside: None,
            top: top(&curve),
            curve,
            at: now,
        }
    }

    fn network_tile(&self, hub: &Hub, now: Instant) -> Tile {
        let of = hub.network.shown(now).map(|all| {
            let has_hardware = all.each.iter().any(|n| n.is_hardware);
            (has_hardware, all.received.sum, all.sent.sum)
        });
        let value = match of {
            Shown::Value((false, ..)) => Err(State::NoHardware),
            of => {
                let sum = of.and_then(|(_, down, up)| down.and_then(|down| up.map(|up| down + up)));
                number(sum, |sum| apart(&a_second(sum)))
            }
        };
        let up = self.curve_of(&Key::Total, 1, now);
        let curve = both(self.curve_of(&Key::Total, 0, now), &up);
        Tile {
            field: Field::Traffic,
            name: words::NETWORK.text(),
            kind: None,
            value,
            beside: None,
            top: top(&curve),
            curve,
            at: now,
        }
    }

    /// Of several the separate one, and of these the largest. None where there is no card.
    fn card_tile(&self, hub: &Hub, now: Instant) -> Option<Tile> {
        let cards = hub.cards(now);
        let blank = |value| Tile {
            field: Field::Cards,
            name: words::CARD.text(),
            kind: None,
            value: Err(value),
            beside: None,
            curve: Vec::new(),
            at: now,
            top: 1.,
        };
        let waits = state(&cards);
        let Shown::Value(cards) = cards else {
            return Some(blank(waits));
        };
        let size = |n: &usize| {
            let load = cards[*n].shown.value();
            load.map_or((false, 0), |load| {
                (is_separate(load), load.about.dedicated.unwrap_or(0))
            })
        };
        // Of two that are alike the first.
        let n = (0..cards.len()).rev().max_by_key(size)?;
        let card = &cards[n];
        let load = card.shown;
        let kind = |load: &crate::metrics::cards::Load| match is_separate(load) {
            true => words::CARD_SEPARATE,
            false => words::CARD_BUILT_IN,
        };
        let has = load.value().and_then(|load| match is_separate(load) {
            true => Some((load.dedicated, load.about.dedicated?)),
            false => None,
        });
        let has = has.map(|(used, whole)| {
            let (used, whole) = (bytes(used as f64), bytes(whole as f64));
            let (number, unit) = apart(&used);
            let used = match whole.ends_with(&*unit) {
                true => number.to_string(),
                false => used,
            };
            words::CARD_HAS.with(&[&used, &whole])
        });
        Some(Tile {
            name: card_name(n),
            kind: load.value().map(|load| kind(load).text()),
            value: number(load.and_then(|l| l.usage), whole),
            beside: has,
            curve: self.curve_of(&Key::Card(card.of.plugged.clone()), 0, now),
            ..blank(State::Reading)
        })
    }

    /// Those that do the most of it are first from now on.
    fn order_by(&mut self, field: Field, cx: &mut Context<Self>) {
        let how = self.settings.how();
        if how.sort != field || !how.falling {
            self.sort_so(field, true, cx);
        }
    }

    pub(super) fn tiles_view(&self, is_low: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tiles = &self.processes.tiles.all;
        if tiles.is_empty() {
            return None;
        }
        let views = tiles.iter().map(|tile| self.tile_view(tile, is_low, cx));
        let views: Vec<_> = views.collect();
        let row = div().flex_none().flex().flex_wrap().gap(rems(0.75));
        Some(row.children(views).into_any_element())
    }

    fn tile_view(&self, tile: &Tile, is_low: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = self.colors();
        let field = tile.field;
        let how = self.processes.table.how();
        let is_by = how.sort == field && how.falling;
        let own = color(of_field(field, colors.of).unwrap_or(colors.text));
        let filled = color(of_field(field, colors.filled).unwrap_or(colors.chosen));
        let on = match colors.contrast {
            true => color(colors.on_chosen),
            false => white(),
        };
        let (name, text, faint) = match is_by {
            true => (on, on, on),
            false => (own, color(colors.text), color(colors.faint)),
        };
        let number = match &tile.value {
            Ok((number, unit)) => div()
                .flex()
                .items_baseline()
                .gap(rems(0.2))
                .whitespace_nowrap()
                .child(
                    div()
                        .font(display())
                        .font_weight(FontWeight::BOLD)
                        .text_size(rems(1.375))
                        .line_height(rems(1.6))
                        .child(number.clone()),
                )
                .child(div().text_xs().text_color(faint).child(unit.clone())),
            Err(state) => div()
                .line_height(rems(1.6))
                .text_color(faint)
                .child(state.text()),
        };
        let title = div()
            .flex()
            .gap(rems(0.3))
            .whitespace_nowrap()
            .text_xs()
            .text_color(name)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tile.name.clone()),
            )
            .children(
                tile.kind
                    .clone()
                    .map(|kind| div().text_color(faint).child(kind)),
            );
        let curve = (!is_low && !tile.curve.is_empty()).then(|| {
            let shade = if is_by { on } else { own };
            let curve = small(
                tile.curve.clone(),
                RANGE,
                tile.at,
                tile.top,
                shade,
                !colors.contrast,
            );
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(rems(2.1))
                .child(curve)
        });
        let ground = self.ground();
        let ground = match (is_by, colors.contrast) {
            (true, false) => ground.bg(linear_gradient(
                160.,
                linear_color_stop(lighter(filled), 0.),
                linear_color_stop(filled, 1.),
            )),
            (true, true) => ground.bg(filled),
            _ => ground.hover(|d| d.bg(color(colors.hover))),
        };
        let face = ground
            .relative()
            .overflow_hidden()
            .w_full()
            .h(rems(if is_low { 3.4 } else { 5.6 }))
            .px(rems(if is_low { 0.65 } else { 0.875 }))
            .py(rems(0.55))
            .text_color(text)
            .child(title)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .gap_2()
                    .child(number)
                    .children(tile.beside.clone().filter(|_| !is_low).map(|beside| {
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(faint)
                            .child(beside)
                    })),
            )
            .children(curve);
        let mut said = vec![tile.name.to_string()];
        said.extend(tile.kind.as_ref().map(ToString::to_string));
        said.push(match &tile.value {
            Ok((number, unit)) => format!("{number} {unit}"),
            Err(state) => state.whole().to_string(),
        });
        said.extend(tile.beside.as_ref().map(ToString::to_string));
        let said = said.join(&words::AND.text());
        let what = words::TILE_WHAT.with(&[&field.title().text()]);
        let tip = what.clone();
        self.pressable(
            format!("tile-{}", field.key()).into(),
            Role::Button,
            said.into(),
            Some(Region::Page),
            cx,
            move |this, _, cx| this.order_by(field, cx),
        )
        .aria_description(what)
        .tooltip(self.tip(move || div().child(tip.clone()).into_any_element()))
        .p_0()
        .rounded(rems(1.))
        .flex_1()
        .min_w(rems(6.6))
        .child(face)
        .into_any_element()
    }
}

fn lighter(of: gpui::Hsla) -> gpui::Hsla {
    gpui::Hsla {
        l: (of.l + 0.09).min(1.),
        ..of
    }
}

fn top(curve: &[Stretch]) -> f64 {
    let most = curve.iter().filter_map(|s| s.what.ok());
    Axis::Rate.top(most.fold(0., |most: f64, v| most.max(v.value)))
}

/// The colour of what the column is about. None for what is not measured.
pub fn of_field(field: Field, of: Measured) -> Option<u32> {
    Some(match field {
        Field::Processor => of.processor,
        Field::Private => of.memory,
        Field::Moved => of.disk,
        Field::Traffic => of.network,
        Field::Cards | Field::Video | Field::Engine | Field::OfCard(_) | Field::Borrowed => of.card,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processes::field::percent;

    #[test]
    fn a_number_is_apart_from_what_it_is_counted_in() {
        let of = |text: &str| {
            let (number, unit) = apart(text);
            (number.to_string(), unit.to_string())
        };
        assert_eq!(of("9.6 GB"), ("9.6".into(), "GB".into()));
        assert_eq!(of(&percent(0.36)), ("36.0".into(), "%".into()));
        assert_eq!(of(&a_second(51e6)), ("48.6".into(), "MB/s".into()));
    }
}
