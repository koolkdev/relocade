//! Runtime decoding continues between block boundaries.

#[path = "interpreter_runs/fetch.rs"]
mod fetch;

use crate::support::{
    machine::{expected, Exit, Image, Step},
    step::{Event, SegmentResolution, TestModule},
};
use relocade_x86::{Segment, SegmentProfile, SegmentRegister};

fn check(module: &TestModule, name: &str, image: &Image, step: Step<'_>) {
    assert_eq!(
        module.observe(&image.input(), 1),
        expected(image, &[step]),
        "{name}"
    );
}

fn execution_boundaries(module: &TestModule) {
    let image = Image::new(&[
        0xb8, 0x78, 0x56, 0x34, 0x12, // MOV EAX,12345678
        0xb4, 0x9a, // MOV AH,9A
        0x0f, 0x1f, 0x44, 0x00, 0x7f, // NOP [EAX+EAX+7F]
        0x89, 0xc1, // MOV ECX,EAX
        0xeb, 0, 0xf1, // JMP to unsupported successor
    ]);
    let mut cpu = image.cpu;
    cpu.registers.eax = 0x1234_9a78;
    cpu.registers.ecx = 0x1234_9a78;
    cpu.eip = 0x1010;
    cpu.instruction_count = 4;
    check(
        module,
        "padding preserves dependent aliases until dispatch and retirement wraps",
        &image,
        Step {
            cpu,
            ram: &[],
            exit: Exit::Dispatch(0x1010),
        },
    );

    let image = Image::new(&[
        0xb8, 0xff, 0xff, 0xff, 0xff, // MOV EAX,FFFFFFFF
        0x83, 0xc0, 1, // ADD EAX,1
        0x0f, 0x92, 0xc1, // SETB CL
        0x72, 0, // JB to fallthrough
    ]);
    let mut cpu = image.cpu;
    cpu.registers.eax = 0;
    cpu.registers.ecx = 0x2222_2201;
    cpu.flags.status_source.kind = 10;
    cpu.flags.status_source.left = u32::MAX;
    cpu.flags.status_source.right = 1;
    cpu.eip = 0x100d;
    cpu.instruction_count = 3;
    check(
        module,
        "lazy arithmetic flags feed later SETcc and branch instructions",
        &image,
        Step {
            cpu,
            ram: &[],
            exit: Exit::Dispatch(cpu.eip),
        },
    );

    for taken in [false, true] {
        let mut image = Image::empty();
        image.cpu.eip = 0x1ff5;
        image.cpu.flags.status_source.kind = 0;
        image.cpu.flags.bytes.zf = u8::from(taken);
        image.map(1, 0x3000, false);
        image.data(0x3ff5, &[0xb8, 42, 0, 0, 0, 0x0f, 0x84, 0, 0x10, 0, 0]);
        let mut cpu = image.cpu;
        cpu.registers.eax = 42;
        cpu.eip = if taken { 0x3000 } else { 0x2000 };
        cpu.instruction_count = 1;
        check(
            module,
            "both conditional outcomes dispatch before fetching an absent successor page",
            &image,
            Step {
                cpu,
                ram: &[],
                exit: Exit::Dispatch(cpu.eip),
            },
        );
    }

    let mut code = vec![0x90; 12_000];
    code.extend_from_slice(&[0xeb, 0]);
    let mut image = Image::new(&code);
    image.map(2, 0x4000, false);
    image.map(3, 0x5000, false);
    let mut cpu = image.cpu;
    cpu.eip = 0x1000 + 12_002;
    cpu.instruction_count = 12_000;
    check(
        module,
        "long straight-line execution reaches its explicit boundary",
        &image,
        Step {
            cpu,
            ram: &[],
            exit: Exit::Dispatch(cpu.eip),
        },
    );

    let image = Image::new(&[
        0xb4, 0x9a, // MOV AH,9A
        0x66, 0x0f, 0x0b, // UD2
        0xb0, 0x77, // Unexecuted MOV AL,77
    ]);
    let mut cpu = image.cpu;
    cpu.registers.eax = 0x1111_9a11;
    cpu.eip = 0x1002;
    cpu.instruction_count = 0;
    check(
        module,
        "UD2 returns its guest fault without retiring or dispatching",
        &image,
        Step {
            cpu,
            ram: &[],
            exit: Exit::InvalidOpcode,
        },
    );
}

#[test]
fn only_near_calls_use_the_hosted_call_dispatch_import() {
    let module = TestModule::interpreter_run_with_profile(SegmentProfile::Flat32);
    let mut image = Image::new(&[
        0xe8, 2, 0, 0, 0, // CALL 1007h
        0xeb, 1,    // JMP 1008h
        0xc3, // RET
    ]);
    image.map(9, 0x8000, true);
    image.cpu.registers.esp = 0x9004;
    image.cpu.instruction_count = 0;

    let mut callee = image.cpu;
    callee.eip = 0x1007;
    callee.registers.esp = 0x9000;
    callee.instruction_count = 1;
    let mut caller = image.cpu;
    caller.eip = 0x1005;
    caller.instruction_count = 2;
    let mut target = caller;
    target.eip = 0x1008;
    target.instruction_count = 3;
    let steps = [
        Step {
            cpu: callee,
            ram: &[(0x8000, &0x1005_u32.to_le_bytes())],
            exit: Exit::DispatchCall(0x1007),
        },
        Step {
            cpu: caller,
            ram: &[],
            exit: Exit::Dispatch(0x1005),
        },
        Step {
            cpu: target,
            ram: &[],
            exit: Exit::Dispatch(0x1008),
        },
    ];
    assert_eq!(
        module.observe(&image.input(), steps.len()),
        expected(&image, &steps)
    );
}

