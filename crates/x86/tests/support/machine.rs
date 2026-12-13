use relocade_x86::{page_table, CpuState, Exception, ExecutionExit, Registers};

use super::step::{returned, Event, Input, Observation, Snapshot, TestModule};

/// Gives execution fixtures valid mode state while keeping opaque flag sources,
/// inactive fields and padding filled for preservation checks.
pub(crate) fn protected_state(fill: u8) -> CpuState {
    let initialized = CpuState::default();
    let mut cpu = CpuState {
        cr0: initialized.cr0,
        cr4: initialized.cr4,
        segments: initialized.segments,
        ..CpuState::filled(fill)
    };
    cpu.flags.bytes.if_ |= 1;
    cpu.flags.bytes.iopl &= !3;
    cpu.flags.bytes.vm = 0;
    cpu
}

#[derive(Clone)]
pub(crate) struct Image {
    pub(crate) cpu: CpuState,
    pub(crate) guest: Vec<(u32, Vec<u8>)>,
    pub(crate) machine: Vec<(u32, Vec<u8>)>,
    pub(crate) physical_pages: Vec<(u32, u32, bool)>,
}

impl Image {
    pub(crate) fn new(code: &[u8]) -> Self {
        let mut image = Self::empty();
        image.data(0x3000, code);
        image.map(1, 0x3000, false);
        image
    }

    pub(crate) fn empty() -> Self {
        let mut cpu = protected_state(0xa5);
        cpu.registers = Registers {
            eax: 0x1111_1111,
            ecx: 0x2222_2222,
            edx: 0xdead_beef,
            ebx: 0x4444_4444,
            esp: 0x5555_5555,
            ebp: 0x6666_6666,
            esi: 0x7777_7777,
            edi: 0x8888_8888,
        };
        cpu.eip = 0x1000;
        cpu.instruction_count = u64::MAX;
        cpu.flags.bytes.if_ = 1;
        cpu.flags.bytes.iopl = 0;
        Self {
            cpu,
            guest: vec![],
            machine: vec![],
            physical_pages: vec![],
        }
    }

    /// Selects the initial mode while retaining the fixture's registers and
    /// floating-point environment. This does not simulate a guest transition.
    pub(crate) fn initialize_real_mode(&mut self) {
        let initial = CpuState::real_mode();
        self.cpu.cr0 = initial.cr0;
        self.cpu.cr4 = initial.cr4;
        self.cpu.flags.bytes.vm = 0;
        self.cpu.segments = initial.segments;
    }
    pub(crate) fn map(&mut self, page: u32, frame: u32, writable: bool) {
        let offset = page_table::entry_offset(page * page_table::PAGE_BYTES);
        let entry = page_table::encode_entry(frame, writable).expect("page-aligned backing");
        self.machine.push((offset, entry.to_vec()));
        self.physical_pages.push((page, frame, writable));
    }
    pub(crate) fn data(&mut self, offset: u32, bytes: &[u8]) {
        self.guest.push((offset, bytes.to_vec()));
    }
    pub(crate) fn input(&self) -> Input {
        Input {
            guest: self.guest.clone(),
            machine: self.machine.clone(),
            physical_pages: self.physical_pages.clone(),
            observe_guest: true,
            ..Input::new(&self.cpu.to_bytes())
        }
    }

    /// Continues from observed CPU/RAM, retaining the fixture's physical mappings.
    pub(crate) fn continue_from(&mut self, snapshot: &Snapshot) {
        self.cpu = CpuState::from_bytes(snapshot.cpu.as_slice().try_into().unwrap());
        for &(address, byte) in snapshot.guest.as_ref().expect("observe guest RAM") {
            self.data(address, &[byte]);
        }
    }

    /// Expect one exit with the entire CPU record and both memories unchanged.
    #[track_caller]
    pub(crate) fn check_unchanged_exit(&self, module: &TestModule, name: &str, exit: Exit) {
        assert_eq!(
            module.observe(&self.input(), 1),
            expected(
                self,
                &[Step {
                    cpu: self.cpu,
                    ram: &[],
                    exit
                }]
            ),
            "{name}, {}",
            module.entry,
        );
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Exit {
    Interpret,
    Dispatch(u32),
    DispatchCall(u32),
    DivideError,
    BoundRangeExceeded,
    InvalidOpcode,
    FloatingPoint,
    SimdFloatingPoint,
    GeneralProtection { error: u32 },
    StackFault { error: u32 },
    PageFault { address: u32, error: u32 },
    SegmentNotPresent { error: u32 },
    UnsupportedInstruction { eip: u32 },
    Other(ExecutionExit),
}

impl Exit {
    pub(crate) fn from_exit(exit: ExecutionExit) -> Self {
        match exit {
            ExecutionExit::Exception(exception) => match exception {
                Exception::DivideError => Self::DivideError,
                Exception::BoundRangeExceeded => Self::BoundRangeExceeded,
                Exception::InvalidOpcode => Self::InvalidOpcode,
                Exception::FloatingPoint => Self::FloatingPoint,
                Exception::SimdFloatingPoint => Self::SimdFloatingPoint,
                Exception::GeneralProtection { error_code } => {
                    Self::GeneralProtection { error: error_code }
                }
                Exception::StackFault { error_code } => Self::StackFault { error: error_code },
                Exception::PageFault {
                    linear_address,
                    error_code,
                } => Self::PageFault {
                    address: linear_address,
                    error: error_code,
                },
                Exception::SegmentNotPresent { error_code } => {
                    Self::SegmentNotPresent { error: error_code }
                }
            },
            ExecutionExit::UnsupportedInstruction { eip } => Self::UnsupportedInstruction { eip },
            _ => Self::Other(exit),
        }
    }
}
pub(crate) struct Step<'a> {
    pub(crate) cpu: CpuState,
    pub(crate) ram: &'a [(u32, &'a [u8])],
    pub(crate) exit: Exit,
}

