//! The engine behind the ABI. [`Engine::new`] makes one for the program; [`Engine::load`] compiles and instantiates
//! a module into a [`Sandbox`], which runs `ft_api` and `ft_handle` and collects the frames `ft_send` brings. The
//! engine is `wasmi`; the plan's other candidate, `wasmtime`, was measured through the same [`Sandbox`] trait and
//! set aside (`docs/08-plugins/design.md`, section 6).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use crate::Limits;

mod wasmi_engine;

/// The program's way to stop a plug-in that is running on another thread: the panel closed, the person cancelled.
/// Clones share one flag. The running call sees it at the end of its current fuel slice ([`Limits::fuel_per_slice`])
/// and ends with [`Trap::Cancelled`]; the plug-in does nothing for it.
#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn new() -> Stop {
        Stop::default()
    }

    /// Asks the plug-in's running call, and every later one, to end.
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// What a call into the module is watched by between two fuel slices: the program's [`Stop`] and the moment the
/// message's time ([`Limits::time_per_message`]) is up, if it ends at all. One watch covers one program call, every
/// call into the module it makes included (`open`: `ft_api` and `Open`; any other: the session's own answers).
#[derive(Clone, Debug)]
pub struct Watch {
    pub stop: Stop,
    pub deadline: Option<Instant>,
}

impl Watch {
    /// A watch on `stop` whose time runs from now for `limits.time_per_message`.
    pub fn new(stop: &Stop, limits: &Limits) -> Watch {
        Watch { stop: stop.clone(), deadline: Instant::now().checked_add(limits.time_per_message) }
    }

    /// Whether the call may have one more slice of fuel, or the trap that ends it.
    pub fn go_on(&self) -> Result<(), Trap> {
        if self.stop.is_stopped() {
            return Err(Trap::Cancelled);
        }
        if self.deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(Trap::Time);
        }
        Ok(())
    }
}

/// The module's import: what `ft_send` collects and the limits it applies while the plug-in runs. Every check is
/// made on the length alone, before a byte is copied out of the module.
#[derive(Debug, Default)]
pub(crate) struct Outbox {
    pub frames: Vec<Vec<u8>>,
    /// Bytes of `frames` together.
    pub bytes: usize,
    pub frames_per_message: usize,
    pub frame_bytes: usize,
    pub bytes_per_message: usize,
}

impl Outbox {
    /// `ft_send`'s check: one more frame of `len` bytes, or the reason the call must trap. On `Ok` the frame is
    /// counted; the caller copies it.
    pub fn accept(&mut self, len: usize) -> Result<(), &'static str> {
        if self.frames.len() >= self.frames_per_message {
            return Err("the plug-in sent more frames in one call than allowed");
        }
        if len > self.frame_bytes {
            return Err("the plug-in sent a frame longer than allowed");
        }
        if self.bytes.saturating_add(len) > self.bytes_per_message {
            return Err("the plug-in sent more bytes in one call than allowed");
        }
        self.bytes += len;
        Ok(())
    }

    /// Everything sent so far, and the counters back to nothing.
    pub fn take(&mut self) -> Vec<Vec<u8>> {
        self.bytes = 0;
        std::mem::take(&mut self.frames)
    }
}

/// Why a module could not be loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// Larger than [`Limits::wasm_bytes`]; not compiled.
    TooLarge(usize),
    /// Not a valid WebAssembly module for this engine, or one with a start function (a plug-in has none: nothing of
    /// it runs before `ft_api` is checked).
    Invalid(String),
    /// An import other than `finaltools.ft_send`, or more of a memory or a table at the start than the limits allow.
    Link(String),
    /// An export missing or of the wrong type.
    Export(&'static str),
    /// `ft_api` answered another API number.
    Api(i32),
    /// `ft_api` trapped, ran past the time limit or was cancelled ([`Session::open`](crate::Session::open) reports
    /// this as the [`Trap`] itself, like any later call).
    Trap(Trap),
}

/// Why the plug-in stopped while running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trap {
    /// The message ran longer than [`Limits::time_per_message`] (counted at the end of each fuel slice).
    Time,
    /// The program's [`Stop`] was used.
    Cancelled,
    /// A growth past the memory limit, or an access outside memory.
    Memory,
    /// `ft_send` refused a frame (too many, too long, outside memory).
    Send(String),
    /// Any other trap: unreachable, a stack overflow, a bad call.
    Other(String),
}

