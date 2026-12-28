//! Every value of `metrics` as it was read, before it is rounded or put in units, until 04 and 06 have their pages
//! (SPEC 03). The process whose number is in the file `chosen` is the one looked at.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{div, rems, uniform_list, AnyElement, Context, SharedString};

use super::super::values::not_read;
use super::super::view::words_of;
use super::super::{Letter, Page, Shell};
use crate::metrics::details::{About, Details};
use crate::metrics::hub::Hub;
use crate::metrics::identity::{Identity, Sequence};
use crate::metrics::outside::Outside;
use crate::metrics::processes::{find, parent, Found, Process};
use crate::metrics::rate::Sum;
use crate::settings::{INTERVAL, SECONDS};
use crate::source::{Lack, Shown};
use crate::theme::color;
use crate::trial::{number, wants};
use crate::words::{self, trial as own};

#[derive(Default)]
pub struct All {
    hub: Option<Hub>,
    /// The process looked at, as it was known when it was chosen. It stays chosen as long as it is that one.
    chosen: Option<Identity>,
    has_ended: bool,
}

fn interval(shell: &Shell) -> Duration {
    Duration::from_secs(SECONDS[shell.settings.value(INTERVAL)])
}

/// Every 50 ms, and when something has come. Nothing is asked while another page is shown; but the hub stays, since a
/// source that hangs would do so for good and a new one beside it.
pub fn look(shell: &mut Shell, now: Instant, cx: &mut Context<Shell>) {
    let interval = interval(shell);
    if shell.page != Page::All {
        return;
    }
    let mail = shell.mail.clone();
    let all = &mut shell.trial.all;
    let hub = all
        .hub
        .get_or_insert_with(|| Hub::new(interval, move || mail.send(Letter::Trial)));
    if wants("paused") {
        return;
    }
    hub.set_interval(interval, now);
    if !hub.tick(now) {
        return;
    }
    if let Shown::Value(list) = hub.processes.shown(now) {
        let wish = number("chosen").filter(|n| all.chosen.is_none_or(|c| c.pid != *n));
        if let Some(wish) = wish {
            let of = list
                .all
                .iter()
                .find(|p| p.id.pid == wish && p.id.is_known());
            all.chosen = of.map(|p| p.id);
            all.has_ended = false;
        }
        if let Some(chosen) = &all.chosen {
            all.has_ended |= matches!(find(chosen, &list.all), Found::Gone);
        }
    }
    cx.notify();
}

type Line = (SharedString, AnyElement);

fn number_of(_: &Shell, id: SharedString, n: impl ToString) -> AnyElement {
    words_of(id, n.to_string().into()).into_any_element()
}

fn rate(_: &Shell, id: SharedString, n: f64) -> AnyElement {
    words_of(id, format!("{n:.3} B/s").into()).into_any_element()
}

fn share(_: &Shell, id: SharedString, n: f64) -> AnyElement {
    words_of(id, format!("{:.3}%", n * 100.).into()).into_any_element()
}

fn bytes(_: &Shell, id: SharedString, n: u64) -> AnyElement {
    words_of(id, format!("{n} B").into()).into_any_element()
}

fn outside(shell: &Shell, id: SharedString, of: &Outside) -> AnyElement {
    shell.outside(id, of)
}

fn sequence(of: &Identity) -> Shown<u64> {
    match of.sequence {
        Sequence::Known(n) => Shown::Value(n),
        Sequence::Unread => Shown::Unavailable(Lack::Unknown),
        Sequence::Unsupported => Shown::Unavailable(Lack::NotProvided),
    }
}

fn created(of: &Identity) -> Shown<u64> {
    of.created.ok_or(Lack::Unknown).into()
}

