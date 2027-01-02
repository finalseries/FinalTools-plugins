//! What is counted of a keyboard and a mouse, against how often the test pressed, turned and moved them (AS-REQ-301 to 323).
//! The test takes the place of what the person sees while it runs, on a desktop of its own, so that nothing of it goes to
//! another program. So none of it runs by itself, and none begins while somebody is at the computer. For one test after the
//! other, in a process that was started on that desktop:
//!
//!   cargo test -p activity-stats --features trial --test live -- --ignored --test-threads=1
//!
//! `AS_EXE` is another program to try than the one built for this. With `AS_NOW` two seconds without anybody are enough.
#![cfg(all(windows, feature = "trial"))]

mod person;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use activity_stats::disk::Folder;
use activity_stats::stats::day::{Count, Counts, Of};
use activity_stats::stats::set;
use activity_stats::status::State;
use activity_stats::words;
use person::{pause, processor_time, until, Person, Place, LONG};
use windows::core::{s, w, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn exe() -> PathBuf {
    let own = env!("CARGO_BIN_EXE_activity-stats-plugin");
    std::env::var_os("AS_EXE").map_or_else(|| own.into(), PathBuf::from)
}

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// When something was last done at this computer, by the test or by the person.
fn last_done() -> u32 {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure says its length and outlives the call.
    unsafe { GetLastInputInfo(&mut info).ok().unwrap() };
    info.dwTime
}

/// The last that a test did.
static OWN: AtomicU32 = AtomicU32::new(0);

/// As long as it is there the person sees the desktop of the test.
struct Seen {
    before: HDESK,
    place: POINT,
}

impl Seen {
    /// Ends the test where it would be in somebody's way: while they are at the computer, or at their own desktop.
    fn is_allowed() {
        // SAFETY: calls by value, and a place that outlives its call and is as long as said.
        unsafe {
            let (last, now) = (last_done(), GetTickCount());
            let is_own = last.wrapping_sub(OWN.load(Ordering::Relaxed)) < 100;
            // Who has said that they leave does not have to be waited for so long.
            let quiet = std::env::var_os("AS_NOW").map_or(120_000, |_| 2_000);
            assert!(is_own || now.wrapping_sub(last) > quiet, "somebody is here");
            let own = GetThreadDesktop(GetCurrentThreadId()).unwrap();
            let mut is_seen = BOOL(1);
            let (to, long) = ((&raw mut is_seen).cast(), size_of::<BOOL>() as u32);
            GetUserObjectInformationW(HANDLE(own.0), UOI_IO, Some(to), long, None).unwrap();
            assert!(!is_seen.as_bool(), "this is the desktop of the person");
        }
    }

    fn new() -> Seen {
        // They may have come meanwhile.
        Seen::is_allowed();
        // SAFETY: calls by value, places that outlive the calls, and a desktop that is closed once.
        unsafe {
            let mut place = POINT::default();
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let before =
                OpenInputDesktop(Default::default(), false, DESKTOP_SWITCHDESKTOP).unwrap();
            let _ = GetCursorPos(&mut place);
            let own = GetThreadDesktop(GetCurrentThreadId()).unwrap();
            SwitchDesktop(own).unwrap();
            Seen { before, place }
        }
    }
}

impl Drop for Seen {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe {
            let _ = SetCursorPos(self.place.x, self.place.y);
            OWN.store(last_done(), Ordering::Relaxed);
            let _ = SwitchDesktop(self.before);
            let _ = CloseDesktop(self.before);
        }
    }
}

/// What came to the window in front: the number that was sent with it, which key, whether down, and when.
type Came = Arc<Mutex<Vec<(usize, u16, bool, Instant)>>>;

