mod hosted;

use crate::{Error, Result};
use relocade_wasm_runtime::{Function, SharedMemory, WasmRuntime, WasmSharedMemory};
use relocade_x86::{abi, CpuState, EntryAssumptions, ExecutionContext, ExecutionExit};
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
        state.instruction_count = self.context.load(COUNT);
        self.context.write(STATE, &state.to_bytes());
        Ok(())
    }

    /// Executes one instruction, publishing its effects or its restart state.
    pub fn step(&mut self) -> ExecutionExit {
        self.step.call(&mut self.runtime, ())
    }

    /// Runs through guest branches until the interpreter reports an exit.
    pub fn run(&mut self) -> ExecutionExit {
        self.run.call(&mut self.runtime, ())
    }
}

fn validate(state: &CpuState, assumptions: EntryAssumptions) -> Result<()> {
    if !state.is_compatible_with(assumptions) {
        return Err(Error::IncompatibleCpu);
    }
    Ok(())
}
