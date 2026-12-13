//! Standalone hosted x86 execution. Each CPU owns its architectural state.
//! CPUs in the same process can share an [`AddressSpace`].
#![forbid(unsafe_code)]

mod config;
mod descriptors;
mod execution;
mod memory;

pub use config::HostedConfig;
pub use execution::Cpu;
pub use memory::AddressSpace;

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
