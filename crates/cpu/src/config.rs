use relocade_x86::{
    CpuModel, CpuState, DescriptorTables, SegmentDefaultSize, SegmentDescriptor,
    SegmentDescriptorKind, SegmentLimit,
};

/// Initial state and descriptor view for one hosted Flat32 CPU.
///
/// The default tables match the ring-3 code and data selectors in the initial
/// state. Hosts can replace the tables or insert additional descriptors before
/// creating a CPU. Table edits affect subsequent loads and queries. They leave
/// the segment caches already loaded in [`Self::state`] intact.
pub struct HostedConfig {
    pub state: CpuState,
    pub model: CpuModel,
    pub descriptors: DescriptorTables,
}

impl Default for HostedConfig {
    fn default() -> Self {
        let state = CpuState::default();
        let mut descriptors = DescriptorTables::default();
        let flat = |kind| {
            SegmentDescriptor::new(
                0,
                SegmentLimit::from_effective(u32::MAX).unwrap(),
                kind,
                SegmentDefaultSize::Bits32,
            )
        };
        descriptors.insert(
            state.segments.cs.selector,
            flat(SegmentDescriptorKind::Code {
                readable: true,
                conforming: false,
            }),
        );
        descriptors.insert(
            state.segments.ds.selector,
            flat(SegmentDescriptorKind::Data {
                writable: true,
                expand_down: false,
            }),
        );
        Self {
            state,
            model: CpuModel::default(),
            descriptors,
        }
    }
}