/// One running module. `Send`, so the program runs a plug-in on a thread of its own and keeps its interface free.
/// Every call runs in slices of [`Limits::fuel_per_slice`]; between two slices the call asks its [`Watch`] whether to
/// go on, and is given another slice where it stopped when it may.
pub trait Sandbox: Send {
    /// `ft_api()`.
    fn api(&mut self, watch: &Watch) -> Result<i32, Trap>;
    /// Writes `frame` into the module through `ft_alloc`, calls `ft_handle`, and gives back the frames the module
    /// sent, in order.
    fn handle(&mut self, frame: &[u8], watch: &Watch) -> Result<Vec<Vec<u8>>, Trap>;
    /// The linear memory's current size in bytes.
    fn memory_bytes(&self) -> usize;
}

/// The engine, shared by every plug-in the program runs.
pub struct Engine {
    inner: wasmi_engine::Runtime,
}

impl Engine {
    pub fn new() -> Engine {
        Engine { inner: wasmi_engine::Runtime::new() }
    }

    /// Compiles and instantiates `wasm` under `limits` and checks its exports and its `ft_api`, which runs under
    /// `watch` like any call (the session passes the watch its `Open` runs under too).
    pub fn load(&self, wasm: &[u8], limits: &Limits, watch: &Watch) -> Result<Box<dyn Sandbox>, LoadError> {
        // Compiling is the host's own work, which no fuel slice or time limit reaches: bound it by the module's size,
        // and do not start it for a plug-in already stopped.
        if wasm.len() > limits.wasm_bytes {
            return Err(LoadError::TooLarge(wasm.len()));
        }
        watch.go_on().map_err(LoadError::Trap)?;
        let mut sandbox: Box<dyn Sandbox> = Box::new(self.inner.load(wasm, limits)?);
        match sandbox.api(watch) {
            Ok(api) if api == ft_plugin_core::API as i32 => Ok(sandbox),
            Ok(api) => Err(LoadError::Api(api)),
            Err(trap) => Err(LoadError::Trap(trap)),
        }
    }
}

impl Default for Engine {
    fn default() -> Engine {
        Engine::new()
    }
}

/// What `ft_send` traps with; the engines carry it as a host error and [`Trap::Send`] gets its text.
#[derive(Debug)]
pub(crate) struct SendError(pub &'static str);

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for SendError {}

/// The frame's place in the module's memory, from the two `i32`s of the ABI.
pub(crate) fn span(ptr: i32, len: i32) -> Option<(usize, usize)> {
    let ptr = usize::try_from(ptr).ok()?;
    let len = usize::try_from(len).ok()?;
    ptr.checked_add(len).map(|_| (ptr, len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outbox_counts_frames_and_bounds_their_length_and_their_sum() {
        let mut o = Outbox { frames: Vec::new(), bytes: 0, frames_per_message: 3, frame_bytes: 10, bytes_per_message: 15 };
        assert_eq!(o.accept(10), Ok(()));
        o.frames.push(vec![0; 10]);
        assert!(o.accept(11).is_err(), "longer than a frame may be");
        assert!(o.accept(6).is_err(), "the sum would pass fifteen");
        assert_eq!(o.accept(5), Ok(()));
        o.frames.push(vec![0; 5]);
        assert!(o.accept(1).is_err(), "nothing left for one more byte");
        assert_eq!(o.accept(0), Ok(()), "an empty frame still fits");
        o.frames.push(Vec::new());
        assert!(o.accept(0).is_err(), "the fourth frame");
        assert_eq!(o.take().len(), 3);
        assert_eq!(o.bytes, 0);
        assert_eq!(o.accept(10), Ok(()), "a new call, a new budget");
    }

    #[test]
    fn a_span_is_two_non_negative_numbers_that_do_not_overflow() {
        assert_eq!(span(0, 0), Some((0, 0)));
        assert_eq!(span(16, 4), Some((16, 4)));
        assert_eq!(span(-1, 4), None);
        assert_eq!(span(4, -1), None);
        assert_eq!(span(i32::MAX, i32::MAX), Some((i32::MAX as usize, i32::MAX as usize)));
    }
}
