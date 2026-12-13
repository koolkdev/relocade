use relocade_cpu::{AddressSpace, Cpu, Error, HostedConfig};
use relocade_x86::{Exception, ExecutionExit, HostExit};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

async fn host_exit_bindings() {
    const STUB: u32 = 0x2001f;
    let memory = AddressSpace::new(0x21000).unwrap();
    // MOV EAX,[2001Fh] / CALL 2001Fh. The start and stub share their low word.
    memory
        .write(0x1f, &[0xa1, 0x1f, 0, 2, 0, 0xe8, 0xf6, 0xff, 1, 0])
        .unwrap();
    memory.write(STUB, &[0x90, 0x90, 0xc2, 4, 0]).unwrap();
    let mut config = HostedConfig::default();
    config.state.eip = 0x1f;
    config.state.registers.esp = 0x8000;
    let mut cpu = Cpu::hosted(&memory, config).await.unwrap();
    let call = HostExit::Call { service_id: 17 };
    assert_eq!(memory.bind_host_exit(STUB, call).unwrap(), None);
    assert_eq!(cpu.run(), ExecutionExit::Host(call));
    let stopped = cpu.snapshot();
    assert_eq!((stopped.eip, stopped.instruction_count), (STUB, 2));
    assert_eq!(stopped.registers.eax, 0x04c29090);
    assert_eq!(stopped.registers.esp, 0x7ffc);
    let mut saved = [0; 4];
    memory.read(0x7ffc, &mut saved).unwrap();
    assert_eq!(u32::from_le_bytes(saved), 0x29);

    let peer = memory.clone();
    let mut config = HostedConfig::default();
    config.state.eip = STUB;
    let mut second = Cpu::hosted(&peer, config).await.unwrap();
    assert_eq!(second.step(), ExecutionExit::Host(call));
    assert_eq!(
        peer.bind_host_exit(STUB, HostExit::Resume).unwrap(),
        Some(call)
    );
    assert_eq!(cpu.run_for(0), ExecutionExit::BudgetExhausted);
    assert_eq!(cpu.step(), ExecutionExit::Host(HostExit::Resume));
    assert_eq!(cpu.snapshot(), stopped);
    assert_eq!(
        memory.unbind_host_exit(STUB).unwrap(),
        Some(HostExit::Resume)
    );
    assert_eq!(memory.unbind_host_exit(STUB).unwrap(), None);
    assert_eq!(second.step(), ExecutionExit::StepComplete);
    assert_eq!(second.snapshot().eip, STUB + 1);

    // An immediate can span a binding. Only the next instruction start counts.
    memory.bind_host_exit(STUB, call).unwrap();
    memory.write(STUB - 1, &[0xb8]).unwrap(); // MOV EAX,imm32
    let mut image = stopped;
    image.eip = STUB - 1;
    cpu.restore(&image).unwrap();
    assert_eq!(cpu.step(), ExecutionExit::StepComplete);
    assert_eq!(cpu.snapshot().eip, STUB + 4);
    memory.write(STUB - 1, &[0x40]).unwrap(); // INC EAX
    cpu.restore(&image).unwrap();
    assert_eq!(cpu.run(), ExecutionExit::Host(call));
    assert_eq!(cpu.snapshot().registers.eax, image.registers.eax + 1);
    assert_eq!(cpu.snapshot().eip, STUB);
    cpu.restore(&image).unwrap();
    assert_eq!(cpu.run_for(1), ExecutionExit::BudgetExhausted);
    assert_eq!(cpu.snapshot().eip, STUB);

    memory.write(STUB - 2, &[0xeb, 0]).unwrap(); // JMP 2001Fh
    image.eip = STUB - 2;
    cpu.restore(&image).unwrap();
    assert_eq!(cpu.run(), ExecutionExit::Host(call));

    assert!(matches!(
        memory.bind_host_exit(0x21000, call),
        Err(Error::OutOfBounds)
    ));
    image.eip = 0x21000;
    cpu.restore(&image).unwrap();
    assert_eq!(
        cpu.run(),
        ExecutionExit::Exception(Exception::PageFault {
            linear_address: 0x21000,
            error_code: 0x10,
        })
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn only_instruction_starts_trigger_bound_host_exits() {
    pollster::block_on(host_exit_bindings());
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn only_instruction_starts_trigger_bound_host_exits() {
    host_exit_bindings().await;
}
