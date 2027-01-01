//! The memory and the battery.

use std::mem::size_of;
use std::time::Duration;

use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::GetTickCount64;

use super::lack;
use crate::source::Lack;

/// In bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
    pub committed: u64,
    pub limit: u64,
    pub running: Running,
}

/// What Windows tells with the memory: how much runs, and since when.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Running {
    pub processes: u32,
    pub threads: u32,
    /// Since Windows was started, the time asleep with it.
    pub up: Duration,
}

pub fn memory() -> Result<Memory, Lack> {
    let size = size_of::<PERFORMANCE_INFORMATION>() as u32;
    let mut all = PERFORMANCE_INFORMATION {
        cb: size,
        ..Default::default()
    };
    // SAFETY: the structure is of the length said and outlives the call.
    if !unsafe { K32GetPerformanceInfo(&mut all, size) }.as_bool() {
        return Err(lack(windows::core::Error::from_thread().code()));
    }
    let bytes = |pages: usize| (pages as u64).saturating_mul(all.PageSize as u64);
    Ok(Memory {
        total: bytes(all.PhysicalTotal),
        available: bytes(all.PhysicalAvailable),
        committed: bytes(all.CommitTotal),
        limit: bytes(all.CommitLimit),
        running: Running {
            processes: all.ProcessCount,
            threads: all.ThreadCount,
            // SAFETY: it only gives back a number.
            up: Duration::from_millis(unsafe { GetTickCount64() }),
        },
    })
}

/// As Windows says it: 255 stands for what it does not know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub line: u8,
    pub flag: u8,
    pub percent: u8,
}

pub fn battery() -> Result<Battery, Lack> {
    let mut all = SYSTEM_POWER_STATUS::default();
    // SAFETY: the structure outlives the call.
    unsafe { GetSystemPowerStatus(&mut all) }.map_err(|e| lack(e.code()))?;
    #[cfg(feature = "trial")]
    if crate::trial::wants("battery-unknown") {
        (all.ACLineStatus, all.BatteryFlag, all.BatteryLifePercent) = (255, 255, 255);
    }
    Ok(Battery {
        line: all.ACLineStatus,
        flag: all.BatteryFlag,
        percent: all.BatteryLifePercent,
    })
}
