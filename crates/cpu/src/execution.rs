mod controls;
mod hosted;

pub use controls::ExecutionInterrupt;

use crate::{Error, Result};
use relocade_wasm_runtime::{Function, SharedMemory, WasmRuntime, WasmSharedMemory};
use relocade_x86::{abi, CpuState, EntryAssumptions, ExecutionContext};
use std::mem::offset_of;

const STATE: u32 = offset_of!(ExecutionContext, cpu) as u32;
const COUNT: u32 = offset_of!(ExecutionContext, cpu.instruction_count) as u32;

/// A CPU owns its architectural state and bound execution functions.
/// The environment supplies the entry assumptions at construction.
pub struct Cpu {
    context: SharedMemory,
    assumptions: EntryAssumptions,
    runtime: WasmRuntime,
    run: Function<WasmRuntime, abi::ExecutionSignature>,
    step: Function<WasmRuntime, abi::ExecutionSignature>,
}

impl Cpu {
    pub(crate) fn instruction_count(&self) -> u64 {
        self.context.load(COUNT)
    }

    pub fn snapshot(&self) -> CpuState {
        let mut bytes = [0; CpuState::BYTE_LEN];
        self.context.read(STATE, &mut bytes);
        CpuState::from_bytes(bytes)
    }

    /// Replaces the architectural state while preserving this CPU's cumulative
    /// retirement count, processor model and environment bindings.
    pub fn restore(&mut self, image: &CpuState) -> Result<()> {
        validate(image, self.assumptions)?;
        let mut state = *image;
        state.instruction_count = self.instruction_count();
        self.context.write(STATE, &state.to_bytes());
        Ok(())
    }
}

fn validate(state: &CpuState, assumptions: EntryAssumptions) -> Result<()> {
    if !state.is_compatible_with(assumptions) {
        return Err(Error::IncompatibleCpu);
    }
    Ok(())
}
