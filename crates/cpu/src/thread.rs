//! Drive native async services at guest execution boundaries.

use crate::{Cpu, Result as CpuResult};
use futures_channel::oneshot;
use relocade_x86::{CpuState, Exception, ExecutionExit, HostExit};
use std::{
    cell::Cell,
    future::{poll_fn, Future},
    pin::Pin,
    rc::Rc,
    task::{Context, Poll},
};

type Invocation = Pin<Box<dyn Future<Output = (CpuState, Result<(), Exception>)>>>;

/// A service's stopped guest state. Prepare arguments and the return frame in
/// the platform ABI, then await [`Self::call_guest`]. The service can keep
/// ordinary Rust locals and borrows across both host and guest waits.
pub struct ServiceContext {
    /// Published on guest entry and service completion. A callback replaces
    /// this image with the live state at its resume address.
    pub state: CpuState,
    request: Rc<Cell<Option<Callback>>>,
}

struct Callback {
    entry: CpuState,
    returned: oneshot::Sender<CpuState>,
}

impl ServiceContext {
    /// Run the prepared guest frame until it reaches a [`HostExit::Resume`]
    /// address. A callback can itself invoke another service. The caller
    /// owns stack layout and cleanup for its calling convention.
    pub async fn call_guest(&mut self) {
        let (returned, result) = oneshot::channel();
        self.request.set(Some(Callback {
            entry: self.state,
            returned,
        }));
        self.state = result.await.expect("caller retained until guest return");
    }
}

struct Suspended {
    caller: Invocation,
    returned: oneshot::Sender<CpuState>,
}

/// One CPU and its pending Rust invocations. The host chooses which thread
/// to poll and supplies the instruction allowance for each run.
pub struct GuestThread {
    cpu: Cpu,
    start: Box<dyn Fn(u32, ServiceContext) -> Invocation>,
    active: Option<Invocation>,
    suspended: Vec<Suspended>,
    request: Rc<Cell<Option<Callback>>>,
}

impl GuestThread {
    /// Dispatch service IDs with an ordinary async Rust function. The handler
    /// supplies the continuation and register results on success. Leaving EIP
    /// at the service address invokes it again. Returning an exception
    /// publishes the supplied fault position and returns control to the host.
    pub fn new(
        cpu: Cpu,
        handler: impl AsyncFn(u32, &mut ServiceContext) -> Result<(), Exception> + 'static,
    ) -> Self {
        let handler = Rc::new(handler);
        let start = move |id, mut call: ServiceContext| -> Invocation {
            // The future owns the handler and context it borrows while pending.
            let handler = handler.clone();
            Box::pin(async move {
                let result = handler(id, &mut call).await;
                (call.state, result)
            })
        };
        Self {
            cpu,
            start: Box::new(start),
            active: None,
            suspended: Vec::new(),
            request: Rc::default(),
        }
    }

    /// Inspect the last published state or obtain the execution interrupt handle.
    pub fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    /// Run until the CPU exits, awaiting services as needed. Dropping this
    /// waiter preserves pending work. A new waiter polls it with its own waker.
    /// A zero allowance lets pending services complete without running guest
    /// instructions. Nested guest execution spends the same allowance.
    pub async fn run_for(&mut self, allowance: u32) -> CpuResult<ExecutionExit> {
        let start = self.cpu.instruction_count();
        let mut remaining = allowance;
        loop {
            if self.active.is_some() {
                if let Some(fault) = poll_fn(|cx| self.poll_service(cx)).await? {
                    return Ok(ExecutionExit::Exception(fault));
                }
                let retired = self.cpu.instruction_count().wrapping_sub(start);
                remaining = u64::from(allowance).saturating_sub(retired) as u32;
            }

            let exit = self.cpu.run_for(remaining);
            match exit {
                ExecutionExit::Host(HostExit::Call { service_id }) => {
                    let call = ServiceContext {
                        state: self.cpu.snapshot(),
                        request: self.request.clone(),
                    };
                    self.active = Some((self.start)(service_id, call));
                }
                ExecutionExit::Host(HostExit::Resume) => {
                    let Some(frame) = self.suspended.pop() else {
                        return Ok(exit);
                    };
                    let _ = frame.returned.send(self.cpu.snapshot());
                    self.active = Some(frame.caller);
                }
                _ => return Ok(exit),
            }
        }
    }

    /// Redirect a stopped guest and abandon its entire chain of services.
    /// Supply a continuation that no longer needs the old frames. Rejected
    /// state leaves the pending future and suspended callers intact.
    pub fn cancel_services(&mut self, next: &CpuState) -> CpuResult<()> {
        self.cpu.restore(next)?;
        self.release_services();
        Ok(())
    }

    fn release_services(&mut self) {
        self.active.take();
        // Unwind innermost first. Each caller drops its receiver before
        // its matching sender, so cancellation cannot wake a parked call.
        while self.suspended.pop().is_some() {}
    }

    fn poll_service(&mut self, cx: &mut Context<'_>) -> Poll<CpuResult<Option<Exception>>> {
        let mut service = self.active.take().expect("active service");
        let result = service.as_mut().poll(cx);
        // A select can drop a callback before this poll finishes.
        let request = self.request.take().filter(|r| !r.returned.is_canceled());
        match result {
            Poll::Ready((state, outcome)) => {
                self.cpu.restore(&state)?;
                Poll::Ready(Ok(outcome.err()))
            }
            Poll::Pending => {
                let Some(callback) = request else {
                    self.active = Some(service);
                    return Poll::Pending;
                };
                self.cpu.restore(&callback.entry)?;
                self.suspended.push(Suspended {
                    caller: service,
                    returned: callback.returned,
                });
                Poll::Ready(Ok(None))
            }
        }
    }
}

impl Drop for GuestThread {
    fn drop(&mut self) {
        self.release_services();
    }
}
