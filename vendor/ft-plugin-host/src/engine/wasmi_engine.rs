//! The ABI on `wasmi`: an interpreter, no code generation, so a module is ready as soon as it is validated and
//! translated, and the program carries no compiler. The same file stood over `wasmtime` for the measurement, with
//! only the imports and the trap codes different.

use wasmi::{Caller, CompilationMode, Config, Engine, Extern, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TrapCode, TypedFunc, TypedResumableCall, WasmParams, WasmResults};

use super::{span, LoadError, Outbox, Sandbox, SendError, Trap, Watch};
use crate::Limits;

impl wasmi::errors::HostError for SendError {}

pub struct Runtime {
    engine: Engine,
}

struct Data {
    outbox: Outbox,
    limits: StoreLimits,
}

pub struct Instance {
    store: Store<Data>,
    memory: Memory,
    api: TypedFunc<(), i32>,
    alloc: TypedFunc<i32, i32>,
    handle: TypedFunc<(i32, i32), ()>,
    fuel: u64,
}

impl Runtime {
    pub fn new() -> Runtime {
        let mut config = Config::default();
        // Fuel is what slices a call: when a slice runs out the call is paused, not ended, and resumed with the next
        // slice once its `Watch` agrees (`run`).
        config.consume_fuel(true);
        // Eager: a call's fuel does not depend on which functions earlier calls translated.
        config.compilation_mode(CompilationMode::Eager);
        // No start function: nothing of the module runs before its `ft_api` is checked.
        config.allow_start_fn(false);
        Runtime { engine: Engine::new(&config) }
    }

    pub fn load(&self, wasm: &[u8], limits: &Limits) -> Result<Instance, LoadError> {
        let module = Module::new(&self.engine, wasm).map_err(|e| LoadError::Invalid(e.to_string()))?;
        let data = Data {
            outbox: Outbox { frames: Vec::new(), bytes: 0, frames_per_message: limits.frames_per_message, frame_bytes: limits.frame_bytes, bytes_per_message: limits.bytes_per_message },
            limits: StoreLimitsBuilder::new()
                .memory_size(limits.memory_bytes)
                .table_elements(limits.table_elements)
                .memories(1)
                .tables(1)
                .instances(1)
                .trap_on_grow_failure(true)
                .build(),
        };
        let mut store = Store::new(&self.engine, data);
        store.limiter(|d| &mut d.limits);
        store.set_fuel(limits.fuel_per_slice).map_err(|e| LoadError::Link(e.to_string()))?;
        let mut linker = <Linker<Data>>::new(&self.engine);
        linker
            .func_wrap("finaltools", "ft_send", |mut caller: Caller<'_, Data>, ptr: i32, len: i32| -> Result<(), wasmi::Error> {
                let memory = caller.get_export("memory").and_then(Extern::into_memory).ok_or_else(|| wasmi::Error::host(SendError("the module has no memory")))?;
                let (ptr, len) = span(ptr, len).ok_or_else(|| wasmi::Error::host(SendError("a frame outside memory")))?;
                let (bytes, data) = memory.data_and_store_mut(&mut caller);
                data.outbox.accept(len).map_err(|why| wasmi::Error::host(SendError(why)))?;
                let frame = bytes.get(ptr..ptr + len).ok_or_else(|| wasmi::Error::host(SendError("a frame outside memory")))?;
                data.outbox.frames.push(frame.to_vec());
                Ok(())
            })
            .map_err(|e| LoadError::Link(e.to_string()))?;
        let instance = linker.instantiate_and_start(&mut store, &module).map_err(|e| LoadError::Link(e.to_string()))?;
        let memory = instance.get_memory(&store, "memory").ok_or(LoadError::Export("memory"))?;
        let api = instance.get_typed_func::<(), i32>(&store, "ft_api").map_err(|_| LoadError::Export("ft_api"))?;
        let alloc = instance.get_typed_func::<i32, i32>(&store, "ft_alloc").map_err(|_| LoadError::Export("ft_alloc"))?;
        let handle = instance.get_typed_func::<(i32, i32), ()>(&store, "ft_handle").map_err(|_| LoadError::Export("ft_handle"))?;
        Ok(Instance { store, memory, api, alloc, handle, fuel: limits.fuel_per_slice })
    }
}

fn trap(e: &wasmi::Error) -> Trap {
    if let Some(send) = e.downcast_ref::<SendError>() {
        return Trap::Send(send.0.to_string());
    }
    match e.as_trap_code() {
        Some(TrapCode::MemoryOutOfBounds) | Some(TrapCode::GrowthOperationLimited) | Some(TrapCode::TableOutOfBounds) => Trap::Memory,
        _ => Trap::Other(e.to_string()),
    }
}

/// Calls `func` a slice of fuel at a time: when a slice runs out the call is paused where it was, `watch` decides
/// whether it goes on, and if it does the store gets another slice (or what the next step needs, if more) and the
/// call resumes. A host error (`ft_send` refusing a frame) ends the call; it is never resumed.
fn run<P: WasmParams, R: WasmResults>(store: &mut Store<Data>, func: &TypedFunc<P, R>, params: P, slice: u64, watch: &Watch) -> Result<R, Trap> {
    watch.go_on()?;
    store.set_fuel(slice).map_err(|e| trap(&e))?;
    let mut call = func.call_resumable(&mut *store, params).map_err(|e| trap(&e))?;
    loop {
        match call {
            TypedResumableCall::Finished(results) => return Ok(results),
            TypedResumableCall::HostTrap(paused) => return Err(trap(paused.host_error())),
            TypedResumableCall::OutOfFuel(paused) => {
                watch.go_on()?;
                store.set_fuel(slice.max(paused.required_fuel())).map_err(|e| trap(&e))?;
                call = paused.resume(&mut *store).map_err(|e| trap(&e))?;
            }
        }
    }
}

impl Sandbox for Instance {
    fn api(&mut self, watch: &Watch) -> Result<i32, Trap> {
        run(&mut self.store, &self.api, (), self.fuel, watch)
    }

    fn handle(&mut self, frame: &[u8], watch: &Watch) -> Result<Vec<Vec<u8>>, Trap> {
        self.store.data_mut().outbox.take();
        let len = i32::try_from(frame.len()).map_err(|_| Trap::Memory)?;
        let ptr = run(&mut self.store, &self.alloc, len, self.fuel, watch)?;
        let (at, _) = span(ptr, len).ok_or(Trap::Memory)?;
        self.memory.write(&mut self.store, at, frame).map_err(|_| Trap::Memory)?;
        run(&mut self.store, &self.handle, (ptr, len), self.fuel, watch)?;
        Ok(self.store.data_mut().outbox.take())
    }

    fn memory_bytes(&self) -> usize {
        self.memory.data(&self.store).len()
    }
}
