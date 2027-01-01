//! The monitors through Windows' monitor configuration functions (`Dxva2`), which speak DDC/CI over the picture's cable,
//! a laptop's own screen through [`Own`]; and which window is in front.

use std::cell::Cell;
use std::time::Duration;

use windows::core::BOOL;
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitor, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO,
    MONITORINFOEXW, MONITOR_DEFAULTTONULL,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
};

use crate::config::{self, until_nul, Target};
use crate::desk::{Desk, Screen};
use crate::maker;
use crate::own::Own;
use crate::place::{self, Area};

/// How often a monitor is asked before it counts as one that does not answer, and how long it is left alone in between.
/// A word is lost now and then.
const TRIES: usize = 3;
const PAUSE: Duration = Duration::from_millis(40);
/// How often Windows is asked which monitor is which before an order for one is given up, and the pause in between: for a
/// moment it may not say, and a refresh rate that must go back has no other time.
const LOOKS: usize = 10;
const LOOK_PAUSE: Duration = Duration::from_millis(100);

pub struct Monitors {
    pub off_ready: Box<dyn Fn(bool)>,
    /// FinalTools, which started this program.
    host: Option<u32>,
    /// The input window: the first one of FinalTools' that was seen in front, as the person may have gone to another
    /// before this program had a look.
    window: Option<isize>,
    /// What Windows had when `open` was made.
    places: Vec<Place>,
    targets: Vec<Target>,
    here: isize,
    open: Vec<Open>,
    told: Option<Vec<Screen>>,
    /// Windows did not say all: it is asked anew the next time.
    missed: bool,
    /// The numbers the panel knows the monitors by: a monitor's is one more than its place here.
    keys: Vec<Key>,
    own: Own,
    /// There is one built-in screen and no other.
    only: bool,
}

/// What makes a monitor the same one: the part of the desktop, which of those behind it, and Windows' path of it, since
/// another one may come in its place.
#[derive(Clone, PartialEq)]
struct Key {
    device: Vec<u16>,
    nth: usize,
    path: Option<String>,
}

/// A part of the desktop, on one monitor or on several that show the same.
#[derive(Clone, PartialEq)]
struct Place {
    monitor: isize,
    device: Vec<u16>,
    area: Area,
}

impl Key {
    /// The monitor among these, or none when it is gone. No answer when it is not sure to be the same one; whether the
    /// others are does not matter.
    fn find(&self, all: Vec<Target>) -> Option<Option<Target>> {
        // Several show the same by now: what is asked of one would be done to all of them.
        if all.iter().filter(|t| t.device == self.device).count() > 1 {
            return Some(None);
        }
        let mut its: Vec<Target> = all.into_iter().filter(|t| t.path == self.path).collect();
        if let Some(n) = its.iter().position(|t| t.sure && t.device == self.device) {
            return Some(Some(its.swap_remove(n)));
        }
        // Of one that is not sure the part of the desktop may be unknown too.
        its.iter().all(|t| t.sure).then_some(None)
    }

    /// Whether it is behind this part of the desktop still, as far as Windows says which monitor is there.
    fn stays(&self, device: &[u16], there: Option<&Target>) -> bool {
        let path = there.and_then(|t| t.path.as_ref());
        self.device == device && (self.path.is_none() || self.path.as_ref() == path)
    }
}

struct Open {
    id: u32,
    handle: Handle,
    /// The monitor's own numbers for the darkest and the brightest, as it said last: they may change with its mode.
    range: Cell<Option<(u32, u32)>>,
    /// Windows' path of it, for a built-in one, which is not asked over the cable. Empty when Windows does not say.
    own: Option<String>,
}

/// A monitor's, let go with this.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is this one's alone and is not used after.
        let _ = unsafe { DestroyPhysicalMonitor(self.0) };
    }
}

impl Open {
    fn read(&self, tries: usize) -> Option<i32> {
        let (mut min, mut now, mut max) = (0, 0, 0);
        // SAFETY: the handle is open, and the three numbers are there for the call.
        let answered = tried(tries, || unsafe {
            GetMonitorBrightness(self.handle.0, &mut min, &mut now, &mut max) != 0
        });
        if answered {
            self.says(min, now, max)
        } else {
            None
        }
    }

    fn says(&self, min: u32, now: u32, max: u32) -> Option<i32> {
        if min >= max {
            return None;
        }
        self.range.set(Some((min, max)));
        Some(percent(min, now, max))
    }