/// A window over all there is, to which all of it goes.
struct Target {
    window: isize,
    came: Came,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Target {
    fn drop(&mut self) {
        let own = Some(HWND(self.window as _));
        // SAFETY: a message without pointers.
        let _ = unsafe { PostMessageW(own, WM_CLOSE, WPARAM(0), LPARAM(0)) };
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

thread_local! {
    static CAME: std::cell::RefCell<Came> = Default::default();
}

extern "system" fn hear(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
            let is_down = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
            // SAFETY: a call without anything.
            let number = unsafe { GetMessageExtraInfo() }.0 as usize;
            let it = (number, w.0 as u16, is_down, Instant::now());
            CAME.with_borrow(|came| came.lock().unwrap().push(it));
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: a call by value.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: passed on as it came.
        _ => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

impl Target {
    fn new() -> Target {
        let (to, made) = channel();
        let came = Came::default();
        let own = came.clone();
        let thread = std::thread::spawn(move || {
            CAME.set(own);
            // SAFETY: the class is of this process, and the window of this thread.
            unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let class = WNDCLASSW {
                    lpfnWndProc: Some(hear),
                    hInstance: GetModuleHandleW(None).unwrap().into(),
                    hbrBackground: HBRUSH(GetStockObject(GRAY_BRUSH).0),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap(),
                    lpszClassName: w!("ActivityStatsTarget"),
                    ..Default::default()
                };
                RegisterClassW(&class);
                let [x, y, wide, high] = [
                    SM_XVIRTUALSCREEN,
                    SM_YVIRTUALSCREEN,
                    SM_CXVIRTUALSCREEN,
                    SM_CYVIRTUALSCREEN,
                ]
                .map(|of| GetSystemMetrics(of));
                let window = CreateWindowExW(
                    WS_EX_TOPMOST,
                    class.lpszClassName,
                    w!("Activity Stats is being tried"),
                    WS_POPUP | WS_VISIBLE,
                    x,
                    y,
                    wide,
                    high,
                    None,
                    None,
                    Some(class.hInstance),
                    None,
                )
                .unwrap();
                // For somebody who comes back to the computer meanwhile.
                let _ = CreateWindowExW(
                    Default::default(),
                    w!("STATIC"),
                    w!("正在测试活动统计，几分钟内会自动恢复。\nActivity Stats is being tried. This ends by itself in a few minutes."),
                    WS_CHILD | WS_VISIBLE,
                    40,
                    40,
                    900,
                    60,
                    Some(window),
                    None,
                    Some(class.hInstance),
                    None,
                );
                let _ = SetForegroundWindow(window);
                to.send(window.0 as isize).unwrap();
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {
                    if message.message == WM_APP {
                        let _ = SetForegroundWindow(window);
                    }
                    DispatchMessageW(&message);
                }
            }
        });
        let window = made.recv().unwrap();
        let thread = Some(thread);
        Target {
            window,
            came,
            thread,
        }
    }

    fn comes_first(&self) {
        let own = HWND(self.window as _);
        // SAFETY: a message without pointers, and calls by value.
        unsafe {
            PostMessageW(Some(own), WM_APP, WPARAM(0), LPARAM(0)).unwrap();
            until("the window in front", seconds(5), || {
                (GetForegroundWindow() == own).then_some(())
            });
        }
    }
}

fn send(all: &[INPUT]) {
    // SAFETY: the list outlives the call, and its length and that of each is said.
    let sent = unsafe { SendInput(all, size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, all.len());
}

const UP: KEYBD_EVENT_FLAGS = KEYEVENTF_KEYUP;

fn key(name: u16, place: u16, flags: KEYBD_EVENT_FLAGS, number: usize) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(name),
                wScan: place,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: number,
            },
        },
    }
}

/// By its place, as [`activity_stats::input::keys`] has it.
fn placed(of: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let more = match of & 0xFF00 {
        0xE000 => KEYEVENTF_EXTENDEDKEY,
        _ => Default::default(),
    };
    key(0, of & 0xFF, KEYEVENTF_SCANCODE | more | flags, 0)
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32, (x, y): (i32, i32)) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn clicks(down: MOUSE_EVENT_FLAGS, up: MOUSE_EVENT_FLAGS, data: i32) {
    send(&[mouse(down, data, (0, 0)), mouse(up, data, (0, 0))]);
}

/// All that is saved, and the single keys, which are only at the end.
fn saved(place: &Place) -> (Counts, BTreeMap<u16, u64>, [u64; 2]) {
    let whole = until("what is saved", LONG, || {
        // As it is saved a file goes that was just looked for.
        set::look_in(&Folder::new(place.data("stats"))).ok()
    });
    let (mut counts, mut keys, mut missing) = (Counts::default(), BTreeMap::new(), [0; 2]);
    if let Some((whole, _)) = whole {
        for day in whole.recent.values() {
            counts.add(&day.whole());
            for (to, of) in missing.iter_mut().zip([Of::NoKeyboard, Of::NoMouse]) {
                *to += day.of(of).many();
            }
        }
        for (key, many) in whole.recent_keys.values().flatten() {
            *keys.entry(*key).or_default() += many;
        }
    }
    (counts, keys, missing)
}

