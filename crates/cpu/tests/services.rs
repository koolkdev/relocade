use futures_channel::oneshot;
use relocade_cpu::{AddressSpace, Cpu, GuestThread, HostedConfig};
use relocade_x86::{Exception, ExecutionExit, HostExit};
use std::{
    cell::{Cell, RefCell},
    future::Future,
    pin::pin,
    rc::Rc,
    task::{Context, Waker},
};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_dedicated_worker);

const CALLBACK: u32 = 0x10100;
const SERVICE: u32 = 0x10200;
const RESUME: u32 = SERVICE + 1;
const RETURN: u32 = SERVICE + 2;

fn process() -> AddressSpace {
    let memory = AddressSpace::new(0x11000).unwrap();
    memory
        .bind_host_exit(SERVICE, HostExit::Call { service_id: 7 })
        .unwrap();
    memory.bind_host_exit(RESUME, HostExit::Resume).unwrap();
    // The import points at a readable DLL stub. Its two NOP addresses
    // enter and resume the service. The guest executes RET 4 on completion.
    memory.write(0x80, &SERVICE.to_le_bytes()).unwrap();
    memory.write(SERVICE, &[0x90, 0x90, 0xc2, 4, 0]).unwrap();
    // PUSH 40 / CALL [80h] / UD2
    memory
        .write(0x10000, &[0x6a, 40, 0xff, 0x15, 0x80, 0, 0, 0, 0x0f, 0x0b])
        .unwrap();
    // PUSH 41 / CALL [80h] / INC EAX / RET
    memory
        .write(CALLBACK, &[0x6a, 41, 0xff, 0x15, 0x80, 0, 0, 0, 0x40, 0xc3])
        .unwrap();
    memory
}

async fn cpu(memory: &AddressSpace, stack: u32) -> Cpu {
    let mut config = HostedConfig::default();
    config.state.eip = 0x10000;
    config.state.registers.esp = stack;
    Cpu::hosted(memory, config).await.unwrap()
}

fn pending(waiter: impl Future) {
    assert!(pin!(waiter)
        .poll(&mut Context::from_waker(Waker::noop()))
        .is_pending());
}

async fn nested_wait() {
    let memory = process();
    let starts = Rc::new(Cell::new(0));
    let create = async |stack| {
        let cpu = cpu(&memory, stack).await;
        let memory = memory.clone();
        let starts = starts.clone();
        let (send, receive) = oneshot::channel::<u32>();
        let input = RefCell::new(Some(receive));
        let thread = GuestThread::new(cpu, async move |id, call| {
            assert_eq!(id, 7);
            starts.set(starts.get() + 1);
            let esp = call.state.registers.esp;
            let mut bytes = [0; 4];
            memory.read(esp + 4, &mut bytes).unwrap();
            let arg = u32::from_le_bytes(bytes);
            if arg == 40 {
                memory.write(esp - 4, &RESUME.to_le_bytes()).unwrap();
                call.state.registers.esp = esp - 4;
                call.state.eip = CALLBACK;
                call.call_guest().await;
                assert_eq!((call.state.eip, call.state.registers.esp), (RESUME, esp));
                call.state.registers.eax += arg;
            } else {
                let read = input.borrow_mut().take().unwrap();
                call.state.registers.eax = arg + read.await.unwrap();
            }
            call.state.eip = RETURN;
            Ok(())
        });
        (thread, send)
    };
    let (mut first, input) = create(0x8000).await;
    let (mut peer, other) = create(0x9000).await;

    // Both calls spend the same four-instruction allowance.
    assert_eq!(
        first.run_for(4).await.unwrap(),
        ExecutionExit::BudgetExhausted
    );
    assert_eq!(first.cpu().snapshot().instruction_count, 4);
    assert_eq!(starts.get(), 1);
    pending(first.run_for(10));
    let inner = first.cpu().snapshot();
    assert_eq!((inner.eip, inner.registers.esp), (SERVICE, 0x7fec));
    pending(peer.run_for(12));
    other.send(2).unwrap();
    assert_eq!(
        peer.run_for(12).await.unwrap(),
        ExecutionExit::Exception(Exception::InvalidOpcode)
    );
    assert_eq!(peer.cpu().snapshot().registers.eax, 84);
    pending(first.run_for(10));
    assert_eq!(first.cpu().snapshot(), inner);

    // Completing the read publishes its result without retiring a guest RET.
    input.send(1).unwrap();
    assert_eq!(
        first.run_for(0).await.unwrap(),
        ExecutionExit::BudgetExhausted
    );
    let ready = first.cpu().snapshot();
    assert_eq!(
        (ready.eip, ready.registers.eax, ready.instruction_count),
        (RETURN, 42, 4)
    );
    assert_eq!(
        first.run_for(10).await.unwrap(),
        ExecutionExit::Exception(Exception::InvalidOpcode)
    );
    let done = first.cpu().snapshot();
    assert_eq!((done.eip, done.registers.esp), (0x10008, 0x8000));
    assert_eq!((done.registers.eax, done.instruction_count), (83, 8));
    assert_eq!(starts.get(), 4);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn nested_services_resume_once_on_their_own_thread() {
    pollster::block_on(nested_wait());
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn nested_services_resume_once_on_their_own_thread() {
    nested_wait().await;
}