    fn set(&self, to: i32) -> bool {
        if self.range.get().is_none() {
            self.read(TRIES);
        }
        let Some((min, max)) = self.range.get() else {
            return false;
        };
        // SAFETY: the handle is open.
        tried(TRIES, || unsafe {
            SetMonitorBrightness(self.handle.0, raw(min, to, max)) != 0
        })
    }
}

fn tried(tries: usize, mut word: impl FnMut() -> bool) -> bool {
    (0..tries).any(|n| {
        if n > 0 {
            std::thread::sleep(PAUSE);
        }
        word()
    })
}

/// The first answer, if one comes in a while.
fn said<T>(mut ask: impl FnMut() -> Option<T>) -> Option<T> {
    (0..LOOKS).find_map(|n| {
        if n > 0 {
            std::thread::sleep(LOOK_PAUSE);
        }
        ask()
    })
}

fn percent(min: u32, now: u32, max: u32) -> i32 {
    let (up, all) = (u64::from(now.clamp(min, max) - min), u64::from(max - min));
    ((up * 100 + all / 2) / all) as i32
}

fn raw(min: u32, percent: i32, max: u32) -> u32 {
    let (part, all) = (percent.clamp(0, 100) as u64, u64::from(max - min));
    min + ((part * all + 50) / 100) as u32
}

impl Monitors {
    pub fn new() -> Monitors {
        Monitors {
            off_ready: Box::new(|_| ()),
            host: parent(),
            window: None,
            places: Vec::new(),
            targets: Vec::new(),
            here: 0,
            open: Vec::new(),
            told: None,
            missed: false,
            keys: Vec::new(),
            own: Own::default(),
            only: false,
        }
    }

    fn id(&mut self, key: Key) -> u32 {
        let at = self.keys.iter().position(|k| *k == key);
        let at = at.unwrap_or_else(|| {
            self.keys.push(key);
            self.keys.len() - 1
        });
        at as u32 + 1
    }

    /// What Windows says now of monitor `id`. None when it is gone, though another may be in its place.
    fn target(&self, id: u32) -> Option<Target> {
        let key = self.keys.get((id as usize).checked_sub(1)?)?;
        said(|| key.find(config::targets(&self.targets, false)?))?
    }

    /// The window in front and the input window, when both are known.
    fn windows(&mut self) -> Option<(isize, isize)> {
        // SAFETY: takes nothing and may give none.
        let front = unsafe { GetForegroundWindow() };
        if front.is_invalid() {
            return None;
        }
        if self.window.is_none() {
            let mut of = 0;
            // SAFETY: a window that is gone is of no process, and `of` is there for the call.
            unsafe { GetWindowThreadProcessId(front, Some(&mut of)) };
            self.window = (of != 0 && self.host == Some(of)).then_some(front.0 as isize);
        }
        Some((front.0 as isize, self.window?))
    }

    /// The monitor the input window is on, or zero when it is unknown.
    fn here(&mut self) -> isize {
        self.windows();
        let Some(window) = self.window else { return 0 };
        // SAFETY: a window that is gone gives no monitor.
        unsafe { MonitorFromWindow(HWND(window as *mut _), MONITOR_DEFAULTTONULL) }.0 as isize
    }
}

