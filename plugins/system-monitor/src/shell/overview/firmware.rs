//! SMBIOS records from the copy Windows keeps. Only explicitly listed fields reach the UI.
use gpui::SharedString;

use super::{public, Inventory, Rows};
use crate::performance::units::bytes;
use crate::processes::copy::Names;
use crate::words;

fn word(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

fn long(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

fn capacity(data: &[u8]) -> Option<u64> {
    match word(data, 12)? {
        0 | 0xffff => None,
        0x7fff => Some(u64::from(long(data, 28)? & 0x7fff_ffff) << 20),
        size if size & 0x8000 != 0 => Some(u64::from(size & 0x7fff) << 10),
        size => Some(u64::from(size) << 20),
    }
}

fn speed(data: &[u8], at: usize, extended: usize) -> Option<u32> {
    match word(data, at)? {
        0 => None,
        0xffff => long(data, extended).filter(|n| *n > 0 && *n < 0x8000_0000),
        n => Some(n.into()),
    }
}

/// One place for memory, and what is in it.
#[derive(Default)]
pub(super) struct Slot {
    pub place: Option<SharedString>,
    /// In bytes. None where there is nothing in it, or it does not say.
    pub size: Option<u64>,
    pub is_used: bool,
    pub kind: &'static str,
    /// As sold and as set, in millions of transfers a second.
    pub rated: Option<u32>,
    pub set: Option<u32>,
    pub rows: Rows,
}

impl Slot {
    /// How fast it is sold as. What it calls its rate is often only what it does without being set to more, and the other
    /// number is in its name.
    pub fn sold(&self) -> Option<u32> {
        let part = words::SYS_PART.text();
        let (_, name) = self.rows.iter().find(|(label, _)| *label == part)?;
        let numbers = name.split(|c: char| !c.is_ascii_digit());
        let of_name = numbers
            .filter(|n| n.len() == 4)
            .filter_map(|n| n.parse().ok());
        of_name
            .filter(|n| RATES.contains(n))
            .chain(self.rated)
            .max()
    }
}

/// What memory is sold as, in millions of transfers a second.
const RATES: [u32; 32] = [
    2400, 2666, 2667, 2800, 2933, 3000, 3200, 3333, 3400, 3466, 3600, 3733, 3800, 3866, 4000, 4133,
    4266, 4400, 4800, 5200, 5600, 6000, 6200, 6400, 6600, 6800, 7000, 7200, 7600, 8000, 8200, 8400,
];

#[derive(Default)]
pub(super) struct Ram {
    pub slots: Vec<Slot>,
    /// In bytes, of all sticks together, if each of them says it.
    pub total: Option<u64>,
    /// How much the board takes at most.
    pub most: Option<u64>,
}

impl Ram {
    pub fn used(&self) -> impl Iterator<Item = &Slot> {
        self.slots.iter().filter(|s| s.is_used)
    }
}

fn kind(of: u8) -> &'static str {
    match of {
        0x12 => "DDR",
        0x13 => "DDR2",
        0x18 => "DDR3",
        0x1a => "DDR4",
        0x1d => "LPDDR3",
        0x1e => "LPDDR4",
        0x22 => "DDR5",
        0x23 => "LPDDR5",
        _ => "",
    }
}

fn stick(data: &[u8], field: impl Fn(usize) -> Option<SharedString>) -> Slot {
    let mut slot = Slot {
        place: field(16),
        is_used: word(data, 12) != Some(0),
        ..Slot::default()
    };
    if !slot.is_used {
        return slot;
    }
    slot.size = capacity(data);
    slot.kind = data.get(18).map_or("", |k| kind(*k));
    slot.rated = speed(data, 21, 84);
    slot.set = speed(data, 32, 88);
    let speed = |n: u32| SharedString::from(format!("{n} MT/s"));
    let ranks = data.get(27).map(|n| n & 15).filter(|n| *n > 0);
    let volts = word(data, 38).filter(|v| *v != 0);
    // Manufacturer and part number. Never serial or asset tag.
    for (label, text) in [
        (words::SYS_CAPACITY, slot.size.map(|n| bytes(n as f64))),
        (
            words::SYS_KIND,
            Some(slot.kind.into()).filter(|k: &SharedString| !k.is_empty()),
        ),
        (words::SYS_MADE_BY, field(23)),
        (words::SYS_PART, field(26)),
        (words::SYS_RATED, slot.rated.map(speed)),
        (words::SYS_SET, slot.set.map(speed)),
        (words::SYS_RANKS, ranks.map(|n| n.to_string().into())),
        (
            words::SYS_VOLTS,
            volts.map(|v| format!("{:.2} V", f64::from(v) / 1000.).into()),
        ),
    ] {
        slot.rows.extend(text.map(|text| (label.text(), text)));
    }
    slot
}

/// Some boards say where it is drawn on their plan instead.
fn is_socket(name: &str) -> bool {
    let known = [
        "LGA", "AM", "BGA", "FP", "FCLGA", "FCBGA", "SP", "STR", "SOCKET",
    ];
    let name = name.to_ascii_uppercase();
    known.iter().any(|k| name.starts_with(k))
}

/// A slot for a card: how wide it is, and whether there is one in it.
fn card_slot(data: &[u8]) -> Option<SharedString> {
    let wide = match data.get(6)? {
        0x08 => "\u{d7}1",
        0x09 => "\u{d7}2",
        0x0a => "\u{d7}4",
        0x0b => "\u{d7}8",
        0x0c => "\u{d7}12",
        0x0d => "\u{d7}16",
        _ => "",
    };
    let state = match data.get(7)? {
        3 => words::SYS_SLOT_FREE,
        4 => words::SYS_SLOT_USED,
        _ => return None,
    };
    let state = state.text();
    Some(match wide {
        "" => state,
        wide => super::detail(wide, &state),
    })
}

pub(super) fn read(raw: &[u8], names: &Names, info: &mut Inventory) -> Option<()> {
    let mut table = raw.get(8..)?.get(..long(raw, 4)? as usize)?;
    let version = format!("{}.{}", raw[1], raw[2]);
    info.board.push(("SMBIOS".into(), version.into()));
    let mut ram = Ram::default();
    while table.len() >= 4 {
        if table[0] == 127 {
            let sizes = ram.used().map(|s| s.size);
            ram.total = sizes.sum::<Option<u64>>().filter(|n| *n > 0);
            info.ram = ram;
            break;
        }
        let length = usize::from(table[1]);
        if length < 4 || length > table.len() {
            break;
        }
        let (data, rest) = table.split_at(length);
        let Some(end) = rest.windows(2).position(|p| p == [0, 0]) else {
            break;
        };
        let strings = &rest[..end];
        table = &rest[end + 2..];
        let field = |at: usize| {
            let index = data.get(at)?.checked_sub(1)?;
            let text = strings.split(|&b| b == 0).nth(usize::from(index))?;
            let text = std::str::from_utf8(text).ok()?.trim();
            (!text.is_empty()
                && !matches!(
                    text.to_ascii_lowercase().as_str(),
                    "unknown"
                        | "default string"
                        | "system product name"
                        | "to be filled by o.e.m."
                        | "not specified"
                ))
            .then(|| public(text, names))
        };
        match data[0] {
            1 => {
                let parts: Vec<_> = [4, 5].into_iter().filter_map(field).collect();
                if !parts.is_empty() {
                    info.board
                        .push((words::SYS_MODEL.text(), parts.join(" ").into()));
                }
            }
            3 => {
                let kind = match data.get(5).map(|v| v & 127) {
                    Some(3..=7 | 13 | 15 | 16 | 35 | 36) => words::SYS_DESKTOP,
                    Some(8..=10 | 14 | 30..=32) => words::SYS_PORTABLE,
                    Some(17 | 23 | 28) => words::SYS_SERVER,
                    _ => continue,
                };
                info.board.push((words::SYS_TYPE.text(), kind.text()));
            }
            4 => info.cpu.extend(
                field(4)
                    .filter(|n| is_socket(n))
                    .map(|n| (words::SYS_SOCKET.text(), n)),
            ),
            9 => {
                if let (Some(name), Some(state)) = (field(4), card_slot(data)) {
                    info.slots.push((name, state));
                }
            }
            // Of the memory of the computer itself. 0x80000000 says that the number is too large for the field.
            16 if data.get(5) == Some(&3) => {
                let most = match long(data, 7) {
                    Some(0x8000_0000) => data
                        .get(15..)
                        .and_then(|d| d.first_chunk())
                        .map(|d| u64::from_le_bytes(*d)),
                    kilobytes => kilobytes.map(|n| u64::from(n) << 10),
                };
                ram.most = most.filter(|n| *n > 0).or(ram.most);
            }
            17 => ram.slots.push(stick(data, field)),
            43 if data.len() >= 10 => {
                let version = format!("{}.{}", data[8], data[9]);
                info.tpm = Some(format!("TPM {version}").into());
            }
            _ => {}
        }
    }
    Some(())
}
