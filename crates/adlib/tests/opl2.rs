use nuked_opl3_reference::Opl3Chip;
use relocade_adlib::Opl2;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

fn tone(chip: &mut Opl2) {
    for (register, value) in [
        (0x20, 0x21), // Sustaining operators, frequency multiplier 1.
        (0x23, 0x21),
        (0x40, 0x3f), // Silent modulator, audible carrier.
        (0x43, 0x00),
        (0x60, 0xf0), // Immediate attack, no decay.
        (0x63, 0xf0),
        (0x80, 0x0f), // Fast release.
        (0x83, 0x0f),
        (0xa0, 0x98), // F-number 408, block 4: approximately 309.5 Hz.
        (0xb0, 0x31),
    ] {
        chip.write_register(register, value);
    }
}

fn compare_frames(chip: &mut Opl2, reference: &mut Opl3Chip, frames: usize) -> f32 {
    let mut peak = 0.0_f32;
    for frame in 0..frames {
        let mut stereo = [0; 2];
        reference.generate_resampled(&mut stereo).unwrap();
        let sample = chip.sample();
        assert_eq!(sample, f32::from(stereo[0]) / 32768.0, "frame {frame}");
        peak = peak.max(sample.abs());
    }
    peak
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn first_pitch_key_or_drum_after_reset_matches_continuous_synthesis() {
    for (register, value) in [
        (0xa0, 0xff), // Unkeyed pitch, low F-number bits.
        (0xb0, 0x01), // Unkeyed pitch, high F-number bits.
        (0xb0, 0x20), // Key-on at zero pitch.
        (0xb0, 0x31), // Pitched note.
        (0xbd, 0x29), // Rhythm mode with hi-hat and snare.
    ] {
        let mut chip = Opl2::new(44_100).unwrap();
        let mut reference = Opl3Chip::new(44_100);
        // Set up channel zero and the hi-hat/snare operators before any pitch or key.
        for offset in [0, 3, 0x11, 0x14] {
            for (base, setting) in [(0x20, 0xe1), (0x60, 0xb2), (0x80, 0x36)] {
                chip.write_register(base + offset, setting);
                reference.write_register(u16::from(base + offset), setting);
            }
        }
        assert_eq!(compare_frames(&mut chip, &mut reference, 8_193), 0.0);
        chip.write_register(register, value);
        reference.write_register(u16::from(register), value);
        assert!(
            compare_frames(&mut chip, &mut reference, 2_048) > 0.0,
            "register {register:#x}"
        );
        chip.write_register(register, 0);
        reference.write_register(u16::from(register), 0);
        compare_frames(&mut chip, &mut reference, 2_048);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn mono_tone_keeps_pitch_at_both_output_rates_and_releases() {
    for rate in [44_100, 48_000] {
        let mut chip = Opl2::new(rate).unwrap();
        assert!((0..100).all(|_| chip.sample() == 0.0));
        tone(&mut chip);
        let samples: Vec<_> = (0..rate / 5).map(|_| chip.sample()).collect();
        assert!(samples.iter().all(|s| (-1.0..=1.0).contains(s)));
        let edges = samples
            .windows(2)
            .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0)
            .count();
        assert!((60..=63).contains(&edges), "rate {rate}: {edges} cycles");
        chip.write_register(0xb0, 0x11);
        for _ in 0..rate / 5 {
            chip.sample();
        }
        assert!((0..100).all(|_| chip.sample().abs() < 0.001));
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn waveform_selection_requires_the_ym3812_enable_bit() {
    let mut sine = Opl2::new(48_000).unwrap();
    let mut selected = Opl2::new(48_000).unwrap();
    tone(&mut sine);
    tone(&mut selected);
    selected.write_register(0xe3, 1);
    for _ in 0..1000 {
        assert_eq!(sine.sample(), selected.sample());
    }
    selected.write_register(0x01, 0x20);
    let differs = (0..1000).any(|_| sine.sample() != selected.sample());
    assert!(differs);
}
