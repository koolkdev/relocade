use relocade_cpu::{AddressSpace, Error, HostedConfig};
use relocade_x86::Segment;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn linear_access_stops_at_the_last_mapped_page() {
    assert!(matches!(
        AddressSpace::new(4097),
        Err(Error::InvalidMemorySize)
    ));
    let memory = AddressSpace::new(0x3000).unwrap();
    let peer = memory.clone();
    memory.write(0x2fff, &[42]).unwrap();
    assert!(matches!(
        peer.write(0x2fff, &[1, 2]),
        Err(Error::OutOfBounds)
    ));
    let mut byte = [0];
    peer.read(0x2fff, &mut byte).unwrap();
    assert_eq!(byte, [42]);
    assert!(matches!(
        memory.read(0x3000, &mut byte),
        Err(Error::OutOfBounds)
    ));
    assert!(matches!(
        memory.write(u32::MAX, &[1, 2]),
        Err(Error::OutOfBounds)
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn default_descriptors_reload_the_initial_segments() {
    let config = HostedConfig::default();
    for segment in Segment::ALL {
        let loaded = config.state.segments[segment];
        assert_eq!(
            config
                .descriptors
                .resolve_user_segment(segment, loaded.selector),
            Ok(loaded),
        );
    }
}
