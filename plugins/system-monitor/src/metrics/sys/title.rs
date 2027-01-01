//! The titles of windows, as the window manager has them: no window is sent anything, so one that hangs holds nothing up
//! (SM-REQ-341).

use std::collections::HashMap;

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::super::outside::{Outside, SHORT};
use super::lack;
use crate::source::Lack;

/// The title of each process that has a window to be seen, by its number: that of the foremost with one at all.
pub fn titles() -> Result<HashMap<u32, Outside>, Lack> {
    unsafe extern "system" fn each(window: HWND, all: LPARAM) -> BOOL {
        // SAFETY: `all` is the map below, which outlives the enumeration and is touched by nothing else meanwhile. A
        // window that is gone by now has no title and no process.
        unsafe {
            if !IsWindowVisible(window).as_bool() {
                return true.into();
            }
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            // Two more than are kept: Windows puts a 0 at the end, and one too many is to be seen.
            let mut title = [0_u16; SHORT + 2];
            let long = InternalGetWindowText(window, &mut title).max(0) as usize;
            let all = &mut *(all.0 as *mut HashMap<u32, Outside>);
            let of = all.entry(process).or_default();
            if of.is_empty() {
                *of = Outside::new(&title[..long], SHORT);
            }
        }
        true.into()
    }
    #[cfg(feature = "trial")]
    if let Some(made) = crate::trial::processes::titles() {
        return Ok(made);
    }
    let mut all = HashMap::new();
    // SAFETY: as above.
    unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) }
        .map_err(|e| lack(e.code()))?;
    Ok(all)
}