/// One that records what is done with the keyboard and the mouse, and a window over all for that.
struct Trial {
    place: Place,
    person: Person,
    target: Target,
    _seen: Seen,
}

impl Trial {
    fn new(name: &str, wishes: &[&str]) -> Trial {
        Seen::is_allowed();
        let place = Place::new(name);
        for wish in [&["quick", "listens"], wishes].concat() {
            place.wish(wish);
        }
        place.has_agreed("Recording");
        let person = place.open(&exe(), Some(true));
        let state = words::of_state(State::Recording).text();
        person.waits_for(&words::STATE_IS.with(&[&state]), LONG);
        // Nobody is at that desktop yet.
        let target = Target::new();
        let seen = Seen::new();
        target.comes_first();
        pause(1100);
        Trial {
            place,
            person,
            target,
            _seen: seen,
        }
    }

    /// Until what was counted is no longer on its way.
    fn counts(&self) -> Counts {
        pause(1500);
        saved(&self.place).0
    }

    /// The program is ended, and with that the single keys are saved.
    fn ends(self) -> (Counts, BTreeMap<u16, u64>, [u64; 2]) {
        let Trial {
            place,
            person,
            _seen: seen,
            ..
        } = self;
        drop(seen);
        person.quits();
        saved(&place)
    }
}

/// The buttons of the mouse are the other way round as long as it is there.
struct Swapped(bool);

impl Swapped {
    fn new() -> Swapped {
        // SAFETY: a call by value.
        Swapped(unsafe { SwapMouseButton(true) }.as_bool())
    }
}

impl Drop for Swapped {
    fn drop(&mut self) {
        // SAFETY: as above.
        let _ = unsafe { SwapMouseButton(self.0) };
    }
}

/// AS-REQ-301 to 311, 315, 316: each once, by where it is, and it is seen within a second.
#[test]
#[ignore = "takes the place of what the person sees"]
fn each_is_counted_once() {
    let trial = Trial::new("each", &[]);
    let once = [
        0x1E, 0x30, 0x02, 0x4F, 0x1C, 0xE01C, 0x2A, 0x36, 0x1D, 0xE01D, 0x38, 0xE038, 0xE048, 0x48,
        0xE053, 0x3F, 0x56, 0x7D,
    ];
    let mut keys: BTreeMap<u16, u64> = once.iter().map(|k| (*k, 1)).collect();
    for of in once {
        send(&[placed(of, Default::default()), placed(of, UP)]);
    }
    // It is a switch: twice, and it is as it was.
    (0..2).for_each(|_| send(&[placed(0x45, Default::default()), placed(0x45, UP)]));
    keys.insert(0x45, 2);
    // One that is held says so again and again.
    (0..40).for_each(|_| {
        send(&[placed(0x1E, Default::default())]);
        pause(10);
    });
    send(&[placed(0x1E, UP)]);
    *keys.get_mut(&0x1E).unwrap() += 1;
    // From a program that gives the name alone.
    send(&[
        key(b'B'.into(), 0, Default::default(), 0),
        key(b'B'.into(), 0, UP, 0),
    ]);
    *keys.get_mut(&0x30).unwrap() += 1;
    // Of one that gives a letter and no key Windows says nothing here (docs/activity-stats-m3.md).
    for letter in "中文".encode_utf16() {
        let is = KEYEVENTF_UNICODE;
        send(&[key(0, letter, is, 0), key(0, letter, is | UP, 0)]);
    }
    let all: u64 = keys.values().sum();
    let at = Instant::now();
    trial.person.waits_for(&all.to_string(), seconds(1));
    println!("{all} keys are seen after {:?}", at.elapsed());

    {
        let _swapped = Swapped::new();
        clicks(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0);
        pause(50);
    }
    for (down, up, data, many) in [
        (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0, 99),
        (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0, 20),
        (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0, 5),
        (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 1, 3),
        (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 2, 2),
    ] {
        (0..many).for_each(|_| clicks(down, up, data));
    }
    let turns = |flags, by: i32, many: usize| {
        (0..many).for_each(|_| send(&[mouse(flags, by, (0, 0))]));
    };
    turns(MOUSEEVENTF_WHEEL, -120, 10);
    turns(MOUSEEVENTF_WHEEL, 120, 4);
    turns(MOUSEEVENTF_HWHEEL, 120, 3);
    turns(MOUSEEVENTF_WHEEL, -1, 120);
    let at = Instant::now();
    let seen = words::CLICKS_ARE.with(&["100", "20", "5", "3", "2"]);
    trial.person.waits_for(&seen, seconds(1));
    println!("the clicks are seen after {:?}", at.elapsed());
    if let Ok(to) = std::env::var("AS_PICTURE") {
        person::picture(trial.person.window, std::path::Path::new(&to));
    }

    let (counts, there, missing) = trial.ends();
    assert_eq!(there, keys);
    let expected = Counts::of(&[
        (Count::Keys, all),
        (Count::Left, 100),
        (Count::Right, 20),
        (Count::Middle, 5),
        (Count::Back, 3),
        (Count::Forward, 2),
        (Count::ScrollDown, 11 * 120),
        (Count::ScrollUp, 4 * 120),
        (Count::ScrollRight, 3 * 120),
        (Count::Distance, counts.get(Count::Distance)),
    ]);
    assert_eq!((counts, missing), (expected, [0; 2]));
}

