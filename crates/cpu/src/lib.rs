//! Standalone hosted x86 execution. Each CPU owns its architectural state.
//! CPUs in the same process can share an [`AddressSpace`]. The host chooses
//! when to enter each CPU and handles exits with the guest stopped.
//!
//! [`AddressSpace::bind_host_exit`] binds a mapped instruction address to a
//! host exit. Guest reads see the stub bytes. Execution at that address returns
//! the exit before the instruction runs. [`AddressSpace::unbind_host_exit`]
//! restores ordinary execution at the address.
//! [`GuestThread`] runs async Rust handlers and retains them across guest callbacks.
//! The host prepares frames and chooses when to poll each thread. Dropping
//! a run waiter preserves the pending call. Dropping the thread releases it.
//!
//! ```
//! use relocade_cpu::{AddressSpace, Cpu, HostedConfig};
//! use relocade_x86::ExecutionExit;
//!
//! # async fn example() -> relocade_cpu::Result<()> {
//! let memory = AddressSpace::new(4096)?;
//! memory.write(0, &[0x40, 0xeb, 0xfd])?; // INC EAX / JMP 0
//! let mut cpu = Cpu::hosted(&memory, HostedConfig::default()).await?;
//! assert_eq!(cpu.run_for(10), ExecutionExit::BudgetExhausted);
//! assert_eq!(cpu.snapshot().registers.eax, 5);
//! # Ok(())
//! # }
//! # #[cfg(not(target_arch = "wasm32"))]
//! # pollster::block_on(example()).unwrap();
//! ```
#![forbid(unsafe_code)]

mod config;
mod descriptors;
mod execution;
mod host_exits;
mod memory;
mod thread;

pub use config::HostedConfig;
pub use execution::{Cpu, ExecutionInterrupt};
pub use memory::AddressSpace;
pub use thread::{GuestThread, ServiceContext};

use std::fmt;

/// A failure during CPU setup or a stopped host operation.
/// Guest faults are reported through [`relocade_x86::ExecutionExit`].
#[derive(Debug)]
pub enum Error {
    InvalidMemorySize,
    OutOfBounds,
    IncompatibleCpu,
    Wasm(relocade_wasm_runtime::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMemorySize => f.write_str("expected whole 4 KiB pages within 4 GiB"),
            Self::OutOfBounds => f.write_str("address range is outside guest memory"),
            Self::IncompatibleCpu => f.write_str("CPU state violates hosted Flat32 requirements"),
            Self::Wasm(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Wasm(error) => Some(error),
            _ => None,
        }
    }
}

impl From<relocade_wasm_runtime::Error> for Error {
    fn from(error: relocade_wasm_runtime::Error) -> Self {
        Self::Wasm(error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
