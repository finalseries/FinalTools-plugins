//! Listens to the service as long as there is a window, on a thread of its own, so that nothing waits for it.

use std::fs::File;
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[cfg(not(feature = "trial"))]
use super::sensor;
use super::sensor::{Maker, Model};
use super::sys::{server_of, ticks, Service};
use super::{Said, LONG, PIPE};
use crate::source::{Lack, Shown};

/// What was said longer ago is not said to be so now (SM-SAFE-10).
const FRESH: u64 = 3500;
/// How long the service has to begin.
const BEGINS: Duration = Duration::from_secs(10);
/// How long it is waited before it is tried again.
const AGAIN: Duration = Duration::from_secs(15);
/// `SECURITY_ANONYMOUS`: whoever is at the other end learns nothing of the person.
const NOBODY: u32 = 0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Now {
    /// It is not known yet.
    Begins,
    /// There is no such service, or only one from before this program, which cannot do what is asked of it.
    Missing,
    /// And when it was measured, in [`ticks`].
    Heard(Said, u64),
    Silent,
}

struct State {
    now: Now,
    /// Something was put into place or taken away: it is looked again at once.
    looks: bool,
    /// Nobody is to listen: it is being taken away.
    pauses: bool,
    /// The person does not want it read, or it is not known yet whether they do.
    is_off: bool,
    /// Nor now: nobody can see it.
    rests: bool,
}

impl State {
    fn is_held(&self) -> bool {
        self.pauses || self.rests || self.is_off
    }

    fn begins_again(&mut self) {
        self.looks = true;
        // What was heard before that is not said to be so now.
        if self.now != Now::Missing {
            self.now = Now::Begins;
        }
        NEWS.notify_all();
    }

    /// Whether it is time to look again. What was to be done at once is still to be done when it was held until now.
    fn goes_on(&mut self, is_late: bool) -> bool {
        !self.is_held() && (std::mem::take(&mut self.looks) || is_late)
    }
}

static STATE: Mutex<State> = Mutex::new(State {
    now: Now::Begins,
    looks: false,
    pauses: false,
    is_off: true,
    rests: false,
});
static NEWS: Condvar = Condvar::new();

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether there is any use in it with that processor.
pub fn can(model: &Model) -> bool {
    match model.maker {
        Maker::Intel => model.has_package,
        Maker::Amd => (0x17..=0x1a).contains(&model.family),
        Maker::Other => false,
    }
}

/// The same of this computer.
pub fn is_possible() -> bool {
    #[cfg(feature = "trial")]
    return !crate::trial::wants("heat-impossible");
    #[cfg(not(feature = "trial"))]
    {
        static CAN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *CAN.get_or_init(|| can(&sensor::model()))
    }
}

