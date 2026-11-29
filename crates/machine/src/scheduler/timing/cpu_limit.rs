//! Limits retired instructions per host second.

use crate::{Clock, Sleep, TickRate, Timestamp};
use std::{
    future::Future,
    num::NonZeroU64,
    pin::Pin,
    task::{ready, Context, Poll},
    time::Duration,
};

const MAX_LAG: Duration = Duration::from_millis(20);

pub(super) struct CpuLimit {
    rate: TickRate,
    burst: u64,
    pacing: Option<Pacing>,
    wait: Option<Sleep>,
}

struct Pacing {
    first_retired: Timestamp,
    host_start: Timestamp,
    burst_start: u64,
}

impl CpuLimit {
    pub(super) fn new(rate: NonZeroU64) -> Self {
        let rate = TickRate::new(rate);
        // Amortize host timer waits across four milliseconds of CPU work.
        let burst = rate
            .deadline_after(Timestamp::from_ticks(0), Duration::from_millis(4))
            .ticks();
        Self {
            rate,
            burst,
            pacing: None,
            wait: None,
        }
    }

    /// Returns the number of instructions left before the next throughput check.
    pub(super) fn poll(&mut self, host: &Clock, retired: u64, cx: &mut Context<'_>) -> Poll<u64> {
        let count = Timestamp::from_ticks(retired);
        let pacing = self.pacing.get_or_insert_with(|| Pacing {
            first_retired: count,
            host_start: host.now(),
            burst_start: retired,
        });
        let used = retired.wrapping_sub(pacing.burst_start);
        if used < self.burst {
            return Poll::Ready(self.burst - used);
        }

        // Charge cumulative retirement so timer jitter and deadline rounding
        // do not reduce throughput on every burst.
        let elapsed = self.rate.duration_between_ceil(pacing.first_retired, count);
        let end = host.deadline_after(pacing.host_start, elapsed);
        let mut now = host.now();
        if now < end {
            let wait = self.wait.get_or_insert_with(|| host.sleep_until(end));
            ready!(Pin::new(wait).poll(cx));
            now = host.now();
        }
        if host.duration_between(end, now) > MAX_LAG {
            // A long stall starts a new schedule without banking CPU time.
            pacing.first_retired = count;
            pacing.host_start = now;
        }
        self.wait = None;
        pacing.burst_start = retired;
        Poll::Ready(self.burst)
    }
}
