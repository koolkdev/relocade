use super::{collected_count, cpu, target};
use crate::{
    real_mode_interrupt::{write_vector, Interrupts},
    DispatchEntry, FarPointer,
};
use relocade_x86::{Compiler, ExecutionExit, ExecutionProfile};

async fn software_interrupts() {
    let code = [0xcd, 0x21]; // INT 21h
    let compiled = Compiler::new(ExecutionProfile::Real16)
        .with_instruction_budgets(true)
        .compile_block(0x100, &code, 1)
        .unwrap();
    for caller in [None, Some(&compiled)] {
        let mut cpu = cpu().await;
        let memory = cpu.memory();
        let state = cpu.cpu_state();
        state.set_sp(0x800);
        memory.view().write(0x100, &code).unwrap();
        // Two handler addresses share the same IRET byte.
        let first = FarPointer::from_packed(0x0010_0200);
        let second = FarPointer::from_packed(0x0020_0100);
        memory.view().write(first.address(), &[0xcf]).unwrap();
        let hooked = target(0x400);
        let mut interrupts = Interrupts::new(&mut cpu);
        interrupts.register_interrupt(0x21, hooked, async |ctx| ctx.cpu.set_ax(42));
        interrupts.install().await.unwrap();
        if let Some(caller) = caller {
            cpu.install_module(
                &caller.bytes,
                &[DispatchEntry {
                    key: 0x100,
                    export: &caller.entry,
                }],
            )
            .await
            .unwrap();
        }

        write_vector(&mut memory.view(), 0x21, first);
        assert_eq!(cpu.step(), ExecutionExit::StepComplete); // INT
        assert_eq!(cpu.step(), ExecutionExit::StepComplete); // IRET
        assert_eq!(collected_count(&mut cpu, first), 0);

        for handler in [first, second, hooked] {
            write_vector(&mut memory.view(), 0x21, handler);
            state.set_eip(0x100);
            state.set_instruction_target(Some(state.instruction_count() + 2));
            assert_eq!(cpu.run().await, ExecutionExit::BudgetExhausted);
            assert_eq!((state.eip(), state.sp()), (0x102, 0x800));
        }
        assert_eq!(collected_count(&mut cpu, first), 1);
        assert_eq!(collected_count(&mut cpu, second), 1);
        assert_eq!(collected_count(&mut cpu, hooked), 0);
        assert_eq!(state.ax(), 42);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn software_interrupts_profile_the_current_guest_handler() {
    pollster::block_on(software_interrupts());
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn software_interrupts_profile_the_current_guest_handler() {
    software_interrupts().await;
}