impl Desk for Monitors {
    fn screens(&mut self, anew: bool) -> Option<Vec<Screen>> {
        let (places, here) = (places(), self.here());
        let anew = anew || self.missed;
        let targets = config::targets(&self.targets, anew);
        self.missed = targets.is_none();
        if self.missed && !self.targets.is_empty() {
            // What is known stays: without their paths they would be taken for others.
            return None;
        }
        let targets = targets.unwrap_or_default();
        self.missed |= targets.iter().any(|t| !t.sure);
        let same = places == self.places && here == self.here && targets == self.targets;
        if self.told.is_some() && !anew && same {
            return None;
        }
        self.only = targets.iter().filter(|t| t.built_in).count() == 1;
        let mut old = std::mem::take(&mut self.open);
        let mut about = Vec::new();
        let mut areas = Vec::new();
        let mut first = None;
        for place in &places {
            // Of several that show the same, nothing says which is which.
            let mut its = targets.iter().filter(|t| t.device == place.device);
            let there = its.next().filter(|_| its.next().is_none());
            let sure = there.is_none_or(|t| t.sure);
            let behind: Vec<Open> = match physical(place.monitor).filter(|_| sure) {
                Some(handles) => {
                    let path = there.filter(|_| handles.len() == 1);
                    let path = path.and_then(|t| t.path.clone());
                    let open = |(nth, handle)| {
                        let (device, path) = (place.device.clone(), path.clone());
                        let id = self.id(Key { device, nth, path });
                        let range = Cell::new(None);
                        let own = None;
                        Open {
                            id,
                            handle,
                            range,
                            own,
                        }
                    };
                    handles.into_iter().enumerate().map(open).collect()
                }
                // What was known behind it stays until Windows says more.
                None => {
                    self.missed = true;
                    let keys = &self.keys;
                    let stays = |o: &mut Open| keys[o.id as usize - 1].stays(&place.device, there);
                    old.extract_if(.., stays).collect()
                }
            };
            if place.monitor == here && !behind.is_empty() {
                first = Some(areas.len());
            }
            let alone = behind.len() == 1;
            for mut open in behind {
                // One from before it was known which monitor it is, is none of these yet.
                let path = &self.keys[open.id as usize - 1].path;
                let its = there.filter(|t| alone && t.path == *path);
                open.own = its
                    .filter(|t| t.built_in)
                    .map(|t| t.path.clone().unwrap_or_default());
                about.push(its);
                self.open.push(open);
                areas.push(place.area);
            }
        }
        // With nothing known behind the one the person looks at, the others are still where they are from there.
        let names = match places.iter().find(|p| p.monitor == here) {
            Some(from) => place::named(&areas, first, &from.area),
            None => (0..areas.len())
                .map(|i| (i, place::Place::Any(i + 1)))
                .collect(),
        };
        let screen = |(at, place): (usize, place::Place)| {
            let (id, plain) = (self.open[at].id, Screen::default());
            let Some(t): Option<&Target> = about[at] else {
                return Screen { id, place, ..plain };
            };
            let maker = t.spec.maker.as_deref();
            let model = maker::name(maker, t.model.as_deref());
            Screen {
                id,
                place,
                logo: maker::logo(maker, model.as_deref()),
                model: t.model.clone(),
                path: t.path.clone(),
                built_in: t.built_in,
                spec: t.spec.clone(),
                link: t.link,
                size: (t.now.0, t.now.1),
                rate: t.now.2,
                rates: t.rates.clone(),
                hdr: t.hdr,
            }
        };
        let screens: Vec<Screen> = names.into_iter().map(screen).collect();
        (self.places, self.targets, self.here) = (places, targets, here);
        let other = self.told.as_ref() != Some(&screens);
        other.then(|| self.told.insert(screens).clone())
    }

    fn read(&mut self, id: u32, once: bool) -> Option<i32> {
        let tries = if once { 1 } else { TRIES };
        let one = self.open.iter().find(|o| o.id == id)?;
        match &one.own {
            Some(path) => self.own.read(path, self.only),
            None => one.read(tries),
        }
    }

    fn set(&mut self, id: u32, percent: i32) -> bool {
        let one = self.open.iter().find(|o| o.id == id);
        one.is_some_and(|one| match &one.own {
            Some(path) => self.own.set(path, self.only, percent),
            None => one.set(percent),
        })
    }

    fn rate(&mut self, id: u32, rate: u32, keep: bool) -> bool {
        // What came of it is told in any case.
        self.told = None;
        self.target(id)
            .is_some_and(|t| config::set_rate(&t.device, rate, keep))
    }

    fn hdr(&mut self, id: u32, on: bool) -> bool {
        self.told = None;
        self.target(id).is_some_and(|t| t.set_hdr(on))
    }

    fn off(&mut self) {
        config::screens_off(&self.off_ready);
    }

    fn shown(&self) -> bool {
        let window = HWND(self.window.unwrap_or(0) as *mut _);
        // SAFETY: both only look, and take a window that is gone. Without the window, nothing says that it is hidden.
        unsafe { !IsWindow(Some(window)).as_bool() || IsWindowVisible(window).as_bool() }
    }

    /// With no window in front, as between two or behind a password prompt, nobody has gone anywhere yet.
    fn away(&mut self) -> bool {
        self.windows().is_some_and(|(front, own)| front != own)
    }
}

