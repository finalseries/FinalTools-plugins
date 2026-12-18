//! The engine behind the ABI. [`Engine::new`] makes one for the program; [`Engine::load`] compiles and instantiates
//! a module into a [`Sandbox`], which runs `ft_api` and `ft_handle` and collects the frames `ft_send` brings. The
//! engine is `wasmi`; the plan's other candidate, `wasmtime`, was measured through the same [`Sandbox`] trait and
//! set aside (`docs/08-plugins/design.md`, section 6).

use crate::Limits;

mod wasmi_engine;

/// The module's import: what `ft_send` collects and the limits it applies while the plug-in runs.
#[derive(Debug, Default)]
pub(crate) struct Outbox {
    pub frames: Vec<Vec<u8>>,
    pub frames_per_message: usize,
    pub frame_bytes: usize,
}

impl Outbox {
    /// `ft_send`'s check: one more frame of `len` bytes, or the reason the call must trap.
    pub fn accept(&mut self, len: usize) -> Result<(), &'static str> {
        if self.frames.len() >= self.frames_per_message {
            return Err("the plug-in sent more frames in one call than allowed");
        }
        if len > self.frame_bytes {
            return Err("the plug-in sent a frame longer than allowed");
        }
        Ok(())
    }
}

/// Why a module could not be loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// Not a valid WebAssembly module for this engine.
    Invalid(String),
    /// An import other than `finaltools.ft_send`, or a start function that trapped.
    Link(String),
    /// An export missing or of the wrong type.
    Export(&'static str),
    /// `ft_api` answered another API number, or trapped.
    Api(i32),
}

/// Why the plug-in stopped while running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trap {
    /// The fuel of one message ran out.
    Fuel,
    /// A growth past the memory limit, or an access outside memory.
    Memory,
    /// `ft_send` refused a frame (too many, too long, outside memory).
    Send(String),
    /// Any other trap: unreachable, a stack overflow, a bad call.
    Other(String),
}

/// One running module.
pub trait Sandbox {
    /// `ft_api()`.
    fn api(&mut self) -> Result<i32, Trap>;
    /// Writes `frame` into the module through `ft_alloc`, calls `ft_handle`, and gives back the frames the module
    /// sent, in order.
    fn handle(&mut self, frame: &[u8]) -> Result<Vec<Vec<u8>>, Trap>;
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

    /// Compiles and instantiates `wasm` under `limits` and checks its exports and its `ft_api`.
    pub fn load(&self, wasm: &[u8], limits: &Limits) -> Result<Box<dyn Sandbox>, LoadError> {
        let mut sandbox: Box<dyn Sandbox> = Box::new(self.inner.load(wasm, limits)?);
        match sandbox.api() {
            Ok(api) if api == ft_plugin_core::API as i32 => Ok(sandbox),
            Ok(api) => Err(LoadError::Api(api)),
            Err(_) => Err(LoadError::Api(-1)),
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
    fn the_outbox_counts_frames_and_bounds_their_length() {
        let mut o = Outbox { frames: Vec::new(), frames_per_message: 2, frame_bytes: 10 };
        assert_eq!(o.accept(10), Ok(()));
        assert!(o.accept(11).is_err());
        o.frames.push(vec![0; 10]);
        o.frames.push(vec![0; 10]);
        assert!(o.accept(1).is_err(), "the third frame");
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
