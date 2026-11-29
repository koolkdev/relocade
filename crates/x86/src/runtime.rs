//! Host execution imports and their adapters to architectural values.

mod ports;
mod segments;

use relocade_compiler::{BlockBuilder, BuildError, Func, Program, Table, TypedFunc};

#[derive(Clone, Copy)]
pub(crate) struct Runtime {
    dispatch: Func,
    resolve_call: TypedFunc<crate::abi::ResolveCallSignature>,
    functions: Table,
    interpret: Func,
    pub(crate) descriptors: Option<segments::HostedDescriptors>,
    ports: ports::Ports,
}

impl Runtime {
    pub(crate) fn declare(program: &mut Program) -> Self {
        let dispatch = program.import_function(crate::abi::DISPATCH);
        let interpret = program.import_function(crate::abi::INTERPRET);
        Self {
            ports: ports::Ports::declare(program),
            dispatch,
            resolve_call: crate::abi::RESOLVE_CALL.import(program),
            functions: program.import_table(crate::abi::EXECUTION_FUNCTIONS),
            interpret,
            descriptors: None,
        }
    }

    pub(crate) fn dispatch(self, body: BlockBuilder<'_>) -> Result<(), BuildError> {
        body.tail_call(self.dispatch, &[])
    }

    /// Records a Real16 lookup miss at the published destination. A checkpoint
    /// can stop a completed CALL or software INT before it contributes a sample.
    pub(crate) fn dispatch_profiled(self, mut body: BlockBuilder<'_>) -> Result<(), BuildError> {
        let (slot, can_continue) = self.resolve_call.call(&mut body, ())?;
        body.if_(can_continue.eq(false), |body| {
            body.return_(crate::ExecutionExitValues::call_profile_full())
        })?;
        body.tail_call_indirect(self.functions, slot, &[])
    }

    /// Enters ordinary execution at the already-published instruction boundary.
    pub(crate) fn interpret(self, body: BlockBuilder<'_>) -> Result<(), BuildError> {
        body.tail_call(self.interpret, &[])
    }
}
