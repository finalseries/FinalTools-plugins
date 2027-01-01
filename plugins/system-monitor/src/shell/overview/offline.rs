//! Local performance counters and power information. Never retain page-file paths.
#![allow(unsafe_code)]
use super::{public, Inventory, Rows};
use crate::performance::units::bytes;
use crate::processes::copy::Names;
use crate::words;
use windows::core::{BOOL, PCWSTR};
use windows::Devices::Power::Battery;
use windows::Win32::Foundation::{LocalFree, ERROR_SUCCESS, HLOCAL};
use windows::Win32::System::{Power::*, ProcessStatus::*, WinRT::*};

pub(super) struct Apartment;
impl Apartment {
    pub fn enter() -> Option<Self> {
        // SAFETY: initialized and balanced on this synchronous worker thread.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
            .ok()
            .map(|_| Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: paired with successful initialization on the same thread.
        unsafe { RoUninitialize() }
    }
}

fn scheme() -> Option<String> {
    let mut guid = std::ptr::null_mut();
    let mut name = [0u16; 256];
    let mut len = size_of_val(&name) as u32;
    // SAFETY: the scheme is owned until LocalFree, the buffer holds len bytes.
    unsafe {
        if PowerGetActiveScheme(None, &mut guid) != ERROR_SUCCESS || guid.is_null() {
            return None;
        }
        let status = PowerReadFriendlyName(
            None,
            Some(guid),
            None,
            None,
            Some(name.as_mut_ptr().cast()),
            &mut len,
        );
        let _ = LocalFree(Some(HLOCAL(guid.cast())));
        if status != ERROR_SUCCESS {
            return None;
        }
    }
    Some(String::from_utf16_lossy(name.split(|n| *n == 0).next()?))
}

fn battery(rows: &mut Rows) {
    let Some(_apartment) = Apartment::enter() else {
        return;
    };
    let Ok(report) = Battery::AggregateBattery().and_then(|b| b.GetReport()) else {
        return;
    };
    let design = report
        .DesignCapacityInMilliwattHours()
        .and_then(|v| v.Value())
        .ok()
        .filter(|v| *v > 0);
    let full = report
        .FullChargeCapacityInMilliwattHours()
        .and_then(|v| v.Value())
        .ok()
        .filter(|v| *v > 0);
    let remaining = report
        .RemainingCapacityInMilliwattHours()
        .and_then(|v| v.Value())
        .ok()
        .filter(|v| *v >= 0);
    for (key, value) in [
        (words::SYS_DESIGN, design),
        (words::SYS_FULL, full),
        (words::SYS_LEFT, remaining),
    ] {
        if let Some(n) = value {
            rows.push((key.text(), format!("{:.2} Wh", f64::from(n) / 1000.).into()));
        }
    }
    if let Some((a, b)) = full.zip(design) {
        rows.push((
            words::SYS_BAT_HEALTH.text(),
            format!("{:.1}%", 100. * f64::from(a) / f64::from(b)).into(),
        ));
    }
    if let Ok(rate) = report.ChargeRateInMilliwatts().and_then(|v| v.Value()) {
        rows.push((
            words::SYS_BAT_RATE.text(),
            format!("{:+.2} W", f64::from(rate) / 1000.).into(),
        ));
    }
}

unsafe extern "system" fn page(
    context: *mut std::ffi::c_void,
    p: *mut ENUM_PAGE_FILE_INFORMATION,
    _: PCWSTR,
) -> BOOL {
    // SAFETY: enumeration is synchronous. The caller owns this vector for its duration.
    unsafe {
        (*context.cast::<Vec<ENUM_PAGE_FILE_INFORMATION>>()).push(*p);
    }
    BOOL(1)
}

fn memory(rows: &mut Rows) {
    let size = size_of::<PERFORMANCE_INFORMATION>() as u32;
    let mut perf = PERFORMANCE_INFORMATION {
        cb: size,
        ..Default::default()
    };
    // SAFETY: fully sized output, no handles retained.
    if !unsafe { K32GetPerformanceInfo(&mut perf, size) }.as_bool() || perf.PageSize == 0 {
        return;
    }
    let amount = |n: usize| bytes(n as f64 * perf.PageSize as f64);
    rows.push((
        words::SYS_PROCESSES.text(),
        words::SYS_COUNTS.with(&[
            &perf.ProcessCount.to_string(),
            &perf.ThreadCount.to_string(),
            &perf.HandleCount.to_string(),
        ]),
    ));
    rows.push((
        words::SYS_KERNEL_MEM.text(),
        words::SYS_POOL.with(&[&amount(perf.KernelPaged), &amount(perf.KernelNonpaged)]),
    ));
    rows.push((words::SYS_CACHE_MEM.text(), amount(perf.SystemCache)));
    let mut pages: Vec<ENUM_PAGE_FILE_INFORMATION> = Vec::new();
    // SAFETY: callback sees the same live vector and never uses the supplied filename.
    if !unsafe { K32EnumPageFilesW(Some(page), (&raw mut pages).cast()) }.as_bool() {
        rows.push((words::SYS_SWAP.text(), words::UNAVAILABLE.text()));
    } else if pages.is_empty() {
        rows.push((words::SYS_SWAP.text(), words::SYS_NO_PAGES.text()));
    } else {
        for (i, p) in pages.iter().enumerate() {
            rows.push((
                words::SYS_PAGEFILE.with(&[&(i + 1).to_string()]),
                words::SYS_PAGES.with(&[
                    &amount(p.TotalInUse),
                    &amount(p.TotalSize),
                    &amount(p.PeakUsage),
                ]),
            ));
        }
    }
}

pub(super) fn read(names: &Names, info: &mut Inventory) {
    memory(&mut info.memory);
    if let Some(plan) = scheme() {
        info.power
            .push((words::SYS_PLAN.text(), public(&plan, names)));
    }
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: the output lives through the call.
    if unsafe { GetSystemPowerStatus(&mut status) }.is_ok() {
        info.power.push((
            words::SYS_SAVER.text(),
            if status.SystemStatusFlag == 1 {
                words::ON
            } else {
                words::OFF
            }
            .text(),
        ));
        if status.BatteryFlag & 128 == 0 {
            info.has_battery = true;
            battery(&mut info.power);
        }
    }
}
