//! Host execution imports and their adapters to architectural values.

mod ports;
mod segments;

use relocade_compiler::{BlockBuilder, BuildError, Func, Program, Table, TypedFunc};

#[derive(Clone, Copy)]
pub(crate) enum Dispatch {
    /// Send transfers and completed near calls to separate embedding imports.
    Imports,
    /// Resolve calls through the embedding's entry table and optional profiling.
    ResolveCalls,
    /// Continue at the same local Wasm function for every transfer.
    Local(Func),
}

#[derive(Clone, Copy)]
enum CallTarget {
    Direct(Func),
    Resolver {
        resolve: TypedFunc<crate::abi::ResolveCallSignature>,
        functions: Table,
    },
}

#[derive(Clone, Copy)]
pub(crate) struct Runtime {
    dispatch: Func,
    calls: CallTarget,
    interpret: Func,
    pub(crate) descriptors: Option<segments::HostedDescriptors>,
    ports: ports::Ports,
}

impl Runtime {
    pub(crate) fn declare(program: &mut Program, policy: Dispatch) -> Self {
        let dispatch = match policy {
            Dispatch::Local(run) => run,
            _ => program.import_function(crate::abi::DISPATCH),
        };
        let interpret = program.import_function(crate::abi::INTERPRET);
        Self {
            ports: ports::Ports::declare(program),
            dispatch,
            calls: match policy {
                Dispatch::Local(run) => CallTarget::Direct(run),
                Dispatch::Imports => {
                    CallTarget::Direct(program.import_function(crate::abi::DISPATCH_CALL))
                }
                Dispatch::ResolveCalls => CallTarget::Resolver {
                    resolve: crate::abi::RESOLVE_CALL.import(program),
                    functions: program.import_table(crate::abi::EXECUTION_FUNCTIONS),
                },
            },
            interpret,
            descriptors: None,
        }
    }

    pub(crate) fn dispatch(self, body: BlockBuilder<'_>) -> Result<(), BuildError> {
        body.tail_call(self.dispatch, &[])
    }

    /// A checkpoint can stop a completed CALL or software INT before lookup.
    pub(crate) fn dispatch_call(self, mut body: BlockBuilder<'_>) -> Result<(), BuildError> {
        match self.calls {
            CallTarget::Direct(dispatch) => body.tail_call(dispatch, &[]),
            CallTarget::Resolver { resolve, functions } => {
                let (slot, can_continue) = resolve.call(&mut body, ())?;
                body.if_(can_continue.eq(false), |body| {
                    body.return_(crate::ExecutionExitValues::call_profile_full())
                })?;
                body.tail_call_indirect(functions, slot, &[])
            }
        }
    }

    /// Enters ordinary execution at the already-published instruction boundary.
    pub(crate) fn interpret(self, body: BlockBuilder<'_>) -> Result<(), BuildError> {
        body.tail_call(self.interpret, &[])
    }
}
