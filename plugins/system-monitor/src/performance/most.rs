//! Which programs do the most of something now.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::SharedString;

use super::items::{Item, Key};
use crate::processes::field::{a_second, amount, bytes, percent, Field};
use crate::processes::{Entry, Snapshot};

/// So many are told of.
const COUNT: usize = 3;

pub struct Most {
    /// Of its processes the one that does the most.
    pub entry: Arc<Entry>,
    pub amount: f64,
}

/// What it is that programs do with this item. `card` is its place among the cards, of `cards`.
pub fn field_of(item: &Item, card: Option<usize>, cards: usize) -> Option<Field> {
    Some(match item.key {
        Key::Processors => Field::Processor,
        Key::Memory => Field::Private,
        Key::Disk(_) => Field::Moved,
        Key::Total | Key::Network(..) => Field::Traffic,
        // As the columns have it: where there is only one, or of a third, there is none for that card alone.
        Key::Card(_) => match card? {
            n if cards > 1 && n < 2 => Field::OfCard(n as u8),
            _ if cards == 1 => Field::Cards,
            _ => return None,
        },
        Key::Battery => return None,
    })
}

/// The processes of one program together, except of a card: the shares of its engines are not added to one another.
pub fn most(of: &Snapshot, field: Field) -> Vec<Most> {
    let is_added = !matches!(field, Field::Cards | Field::OfCard(_));
    let mut programs: HashMap<&[u16], (usize, f64, f64)> = HashMap::new();
    let mut all = Vec::new();
    for (n, entry) in of.all.iter().enumerate() {
        let Some(amount) = amount(entry, field).filter(|n| *n > 0.) else {
            continue;
        };
        let Some(program) = entry.program() else {
            all.push((n, amount));
            continue;
        };
        let (one, largest, whole) = programs.entry(program).or_insert((n, 0., 0.));
        if amount > *largest {
            (*one, *largest) = (n, amount);
        }
        *whole = match is_added {
            true => *whole + amount,
            false => *largest,
        };
    }
    all.extend(programs.into_values().map(|(n, _, whole)| (n, whole)));
    // Of two that do as much the first in the list, so that they do not change places.
    all.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    all.truncate(COUNT);
    let most = |(n, amount): (usize, f64)| Most {
        entry: of.all[n].clone(),
        amount,
    };
    all.into_iter().map(most).collect()
}

pub fn text(field: Field, amount: f64) -> SharedString {
    match field {
        Field::Processor | Field::Cards | Field::OfCard(_) => percent(amount),
        Field::Private => bytes(amount).into(),
        _ => a_second(amount),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processes::tests::{details, entry, snapshot};
    use crate::source::Shown;

    #[test]
    fn the_processes_of_a_program_are_one_and_nothing_is_not_listed() {
        let of = |pid, program: &str, share: f64| {
            let mut entry = entry(pid, program, 0);
            entry.of.processor = Shown::Value(share);
            let program: Arc<[u16]> = program.encode_utf16().collect();
            details(&mut entry, |d| d.program = Some(program));
            entry
        };
        let all = vec![
            of(4, "a", 0.1),
            of(8, "b", 0.15),
            of(12, "a", 0.2),
            of(16, "c", 0.),
            of(20, "d", 0.01),
            of(24, "e", 0.02),
        ];
        let told = most(&snapshot(all), Field::Processor);
        let told: Vec<_> = told
            .iter()
            .map(|m| {
                (
                    m.entry.id().pid,
                    text(Field::Processor, m.amount).to_string(),
                )
            })
            .collect();
        let as_said = [(12, "30.0%"), (8, "15.0%"), (24, "2.0%")];
        assert_eq!(told, as_said.map(|(pid, text)| (pid, text.to_owned())));
    }
}
