//! The pads that XInput knows, which are all of the Xbox kind. They are asked rather than listened to, a thousand times a
//! second while the window is in front: XInput tells their two triggers apart, raw input does not.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::XboxController::*;

use crate::book::Book;
use crate::state::{button, Battery, Pad, PadId, Report, When};
use crate::win::Place;

const SLOTS: usize = XUSER_MAX_COUNT as usize;
/// To ask for a pad that is not there takes long, and is done this often.
const LOOK: Duration = Duration::from_secs(2);
const BATTERY: Duration = Duration::from_secs(10);
const SHAKE: Duration = Duration::from_millis(400);

enum Ask {
    /// Where the test has the keyboard, if it does.
    Front(Option<Place>),
    /// A pad, and which of its motors.
    Shake(u32, usize),
}

/// Ends with the thread's last pad let go when it is dropped.
pub struct Pads(mpsc::Sender<Ask>);

impl Pads {
    pub fn new(book: Book) -> Pads {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || Thread::new(book).serve(&rx));
        Pads(tx)
    }

    pub fn front(&self, place: Option<Place>) {
        let _ = self.0.send(Ask::Front(place));
    }

    pub fn shake(&self, slot: u32, side: usize) {
        let _ = self.0.send(Ask::Shake(slot, side));
    }
}

/// Wakes the thread each millisecond. An ordinary sleep takes up to 16.
struct Beat(HANDLE);

impl Beat {
    fn new() -> Option<Beat> {
        // SAFETY: a timer of this process, closed below. The due time is read during the call.
        unsafe {
            let how = CREATE_WAITABLE_TIMER_HIGH_RESOLUTION;
            let timer = CreateWaitableTimerExW(None, None, how, TIMER_ALL_ACCESS.0).ok()?;
            let beat = Beat(timer);
            SetWaitableTimer(timer, &-10_000, 1, None, None, false).ok()?;
            Some(beat)
        }
    }
}

impl Drop for Beat {
    fn drop(&mut self) {
        // SAFETY: made above, and not used after this.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Thread {
    book: Book,
    front: Option<Place>,
    /// The number of the last report of each pad that is there.
    last: [Option<u32>; SLOTS],
    /// Those that were asked since the test has the keyboard.
    asked: [bool; SLOTS],
    /// Until when each motor runs.
    shake: [[Option<Instant>; 2]; SLOTS],
    looked: Option<Instant>,
    battery: Option<Instant>,
    beat: Option<Beat>,
    began: Instant,
}

impl Thread {
    fn new(book: Book) -> Thread {
        Thread {
            book,
            front: None,
            last: [None; SLOTS],
            asked: [false; SLOTS],
            shake: [[None; 2]; SLOTS],
            looked: None,
            battery: None,
            beat: None,
            began: Instant::now(),
        }
    }