fn repetition_progress(module: &TestModule) {
    for count in [0, 2] {
        let mut image = Image::new(&[0xb8, 42, 0, 0, 0, 0xf3, 0xa4, 0x89, 0xcb, 0xeb, 0, 0xf1]);
        image.cpu.flags.bytes.df = 0;
        image.cpu.registers.ecx = count;
        image.cpu.registers.esi = 0x8000;
        image.cpu.registers.edi = 0x9000;
        image.map(8, 0x5000, false);
        image.map(9, 0x6000, true);
        image.data(0x5000, &[0x11, 0x22]);
        let mut cpu = image.cpu;
        cpu.registers.eax = 42;
        cpu.registers.ebx = 0;
        cpu.registers.ecx = 0;
        cpu.registers.esi += count;
        cpu.registers.edi += count;
        cpu.eip = 0x100b;
        cpu.instruction_count = 3;
        check(
            module,
            "zero and nonzero REP continue through a successor before dispatch",
            &image,
            Step {
                cpu,
                ram: if count == 0 {
                    &[]
                } else {
                    &[(0x6000, &[0x11, 0x22])]
                },
                exit: Exit::Dispatch(cpu.eip),
            },
        );
    }

    let mut image = Image::new(&[0xb8, 42, 0, 0, 0, 0xf3, 0xa4]);
    image.cpu.flags.bytes.df = 0;
    image.cpu.registers.ecx = 2;
    image.cpu.registers.esi = 0x8fff;
    image.cpu.registers.edi = 0xa000;
    image.map(8, 0x5000, false);
    image.map(10, 0x6000, true);
    image.data(0x5fff, &[0x33]);
    let mut cpu = image.cpu;
    cpu.registers.eax = 42;
    cpu.registers.ecx = 1;
    cpu.registers.esi = 0x9000;
    cpu.registers.edi = 0xa001;
    cpu.eip = 0x1005;
    cpu.instruction_count = 0;
    check(
        module,
        "REP fault preserves predecessors and completed elements without dispatch",
        &image,
        Step {
            cpu,
            ram: &[(0x6000, &[0x33])],
            exit: Exit::PageFault {
                address: 0x9000,
                error: 0,
            },
        },
    );
}

fn terminal_segment_load(module: &TestModule) {
    let image = Image::new(&[0xb8, 0x23, 0, 0, 0, 0x8e, 0xd8, 0xf1]);
    let ds = SegmentRegister {
        base: 0x2000,
        ..SegmentRegister::flat_data32(0x23)
    };
    let mut input = image.input();
    input.segment_resolutions.push(SegmentResolution {
        segment: Segment::Ds as u32,
        selector: 0x23,
        values: [
            0,
            0,
            ds.base,
            ds.limit,
            u32::from(ds.selector),
            u32::from(ds.usable),
            u32::from(ds.readable),
            u32::from(ds.writable),
            u32::from(ds.executable),
            u32::from(ds.expand_down),
            u32::from(ds.big),
            0, // This fixture requires no accessed-bit update.
        ],
    });
    let mut cpu = image.cpu;
    cpu.registers.eax = 0x23;
    cpu.segments.ds = ds;
    cpu.eip = 0x1007;
    cpu.instruction_count = 1;
    let mut observation = expected(
        &image,
        &[Step {
            cpu,
            ram: &[],
            exit: Exit::Dispatch(cpu.eip),
        }],
    );
    observation.events.insert(
        0,
        Event::ResolveSegment {
            segment: Segment::Ds as i32,
            selector: 0x23,
        },
    );
    assert_eq!(
        module.observe(&input, 1),
        observation,
        "a segment load dispatches before executing under incompatible flat assumptions"
    );
}

fn segmented_execution() {
    let module = TestModule::interpreter_run_with_profile(SegmentProfile::Segmented16);
    let mut image = Image::new(&[
        0x66, 0xb8, 0x78, 0x56, 0x34, 0x12, 0xb8, 0xcd, 0xab, 0x67, 0x8b, 0x03, 0x8b, 0x07, 0xeb, 0,
    ]);
    image.cpu.segments.cs.big = 0;
    image.cpu.registers.ebx = 0x18000;
    image.map(0x18, 0x5000, false);
    image.map(8, 0x6000, false);
    image.data(0x5000, &[0x11; 2]);
    image.data(0x6000, &[0x22; 2]);
    let mut cpu = image.cpu;
    cpu.registers.eax = 0x1234_2222;
    cpu.eip = 0x1010;
    cpu.instruction_count = 4;
    check(
        module,
        "16-bit code restores operand and address defaults between instructions",
        &image,
        Step {
            cpu,
            ram: &[],
            exit: Exit::Dispatch(cpu.eip),
        },
    );

    let module = TestModule::interpreter_run_with_profile(SegmentProfile::Segmented32);
    let mut image = Image::new(&[0xb8, 42, 0, 0, 0, 0x90]);
    fetch::segmented_code_pages(module);
    fetch::segment_end(module);
    image.cpu.segments.cs.limit = 0x1004;
    let mut cpu = image.cpu;
    cpu.registers.eax = 42;
    cpu.eip = 0x1005;
    cpu.instruction_count = 0;
    check(
        module,
        "the next instruction checks CS after publishing its predecessor",
        &image,
        Step {
            cpu,
            ram: &[],
            exit: Exit::GeneralProtection { error: 0 },
        },
    );
}

#[test]
fn instructions_continue_to_execution_boundaries() {
    let module = TestModule::interpreter_run_with_profile(SegmentProfile::Flat32);
    execution_boundaries(module);
    fetch::check_fetch(module);
    repetition_progress(module);
    terminal_segment_load(module);
    segmented_execution();
}
