use crate::{Error, Result};
use relocade_wasm_runtime::{
    Memory, SharedMemory, WasmBackend, WasmMemoryAccess, WasmRuntime, WasmSharedMemory,
};
use relocade_x86::{abi, page_table};

/// Contiguous writable guest RAM with an identity mapping. Clones share the
/// same allocation. Perform host edits while all users of the memory are stopped.
#[derive(Clone)]
pub struct AddressSpace {
    pub(crate) backing: SharedMemory,
    size: u64,
}

impl AddressSpace {
    /// Maps whole guest pages starting at linear address zero. Any padding
    /// required by the larger Wasm page size stays inaccessible.
    pub fn new(size: u64) -> Result<Self> {
        if size == 0 || size > 1 << 32 || !size.is_multiple_of(u64::from(page_table::PAGE_BYTES)) {
            return Err(Error::InvalidMemorySize);
        }
        let pages = size.div_ceil(65536) as u32;
        Ok(Self {
            backing: SharedMemory::new(pages, pages)?,
            size,
        })
    }

    /// Each Wasm runtime imports the same guest backing. The immutable identity
    /// mapping is reconstructed locally, leaving the unused tail unmapped.
    pub(crate) fn page_table(&self, runtime: &mut WasmRuntime) -> Result<Memory> {
        let table = runtime.create_memory(abi::PAGE_TABLE)?;
        let entries: Vec<_> = (0..self.size)
            .step_by(page_table::PAGE_BYTES as usize)
            .flat_map(|address| page_table::encode_entry(address as u32, true).unwrap())
            .collect();
        runtime.memory(&table).write(0, &entries);
        Ok(table)
    }

    fn check_range(&self, address: u32, len: usize) -> Result<()> {
        if u64::from(address).saturating_add(len as u64) > self.size {
            return Err(Error::OutOfBounds);
        }
        Ok(())
    }

    pub fn read(&self, address: u32, bytes: &mut [u8]) -> Result<()> {
        self.check_range(address, bytes.len())?;
        self.backing.read(address, bytes);
        Ok(())
    }

    pub fn write(&self, address: u32, bytes: &[u8]) -> Result<()> {
        self.check_range(address, bytes.len())?;
        self.backing.write(address, bytes);
        Ok(())
    }
}
