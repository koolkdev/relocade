//! CPU entry, execution budgets and interrupt acknowledgement.

use super::{Cpu, COUNT};
use relocade_wasm_runtime::{worker, SharedMemory};
use relocade_x86::{ExecutionContext, ExecutionExit};
use std::mem::offset_of;

const INTERRUPT: u32 = offset_of!(ExecutionContext, interrupt_requested) as u32;
const TARGET: u32 = offset_of!(ExecutionContext, instruction_target) as u32;

/// A request handle for another thread or worker. It does not deliver a guest
/// IRQ or wake a sleeping host.
#[derive(Clone, worker::Transfer)]
#[transfer(crate = worker)]
pub struct ExecutionInterrupt(SharedMemory);

impl ExecutionInterrupt {
    /// Ask the CPU to return control before entry or at its next checkpoint.
    /// Requests coalesce until the CPU reports [`ExecutionExit::Interrupted`].
    pub fn request(&self) {
        self.0.atomic_store(INTERRUPT, 1_u8);
    }
}

enum Entry {
    Step,
    Run,
    RunFor(u32),
}

impl Cpu {
    /// Requests apply to this CPU across restores. The CPU acknowledges
    /// pending requests before returning [`ExecutionExit::Interrupted`].
    pub fn interrupt_handle(&self) -> ExecutionInterrupt {
        ExecutionInterrupt(self.context.clone())
    }

    /// Executes one guest instruction. A pending interrupt or a bound host
    /// exit takes precedence over the instruction.
    pub fn step(&mut self) -> ExecutionExit {
        self.execute(Entry::Step)
    }

    /// Runs through guest branches until a bound host exit or an interpreter exit.
    pub fn run(&mut self) -> ExecutionExit {
        self.execute(Entry::Run)
    }

    /// Runs with an instruction allowance for this entry only. A positive
    /// allowance is checked at completed block boundaries, so the CPU may
    /// retire more instructions or fault before reaching a checkpoint.
    /// Zero executes nothing. Pending interrupts take priority over the budget.
    pub fn run_for(&mut self, allowance: u32) -> ExecutionExit {
        self.execute(Entry::RunFor(allowance))
    }

    fn execute(&mut self, entry: Entry) -> ExecutionExit {
        if self.context.atomic_swap(INTERRUPT, 0_u8) != 0 {
            return ExecutionExit::Interrupted;
        }
        let exit = match entry {
            Entry::Step => self.step.call(&mut self.runtime, ()),
            Entry::Run => self.run.call(&mut self.runtime, ()),
            Entry::RunFor(0) => ExecutionExit::BudgetExhausted,
            Entry::RunFor(allowance) => {
                let count = self.context.load::<u64>(COUNT);
                // Zero disables the checkpoint, even when the count wraps.
                let target = count.wrapping_add(u64::from(allowance)).max(1);
                self.context.store(TARGET, target);
                let exit = self.run.call(&mut self.runtime, ());
                self.context.store(TARGET, 0_u64);
                exit
            }
        };
        // Generated code only observes the request. Leave it pending if
        // another exit (such as a guest fault) won the race.
        if exit == ExecutionExit::Interrupted {
            self.context.atomic_swap(INTERRUPT, 0_u8);
        }
        exit
    }
}
