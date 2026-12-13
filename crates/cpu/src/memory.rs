use crate::{Error, Result};
use relocade_wasm_runtime::{SharedMemory, WasmSharedMemory};
use relocade_x86::page_table;

/// Contiguous writable guest RAM with an identity mapping. Clones share the
/// same allocation. Perform host edits while all users of the memory are stopped.
#[derive(Clone)]
pub struct AddressSpace {
    pub(crate) backing: SharedMemory,
    pub(crate) size: u64,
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