fn places() -> Vec<Place> {
    unsafe extern "system" fn found(m: HMONITOR, _: HDC, _: *mut RECT, to: LPARAM) -> BOOL {
        // SAFETY: `to` is the list below, which nothing else uses while Windows calls this.
        unsafe { &mut *(to.0 as *mut Vec<HMONITOR>) }.push(m);
        true.into()
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    let to = LPARAM(&raw mut monitors as isize);
    // SAFETY: Windows calls `found` before this returns, and not after.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(found), to) };
    monitors.into_iter().filter_map(place).collect()
}

/// None for one that has just gone.
fn place(monitor: HMONITOR) -> Option<Place> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `cbSize` says that the longer kind is meant, which begins with the shorter.
    let told = unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) };
    let r = info.monitorInfo.rcMonitor;
    let place = Place {
        monitor: monitor.0 as isize,
        device: until_nul(&info.szDevice).to_vec(),
        area: Area {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        },
    };
    told.as_bool().then_some(place)
}

/// The monitors behind a part of the desktop, each to be let go. None when Windows does not say.
fn physical(monitor: isize) -> Option<Vec<Handle>> {
    let monitor = HMONITOR(monitor as *mut _);
    let mut count = 0;
    // SAFETY: a monitor that is gone is an error, and `count` is there for the call.
    if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count) }.is_err() {
        return None;
    }
    let mut all = vec![PHYSICAL_MONITOR::default(); count as usize];
    // SAFETY: the list has as many places as it says.
    if !all.is_empty() && unsafe { GetPhysicalMonitorsFromHMONITOR(monitor, &mut all) }.is_err() {
        return None;
    }
    Some(all.iter().map(|p| Handle(p.hPhysicalMonitor)).collect())
}