/// How wide the first screen is, in pixels and in thousandths of a millimetre.
fn screen() -> (i32, f64) {
    // SAFETY: what is got is released once.
    unsafe {
        let all = CreateDCW(w!("DISPLAY"), PCWSTR::null(), None, None);
        let wide = f64::from(GetDeviceCaps(Some(all), HORZSIZE)) * 1000.;
        let _ = DeleteDC(all);
        (GetSystemMetrics(SM_CXSCREEN), wide)
    }
}

/// AS-REQ-312, 313: within 5% of how far it went.
#[test]
#[ignore = "takes the place of what the person sees"]
fn how_far_it_went_is_near_enough() {
    for is_known in [true, false] {
        let wishes: &[&str] = if is_known { &[] } else { &["no-size"] };
        let trial = Trial::new("far", wishes);
        let (wide, long) = screen();
        // SAFETY: a call by value.
        let size = unsafe { GetDpiForSystem() };
        // An inch has 96 of what Windows takes for a pixel at its usual size.
        let long = match is_known {
            true => long,
            false => f64::from(wide) / (f64::from(size) / 96.) * 25_400. / 96.,
        };
        // SAFETY: a call by value.
        unsafe { SetCursorPos(0, 300).unwrap() };
        pause(300);
        let before = trial.counts().get(Count::Distance);
        const TIMES: i32 = 50;
        for n in 0..TIMES {
            for step in 1..=60 {
                let part = if n % 2 == 0 { step } else { 60 - step };
                let x = (wide - 1) * part / 60;
                // By its place: how fast the pointer is set to go does not matter for that.
                let to = ((i64::from(x) * 65536 + 32768) / i64::from(wide)) as i32;
                // SAFETY: as above.
                let y = 300 * 65536 / unsafe { GetSystemMetrics(SM_CYSCREEN) };
                send(&[mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, 0, (to, y))]);
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let went = trial.counts().get(Count::Distance) - before;
        let is = long * f64::from(TIMES);
        let off = (went as f64 - is) / is * 100.;
        println!(
            "known: {is_known}, {:.2} m instead of {:.2}: {off:.2}%",
            went as f64 / 1e6,
            is / 1e6
        );
        assert!(off.abs() <= 5.);
        trial.ends();
    }
}

/// AS-REQ-322: nothing is missing and nothing too much, and the computer hardly notices.
#[test]
#[ignore = "takes the place of what the person sees"]
fn many_at_once_are_all_counted() {
    let trial = Trial::new("many", &[]);
    let all = [trial.person.resident, trial.person.pid];
    let processors = std::thread::available_parallelism().unwrap().get() as f64;
    let used = || all.map(processor_time);
    let part = |before: [Duration; 2], took: Duration| {
        let now = used();
        let of =
            |n: usize| (now[n] - before[n]).as_secs_f64() / took.as_secs_f64() * 100. / processors;
        (of(0), of(1))
    };
    let before = trial.counts();
    let (began, was) = (Instant::now(), used());
    for n in 0..10_000u32 {
        let of = [0x1E, 0x30, 0x2E, 0x20][n as usize % 4];
        send(&[placed(of, Default::default()), placed(of, UP)]);
        waits(began, Duration::from_micros(1000) * (n + 1));
    }
    let (took, keys) = (began.elapsed(), part(was, began.elapsed()));
    println!(
        "10,000 keys in {took:?}: {:.2}% and the window {:.2}%",
        keys.0, keys.1
    );
    let now = trial.counts();
    assert_eq!(now.get(Count::Keys) - before.get(Count::Keys), 10_000);

    let (began, was) = (Instant::now(), used());
    const MOVES: u32 = 480_000;
    // Four at a time: one by one Windows takes no more than six or seven thousand a second of a program.
    for n in (0..MOVES).step_by(4) {
        let by = if n / 400 % 2 == 0 { 3 } else { -3 };
        send(&[mouse(MOUSEEVENTF_MOVE, 0, (by, 0)); 4]);
        if n % (MOVES / 100) == 0 {
            clicks(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0);
        }
        waits(began, Duration::from_micros(125) * (n + 4));
    }
    let (took, moves) = (began.elapsed(), part(was, began.elapsed()));
    assert!(took < seconds(61), "not so many a second: {took:?}");
    println!(
        "{MOVES} moves in {took:?}: {:.2}% and the window {:.2}%",
        moves.0, moves.1
    );
    let (after, was) = (Instant::now(), used());
    let now = trial.counts();
    assert_eq!(now.get(Count::Left) - before.get(Count::Left), 100);
    pause(8500);
    let was_at = (after.elapsed(), part(was, after.elapsed()));
    println!(
        "the {:?} after it: {:.3}% and the window {:.3}%",
        was_at.0, was_at.1 .0, was_at.1 .1
    );
    for (own, window) in [keys, moves] {
        assert!(own + window <= 3., "{own} and {window}");
    }
    let (_, single, missing) = trial.ends();
    assert_eq!(single, [0x1E, 0x30, 0x2E, 0x20].map(|k| (k, 2_500)).into());
    assert_eq!(missing, [0; 2]);
}

/// Until then, to the microsecond: a rest of Windows is longer than what is between two.
fn waits(began: Instant, until: Duration) {
    while began.elapsed() < until {
        std::hint::spin_loop();
    }
}

/// How long it took each of a thousand to come, with Shift held for the half of them.
fn delays(target: &Target, began_with: usize) -> Vec<Duration> {
    target.came.lock().unwrap().clear();
    let (mut sent, mut expected) = (Vec::new(), Vec::new());
    for n in 0..1000usize {
        let of = began_with + n;
        for (at, flags) in [(250, Default::default()), (750, UP)] {
            if n == at {
                // No other has that number.
                let number = began_with + 5_000 + n;
                send(&[key(VK_SHIFT.0, 0x2A, flags, number)]);
                expected.push((number, VK_SHIFT.0, flags != UP));
            }
        }
        expected.extend([true, false].map(|is| (of, VK_A.0, is)));
        sent.push(Instant::now());
        send(&[
            key(b'A'.into(), 0x1E, Default::default(), of),
            key(b'A'.into(), 0x1E, UP, of),
        ]);
        std::thread::sleep(Duration::from_millis(2));
    }
    pause(300);
    let came = target.came.lock().unwrap().clone();
    let all: Vec<_> = came.iter().map(|c| (c.0, c.1, c.2)).collect();
    assert!(all == expected, "not all of it came, or not in its order");
    // SAFETY: calls by value.
    let held = unsafe { [VK_SHIFT, VK_A].map(|k| GetAsyncKeyState(k.0.into()) < 0) };
    assert_eq!(held, [false; 2]);
    let downs = came.iter().filter(|c| c.1 == VK_A.0 && c.2);
    downs
        .zip(sent)
        .map(|(c, sent)| c.3.saturating_duration_since(sent))
        .collect()
}

fn middle(mut of: Vec<Duration>) -> Duration {
    of.sort();
    of[of.len() / 2]
}

/// AS-REQ-323: other programs have all of it, in order and at once, whatever becomes of this one.
#[test]
#[ignore = "takes the place of what the person sees"]
fn nothing_waits_for_the_program() {
    let trial = Trial::new("stuck", &[]);
    let process = Process::open(trial.person.resident);
    let goes = middle(delays(&trial.target, 10_000));
    process.says(s!("NtSuspendProcess"));
    let stuck = middle(delays(&trial.target, 20_000));
    process.says(s!("NtResumeProcess"));
    let now = until("what came meanwhile", seconds(10), || {
        let now = saved(&trial.place).0.get(Count::Keys);
        (now >= 2002).then_some(now)
    });
    assert_eq!(now, 2002, "with Shift, and what came while it was stuck");
    let Trial {
        place,
        person,
        target,
        _seen,
    } = trial;
    // SAFETY: the process is the test's own.
    unsafe { TerminateProcess(process.0, 1).unwrap() };
    let without = middle(delays(&target, 30_000));
    println!("as it goes {goes:?}, stuck {stuck:?}, without it {without:?}");
    for with in [goes, stuck] {
        assert!(
            with <= without + Duration::from_millis(1),
            "{with:?}, {without:?}"
        );
    }
    drop((_seen, person, place));
}

struct Process(HANDLE);

impl Process {
    fn open(process: u32) -> Process {
        let rights = PROCESS_SUSPEND_RESUME | PROCESS_TERMINATE;
        // SAFETY: a call by value.
        Process(unsafe { OpenProcess(rights, false, process) }.unwrap())
    }

    /// As the tools for it do: there is no other way to have a program stop where it is.
    fn says(&self, what: windows::core::PCSTR) {
        // SAFETY: both take the handle alone and give a number.
        unsafe {
            let all = GetModuleHandleW(w!("ntdll.dll")).unwrap();
            let does = GetProcAddress(all, what).unwrap();
            let does: extern "system" fn(HANDLE) -> i32 = std::mem::transmute(does);
            assert_eq!(does(self.0), 0);
        }
    }
}

/// AS-EDGE-313: a window of which Windows does not say what it may do is counted as long as it is heard, and when it is not,
/// that is said.
#[test]
#[ignore = "takes the place of what the person sees"]
fn what_is_not_heard_is_said() {
    let presses = |many: usize, rest: u64| {
        (0..many).for_each(|_| {
            send(&[placed(0x1E, Default::default()), placed(0x1E, UP)]);
            pause(rest);
        });
    };
    let trial = Trial::new("heard", &["level-unknown"]);
    presses(50, 20);
    let (counts, _, missing) = trial.ends();
    assert_eq!((counts.get(Count::Keys), missing), (50, [0; 2]));
    // Windows is not asked for it, and so it is not heard.
    let trial = Trial::new("unheard", &["level-unknown"]);
    trial.place.unwish("listens");
    trial.person.presses(words::PAUSE);
    pause(500);
    trial.person.presses(words::CONTINUE);
    trial.target.comes_first();
    // In one of two minutes it is most of it.
    presses(66, 1000);
    trial
        .person
        .waits_for(&words::UNHEARD_IS.text(), seconds(2));
    let (counts, _, missing) = trial.ends();
    assert_eq!(counts.get(Count::Keys), 0);
    assert!(
        (1..=2).contains(&missing[0]) && missing[0] == missing[1],
        "{missing:?}"
    );
}

/// AS-SAFE-08, AS-REQ-319: what is done while it is paused, or at another desktop, is not counted.
#[test]
#[ignore = "takes the place of what the person sees"]
fn what_is_done_while_it_is_paused_is_not_counted() {
    let trial = Trial::new("paused", &[]);
    let presses = |many: usize| {
        (0..many).for_each(|_| send(&[placed(0x1E, Default::default()), placed(0x1E, UP)]));
    };
    presses(10);
    trial.person.presses(words::PAUSE);
    let state = words::of_state(State::Paused).text();
    trial
        .person
        .waits_for(&words::STATE_IS.with(&[&state]), seconds(1));
    trial.target.comes_first();
    presses(30);
    trial.person.presses(words::CONTINUE);
    let state = words::of_state(State::Recording).text();
    trial
        .person
        .waits_for(&words::STATE_IS.with(&[&state]), seconds(1));
    trial.target.comes_first();
    presses(7);
    let (counts, keys, _) = trial.ends();
    assert_eq!(counts.get(Count::Keys), 17);
    assert_eq!(keys, [(0x1E, 17)].into());
}
