//! Lets the exit path stop the monitor thread and wait until it has finished.
//!
//! The monitor thread owns the GPU handles, so only it can hand the fans back to
//! automatic control. The process must not end before that has happened.

use parking_lot::Mutex;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

/// App side: asks the monitor thread to stop and waits for it.
pub struct MonitorStopper {
    stop: Sender<()>,
    done: Mutex<Option<Receiver<()>>>,
}

/// Monitor thread side. Nothing is ever sent on `_done`: dropping the token is what
/// tells the app that the thread has ended, whether it returned or panicked.
pub struct StopToken {
    stop:  Receiver<()>,
    _done: Sender<()>,
}

pub fn stop_pair() -> (MonitorStopper, StopToken) {
    let (stop_tx, stop_rx) = channel();
    let (done_tx, done_rx) = channel();
    (
        MonitorStopper { stop: stop_tx, done: Mutex::new(Some(done_rx)) },
        StopToken { stop: stop_rx, _done: done_tx },
    )
}

impl MonitorStopper {
    /// Returns false if the thread was still running after `timeout`.
    /// Only the first call waits; later calls return true immediately.
    pub fn stop_and_wait(&self, timeout: Duration) -> bool {
        let Some(done) = self.done.lock().take() else { return true };
        let _ = self.stop.send(());
        !matches!(done.recv_timeout(timeout), Err(RecvTimeoutError::Timeout))
    }
}

impl StopToken {
    /// Sleeps for `tick`, or returns true early when the app is exiting.
    pub fn stopped_within(&self, tick: Duration) -> bool {
        !matches!(self.stop.recv_timeout(tick), Err(RecvTimeoutError::Timeout))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Instant;

    /// Stands in for `Monitor`, which releases the fans when dropped.
    /// The delay makes a stopper that does not wait for the drop fail the test.
    struct FakeMonitor(Arc<AtomicBool>);

    impl Drop for FakeMonitor {
        fn drop(&mut self) {
            std::thread::sleep(Duration::from_millis(100));
            self.0.store(true, Ordering::SeqCst);
        }
    }

    const LONG: Duration = Duration::from_secs(30);

    #[test]
    fn waits_until_the_monitor_has_been_dropped() {
        let (stopper, token) = stop_pair();
        let released = Arc::new(AtomicBool::new(false));
        let flag = released.clone();
        std::thread::spawn(move || {
            let _monitor = FakeMonitor(flag);
            while !token.stopped_within(LONG) {}
        });

        let start = Instant::now();
        assert!(stopper.stop_and_wait(LONG));
        assert!(released.load(Ordering::SeqCst));
        assert!(start.elapsed() < LONG, "stop request did not cut the tick short");
    }

    #[test]
    fn a_panicking_monitor_thread_still_releases() {
        let (stopper, token) = stop_pair();
        let released = Arc::new(AtomicBool::new(false));
        let flag = released.clone();
        std::thread::spawn(move || {
            let _monitor = FakeMonitor(flag);
            if !token.stopped_within(Duration::from_millis(1)) {
                panic!("expected by this test");
            }
        });

        // The thread may already be gone here, or end because of the stop request.
        assert!(stopper.stop_and_wait(LONG));
        assert!(released.load(Ordering::SeqCst));
    }

    #[test]
    fn gives_up_after_the_timeout_and_waits_only_once() {
        let (stopper, token) = stop_pair();
        // `token` stays alive, like a monitor thread stuck in a driver call.
        assert!(!stopper.stop_and_wait(Duration::from_millis(50)));

        let start = Instant::now();
        assert!(stopper.stop_and_wait(LONG));
        assert!(start.elapsed() < LONG);
        drop(token);
    }

    #[test]
    fn tick_runs_its_full_length_without_a_stop_request() {
        let (_stopper, token) = stop_pair();
        let start = Instant::now();
        assert!(!token.stopped_within(Duration::from_millis(50)));
        assert!(start.elapsed() >= Duration::from_millis(50));
    }
}
