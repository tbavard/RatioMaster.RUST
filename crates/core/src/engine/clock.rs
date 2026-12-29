//! Time as seen by a session: the system clock, or a manual one in tests.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use tokio::sync::oneshot;
use tokio::time::Instant;

pub trait Clock: Send + Sync + 'static {
    /// Time elapsed since an arbitrary origin.
    fn now(&self) -> Duration;

    /// Completes once `now()` reaches `deadline`.
    fn sleep_until(&self, deadline: Duration) -> BoxFuture<'static, ()>;
}

pub struct SystemClock {
    origin: Instant,
}

impl Default for SystemClock {
    fn default() -> Self {
        Self { origin: Instant::now() }
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }

    fn sleep_until(&self, deadline: Duration) -> BoxFuture<'static, ()> {
        Box::pin(tokio::time::sleep_until(self.origin + deadline))
    }
}

/// A clock that only moves when told to; sleepers whose deadline is reached wake up.
#[derive(Clone, Default)]
pub struct ManualClock {
    inner: Arc<Mutex<ManualState>>,
}

#[derive(Default)]
struct ManualState {
    now: Duration,
    sleepers: Vec<(Duration, oneshot::Sender<()>)>,
}

impl ManualClock {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn advance(&self, by: Duration) {
        let mut state = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.now += by;
        let now = state.now;
        let (due, waiting): (Vec<_>, Vec<_>) = state.sleepers.drain(..).partition(|(deadline, _)| *deadline <= now);
        state.sleepers = waiting;
        drop(state);
        for (_, sender) in due {
            let _ = sender.send(());
        }
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).now
    }

    fn sleep_until(&self, deadline: Duration) -> BoxFuture<'static, ()> {
        let mut state = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if deadline <= state.now {
            return Box::pin(async {});
        }
        let (sender, receiver) = oneshot::channel();
        state.sleepers.push((deadline, sender));
        Box::pin(async move {
            let _ = receiver.await;
        })
    }
}

/// Fires every second on a fixed schedule; missed ticks are merged into one, like .NET's PeriodicTimer.
pub struct Ticker {
    clock: Arc<dyn Clock>,
    period: Duration,
    next: Duration,
}

impl Ticker {
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>, period: Duration) -> Self {
        let next = clock.now() + period;
        Self { clock, period, next }
    }

    pub async fn tick(&mut self) {
        self.clock.sleep_until(self.next).await;
        let now = self.clock.now();
        while self.next <= now {
            self.next += self.period;
        }
    }
}
