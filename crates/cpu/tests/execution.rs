use relocade_cpu::{AddressSpace, Cpu, Error, HostedConfig};
use relocade_x86::{CpuState, Exception, ExecutionExit, SegmentLimit};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

async fn hosted_execution() {
    let memory = AddressSpace::new(0x21000).unwrap();
    let mut config = HostedConfig::default();
    config.state.eip = 0x10000;
    let initial = config.state;
    // MOV EAX,41 / JMP 20000h. Both addresses have the same low 16 bits.
    memory
        .write(0x10000, &[0xb8, 41, 0, 0, 0, 0xe9, 0xf6, 0xff, 0, 0])
        .unwrap();
    // INC EAX / MOV [20080h],EAX / UD2
    memory
        .write(0x20000, &[0x40, 0xa3, 0x80, 0, 2, 0, 0x0f, 0x0b])
        .unwrap();
    let mut cpu = Cpu::hosted(&memory, config).await.unwrap();
    assert_eq!(cpu.step(), ExecutionExit::StepComplete);
    let after_step = cpu.snapshot();
    assert_eq!(
        (
            after_step.eip,
            after_step.registers.eax,
            after_step.instruction_count
        ),
        (0x10005, 41, 1)
    );
    assert_eq!(
        cpu.run(),
        ExecutionExit::Exception(Exception::InvalidOpcode)
    );
    let stopped = cpu.snapshot();
    assert_eq!((stopped.eip, stopped.instruction_count), (0x20006, 4));
    let mut value = [0; 4];
    memory.read(0x20080, &mut value).unwrap();
    assert_eq!(u32::from_le_bytes(value), 42);

    // The backing Wasm page extends beyond the last mapped guest page.
    cpu.restore(&CpuState {
        eip: 0x21000,
        ..initial
    })
    .unwrap();
    assert_eq!(
        cpu.step(),
        ExecutionExit::Exception(Exception::PageFault {
            linear_address: 0x21000,
            error_code: 0x10,
        })
    );
    assert_eq!(cpu.snapshot().instruction_count, 4);
}

async fn segment_loads() {
    let memory = AddressSpace::new(4096).unwrap();
    // MOV DS,AX
    memory.write(0, &[0x8e, 0xd8]).unwrap();
    let mut invalid = HostedConfig::default();
    invalid.state.segments.ds.base = 1;
    let invalid_state = invalid.state;
    assert!(matches!(
        Cpu::hosted(&memory, invalid).await,
        Err(Error::IncompatibleCpu)
    ));
    let mut cpu = Cpu::hosted(&memory, HostedConfig::default()).await.unwrap();
    let mut initial = cpu.snapshot();
    assert!(matches!(
        cpu.restore(&invalid_state),
        Err(Error::IncompatibleCpu)
    ));
    assert_eq!(cpu.snapshot(), initial);

    for (selector, expected) in [
        (
            0x30,
            ExecutionExit::Exception(Exception::GeneralProtection { error_code: 0x30 }),
        ),
        // A null data selector is legal, but the unusable cache would break Flat32.
        (0, ExecutionExit::UnsupportedInstruction { eip: 0 }),
    ] {
        initial.registers.eax = selector;
        cpu.restore(&initial).unwrap();
        assert_eq!(cpu.step(), expected);
        assert_eq!(cpu.snapshot(), initial);
    }
    initial.registers.eax = 0x20;
    cpu.restore(&initial).unwrap();
    assert_eq!(cpu.step(), ExecutionExit::StepComplete);
    assert_eq!(cpu.snapshot().segments.ds.selector, 0x20);
}

async fn thread_segments() {
    let memory = AddressSpace::new(0x3000).unwrap();
    // MOV FS,AX / LSL ECX,AX / MOV EAX,FS:[0] / UD2
    memory
        .write(
            0,
            &[
                0x8e, 0xe0, 0x0f, 0x03, 0xc8, 0x64, 0xa1, 0, 0, 0, 0, 0x0f, 0x0b,
            ],
        )
        .unwrap();
    memory.write(0x1000, &41_u32.to_le_bytes()).unwrap();
    memory.write(0x2000, &42_u32.to_le_bytes()).unwrap();

    let create = |base, limit| {
        let mut config = HostedConfig::default();
        config.state.registers.eax = 0x33;
        let mut fs = *config
            .descriptors
            .get(config.state.segments.ds.selector)
            .unwrap();
        fs.base = base;
        fs.limit = SegmentLimit::bytes(limit).unwrap();
        config.descriptors.insert(0x33, fs);
        Cpu::hosted(&memory, config)
    };
    let first = create(0x1000, 0xff).await.unwrap();
    let second = create(0x2000, 0x1ff).await.unwrap();
    for (mut cpu, base, limit, value) in [(first, 0x1000, 0xff, 41), (second, 0x2000, 0x1ff, 42)] {
        assert_eq!(cpu.snapshot().segments.fs.base, 0);
        assert_eq!(
            cpu.run(),
            ExecutionExit::Exception(Exception::InvalidOpcode)
        );
        let state = cpu.snapshot();
        assert_eq!(
            (state.segments.fs.selector, state.segments.fs.base),
            (0x33, base)
        );
        assert_eq!((state.registers.ecx, state.registers.eax), (limit, value));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn segment_loads_and_queries_use_per_cpu_tables() {
    pollster::block_on(thread_segments());
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn segment_loads_and_queries_use_per_cpu_tables() {
    thread_segments().await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn hosted_execution_publishes_progress_and_faults() {
    pollster::block_on(hosted_execution());
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn hosted_execution_publishes_progress_and_faults() {
    hosted_execution().await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn segment_loads_preserve_flat_entry_requirements() {
    pollster::block_on(segment_loads());
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn segment_loads_preserve_flat_entry_requirements() {
    segment_loads().await;
}