    fn serve(mut self, asks: &mpsc::Receiver<Ask>) {
        loop {
            let polled = self.last.iter().any(Option::is_some);
            let ask = if self.front.is_none() {
                asks.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else if !polled {
                asks.recv_timeout(LOOK)
            } else {
                match &self.beat {
                    // SAFETY: the timer lives as long as the beat.
                    Some(beat) => unsafe {
                        WaitForSingleObject(beat.0, 20);
                    },
                    None => std::thread::sleep(Duration::from_millis(1)),
                }
                asks.try_recv().map_err(|e| match e {
                    mpsc::TryRecvError::Empty => RecvTimeoutError::Timeout,
                    mpsc::TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
                })
            };
            match ask {
                Ok(Ask::Front(front)) => {
                    self.front = front;
                    self.looked = None;
                    self.asked = [false; SLOTS];
                    self.beat = front.and_then(|_| Beat::new());
                    if front.is_none() {
                        self.still();
                        self.book.write(|s| {
                            s.xbox_let_go();
                            true
                        });
                    }
                }
                Ok(Ask::Shake(slot, side)) if self.front.is_some() => self.start(slot, side),
                Ok(Ask::Shake(..)) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return self.still(),
            }
            if self.front.is_some() {
                self.ask();
            }
        }
    }

    fn ask(&mut self) {
        let now = Instant::now();
        self.stop(now);
        // The window that comes to the front next is told of later than what is done there.
        if !self.front.is_some_and(Place::holds) {
            return;
        }
        let due = |last: Option<Instant>, each| last.is_none_or(|l| now - l >= each);
        let look = due(self.looked, LOOK);
        let battery = due(self.battery, BATTERY);
        if look {
            self.looked = Some(now);
        }
        if battery {
            self.battery = Some(now);
        }
        for slot in 0..SLOTS {
            let known = self.last[slot].is_some();
            if known || look {
                self.ask_one(slot, battery || !known);
            }
        }
    }

    fn ask_one(&mut self, slot: usize, battery: bool) {
        let id = PadId::Xbox(slot as u32);
        let mut state = XINPUT_STATE::default();
        // SAFETY: the structure outlives the call.
        if unsafe { XInputGetState(slot as u32, &mut state) } != 0 {
            self.asked[slot] = false;
            if self.last[slot].take().is_some() {
                self.book.write(|s| s.pad_left(id));
            }
            return;
        }
        let number = state.dwPacketNumber;
        let before = self.last[slot].replace(number);
        if before.is_none() {
            self.book.write(|s| s.pad_came(Pad::xbox(slot as u32)));
        }
        let reports = before.map_or(0, |b| number.wrapping_sub(b));
        let at = Instant::now();
        let tick = (at - self.began).as_millis() as u32;
        let says = report(&state.Gamepad);
        let when = When { at, tick };
        let first = !std::mem::replace(&mut self.asked[slot], true);
        self.book.write(|s| match first {
            true => s.pad_is(id, says, when),
            false => s.pad_says(id, says, reports, when),
        });
        if battery {
            let level = level(slot as u32);
            self.book.write(|s| s.battery(id, level));
        }
    }

    fn start(&mut self, slot: u32, side: usize) {
        if let Some(motor) = (self.shake.get_mut(slot as usize)).and_then(|s| s.get_mut(side)) {
            *motor = Some(Instant::now() + SHAKE);
            let ok = self.drive(slot as usize);
            if !ok {
                self.shake[slot as usize][side] = None;
            } else {
                self.book.write(|s| {
                    if let Some(pad) = s.pad_mut().filter(|p| p.id == PadId::Xbox(slot) && p.there)
                    {
                        pad.shaken[side] = true;
                    }
                    false
                });
            }
            self.book.vibrated(slot, ok);
        }
    }

    /// Stops the motors whose time is up.
    fn stop(&mut self, now: Instant) {
        for slot in 0..SLOTS {
            let mut any = false;
            for motor in &mut self.shake[slot] {
                if motor.is_some_and(|until| now >= until) {
                    (*motor, any) = (None, true);
                }
            }
            if any {
                self.drive(slot);
            }
        }
    }

    fn still(&mut self) {
        for slot in 0..SLOTS {
            if self.shake[slot].iter().any(Option::is_some) {
                self.shake[slot] = [None; 2];
                self.drive(slot);
            }
        }
    }

    /// Has the motors of a pad run that are to, and the others not.
    fn drive(&self, slot: usize) -> bool {
        // The one on the right is the lighter of the two, and needs more to be felt.
        let [left, right] = self.shake[slot].map(|m| m.is_some());
        let speed = XINPUT_VIBRATION {
            wLeftMotorSpeed: if left { 45_000 } else { 0 },
            wRightMotorSpeed: if right { 65_535 } else { 0 },
        };
        // SAFETY: the structure outlives the call.
        unsafe { XInputSetState(slot as u32, &speed) == 0 }
    }
}

fn level(slot: u32) -> Battery {
    let mut about = XINPUT_BATTERY_INFORMATION::default();
    // SAFETY: the structure outlives the call.
    let told = unsafe { XInputGetBatteryInformation(slot, BATTERY_DEVTYPE_GAMEPAD, &mut about) };
    match about.BatteryType {
        _ if told != 0 => Battery::Unknown,
        BATTERY_TYPE_WIRED => Battery::Wired,
        BATTERY_TYPE_ALKALINE | BATTERY_TYPE_NIMH => Battery::Level(about.BatteryLevel.0),
        _ => Battery::Unknown,
    }
}

/// As it is: XInput takes no dead zone off, and neither does this.
fn report(pad: &XINPUT_GAMEPAD) -> Report {
    use button::*;
    const BITS: [(XINPUT_GAMEPAD_BUTTON_FLAGS, u8); COUNT as usize] = [
        (XINPUT_GAMEPAD_DPAD_UP, UP),
        (XINPUT_GAMEPAD_DPAD_DOWN, DOWN),
        (XINPUT_GAMEPAD_DPAD_LEFT, LEFT),
        (XINPUT_GAMEPAD_DPAD_RIGHT, RIGHT),
        (XINPUT_GAMEPAD_START, MENU),
        (XINPUT_GAMEPAD_BACK, VIEW),
        (XINPUT_GAMEPAD_LEFT_THUMB, LS),
        (XINPUT_GAMEPAD_RIGHT_THUMB, RS),
        (XINPUT_GAMEPAD_LEFT_SHOULDER, LB),
        (XINPUT_GAMEPAD_RIGHT_SHOULDER, RB),
        (XINPUT_GAMEPAD_A, A),
        (XINPUT_GAMEPAD_B, B),
        (XINPUT_GAMEPAD_X, X),
        (XINPUT_GAMEPAD_Y, Y),
    ];
    let part = |v: i16| (f32::from(v) / 32767.).max(-1.);
    let down = BITS.iter().filter(|(flag, _)| pad.wButtons.0 & flag.0 != 0);
    Report {
        buttons: down.fold(0, |all, (_, b)| all | 1 << b),
        // Up is positive there.
        sticks: [
            (part(pad.sThumbLX), -part(pad.sThumbLY)),
            (part(pad.sThumbRX), -part(pad.sThumbRY)),
        ],
        triggers: [pad.bLeftTrigger, pad.bRightTrigger].map(|t| f32::from(t) / 255.),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_turned_the_way_of_the_screen() {
        let pad = XINPUT_GAMEPAD {
            wButtons: XINPUT_GAMEPAD_BUTTON_FLAGS(0x9001),
            bRightTrigger: 255,
            sThumbLX: -32768,
            sThumbLY: 32767,
            ..Default::default()
        };
        let says = report(&pad);
        let down = 1 << button::Y | 1 << button::A | 1 << button::UP;
        assert_eq!(says.buttons, down);
        assert_eq!(says.sticks, [(-1., -1.), (0., 0.)]);
        assert_eq!(says.triggers, [0., 1.]);
    }
}
