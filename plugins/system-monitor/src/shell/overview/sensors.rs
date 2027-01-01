//! Optional read-only HWiNFO v2 snapshot. No driver is loaded and no sensor poll is requested.
#![allow(unsafe_code)]
use super::Rows;
use crate::words;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Memory::*;

fn copy(handle: HANDLE, len: usize) -> Option<Vec<u8>> {
    // SAFETY: mapping fails if shorter than requested. The producer can change bytes,
    // so take a bounded snapshot before parsing any offsets. Never borrow the shared bytes.
    unsafe {
        let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, len);
        if view.Value.is_null() {
            return None;
        }
        let data = (0..len)
            .map(|i| view.Value.cast::<u8>().add(i).read_volatile())
            .collect();
        let _ = UnmapViewOfFile(view);
        Some(data)
    }
}

fn num(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(*b.get(i..)?.first_chunk()?) as usize)
}

#[derive(PartialEq)]
struct Layout {
    at: usize,
    stride: usize,
    count: usize,
    sensors: usize,
    stamp: u64,
}

impl Layout {
    fn read(b: &[u8]) -> Option<Self> {
        if b.get(..4)? != b"SiWH" || num(b, 4)? != 2 {
            return None;
        }
        for time in [12, 16] {
            let stamp = u64::from_le_bytes(*b.get(time..)?.first_chunk()?);
            let sensors = num(b, time + 16)?;
            let at = num(b, time + 20)?;
            let stride = num(b, time + 24)?;
            let count = num(b, time + 28)?;
            if (44..=8_388_608).contains(&at)
                && (316..=4096).contains(&stride)
                && count <= 16384
                && sensors <= 4096
                && at + stride * count <= 16_777_216
            {
                return Some(Self {
                    at,
                    stride,
                    count,
                    sensors,
                    stamp,
                });
            }
        }
        None
    }
}

fn snapshot() -> Option<Vec<u8>> {
    // SAFETY: only open an existing local mapping with read access; close after both views.
    unsafe {
        let h = OpenFileMappingW(FILE_MAP_READ.0, false, w!(r"Global\HWiNFO_SENS_SM2"))
            .or_else(|_| OpenFileMappingW(FILE_MAP_READ.0, false, w!(r"Local\HWiNFO_SENS_SM2")))
            .ok()?;
        let result = copy(h, 48)
            .and_then(|b| Layout::read(&b))
            .and_then(|layout| {
                let data = copy(h, layout.at + layout.stride * layout.count)?;
                (Layout::read(&data)? == layout).then_some(data)
            });
        let _ = CloseHandle(h);
        result
    }
}

pub(super) fn parse(data: &[u8], now: u64, rows: &mut Rows) -> Option<()> {
    let layout = Layout::read(data)?;
    if layout.stamp.abs_diff(now) > 120 {
        rows.push(("HWiNFO".into(), words::SYS_SENSOR_STALE.text()));
        return Some(());
    }
    let entries = data.get(layout.at..layout.at + layout.stride * layout.count)?;
    let before = rows.len();
    for e in entries.chunks_exact(layout.stride) {
        let index = num(e, 4)?;
        if index >= layout.sensors {
            continue;
        }
        let label =
            String::from_utf8_lossy(e[12..140].split(|b| *b == 0).next()?).to_ascii_lowercase();
        let unit = &e[268..284];
        let value = f64::from_le_bytes(*e[284..292].first_chunk()?);
        if !value.is_finite() {
            continue;
        }
        // Only fixed labels and numbers can reach a share. Never use sensor names (often serials).
        let (name, v) = match num(e, 0)? {
            3 if (0.0..=100_000.).contains(&value) && unit.starts_with(b"RPM") => {
                (words::SYS_FAN, format!("{value:.0} RPM"))
            }
            1 if (-50.0..=200.).contains(&value) && unit.contains(&b'C') => {
                let name = if label.contains("cpu package") {
                    words::SYS_CPU_TEMP
                } else if label.contains("drive temperature") {
                    words::SYS_DISK_TEMP
                } else if label.contains("motherboard") {
                    words::SYS_BOARD_TEMP
                } else if label.contains("gpu hot spot") {
                    words::SYS_GPU_HOT
                } else {
                    continue;
                };
                (name, format!("{value:.1} °C"))
            }
            _ if (label.contains("drive remaining life")
                || label.contains("ssd remaining life"))
                && unit[0] == b'%'
                && (0.0..=100.).contains(&value) =>
            {
                (words::SYS_LIFE, format!("{value:.0}%"))
            }
            _ if label == "drive failure" && matches!(value, 0. | 1.) => (
                words::SYS_SMART,
                if value == 1. {
                    words::SYS_ALARM
                } else {
                    words::SYS_CLEAR
                }
                .text()
                .to_string(),
            ),
            _ if label == "drive warning" && matches!(value, 0. | 1.) => (
                words::SYS_SMART_WARN,
                if value == 1. {
                    words::SYS_ALARM
                } else {
                    words::SYS_CLEAR
                }
                .text()
                .to_string(),
            ),
            _ => continue,
        };
        rows.push((name.text(), format!("HWiNFO #{} · {v}", index + 1).into()));
        if rows.len() - before >= 128 {
            break;
        }
    }
    (rows.len() > before).then_some(())
}

pub(super) fn read(rows: &mut Rows) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if let Some(data) = snapshot() {
        parse(&data, now, rows);
    }
}