pub(crate) fn expected(image: &Image, steps: &[Step<'_>]) -> Observation {
    let mut initial_ram = vec![0; 65536];
    for (offset, bytes) in &image.guest {
        initial_ram[*offset as usize..*offset as usize + bytes.len()].copy_from_slice(bytes);
    }
    let mut ram = initial_ram.clone();
    let mut events = Vec::new();
    for step in steps {
        for &(offset, bytes) in step.ram {
            ram[offset as usize..offset as usize + bytes.len()].copy_from_slice(bytes);
        }
        let snapshot = Snapshot {
            cpu: step.cpu.to_bytes().to_vec(),
            guest: Some(
                initial_ram
                    .iter()
                    .zip(&ram)
                    .enumerate()
                    .filter(|(_, (old, new))| old != new)
                    .map(|(offset, (_, &new))| (offset as u32, new))
                    .collect(),
            ),
        };
        let outcome = match step.exit {
            Exit::Interpret => {
                events.push(Event::Interpret {
                    snapshot: snapshot.clone(),
                });
                ExecutionExit::Host(relocade_x86::HostExit::Return)
            }
            Exit::Dispatch(eip) | Exit::DispatchCall(eip) => {
                assert_eq!(step.cpu.eip, eip);
                let snapshot = snapshot.clone();
                events.push(if matches!(step.exit, Exit::DispatchCall(_)) {
                    Event::DispatchCall { snapshot }
                } else {
                    Event::Dispatch { snapshot }
                });
                ExecutionExit::Host(relocade_x86::HostExit::Return)
            }
            Exit::DivideError => ExecutionExit::Exception(Exception::DivideError),
            Exit::BoundRangeExceeded => ExecutionExit::Exception(Exception::BoundRangeExceeded),
            Exit::InvalidOpcode => ExecutionExit::Exception(Exception::InvalidOpcode),
            Exit::FloatingPoint => ExecutionExit::Exception(Exception::FloatingPoint),
            Exit::SimdFloatingPoint => ExecutionExit::Exception(Exception::SimdFloatingPoint),
            Exit::GeneralProtection { error } => {
                ExecutionExit::Exception(Exception::GeneralProtection { error_code: error })
            }
            Exit::StackFault { error } => {
                ExecutionExit::Exception(Exception::StackFault { error_code: error })
            }
            Exit::SegmentNotPresent { error } => {
                ExecutionExit::Exception(Exception::SegmentNotPresent { error_code: error })
            }
            Exit::PageFault { address, error } => ExecutionExit::Exception(Exception::PageFault {
                linear_address: address,
                error_code: error,
            }),
            Exit::UnsupportedInstruction { eip } => ExecutionExit::UnsupportedInstruction { eip },
            Exit::Other(exit) => exit,
        };
        events.push(Event::Return {
            outcome: returned(outcome),
            snapshot,
        });
    }
    Observation {
        events,
        guest_unchanged: ram == initial_ram,
        machine_unchanged: true,
    }
}

/// Uses the authored completed states at STEP returns, preserving device events
/// and faults. Only expectations are adapted; observed entry events stay exact.
pub(crate) fn step_returns(expected: Observation) -> Observation {
    let mut source = expected.events.into_iter();
    let mut events = Vec::new();
    while let Some(event) = source.next() {
        if let Event::Dispatch { snapshot } | Event::DispatchCall { snapshot } = event {
            let Some(Event::Return {
                snapshot: returned_state,
                ..
            }) = source.next()
            else {
                panic!("expected dispatch must have its return boundary");
            };
            assert_eq!(snapshot, returned_state);
            events.push(Event::Return {
                outcome: returned(ExecutionExit::StepComplete),
                snapshot,
            });
        } else {
            events.push(event);
        }
    }
    Observation { events, ..expected }
}

pub(crate) fn expected_steps(image: &Image, steps: &[Step<'_>]) -> Observation {
    step_returns(expected(image, steps))
}

impl TestModule {
    /// Selects the expected success boundary for a direct entry. Linked fallback
    /// tests use step_returns explicitly, since their native path may still dispatch.
    pub(crate) fn expected(&self, expected: Observation) -> Observation {
        if self.entry == "step" {
            step_returns(expected)
        } else {
            expected
        }
    }
}

pub(crate) fn check(module: &TestModule, name: &str, image: &Image, steps: &[Step<'_>]) {
    assert_eq!(
        module.observe(&image.input(), steps.len()),
        if module.entry == "step" {
            expected_steps(image, steps)
        } else {
            expected(image, steps)
        },
        "{name}, {}",
        module.entry
    );
}