/// The tests have nothing to do with a service that may be on the computer, unless they are for that.
#[cfg(feature = "trial")]
fn made_up() -> Option<Now> {
    if crate::trial::wants("heat-real") {
        return None;
    }
    Some(match crate::trial::number::<i16>("heat-tenths") {
        Some(tenths) => Now::Heard(Said::Degrees(tenths), ticks()),
        None if crate::trial::wants("reader") => Now::Heard(Said::NoDriver, ticks()),
        None => Now::Missing,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Driver {
    Missing,
    /// It came with the service and goes with it.
    Own,
    OfOthers,
}

/// None when it cannot be told.
pub fn driver() -> Option<Driver> {
    #[cfg(feature = "trial")]
    if let Some(now) = made_up() {
        return Some(match now {
            Now::Heard(Said::Degrees(_), _) => Driver::Own,
            _ => Driver::Missing,
        });
    }
    Some(match super::setup::driver()? {
        (false, _) => Driver::Missing,
        (true, true) => Driver::Own,
        (true, false) => Driver::OfOthers,
    })
}

/// Whether the person wants it read. Without that the service is not begun.
pub fn set_off(is: bool) {
    let mut state = state();
    if state.is_off != is {
        state.is_off = is;
        if !is {
            state.begins_again();
        }
    }
}

pub fn is_off() -> bool {
    state().is_off
}

fn is_now() -> Now {
    #[cfg(feature = "trial")]
    if let Some(now) = made_up() {
        return now;
    }
    state().now
}

/// Whether it is in place, as far as it is known.
pub fn is_there() -> Option<bool> {
    match is_now() {
        Now::Begins => None,
        Now::Missing => Some(false),
        Now::Heard(..) | Now::Silent => Some(true),
    }
}

/// Whether there is one just now, be it an older one.
pub fn is_in_place() -> bool {
    #[cfg(feature = "trial")]
    if let Some(now) = made_up() {
        return now != Now::Missing || crate::trial::wants("reader-older");
    }
    matches!(Service::find(), Ok(Some(_)))
}

/// Whether there is one just now that does what this program asks of it.
pub fn is_of_now() -> bool {
    #[cfg(feature = "trial")]
    if let Some(now) = made_up() {
        return now != Now::Missing;
    }
    is_in_place() && !is_older()
}

/// What cannot be told is not held against it.
fn is_older() -> bool {
    super::setup::is_older() == Some(true)
}

/// In degrees.
pub fn now() -> Shown<f64> {
    #[cfg(not(feature = "trial"))]
    if is_off() {
        return Shown::Unavailable(Lack::Administrator);
    }
    let now = is_now();
    if matches!(now, Now::Heard(Said::NoDriver, _)) && driver() == Some(Driver::Missing) {
        return Shown::Unavailable(Lack::NotInstalled);
    }
    shown(now, ticks())
}

fn shown(now: Now, at: u64) -> Shown<f64> {
    match now {
        Now::Begins => Shown::Reading,
        Now::Missing => Shown::Unavailable(Lack::NotInstalled),
        Now::Silent => Shown::Unavailable(Lack::NoAnswer),
        Now::Heard(_, when) if at.saturating_sub(when) > FRESH => {
            Shown::Unavailable(Lack::NoAnswer)
        }
        Now::Heard(said, _) => match said {
            Said::Degrees(tenths) => Shown::Value(f64::from(tenths) / 10.),
            Said::NotProvided => Shown::Unavailable(Lack::NotProvided),
            Said::NoDriver => Shown::Unavailable(Lack::NoAnswer),
            Said::Unreasonable => Shown::Unavailable(Lack::Unreasonable),
        },
    }
}

/// Begins to listen, once. `tell` is called when it is found to be there or not.
pub fn start(tell: impl Fn() + Send + 'static) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        #[cfg(feature = "trial")]
        if made_up().is_some() {
            return tell();
        }
        std::thread::spawn(move || {
            let mut told = Told(None);
            loop {
                wait(Duration::ZERO);
                let (now, after) = match listen(&mut || told.say(true, &tell)) {
                    // Whoever puts it into place by another way is found within a minute.
                    None => (Now::Missing, Duration::from_secs(60)),
                    Some(()) => (Now::Silent, AGAIN),
                };
                state().now = now;
                told.say(now == Now::Silent, &tell);
                wait(after);
            }
        });
    });
}

/// Whether it was there when that was told last.
struct Told(Option<bool>);

impl Told {
    fn say(&mut self, is: bool, tell: &dyn Fn()) {
        if self.0.replace(is) != Some(is) {
            tell();
        }
    }
}

/// It is let go of, so that it can be taken away.
pub fn pause() {
    state().pauses = true;
}

/// Whether it is being put into place or taken away: then nobody is to begin it.
pub fn is_paused() -> bool {
    state().pauses
}

/// Whether anybody can see it. The service ends by itself soon after nobody listens.
pub fn listens(is: bool) {
    let mut state = state();
    if state.rests != is {
        return;
    }
    state.rests = !is;
    if is {
        state.begins_again();
    }
}

/// It was put into place or taken away, or neither.
pub fn look_again() {
    let mut state = state();
    state.pauses = false;
    state.looks = true;
    if state.now == Now::Missing {
        state.now = Now::Begins;
    }
    NEWS.notify_all();
}

fn wait(limit: Duration) {
    let since = Instant::now();
    let mut state = state();
    loop {
        // While it is held, for as long as that takes.
        let left = limit.saturating_sub(since.elapsed());
        if state.goes_on(left.is_zero()) {
            return;
        }
        let step = left.max(Duration::from_secs(1));
        let waited = NEWS.wait_timeout(state, step);
        state = waited.unwrap_or_else(PoisonError::into_inner).0;
    }
}

/// Until it says nothing more. None when there is no such service, or an older one, which is not begun. `found` is called with each thing it says.
fn listen(found: &mut dyn FnMut()) -> Option<()> {
    let service = match Service::find() {
        Ok(Some(service)) => service,
        Ok(None) => return None,
        Err(_) => return Some(()),
    };
    if is_older() {
        return None;
    }
    let Some(process) = service.runs(BEGINS) else {
        return Some(());
    };
    drop(service);
    let pipe = File::options()
        .read(true)
        .security_qos_flags(NOBODY)
        .open(PIPE);
    // Only the service itself is believed, and not whoever has taken its name.
    let Some(pipe) = pipe.ok().filter(|p| server_of(p) == Some(process)) else {
        return Some(());
    };
    hear(pipe, &mut |said, at| {
        let mut state = state();
        if state.is_held() {
            return false;
        }
        state.now = Now::Heard(said, at);
        drop(state);
        found();
        true
    })
}

/// As long as `keep` wants more. None when it is of another version, which is as good as none: it is put into place anew.
fn hear(mut pipe: impl Read, keep: &mut dyn FnMut(Said, u64) -> bool) -> Option<()> {
    let mut said = [0; LONG];
    while pipe.read_exact(&mut said).is_ok() {
        let (said, at) = Said::read(said)?;
        if !keep(said, at) {
            break;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_said_long_ago_is_not_so_now() {
        let at = 1_000_000;
        let heard = |said| Now::Heard(said, at);
        assert_eq!(shown(heard(Said::Degrees(456)), at), Shown::Value(45.6));
        let late = at + FRESH + 1;
        let silent = Shown::Unavailable(Lack::NoAnswer);
        assert_eq!(shown(heard(Said::Degrees(456)), late), silent);
        assert_eq!(shown(heard(Said::NoDriver), at), silent);
        assert_eq!(shown(Now::Begins, at), Shown::Reading);
        let missing = Shown::Unavailable(Lack::NotInstalled);
        assert_eq!(shown(Now::Missing, at), missing);
    }

    #[test]
    fn it_is_told_as_soon_as_it_says_something_and_once() {
        let said = Said::Degrees(456).written(7);
        let (count, mut told) = (std::cell::Cell::new(0), Told(None));
        let tell = || count.set(count.get() + 1);
        let mut heard = 0;
        // The third is cut short.
        let pipe = [&said[..], &said, &said[..3]].concat();
        let of = hear(&pipe[..], &mut |_, _| {
            heard += 1;
            told.say(true, &tell);
            assert_eq!(count.get(), 1, "before the pipe ends");
            true
        });
        assert_eq!((of, heard), (Some(()), 2));
        told.say(true, &tell);
        assert_eq!(count.get(), 1);
        told.say(false, &tell);
        assert_eq!(count.get(), 2);
        // What is of another version is nothing at all.
        assert_eq!(hear(&[0xff; LONG][..], &mut |_, _| panic!()), None);
    }

    /// Not by being asked for either, as when the window is seen again while it is being taken away.
    #[test]
    fn nobody_listens_while_it_is_held() {
        for (pauses, rests) in [(true, false), (false, true), (true, true)] {
            let mut state = State {
                now: Now::Silent,
                looks: true,
                pauses,
                rests,
                is_off: false,
            };
            assert!(!state.goes_on(true));
            (state.pauses, state.rests) = (false, false);
            assert!(state.goes_on(false), "it was to be looked at once");
            assert!(!state.goes_on(false), "and only once");
            assert!(state.goes_on(true));
        }
    }

    #[test]
    fn it_is_offered_only_where_it_is_of_use() {
        let model = |maker, family, has_package| Model {
            maker,
            family,
            name: String::new(),
            has_package,
        };
        assert!(can(&model(Maker::Intel, 6, true)));
        assert!(!can(&model(Maker::Intel, 6, false)));
        assert!(can(&model(Maker::Amd, 0x19, false)));
        assert!(!can(&model(Maker::Amd, 0x15, false)));
        assert!(!can(&model(Maker::Other, 6, true)));
    }
}
