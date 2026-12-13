use crate::{CpuState, ExecutionProfile};

#[test]
fn profile_admission_requires_supported_mode_and_control_state() {
    use crate::SegmentProfile;
    for (profile, cpu) in [
        (ExecutionProfile::Real16, CpuState::real_mode()),
        (SegmentProfile::Flat32.into(), CpuState::default()),
    ] {
        assert!(cpu.is_compatible_with(profile));
        for change in [
            (|cpu: &mut CpuState| cpu.cr0 ^= 1) as fn(&mut CpuState),
            |cpu| cpu.cr0 |= 1 << 2,     // EM
            |cpu| cpu.cr0 |= 1 << 3,     // TS
            |cpu| cpu.cr0 &= !(1 << 5),  // NE
            |cpu| cpu.cr0 |= 1 << 31,    // PG
            |cpu| cpu.cr4 |= 1 << 2,     // TSD
            |cpu| cpu.cr4 &= !(1 << 9),  // OSFXSR
            |cpu| cpu.cr4 &= !(1 << 10), // OSXMMEXCPT
            |cpu| cpu.flags.bytes.vm = 1,
        ] {
            let mut changed = cpu;
            change(&mut changed);
            assert!(!changed.is_compatible_with(profile), "{changed:?}");
        }
    }
    for cpl in 0..3 {
        let mut cpu = CpuState::default();
        cpu.segments.cs.selector = 0x18 | cpl;
        assert!(!cpu.is_compatible_with(SegmentProfile::Flat32));
        assert!(!cpu.is_compatible_with(SegmentProfile::Segmented32));
    }
}

#[test]
fn segmented_admission_accepts_independent_stack_widths() {
    use crate::{SegmentDefaultSize::*, SegmentProfile};
    for (code, profile, other) in [
        (
            Bits16,
            SegmentProfile::Segmented16,
            SegmentProfile::Segmented32,
        ),
        (
            Bits32,
            SegmentProfile::Segmented32,
            SegmentProfile::Segmented16,
        ),
    ] {
        for stack in [Bits16, Bits32] {
            let cpu = CpuState::protected_mode(code, stack);
            assert!(cpu.is_compatible_with(profile));
            assert!(!cpu.is_compatible_with(other));
            assert_eq!(
                cpu.is_compatible_with(SegmentProfile::Flat32),
                code == Bits32 && stack == Bits32
            );
        }
    }
}

#[test]
fn entry_compatibility_requires_the_complete_target_and_current_segment_assumptions() {
    use crate::{Compiler, CpuFeature, CpuModel, ExecutionTarget, MemoryBackend, SegmentProfile};
    let target = Compiler::new(SegmentProfile::Flat32).target();
    let flat = CpuState::default();
    assert!(target.is_compatible_with(target, &flat));
    let physical = ExecutionTarget {
        memory_backend: MemoryBackend::PhysicalBus,
        ..target
    };
    assert!(!physical.is_compatible_with(target, &flat));
    let restricted = Compiler::new(SegmentProfile::Flat32)
        .with_cpu_model(CpuModel::default().with_feature(CpuFeature::Cmov, false))
        .target();
    assert!(!target.is_compatible_with(restricted, &flat));
    assert!(!restricted.is_compatible_with(target, &flat));
    let unlimited = Compiler::new(SegmentProfile::Flat32)
        .with_instruction_budgets(false)
        .target();
    assert!(!target.is_compatible_with(unlimited, &flat));
    assert!(!unlimited.is_compatible_with(target, &flat));
    let other_profile = Compiler::new(SegmentProfile::Segmented32).target();
    assert!(!target.is_compatible_with(other_profile, &flat));
    assert!(!target.is_compatible_with(target, &CpuState::real_mode()));
    let real = Compiler::new(ExecutionProfile::Real16).target();
    assert!(real.is_compatible_with(real, &CpuState::real_mode()));
    assert!(!real.is_compatible_with(target, &CpuState::real_mode()));
}

#[test]
fn hosted_cpu_images_require_if_set_and_iopl_zero() {
    use crate::{Compiler, MemoryBackend, SegmentProfile};
    let hosted = Compiler::new(SegmentProfile::Flat32).target();
    let pc = crate::ExecutionTarget {
        memory_backend: MemoryBackend::PhysicalBus,
        ..hosted
    };
    // A byte write can replace just part of a constrained multi-byte field.
    let cr0 = std::mem::offset_of!(CpuState, cr0);
    assert!(!hosted.matches_control_write(cr0, &[0]));
    assert!(hosted.matches_control_write(cr0, &[1]));
    assert!(hosted.matches_control_write(cr0 + 1, &[0xff]));

    let mut cpu = CpuState::default();
    cpu.flags.bytes.if_ = 0xff;
    cpu.flags.bytes.iopl = 0xfc;
    assert!(cpu.is_compatible_with(hosted));
    for (interrupts_enabled, iopl) in [(0xfe, 0xfc), (0xff, 0xff)] {
        cpu.flags.bytes.if_ = interrupts_enabled;
        cpu.flags.bytes.iopl = iopl;
        assert!(!cpu.is_compatible_with(hosted));
        assert!(cpu.is_compatible_with(pc));
    }
}

#[test]
fn interrupt_facts_apply_to_full_images_and_partial_writes() {
    use crate::{EntryAssumptions, PrivilegeLevel};

    let entry = EntryAssumptions {
        interrupt_flag: Some(false),
        iopl: Some(PrivilegeLevel::Ring2),
        ..EntryAssumptions::LIVE
    };
    let mut cpu = CpuState::default();
    let if_offset = std::mem::offset_of!(CpuState, flags.bytes.if_);
    let iopl_offset = std::mem::offset_of!(CpuState, flags.bytes.iopl);
    for (if_byte, iopl_byte, accepted) in [(0xfe, 0xfe, true), (1, 2, false), (0, 3, false)] {
        cpu.flags.bytes.if_ = if_byte;
        cpu.flags.bytes.iopl = iopl_byte;
        assert_eq!(cpu.is_compatible_with(entry), accepted);
        assert_eq!(
            super::matches_control_write(entry, if_offset, &[if_byte])
                && super::matches_control_write(entry, iopl_offset, &[iopl_byte]),
            accepted
        );
    }
}

#[test]
fn flat_caches_can_leave_privilege_and_instruction_width_live() {
    use crate::{EntryAssumptions, SegmentAssumptions, SegmentDefaultSize::*};

    let flat = EntryAssumptions {
        segments: Some(SegmentAssumptions::Flat),
        ..EntryAssumptions::LIVE
    };
    for width in [Bits16, Bits32] {
        let mut cpu = CpuState::protected_mode(width, Bits32);
        cpu.segments.cs.selector &= !3;
        assert!(cpu.is_compatible_with(flat));
        cpu.segments.ds.base = 1;
        assert!(!cpu.is_compatible_with(flat));
    }
}

#[test]
fn canonical_real_mode_caches_require_16_bit_code_defaults() {
    use crate::{EntryAssumptions, SegmentDefaultSize::Bits32};

    let real = CpuState::real_mode();
    assert!(real.is_compatible_with(EntryAssumptions {
        code_default_size: None,
        ..EntryAssumptions::REAL_MODE
    }));
    assert!(!real.is_compatible_with(EntryAssumptions {
        code_default_size: Some(Bits32),
        ..EntryAssumptions::REAL_MODE
    }));
}
