//! Bind mapped instruction starts to host exits shared by hosted CPUs.

use crate::Result;
use relocade_wasm_runtime::{FunctionRef, Import, SharedMemory, WasmBackend, WasmRuntime};
use relocade_x86::{abi, host_exits, ExecutionExit, HostExit};
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
};

#[derive(Clone)]
pub(crate) struct HostExitBindings {
    pub(crate) index: SharedMemory,
    bindings: Arc<RwLock<BindingState>>,
}

#[derive(Default)]
struct BindingState {
    by_eip: HashMap<u32, HostExit>,
    bitmaps: u32,
}

impl HostExitBindings {
    pub(crate) fn new() -> Result<Self> {
        Ok(Self {
            index: SharedMemory::new(abi::HOST_EXIT_INDEX.minimum, host_exits::MAX_PAGES)?,
            bindings: Arc::default(),
        })
    }

    pub(crate) fn set(&self, eip: u32, exit: Option<HostExit>) -> Result<Option<HostExit>> {
        let mut bindings = self.bindings.write().unwrap();
        let directory = host_exits::directory_offset(eip);
        let mut bitmap = self.index.load::<u32>(directory);
        if bitmap == 0 {
            if exit.is_none() {
                return Ok(None);
            }
            bitmap = host_exits::DIRECTORY_BYTES + bindings.bitmaps * host_exits::BITMAP_BYTES;
            self.index
                .ensure_size(u64::from(bitmap + host_exits::BITMAP_BYTES))?;
            self.index.store(directory, bitmap);
            bindings.bitmaps += 1;
        }
        let (offset, bit) = host_exits::bit(eip);
        let bits = self.index.load::<u32>(bitmap + offset);
        let next = if exit.is_some() {
            bits | bit
        } else {
            bits & !bit
        };
        self.index.store(bitmap + offset, next);
        Ok(match exit {
            Some(exit) => bindings.by_eip.insert(eip, exit),
            None => bindings.by_eip.remove(&eip),
        })
    }

    pub(crate) fn import_bound_exit(
        &self,
        runtime: &mut WasmRuntime,
    ) -> Import<'static, WasmRuntime> {
        let bindings = self.bindings.clone();
        FunctionRef::new(&mut runtime.context(), move |_, (eip,)| {
            ExecutionExit::Host(bindings.read().unwrap().by_eip[&eip])
        })
        .import(abi::BOUND_HOST_EXIT)
    }
}