impl Shell {
    fn line(&self, key: impl Into<SharedString>, value: AnyElement) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .text_color(color(self.colors().faint))
                    .child(key.into()),
            )
            .child(value)
            .into_any_element()
    }

    fn lines(&self, title: &'static str, name: words::Word, lines: Vec<Line>) -> gpui::Div {
        self.card()
            .gap_1()
            .child(self.heading(title, name.text()))
            .children(lines.into_iter().map(|(key, value)| self.line(key, value)))
    }

    fn sum(&self, id: &'static str, sum: Sum) -> AnyElement {
        let missing = (sum.missing > 0)
            .then(|| words::MISSING.with(&[&sum.missing.to_string()]))
            .map(|w| self.state(format!("{id}-missing").into(), w));
        div()
            .flex()
            .gap_1()
            .child(self.shown(id, sum.sum, rate))
            .children(missing)
            .into_any_element()
    }

    pub(in super::super) fn all_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(hub) = &self.trial.all.hub else {
            return words_of("all-none", words::LOADING.text()).into_any_element();
        };
        let now = Instant::now();
        let age = |at: Instant| {
            let ago = now.saturating_duration_since(at).as_millis().to_string();
            own::ALL_READ.with(&[&ago])
        };
        let name = |word: words::Word, at: Instant| -> SharedString {
            format!("{} · {}", word.text(), age(at)).into()
        };

        let mut whole: Vec<Line> = Vec::new();
        let of = hub.processors.shown(now);
        let at = hub.processors.read_at();
        let all = of.as_ref().and_then(|p| p.all);
        whole.push((
            name(own::ALL_PROCESSOR, at),
            self.shown("processor", all, share),
        ));
        if let Shown::Value(of) = of {
            let each = of.each.iter().enumerate().map(|(g, group)| {
                let each = group.iter().map(|p| match p {
                    Shown::Value(p) => format!("{:.1}", p * 100.),
                    Shown::Reading => words::READING.text().to_string(),
                    Shown::Unavailable(lack) => {
                        super::super::values::unavailable(*lack).to_string()
                    }
                });
                let each: Vec<String> = each.collect();
                let id = format!("processors-{g}");
                words_of(id, each.join(" ").into()).into_any_element()
            });
            let each: Vec<_> = each.collect();
            whole.push((
                name(own::ALL_PROCESSORS, at),
                div().flex().flex_col().children(each).into_any_element(),
            ));
        }
        let (memory, at) = (hub.memory.shown(now), hub.memory.read_at());
        for (id, word, value) in [
            ("memory-total", own::ALL_TOTAL, memory.map(|m| m.total)),
            (
                "memory-available",
                own::ALL_AVAILABLE,
                memory.map(|m| m.available),
            ),
            ("memory-used", own::ALL_USED, memory.map(|m| m.used())),
            (
                "memory-committed",
                own::ALL_COMMITTED,
                memory.map(|m| m.committed),
            ),
            ("memory-limit", own::ALL_LIMIT, memory.map(|m| m.limit)),
        ] {
            whole.push((name(word, at), self.shown(id, value, bytes)));
        }
        let at = hub.battery.read_at();
        let battery = self.shown("battery", hub.battery.shown(now), |this, id, battery| {
            let Some(battery) = battery else {
                return this.state(id, words::NO_BATTERY.text());
            };
            let percent = format!("{id}-percent");
            let charge = |this: &Shell, id, charge| number_of(this, id, format!("{charge:?}"));
            div()
                .flex()
                .gap_1()
                .child(this.shown(percent, battery.percent, number_of))
                .child(this.shown(id, battery.charge, charge))
                .into_any_element()
        });
        whole.push((name(own::ALL_BATTERY, at), battery));

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.lines("all-whole", own::ALL_WHOLE, whole))
            .child(self.lines("all-disks", own::ALL_DISKS, self.disk_lines(hub, now)))
            .child(self.lines(
                "all-network",
                own::ALL_NETWORK,
                self.network_lines(hub, now),
            ))
            .child(self.lines("all-cards", own::ALL_CARDS, self.card_lines(hub, now)))
            .child(self.chosen_card(hub, now))
            .child(self.process_card(hub, now, cx))
            .into_any_element()
    }

    fn several(&self, values: Vec<AnyElement>) -> AnyElement {
        let row = div().flex().flex_wrap().gap_2();
        row.children(values).into_any_element()
    }

    fn disk_lines(&self, hub: &Hub, now: Instant) -> Vec<Line> {
        let disks = match hub.disks(now) {
            Shown::Value(disks) if disks.is_empty() => {
                vec![(
                    "".into(),
                    self.state("no-disk".into(), words::NO_DISK.text()),
                )]
            }
            Shown::Value(disks) => {
                let of = disks.iter().enumerate().map(|(n, disk)| {
                    let id = |part: &str| format!("disk-{n}-{part}");
                    let of = disk.shown.as_ref();
                    let kind = |this: &Shell, id, kind| number_of(this, id, format!("{kind:?}"));
                    let values = vec![
                        self.shown(id("number"), of.and_then(|d| d.number), number_of),
                        self.shown(id("name"), of.and_then(|d| d.name.as_ref()), outside),
                        self.shown(id("kind"), of.and_then(|d| d.kind), kind),
                        self.shown(id("size"), of.and_then(|d| d.size), bytes),
                        self.shown(id("read"), of.and_then(|d| d.read), rate),
                        self.shown(id("written"), of.and_then(|d| d.written), rate),
                        self.shown(id("active"), of.and_then(|d| d.active), share),
                    ];
                    (own::ALL_DISK.text(), self.several(values))
                });
                of.collect()
            }
            other => vec![(
                "".into(),
                self.shown("disks", other, |_, _, _| unreachable!()),
            )],
        };
        let volumes = match hub.volumes(now) {
            Shown::Value(volumes) => {
                let of = volumes.iter().map(|volume| {
                    let letter = volume.of.letter;
                    let id = |part: &str| format!("volume-{letter}-{part}");
                    let values = vec![
                        self.shown(id("size"), volume.shown.and_then(|v| v.size), bytes),
                        self.shown(id("free"), volume.shown.and_then(|v| v.free), bytes),
                    ];
                    (format!("{letter}:").into(), self.several(values))
                });
                of.collect()
            }
            other => vec![(
                "".into(),
                self.shown("volumes", other, |_, _, _| unreachable!()),
            )],
        };
        disks.into_iter().chain::<Vec<Line>>(volumes).collect()
    }

    fn network_lines(&self, hub: &Hub, now: Instant) -> Vec<Line> {
        let networks = match hub.network.shown(now) {
            Shown::Value(networks) => networks,
            other => {
                return vec![(
                    "".into(),
                    self.shown("network", other, |_, _, _| unreachable!()),
                )]
            }
        };
        if networks.each.is_empty() {
            return vec![(
                "".into(),
                self.state("no-network".into(), words::NO_NETWORK.text()),
            )];
        }
        let of = networks.each.iter().enumerate().map(|(n, network)| {
            let id = |part: &str| SharedString::from(format!("network-{n}-{part}"));
            let values = vec![
                self.outside(id("name"), &network.name),
                self.outside(id("kind"), &network.kind),
                self.shown(id("received"), network.received, rate),
                self.shown(id("sent"), network.sent, rate),
            ];
            let name = match network.is_hardware {
                true => own::ALL_HARDWARE,
                false => own::ALL_VIRTUAL,
            };
            (name.text(), self.several(values))
        });
        let mut all: Vec<Line> = of.collect();
        let sums = vec![
            self.sum("network-received", networks.received),
            self.sum("network-sent", networks.sent),
        ];
        all.push((own::ALL_SUM.text(), self.several(sums)));
        all
    }

    fn card_lines(&self, hub: &Hub, now: Instant) -> Vec<Line> {
        let cards = match hub.cards(now) {
            Shown::Value(cards) => cards,
            other => {
                return vec![(
                    "".into(),
                    self.shown("cards", other, |_, _, _| unreachable!()),
                )]
            }
        };
        if cards.is_empty() {
            return vec![(
                "".into(),
                self.state("no-card".into(), words::NO_CARD.text()),
            )];
        }
        let of = cards.iter().enumerate().map(|(n, card)| {
            let id = |part: &str| SharedString::from(format!("card-{n}-{part}"));
            let values = vec![
                self.outside(id("name"), &card.of.name),
                self.shown(id("usage"), card.shown.and_then(|c| c.usage), share),
                self.shown(id("dedicated"), card.shown.map(|c| c.dedicated), bytes),
                self.shown(id("shared"), card.shown.map(|c| c.shared), bytes),
            ];
            (own::ALL_CARD.with(&[&n.to_string()]), self.several(values))
        });
        of.collect()
    }

    /// The process that is looked at, whole. When it is gone nothing of the one with its number comes in its place.
    fn chosen_card(&self, hub: &Hub, now: Instant) -> AnyElement {
        let Some(id) = self.trial.all.chosen else {
            let none = self.state("chosen".into(), own::ALL_NONE.text());
            return self
                .lines("all-chosen", own::ALL_CHOSEN, vec![("".into(), none)])
                .into_any_element();
        };
        let mut lines: Vec<Line> = vec![(own::ALL_ID.text(), self.identity("chosen", &id))];
        let list = hub.processes.shown(now);
        let found = list.map(|l| (find(&id, &l.all), l));
        let instead = match found {
            _ if self.trial.all.has_ended => Err(own::ALL_ENDED),
            Shown::Value((Found::There(process), list)) => Ok((process, list)),
            Shown::Value((Found::Gone, _)) => Err(own::ALL_ENDED),
            Shown::Value((Found::Unsure, _)) => Err(words::UNSURE),
            other => {
                let why = self.shown("ended", other, |_, _, _| unreachable!());
                lines.push(("".into(), why));
                let card = self.lines("all-chosen", own::ALL_CHOSEN, lines);
                return card.into_any_element();
            }
        };
        let (process, list) = match instead {
            Ok(of) => of,
            Err(word) => {
                lines.push(("".into(), self.state("ended".into(), word.text())));
                let card = self.lines("all-chosen", own::ALL_CHOSEN, lines);
                return card.into_any_element();
            }
        };
        let of = hub.details(&id, now);
        let text = |of: fn(&Details) -> &Shown<Outside>| {
            hub.details(&id, now).and_then(move |d| of(d).as_ref())
        };
        let parent = match parent(process, &list.all) {
            Some(parent) => self.identity("parent", &parent.id),
            None => self.state("parent".into(), words::NO_PARENT.text()),
        };
        let critical = of.and_then(|d| d.critical).value();
        let critical = match critical {
            Some(true) => words::YES,
            Some(false) => words::NO,
            None => words::UNSURE,
        };
        let integrity = |this: &Shell, id, of| number_of(this, id, format!("{of:?}"));
        lines.extend([
            (
                own::ALL_NAME.text(),
                self.outside("chosen-name".into(), &process.name),
            ),
            (
                own::ALL_TITLE.text(),
                self.shown("chosen-title", process.title.as_ref(), outside),
            ),
            (own::ALL_PARENT.text(), parent),
            (
                own::ALL_PATH.text(),
                self.shown("chosen-path", text(|d| &d.path), outside),
            ),
            (
                own::ALL_COMMAND.text(),
                self.shown("chosen-command", text(|d| &d.command), outside),
            ),
            (
                own::ALL_ACCOUNT.text(),
                self.shown("chosen-account", text(|d| &d.account), outside),
            ),
            (
                own::ALL_INTEGRITY.text(),
                self.shown("chosen-integrity", of.and_then(|d| d.integrity), integrity),
            ),
            (
                own::ALL_CRITICAL.text(),
                self.state("chosen-critical".into(), critical.text()),
            ),
            (
                own::ALL_THREADS.text(),
                number_of(self, "chosen-threads".into(), process.threads),
            ),
        ]);
        let file = hub.file(&id, now);
        for (key, word, part) in [
            ("chosen-description", own::ALL_DESCRIPTION, 0),
            ("chosen-company", own::ALL_COMPANY, 1),
            ("chosen-version", own::ALL_VERSION, 2),
        ] {
            let value = self.shown(key, file, |this, id, about| match &**about {
                About::Said(claims) => {
                    let all = [&claims.description, &claims.company, &claims.version];
                    this.shown(id, all[part].as_ref(), outside)
                }
                About::Left(why) => this.state(id, not_read(*why)),
                About::Unavailable(lack) => {
                    this.shown(id, Shown::<u8>::Unavailable(*lack), number_of)
                }
            });
            lines.push((word.text(), value));
        }
        let rates = [
            self.shown("chosen-processor", process.processor, share),
            bytes(self, "chosen-private".into(), process.private),
            self.shown("chosen-moved", process.moved, rate),
            self.used("chosen-cards", hub, process, now),
        ];
        lines.push((own::ALL_RATES.text(), self.several(rates.into())));
        let mut card = self.lines("all-chosen", own::ALL_CHOSEN, lines);
        for (id, what) in [
            ("what-processor", words::PROCESSOR_WHAT),
            ("what-private", words::PRIVATE_WHAT),
            ("what-moved", words::MOVED_WHAT),
            ("what-claims", words::CLAIMS_WHAT),
            ("what-command", words::COMMAND_WHAT),
        ] {
            card = card.child(self.faint(id, what.text()));
        }
        card.into_any_element()
    }

    /// Whole, as it is compared.
    fn identity(&self, name: &str, id: &Identity) -> AnyElement {
        let part = |part: &str| format!("{name}-{part}");
        self.several(vec![
            number_of(self, part("pid").into(), id.pid),
            self.shown(part("created"), created(id), number_of),
            self.shown(part("sequence"), sequence(id), number_of),
        ])
    }

    fn used(&self, id: &str, hub: &Hub, of: &Process, now: Instant) -> AnyElement {
        self.shown(
            id.to_owned(),
            hub.cards_of(&of.id, now),
            |this, id, used| {
                let missing = (used.missing > 0).then(|| {
                    let words = words::CARDS_MISSING.with(&[&used.missing.to_string()]);
                    this.state(format!("{id}-missing").into(), words)
                });
                let most = this.shown(id, used.most, |this, id, (share, card)| {
                    let card = own::ALL_CARD.with(&[&card.to_string()]);
                    number_of(this, id, format!("{:.3}% {card}", share * 100.))
                });
                this.several(std::iter::once(most).chain(missing).collect())
            },
        )
    }

    fn process_card(&self, hub: &Hub, now: Instant, cx: &mut Context<Self>) -> AnyElement {
        let list = match hub.processes.shown(now) {
            Shown::Value(list) => list,
            other => {
                let none = self.shown("processes", other, |_, _, _| unreachable!());
                let card = self.lines("all-processes", own::ALL_PROCESSES, vec![("".into(), none)]);
                return card.into_any_element();
            }
        };
        let all: Arc<Vec<Process>> = list.all.clone();
        let count = all.len();
        let rows = cx.processor(
            move |this: &mut Shell, range: std::ops::Range<usize>, _, cx| {
                let now = Instant::now();
                let rows = all[range].iter().filter_map(|process| {
                    let hub = this.trial.all.hub.as_ref()?;
                    Some(this.process_row(hub, process, now, cx))
                });
                rows.collect::<Vec<_>>()
            },
        );
        let count_words = own::ALL_COUNT.with(&[&count.to_string()]);
        self.card()
            .child(self.heading("all-processes", own::ALL_PROCESSES.text()))
            .child(words_of("all-count", count_words))
            .child(uniform_list("all-rows", count, rows).h(rems(24.)))
            .into_any_element()
    }

    fn process_row(
        &self,
        hub: &Hub,
        of: &Process,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = of.id;
        let part = |part: &str| format!("row-{}-{part}", id.pid);
        let cell = |width: f32, value: AnyElement| {
            div()
                .w(rems(width))
                .flex_none()
                .overflow_hidden()
                .whitespace_nowrap()
                .child(value)
        };
        let is_chosen = self.trial.all.chosen.is_some_and(|c| c.is(&id));
        div()
            .id(SharedString::from(part("row")))
            .h(rems(1.75))
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .when(is_chosen, |d| {
                d.border_1().border_color(color(self.colors().edge))
            })
            // One that cannot be told from the next with its number cannot be chosen (SM-REQ-305).
            .on_click(cx.listener(move |this, _, _, cx| {
                if id.is_known() {
                    this.trial.all.chosen = Some(id);
                    this.trial.all.has_ended = false;
                    cx.notify();
                }
            }))
            .child(cell(12., self.outside(part("name").into(), &of.name)))
            .child(cell(4., number_of(self, part("pid").into(), id.pid)))
            .child(cell(
                9.,
                self.shown(part("created"), created(&id), number_of),
            ))
            .child(cell(
                6.,
                self.shown(part("sequence"), sequence(&id), number_of),
            ))
            .child(cell(6., self.shown(part("processor"), of.processor, share)))
            .child(cell(8., bytes(self, part("private").into(), of.private)))
            .child(cell(9., self.shown(part("moved"), of.moved, rate)))
            .child(cell(10., self.used(&part("cards"), hub, of, now)))
            .child(cell(
                16.,
                self.shown(part("title"), of.title.as_ref(), outside),
            ))
            .into_any_element()
    }
}
