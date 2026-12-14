use crate::{
    AtomicLoad, AtomicStore, AtomicSwap, Error, Load, MemoryAccess, MemoryValue, Result, Store,
    WasmSharedMemory,
};
use relocade_compiler::abi;
use std::sync::atomic::{AtomicU8, Ordering};
use wasmtime::{AsContextMut, Extern, MemoryType};

/// A private store memory or an independently owned shared memory.
#[derive(Clone)]
pub enum Memory {
    Private(wasmtime::Memory),
    Shared(SharedMemory),
}

/// Shared linear memory that can be read without borrowing the Wasmtime store.
#[derive(Clone)]
pub struct SharedMemory(wasmtime::SharedMemory);

impl SharedMemory {
    /// Grow the allocation to at least this many bytes, preserving existing data.
    pub fn ensure_size(&self, byte_len: u64) -> Result<()> {
        let pages = byte_len.div_ceil(65536);
        let current = self.0.size();
        if pages > current {
            if let Err(error) = self.0.grow(pages - current) {
                // Another owner may have grown the memory since the size check.
                if self.0.size() < pages {
                    return Err(Error::new("grow Wasm memory", error));
                }
            }
        }
        Ok(())
    }

    /// Allocates zeroed shared memory independently of a runtime, in 64-KiB pages.
    pub fn new(minimum: u32, maximum: u32) -> Result<Self> {
        let memory_type = MemoryType::builder()
            .min(minimum.into())
            .max(Some(maximum.into()))
            .shared(true)
            .build()
            .map_err(|error| Error::new("create Wasm memory", error))?;
        wasmtime::SharedMemory::new(super::compilation::shared()?.engine(), memory_type)
            .map(Self)
            .map_err(|error| Error::new("create Wasm memory", error))
    }
}

pub(crate) enum MemoryRegion<'a> {
    Private(&'a mut [u8]),
    Shared(&'a SharedMemory),
}

impl MemoryRegion<'_> {
    pub(crate) fn reborrow(&mut self) -> MemoryRegion<'_> {
        match self {
            Self::Private(bytes) => MemoryRegion::Private(bytes),
            Self::Shared(memory) => MemoryRegion::Shared(memory),
        }
    }

    pub(crate) fn read(&self, offset: u32, bytes: &mut [u8]) {
        match self {
            Self::Private(data) => bytes.copy_from_slice(&data[offset as usize..][..bytes.len()]),
            Self::Shared(memory) => memory.read(offset, bytes),
        }
    }

    pub(crate) fn write(&mut self, offset: u32, bytes: &[u8]) {
        match self {
            Self::Private(data) => data[offset as usize..][..bytes.len()].copy_from_slice(bytes),
            Self::Shared(memory) => memory.write(offset, bytes),
        }
    }
}

impl Memory {
    pub(super) fn new(mut store: impl AsContextMut, declaration: abi::Memory) -> Result<Self> {
        if declaration.shared {
            let maximum = declaration.maximum.ok_or_else(|| {
                Error::new("create Wasm memory", "shared memory requires a maximum")
            })?;
            SharedMemory::new(declaration.minimum, maximum).map(Self::Shared)
        } else {
            wasmtime::Memory::new(
                &mut store,
                MemoryType::new(declaration.minimum, declaration.maximum),
            )
            .map(Self::Private)
            .map_err(|error| Error::new("create Wasm memory", error))
        }
    }

    pub(super) fn access<'a, T>(
        &'a self,
        store: wasmtime::StoreContextMut<'a, T>,
    ) -> MemoryAccess<'a> {
        match self {
            Self::Private(memory) => {
                MemoryAccess::new(MemoryRegion::Private(memory.data_mut(store)))
            }
            Self::Shared(memory) => memory.view(),
        }
    }

    pub(super) fn ensure_size(&self, mut store: impl AsContextMut, byte_len: u64) -> Result<()> {
        let memory = match self {
            Self::Private(memory) => memory,
            Self::Shared(memory) => return memory.ensure_size(byte_len),
        };
        let pages = byte_len.div_ceil(65536);
        let current = memory.size(&store);
        if pages > current {
            memory
                .grow(&mut store, pages - current)
                .map_err(|error| Error::new("grow Wasm memory", error))?;
        }
        Ok(())
    }

    pub(super) fn as_extern(&self) -> Extern {
        match self {
            Self::Private(memory) => (*memory).into(),
            Self::Shared(memory) => memory.0.clone().into(),
        }
    }
}

impl WasmSharedMemory for SharedMemory {
    fn view(&self) -> MemoryAccess<'_> {
        MemoryAccess::new(MemoryRegion::Shared(self))
    }

    fn byte_len(&self) -> u64 {
        self.0.size() * 65536
    }

    #[inline]
    fn write(&self, offset: u32, bytes: &[u8]) {
        for (cell, byte) in self.range(offset, bytes.len()).iter().zip(bytes) {
            cell.store(*byte, Ordering::Relaxed);
        }
    }

    #[inline]
    fn read(&self, offset: u32, bytes: &mut [u8]) {
        for (cell, byte) in self.range(offset, bytes.len()).iter().zip(bytes) {
            *byte = cell.load(Ordering::Relaxed);
        }
    }
}

impl AtomicLoad<u8> for SharedMemory {
    #[inline]
    fn atomic_load(&self, offset: u32) -> u8 {
        self.range(offset, 1)[0].load(Ordering::SeqCst)
    }
}

impl AtomicStore<u8> for SharedMemory {
    #[inline]
    fn atomic_store(&self, offset: u32, value: u8) {
        self.range(offset, 1)[0].store(value, Ordering::SeqCst);
    }
}

impl AtomicSwap<u8> for SharedMemory {
    #[inline]
    fn atomic_swap(&self, offset: u32, value: u8) -> u8 {
        self.range(offset, 1)[0].swap(value, Ordering::SeqCst)
    }
}

impl SharedMemory {
    #[inline]
    #[allow(unsafe_code)]
    fn range(&self, offset: u32, len: usize) -> &[AtomicU8] {
        let data = self.0.data();
        let start = offset as usize;
        let end = start.checked_add(len).expect("Wasm memory range overflow");
        let cells = &data[start..end];
        // SAFETY: Wasmtime reports the live initialized extent and retains this
        // stable allocation for self's lifetime, including across growth. The
        // checked range has AtomicU8's byte size and alignment. All Rust accesses
        // use byte atomics; no mutable or non-atomic reference is created.
        unsafe { std::slice::from_raw_parts(cells.as_ptr().cast::<AtomicU8>(), cells.len()) }
    }
}

impl<V: MemoryValue> Load<V> for MemoryRegion<'_> {
    #[inline]
    fn load(&self, offset: u32) -> V {
        let mut bytes = V::Bytes::default();
        self.read(offset, bytes.as_mut());
        V::from_le_bytes(bytes)
    }
}

impl<V: MemoryValue> Store<V> for MemoryRegion<'_> {
    #[inline]
    fn store(&mut self, offset: u32, value: V) {
        self.write(offset, value.to_le_bytes().as_ref());
    }
}

impl<V: MemoryValue> Load<V> for SharedMemory {
    fn load(&self, offset: u32) -> V {
        let mut bytes = V::Bytes::default();
        self.read(offset, bytes.as_mut());
        V::from_le_bytes(bytes)
    }
}

impl<V: MemoryValue> Store<V> for &SharedMemory {
    fn store(&mut self, offset: u32, value: V) {
        self.write(offset, value.to_le_bytes().as_ref());
    }
}
