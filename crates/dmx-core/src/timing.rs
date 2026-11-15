//! Helpers for the threads whose timing matters: the output clocks and the
//! network receivers.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Bounds of the spin margin: the time before a deadline when a thread stops
/// sleeping and spins instead.
const MIN_MARGIN: Duration = Duration::from_micros(500);
const MAX_MARGIN: Duration = Duration::from_millis(4);

/// Asks the system to schedule the calling thread promptly. Best effort:
/// failures (for instance missing privileges on Linux) are ignored.
pub fn boost_current_thread() {
    #[cfg(target_os = "macos")]
    // Without this, macOS coalesces the thread's timers and wakes it several
    // milliseconds late.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
    #[cfg(windows)]
    {
        // Process-wide: makes sleeps accurate to about a millisecond instead
        // of the default scheduler tick.
        static TIMER_RESOLUTION: std::sync::Once = std::sync::Once::new();
        TIMER_RESOLUTION.call_once(|| unsafe {
            windows_sys::Win32::Media::timeBeginPeriod(1);
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = thread_priority::set_current_thread_priority(thread_priority::ThreadPriority::Max);
    }
}

/// Waits for deadlines precisely.
///
/// Operating systems wake a sleeping thread late, by an amount that depends on
/// the system (around 1 ms on macOS for short sleeps, often more inside a
/// virtual machine), and later for long sleeps. The clock sleeps in
/// shrinking steps until a margin before the deadline, then spins for the
/// rest. The margin follows the worst lateness seen recently that would have
/// eaten into it, so it stays small (and cheap) where sleeps are accurate.
pub struct Clock {
    margin: Duration,
}

impl Default for Clock {
    fn default() -> Self {
        Clock {
            margin: Duration::from_millis(1),
        }
    }
}

impl Clock {
    /// Waits until `deadline`, or until `running` turns false.
    pub fn sleep_until(&mut self, deadline: Instant, running: &AtomicBool) {
        while running.load(Ordering::Relaxed) {
            let now = Instant::now();
            let left = deadline.saturating_duration_since(now);
            if left.is_zero() {
                break;
            }
            if left > self.margin {
                // Lateness grows with the length of a sleep, so sleep half of
                // what is left each time: the last sleeps are short and
                // accurate. Capped so that a stop request is noticed quickly.
                let wanted = ((left - self.margin) / 2)
                    .clamp(Duration::from_micros(100), Duration::from_millis(50));
                std::thread::sleep(wanted);
                // Each step leaves the margin plus as much again as it
                // sleeps, so only lateness beyond the step's own length eats
                // into the margin.
                let late = now.elapsed().saturating_sub(wanted);
                self.learn(late.saturating_sub(wanted));
            } else {
                std::hint::spin_loop();
            }
        }
    }

    fn learn(&mut self, late: Duration) {
        // Jump up at once to cover a late wake-up, come down slowly.
        let wanted = late + late / 2 + Duration::from_micros(200);
        self.margin = if wanted > self.margin {
            wanted
        } else {
            self.margin - (self.margin - wanted) / 64
        }
        .clamp(MIN_MARGIN, MAX_MARGIN);
    }

    pub fn margin(&self) -> Duration {
        self.margin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn margin_rises_fast_and_falls_slowly() {
        let mut clock = Clock::default();
        clock.learn(Duration::from_millis(2));
        assert_eq!(clock.margin(), Duration::from_micros(3200));
        clock.learn(Duration::from_millis(10));
        assert_eq!(clock.margin(), MAX_MARGIN);
        for _ in 0..10 {
            clock.learn(Duration::ZERO);
        }
        assert!(clock.margin() > Duration::from_millis(3));
        for _ in 0..1000 {
            clock.learn(Duration::ZERO);
        }
        assert_eq!(clock.margin(), MIN_MARGIN);
    }
}
