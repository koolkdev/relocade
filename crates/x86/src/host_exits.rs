//! Sparse index of host exit bindings for hosted Flat32 dispatch.
//!
//! Each nonzero directory entry points to a bitmap for a 64 KiB range.
//! The host updates bits only while execution is stopped. A set bit transfers
//! control before decoding, independently of the code bytes at that address.

use crate::{abi, ExecutionExit};
use relocade_compiler::{BlockBuilder, BuildError, Mem, Program, TypedFunc, Val, I32};

const REGION_BYTES: u32 = 1 << 16;
const REGIONS: u32 = 1 << 16;
pub const DIRECTORY_BYTES: u32 = REGIONS * 4;
pub const BITMAP_BYTES: u32 = REGION_BYTES / 8;
pub const MAX_PAGES: u32 = (DIRECTORY_BYTES + REGIONS * BITMAP_BYTES) / 65536;

pub const fn directory_offset(eip: u32) -> u32 {
    (eip >> 16) * 4
}

pub const fn bit(eip: u32) -> (u32, u32) {
    ((eip & 0xffff) / 32 * 4, 1 << (eip & 31))
}

#[derive(Clone, Copy)]
pub(crate) struct HostExitLookup {
    index: Mem,
    bound_exit: TypedFunc<fn(u32) -> ExecutionExit>,
}

impl HostExitLookup {
    pub(crate) fn declare(program: &mut Program) -> Self {
        Self {
            index: program.import_memory(abi::HOST_EXIT_INDEX),
            bound_exit: abi::BOUND_HOST_EXIT.import(program),
        }
    }

    /// A bound address ends the block before any guest instruction bytes are read.
    /// Fallthrough must check the preceding instruction's budget before the exit.
    pub(crate) fn dispatch(
        self,
        body: &mut BlockBuilder<'_>,
        eip: &Val<I32>,
        checkpoint: impl FnOnce(&mut BlockBuilder<'_>) -> Result<(), BuildError>,
    ) -> Result<(), BuildError> {
        let directory = eip.unsigned().shr(16).shl(2);
        let bitmap = body.load_at::<I32>(self.index, directory, 0)?;
        body.if_(bitmap.ne(0), |mut body| {
            let offset = eip.and(0xffe0).unsigned().shr(3);
            let bits = body.load_at::<I32>(self.index, bitmap.add(offset), 0)?;
            // Wasm masks i32 shift counts to the low five bits of EIP.
            body.if_(bits.unsigned().shr(eip).and(1).ne(0), |mut body| {
                checkpoint(&mut body)?;
                self.bound_exit.tail_call(body, eip)
            })
        })
    }
}
