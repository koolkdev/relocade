//! Bind the Flat32 interpreter to a host-managed address space and descriptors.

use super::{validate, Cpu};
use crate::{descriptors, AddressSpace, HostedConfig, Result};
use relocade_wasm_runtime::{
    Module, SharedMemory, WasmBackend, WasmCompiler, WasmRuntime, WasmSharedMemory,
};
use relocade_x86::{abi, EntryAssumptions, ExecutionContext};

impl Cpu {
    /// Creates a stopped CPU on its execution thread. The initial segment
    /// caches come from the supplied state. Guest loads consult the tables.
    /// The CPU retains the shared RAM and the host can keep using the address
    /// space while execution is stopped.
    pub async fn hosted(memory: &AddressSpace, config: HostedConfig) -> Result<Self> {
        let assumptions = EntryAssumptions::FLAT32;
        validate(&config.state, assumptions)?;
        let context = SharedMemory::new(1, 1)?;
        let initial = ExecutionContext {
            cpu: config.state,
            cpu_model: config.model,
            ..ExecutionContext::default()
        };
        context.write(0, &initial.to_bytes());

        let mut runtime = WasmRuntime::new()?;
        let interpreter = hosted_module(&runtime).await?;

        let state = runtime.import_shared_memory(&context);
        let exit_index = runtime.import_shared_memory(&memory.host_exits.index);
        let bound_exit = memory.host_exits.import_bound_exit(&mut runtime);
        let guest = runtime.import_shared_memory(&memory.backing);
        let pages = memory.page_table(&mut runtime)?;
        let [resolve, query, complete] =
            descriptors::imports(&mut runtime, config.descriptors, assumptions);
        let instance = runtime.instantiate(
            &interpreter,
            &[
                runtime.bind(abi::EXECUTION_CONTEXT, &state),
                runtime.bind(abi::GUEST, &guest),
                runtime.bind(abi::PAGE_TABLE, &pages),
                runtime.bind(abi::HOST_EXIT_INDEX, &exit_index),
                bound_exit,
                resolve,
                query,
                complete,
            ],
        )?;
        let run = runtime.function(&instance, abi::RUN)?;
        let step = runtime.function(&instance, abi::STEP)?;
        Ok(Self {
            context,
            assumptions,
            runtime,
            run,
            step,
        })
    }
}

async fn hosted_module(runtime: &WasmRuntime) -> Result<Module> {
    let bytes = relocade_interpreter::flat32();
    let compiler = runtime.compiler();
    Ok(match runtime.module_cache() {
        Some(cache) => {
            cache
                .get_or_compile(bytes, |bytes| compiler.compile(bytes))
                .await?
        }
        None => compiler.compile(bytes).await?,
    })
}
