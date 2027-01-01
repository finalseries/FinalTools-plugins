//! What is asked of Windows about the window, the keyboard and the time.

use std::time::Instant;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, RECT};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The plug-in's window, and the one that has the keyboard for it: FinalTools' input window, for ours is never active. As
/// numbers, for other threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub own: isize,
    pub front: isize,
}

/// Whether this letter stands for a drive now. The drive is not asked: one of the network may take long to answer.
pub fn has_drive(letter: char) -> bool {
    // SAFETY: only asks.
    let all = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
    let number = u32::from(letter.to_ascii_uppercase()).wrapping_sub(u32::from('A'));
    number < 26 && all & 1 << number != 0
}

impl Place {
    /// The window that `own` stands in, if it is in front: FinalTools puts `own` under the input row, as wide as its input
    /// window and within it.
    pub fn of(own: u64) -> Option<Place> {
        let own = HWND(own as usize as _);
        let place = |window| {
            let mut place = RECT::default();
            // SAFETY: only asks, and the place outlives the call.
            let asked = unsafe { GetWindowRect(window, &mut place) };
            asked.ok().map(|()| place)
        };
        // SAFETY: only asks.
        let (front, seen) = unsafe { (GetForegroundWindow(), IsWindowVisible(own).as_bool()) };
        if !seen || front == own || front.is_invalid() {
            return None;
        }
        is_within(place(own)?, place(front)?).then_some(Place {
            own: own.0 as isize,
            front: front.0 as isize,
        })
    }

    /// Whether the keyboard is there now, and the person sees what is done with it. Nothing is asked of it otherwise.
    pub fn holds(self) -> bool {
        // SAFETY: only asks. A window that is gone is not visible.
        unsafe {
            GetForegroundWindow().0 as isize == self.front
                && IsWindowVisible(HWND(self.own as _)).as_bool()
        }
    }
}

fn is_within(own: RECT, input: RECT) -> bool {
    (own.left, own.right) == (input.left, input.right)
        && own.left < own.right
        && own.top > input.top
        && own.top < own.bottom
        && own.bottom <= input.bottom
}

/// Whether a key is down now, by Windows' number for it.
pub fn is_down(key: u16) -> bool {
    // SAFETY: only asks.
    unsafe { GetAsyncKeyState(key.into()) < 0 }
}

/// What is written on a key with a character of its own on this keyboard.
pub fn written(key: u16) -> Option<char> {
    // SAFETY: only asks. The highest bit is of an accent that waits for its letter.
    let says = unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_CHAR) } & 0x7fff_ffff;
    char::from_u32(says).filter(|c| !c.is_control() && !c.is_whitespace())
}

/// Whether the screen is kept on: nobody touches the computer while a pad is played with.
pub fn stay_awake(on: bool) {
    use windows::Win32::System::Power::*;
    let how = if on {
        ES_CONTINUOUS | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    // SAFETY: no pointers. It is of this thread, and ends with it.
    unsafe { SetThreadExecutionState(how) };
}

/// The other programs go first.
pub fn go_last() {
    // SAFETY: this thread's own.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
}

/// Wakes a thread at a time. An ordinary sleep ends up to 16 milliseconds late.
pub struct Alarm(Option<HANDLE>);

impl Alarm {
    pub fn new() -> Alarm {
        let how = CREATE_WAITABLE_TIMER_HIGH_RESOLUTION;
        // SAFETY: a timer of this process, closed below.
        Alarm(unsafe { CreateWaitableTimerExW(None, None, how, TIMER_ALL_ACCESS.0) }.ok())
    }

    pub fn wait(&self, until: Instant) {
        let rest = until.saturating_duration_since(Instant::now());
        if rest.is_zero() {
            return;
        }
        // In units of 100 nanoseconds, and from now on when it is below zero.
        let due = -(rest.as_nanos() as i64 / 100).max(1);
        // SAFETY: the time is read during the call, and the timer lives as long as this.
        let set = self.0.filter(|timer| unsafe {
            SetWaitableTimer(*timer, &due, 0, None, None, false).is_ok()
        });
        match set {
            // SAFETY: as above.
            Some(timer) => unsafe {
                WaitForSingleObject(timer, rest.as_millis() as u32 + 20);
            },
            None => std::thread::sleep(rest),
        }
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        if let Some(timer) = self.0 {
            // SAFETY: made above, and not used after this.
            let _ = unsafe { CloseHandle(timer) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_the_input_window_is_what_the_panel_stands_in() {
        let place = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let own = place(100, 272, 1570, 1160);
        assert!(is_within(own, place(100, 200, 1570, 1160)));
        assert!(!is_within(own, place(0, 0, 2560, 1440)));
        assert!(!is_within(own, own));
        assert!(!is_within(RECT::default(), RECT::default()));
        assert_eq!(Place::of(0), None);
    }

    #[test]
    fn an_alarm_is_never_early() {
        let alarm = Alarm::new();
        for millis in [0, 1, 5, 17] {
            let until = Instant::now() + Duration::from_millis(millis);
            alarm.wait(until);
            assert!(Instant::now() + Duration::from_micros(300) >= until);
        }
    }
}
