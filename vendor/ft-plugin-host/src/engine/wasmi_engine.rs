//! The ABI on `wasmi`: an interpreter, no code generation, so a module is ready as soon as it is validated and
//! translated, and the program carries no compiler. The same file stood over `wasmtime` for the measurement, with
//! only the imports and the trap codes different.

use wasmi::{Caller, CompilationMode, Config, Engine, Extern, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TrapCode, TypedFunc};

use super::{span, LoadError, Outbox, Sandbox, SendError, Trap};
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
        config.consume_fuel(true);
        // Eager: a call's fuel does not depend on which functions earlier calls translated.
        config.compilation_mode(CompilationMode::Eager);
        Runtime { engine: Engine::new(&config) }
    }

    pub fn load(&self, wasm: &[u8], limits: &Limits) -> Result<Instance, LoadError> {
        let module = Module::new(&self.engine, wasm).map_err(|e| LoadError::Invalid(e.to_string()))?;
        let data = Data {
            outbox: Outbox { frames: Vec::new(), frames_per_message: limits.frames_per_message, frame_bytes: limits.frame_bytes },
            limits: StoreLimitsBuilder::new().memory_size(limits.memory_bytes).memories(1).tables(1).instances(1).trap_on_grow_failure(true).build(),
        };
        let mut store = Store::new(&self.engine, data);
        store.limiter(|d| &mut d.limits);
        store.set_fuel(limits.fuel_per_message).map_err(|e| LoadError::Link(e.to_string()))?;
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
        Ok(Instance { store, memory, api, alloc, handle, fuel: limits.fuel_per_message })
    }
}

fn trap(e: wasmi::Error) -> Trap {
    if let Some(send) = e.downcast_ref::<SendError>() {
        return Trap::Send(send.0.to_string());
    }
    match e.as_trap_code() {
        Some(TrapCode::OutOfFuel) => Trap::Fuel,
        Some(TrapCode::MemoryOutOfBounds) | Some(TrapCode::GrowthOperationLimited) => Trap::Memory,
        _ => Trap::Other(e.to_string()),
    }
}

impl Sandbox for Instance {
    fn api(&mut self) -> Result<i32, Trap> {
        self.store.set_fuel(self.fuel).map_err(trap)?;
        self.api.call(&mut self.store, ()).map_err(trap)
    }

    fn handle(&mut self, frame: &[u8]) -> Result<Vec<Vec<u8>>, Trap> {
        self.store.set_fuel(self.fuel).map_err(trap)?;
        self.store.data_mut().outbox.frames.clear();
        let len = i32::try_from(frame.len()).map_err(|_| Trap::Memory)?;
        let ptr = self.alloc.call(&mut self.store, len).map_err(trap)?;
        let (at, _) = span(ptr, len).ok_or(Trap::Memory)?;
        self.memory.write(&mut self.store, at, frame).map_err(|_| Trap::Memory)?;
        self.handle.call(&mut self.store, (ptr, len)).map_err(trap)?;
        Ok(std::mem::take(&mut self.store.data_mut().outbox.frames))
    }

    fn memory_bytes(&self) -> usize {
        self.memory.data(&self.store).len()
    }
}