/// The process that started this one.
fn parent() -> Option<u32> {
    // SAFETY: takes no pointer. The handle is closed below.
    let all = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    let mut one = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let own = std::process::id();
    // SAFETY: `one` says how long it is and is there for each call, and the snapshot is open.
    let mut there = unsafe { Process32FirstW(all, &mut one) }.is_ok();
    while there && one.th32ProcessID != own {
        // SAFETY: as above.
        there = unsafe { Process32NextW(all, &mut one) }.is_ok();
    }
    // SAFETY: opened above and not used after.
    let _ = unsafe { CloseHandle(all) };
    there.then_some(one.th32ParentProcessID)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_percent_is_of_the_monitors_own_range() {
        assert_eq!((percent(0, 80, 100), raw(0, 80, 100)), (80, 80));
        assert_eq!((percent(20, 20, 220), raw(20, 0, 220)), (0, 20));
        assert_eq!((percent(0, 300, 255), raw(0, 100, 255)), (100, 255));
        for p in 0..=100 {
            assert_eq!(percent(0, raw(0, p, 255), 255), p);
        }
        assert_eq!(raw(0, 50, u32::MAX), u32::MAX / 2 + 1);
    }

    #[test]
    fn the_range_is_the_one_the_monitor_said_last() {
        let one = Open {
            id: 1,
            handle: Handle(HANDLE::default()),
            range: Cell::new(None),
            own: None,
        };
        assert_eq!(one.says(0, 50, 100), Some(50));
        assert_eq!(one.says(0, 25, 50), Some(50));
        assert_eq!(one.says(5, 5, 5), None);
        assert_eq!(one.range.get(), Some((0, 50)));
    }

    #[test]
    fn an_order_waits_for_its_own_monitor_only() {
        let target = |device: u16, path: &str, sure| {
            let mut one = Target::default();
            (one.sure, one.device) = (sure, vec![device]);
            one.path = (!path.is_empty()).then(|| path.into());
            one
        };
        let key = Key {
            device: vec![1],
            nth: 0,
            path: Some("a".into()),
        };
        let found = |all| key.find(all).map(|t| t.is_some());
        let other = || target(2, "b", false);
        assert_eq!(found(vec![other(), target(1, "a", true)]), Some(true));
        let mirrored = vec![target(1, "a", true), target(1, "b", true)];
        assert_eq!(found(mirrored), Some(false), "it is not alone any more");
        assert_eq!(found(vec![target(1, "a", false)]), None, "asked again");
        assert_eq!(found(vec![target(0, "a", false)]), None);
        assert_eq!(found(vec![target(1, "c", true), other()]), Some(false));
        let old = Key {
            path: None,
            ..key.clone()
        };
        let found = old.find(vec![target(2, "", false), target(1, "", true)]);
        assert_eq!(found.flatten().map(|t| t.device), Some(vec![1]));
        assert!(old.find(vec![target(2, "", false)]).is_none());
        assert!(key.stays(&[1], Some(&target(1, "a", false))));
        assert!(!key.stays(&[1], Some(&target(1, "c", true))));
        assert!(!key.stays(&[2], Some(&target(2, "a", true))));
        assert!(!key.stays(&[1], None));
    }

    #[test]
    fn an_answer_may_take_a_while() {
        let mut left = 3;
        let answer = said(|| {
            left -= 1;
            (left == 0).then_some("yes")
        });
        assert_eq!((answer, left), (Some("yes"), 0));
    }

    #[test]
    fn no_input_window_means_no_implicit_monitor() {
        let mut desk = Monitors::new();
        desk.host = None;
        assert_eq!(desk.here(), 0);
    }

    /// Reads the monitors there are, if any, and changes nothing.
    #[test]
    fn the_monitors_here_are_read() {
        let mut desk = Monitors::new();
        let screens = desk.screens(false).expect("the first look tells");
        assert_eq!(desk.screens(false), None);
        assert_eq!(desk.screens(true), None, "the same ones, opened again");
        let key = |device: &str, path: Option<&str>| Key {
            device: device.encode_utf16().collect(),
            nth: 0,
            path: path.map(str::to_string),
        };
        let ids = [Some("a"), Some("b"), Some("a"), None].map(|p| desk.id(key("X", p)));
        assert_eq!(ids[0], ids[2]);
        assert!(ids[0] != ids[1] && ids[3] != ids[0], "another in its place");
        assert!(!desk.rate(ids[0], 60, false) && !desk.hdr(ids[0], true));
        for s in &screens {
            let began = std::time::Instant::now();
            let level = desk.read(s.id, false);
            let there = desk.target(s.id).map(|t| t.path);
            assert!(s.path.is_none() || there == Some(s.path.clone()));
            println!("{s:?}: {level:?} in {} ms", began.elapsed().as_millis());
            assert!(level.is_none_or(|l| (0..=100).contains(&l)));
        }
        assert_eq!(desk.read(99, true), None);
        assert!(!desk.set(99, 50));
        // FinalTools did not start this, so none of the windows is its.
        assert!(desk.shown() && !desk.away());
        assert!(parent().is_some_and(|p| p != 0 && p != std::process::id()));
    }

    /// Changes the brightness of the monitors here for some seconds, by 20 at most, and puts it back.
    #[test]
    #[ignore = "changes the brightness of the monitors for some seconds"]
    fn the_monitors_here_take_a_brightness() {
        struct Back(Monitors, u32, i32);
        impl Drop for Back {
            fn drop(&mut self) {
                let took = self.0.set(self.1, self.2);
                std::thread::sleep(Duration::from_millis(500));
                println!(
                    "back to {}: {took}, now {:?}",
                    self.2,
                    self.0.read(self.1, false)
                );
            }
        }
        let mut desk = Monitors::new();
        for s in desk.screens(false).expect("the first look tells") {
            let mut one = Monitors::new();
            one.screens(false);
            let Some(before) = one.read(s.id, false) else {
                println!("{s:?} does not answer");
                continue;
            };
            let mut back = Back(one, s.id, before);
            let by = if before >= 50 { -1 } else { 1 };
            for to in [10, 20, 10, 0].map(|d| before + by * d) {
                assert!(back.0.set(s.id, to));
                let at_once = back.0.read(s.id, false);
                std::thread::sleep(Duration::from_millis(400));
                let later = back.0.read(s.id, false);
                println!(
                    "{:?}: asked {to}, at once {at_once:?}, later {later:?}",
                    s.model
                );
                assert!(later.is_some_and(|l| (l - to).abs() <= 2), "{later:?}");
            }
            // As a slider that is dragged: one after the other without a pause.
            let mut times = Vec::new();
            for to in (1..=20).chain((0..20).rev()).map(|d| before + by * d) {
                let began = std::time::Instant::now();
                assert!(back.0.set(s.id, to), "{to}");
                times.push(began.elapsed().as_millis());
            }
            println!("{:?}: {} words, ms each: {times:?}", s.model, times.len());
            assert!(back
                .0
                .read(s.id, false)
                .is_some_and(|l| (l - before).abs() <= 2));
        }
    }
}
