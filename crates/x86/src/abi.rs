//! Names and logical types shared by generated x86 modules and their embedding.

use relocade_compiler::{
    abi::{Function, Memory, Table},
    I1, I16, I32, I64,
};

pub const EXECUTION_CONTEXT: Memory = Memory {
    shared: true,
    maximum: Some(1),
    ..Memory::new("relocade", "executionContext", 1)
};
/// Guest backing is shared with host devices. The maximum is the Wasm32 address
/// space; each machine still chooses its initial allocation.
pub const GUEST: Memory = Memory {
    maximum: Some(65536),
    shared: true,
    ..Memory::new("relocade", "guest", 1)
};
pub const PHYSICAL_MAP: Memory = Memory::new(
    "relocade",
    "physicalMap",
    crate::PhysicalMemoryMap::BYTE_LEN.div_ceil(65536) as u32,
);
/// Writes one through eight bytes within a tracked RAM backing page. The address
/// is a backing offset after physical translation, and unused value bits are zero.
/// The embedding performs the write, including any required code invalidation,
/// before returning. This callback must not reenter guest execution.
pub type CodeWriteSignature = fn(backing_offset: u32, bytes: u32, value: u64);
pub const WRITE_CODE: Function<CodeWriteSignature> = Function::new("relocade", "writeCode");
pub const PAGE_TABLE: Memory = Memory::new(
    "relocade",
    "machine",
    crate::memory::page_table::BYTE_LEN / 65536,
);
/// Private to one module instance; the embedding binds and updates destinations.
pub const CALL_TARGETS: Table<ExecutionSignature> = Table::new("relocade", "callTargets", 0);
pub const RESOLVE_AND_JUMP: Function<ExecutionSignature> =
    Function::new("relocade", "resolveAndJump");

/// Real-mode hooks and compiled blocks, keyed by packed 16:16 CS:IP.
pub const EXECUTION_ENTRIES: Memory = Memory::new("relocade", "executionEntries", 1);
/// CPU-local call observations. The embedding drains these while execution is stopped.
pub const CALL_PROFILE: Memory = Memory::new("relocade", "callProfile", 1);
pub type ExecutionSignature = fn() -> crate::ExecutionExit;
pub type InterruptSignature = fn(vector: u8) -> crate::ExecutionExit;
pub type FarCallSignature = fn(segment: u16, offset: u16, stack_bytes: u16) -> crate::ExecutionExit;
pub type ResolveCallSignature = fn() -> (u32, bool);
pub const EXECUTION_FUNCTIONS: Table<ExecutionSignature> =
    Table::new("relocade", "executionFunctions", 2);

/// Standalone dispatch tail-calls the interpreter's run export through slot zero.
pub const INTERPRETER_RUN: Table<ExecutionSignature> = Table::new("relocade", "interpreterRun", 1);
/// Sparse index of host exit bindings keyed by the full EIP.
pub const HOST_EXIT_INDEX: Memory = Memory {
    shared: true,
    maximum: Some(crate::host_exits::MAX_PAGES),
    ..Memory::new(
        "relocade",
        "hostExitIndex",
        crate::host_exits::DIRECTORY_BYTES / 65536,
    )
};
/// Return the host exit after the dispatcher confirms a binding at this EIP.
pub const BOUND_HOST_EXIT: Function<fn(u32) -> crate::ExecutionExit> =
    Function::new("relocade", "boundHostExit");

pub const DISPATCH: Function<ExecutionSignature> = Function::new("relocade", "dispatch");
/// Hosted near calls enter here after publishing the callee state and checking
/// execution controls. The embedding can bind the same function as [`DISPATCH`].
pub const DISPATCH_CALL: Function<ExecutionSignature> = Function::new("relocade", "dispatchCall");
/// Resolves the destination of a completed call or software interrupt.
/// Real16 records lookup misses by packed 16:16 CS:IP.
/// Published CPU state must remain compatible with the dispatcher's profile.
/// Check execution controls before resolving. A stopped transfer skips profiling.
/// Returns the callable slot and whether recording can continue without draining.
pub const RESOLVE_CALL: Function<ResolveCallSignature> = Function::new("relocade", "resolveCall");
pub const INTERPRET: Function<ExecutionSignature> = Function::new("relocade", "interpret");
pub const RUN: Function<ExecutionSignature> = Function::new("relocade", "run");
pub const STEP: Function<ExecutionSignature> = Function::new("relocade", "step");
/// Real16 architectural entry; success returns InterruptEntered before ISR dispatch.
/// The embedding owns maskable-interrupt eligibility and acknowledgement.
pub const INTERRUPT: Function<InterruptSignature> = Function::new("relocade", "interrupt");
/// Real16 far-call entry; success returns FarCallEntered before guest dispatch.
/// Reserves stack_bytes above the saved CS:IP, checking the complete frame.
/// The host fills the reserved bytes before dispatch; flags remain unchanged.
pub const FAR_CALL: Function<FarCallSignature> = Function::new("relocade", "farCall");

/// One architectural port read (1, 2 or 4 bytes); the caller consumes the low bits.
pub type PortReadSignature = fn(I16, I32) -> I32;
/// One architectural port write (1, 2 or 4 bytes), with unused value bits zero.
pub type PortWriteSignature = fn(I16, I32, I32);
pub const PORT_READS: Table<PortReadSignature> = {
    let mut table = Table::new("relocade", "portReads", 65536);
    table.maximum = Some(65536);
    table
};
pub const PORT_WRITES: Table<PortWriteSignature> = {
    let mut table = Table::new("relocade", "portWrites", 65536);
    table.maximum = Some(65536);
    table
};
/// A physical-bus transfer of one through eight bytes, including partial widths.
pub type MmioReadSignature = fn(I32, I32) -> I64;
pub type MmioWriteSignature = fn(I32, I32, I64);
pub const MMIO_READS: Table<MmioReadSignature> = Table::new("relocade", "mmioReads", 1);
pub const MMIO_WRITES: Table<MmioWriteSignature> = Table::new("relocade", "mmioWrites", 1);

/// Status, error code, cache fields, and whether the load needs completion.
pub type ResolveSegmentResults = (I32, I32, I32, I32, I16, I1, I1, I1, I1, I1, I1, I1);
pub type ResolveSegmentSignature = fn(I32, I16) -> ResolveSegmentResults;
pub type QuerySegmentDescriptorSignature = fn(u16) -> crate::SegmentDescriptorInfo;

/// The descriptor is legal, but loading it would violate the execution contract.
/// The instruction stops before committing any effects.
pub const UNSUPPORTED_SEGMENT_LOAD: u32 = u32::MAX;

pub const RESOLVE_SEGMENT: Function<ResolveSegmentSignature> =
    Function::new("relocade", "resolveSegment");
pub const QUERY_SEGMENT_DESCRIPTOR: Function<QuerySegmentDescriptorSignature> =
    Function::new("relocade", "querySegmentDescriptor");

/// Completes a resolved selector's load after all instruction guards succeed.
pub const COMPLETE_SEGMENT_LOAD: Function<fn(I16)> =
    Function::new("relocade", "completeSegmentLoad");
