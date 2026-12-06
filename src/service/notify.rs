//! How a background job tells the frame loop that it has something to draw.
//!
//! The service layer draws nothing and knows no windowing toolkit: a job that ends, or a socket
//! that receives, calls the [`Notify`] it was given, which the host made to ask egui for a frame.

use std::sync::Arc;
use std::time::Duration;

/// A call that wakes the frame loop, from any thread. Cheap to clone.
#[derive(Clone)]
pub struct Notify(Arc<dyn Fn() + Send + Sync>, Option<WakeAfter>);

type WakeAfter = Arc<dyn Fn(Duration) + Send + Sync>;

impl Notify {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(wake), None)
    }

    /// A call that can also ask for the frame to come no later than `delay` from now.
    pub fn paced(
        wake: impl Fn() + Send + Sync + 'static,
        wake_after: impl Fn(Duration) + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(wake), Some(Arc::new(wake_after)))
    }

    pub fn notify(&self) {
        (self.0)();
    }

    /// Wakes the frame loop within `delay`, or at once where this call cannot wait.
    pub fn notify_after(&self, delay: Duration) {
        match &self.1 {
            Some(wake_after) => wake_after(delay),
            None => self.notify(),
        }
    }
}

#[cfg(test)]
pub(crate) mod counting {
    use super::Notify;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A [`Notify`] and the number of times it has been called.
    pub(crate) fn counter() -> (Notify, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let notify = Notify::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        (notify, calls)
    }
}

#[cfg(test)]
mod pacing_tests {
    use super::Notify;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    #[test]
    fn a_paced_notify_asks_for_a_frame_within_the_delay_and_a_plain_one_wakes_at_once() {
        let asked = Arc::new(AtomicU64::new(0));
        let sink = Arc::clone(&asked);
        let paced = Notify::paced(
            || {},
            move |delay| {
                sink.store(delay.as_millis() as u64, Ordering::SeqCst);
            },
        );
        paced.notify_after(Duration::from_millis(200));
        assert_eq!(asked.load(Ordering::SeqCst), 200);

        let (plain, calls) = super::counting::counter();
        plain.notify_after(Duration::from_secs(1));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
