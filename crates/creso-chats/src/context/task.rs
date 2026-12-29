//! Work that runs outside the call that started it.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

/// Work for the thread that owns the state.
pub type LocalFuture = Pin<Box<dyn Future<Output = ()>>>;

/// Work for any thread.
pub type SendFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Started work. Dropping the handle stops the work at its next pause.
pub trait JobHandle {
    /// Lets the work run to its end without a handle.
    fn detach(self: Box<Self>);
}

/// Runs work off the thread that owns the state, and keeps time.
pub trait Background: Send + Sync {
    fn spawn(&self, future: SendFuture) -> Box<dyn JobHandle>;
    fn timer(&self, delay: Duration) -> SendFuture;
}

/// Starts background work and timers.
#[derive(Clone)]
pub struct Executor(Arc<dyn Background>);

impl std::fmt::Debug for Executor {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Executor").finish_non_exhaustive()
    }
}

impl Executor {
    pub fn new(background: impl Background + 'static) -> Self {
        Self(Arc::new(background))
    }

    /// Starts `work` in the background. It ends when the task is dropped.
    pub fn spawn<R: Send + 'static>(
        &self,
        work: impl Future<Output = R> + Send + 'static,
    ) -> Task<R> {
        Task::start(work, |future| self.0.spawn(Box::pin(future)))
    }

    /// Resolves after `delay`.
    pub fn timer(&self, delay: Duration) -> SendFuture {
        self.0.timer(delay)
    }
}

/// The result of started work, to be awaited. Dropping the task stops the work.
#[must_use = "dropping a task stops its work; use `detach` to let it run"]
pub struct Task<R> {
    outcome: Arc<Mutex<Outcome<R>>>,
    job: Option<Box<dyn JobHandle>>,
}

struct Outcome<R> {
    result: Option<R>,
    waiting: Option<Waker>,
}

impl<R> std::fmt::Debug for Task<R> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Task").finish_non_exhaustive()
    }
}

impl<R> Task<R> {
    /// A task that has its result already.
    pub fn ready(result: R) -> Self {
        Self {
            outcome: Outcome::new(Some(result)),
            job: None,
        }
    }

    /// Lets the work run to its end without waiting for its result.
    pub fn detach(self) {
        if let Some(job) = self.job {
            job.detach();
        }
    }
}

impl<R: 'static> Task<R> {
    /// Hands `work` to `spawn` and keeps its result.
    pub(super) fn start<W: Future<Output = R> + 'static>(
        work: W,
        spawn: impl FnOnce(Work<W>) -> Box<dyn JobHandle>,
    ) -> Self {
        let outcome = Outcome::new(None);
        let job = spawn(Work {
            work: Box::pin(work),
            outcome: Arc::clone(&outcome),
        });
        Self {
            outcome,
            job: Some(job),
        }
    }
}

impl<R> Future for Task<R> {
    type Output = R;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<R> {
        let mut outcome = self.outcome.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(result) = outcome.result.take() {
            return Poll::Ready(result);
        }
        outcome.waiting = Some(cx.waker().clone());
        Poll::Pending
    }
}

impl<R> Outcome<R> {
    fn new(result: Option<R>) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            result,
            waiting: None,
        }))
    }
}

/// Work that leaves its result for a [`Task`].
pub(super) struct Work<W: Future> {
    work: Pin<Box<W>>,
    outcome: Arc<Mutex<Outcome<W::Output>>>,
}

impl<W: Future> Future for Work<W> {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let Poll::Ready(result) = self.work.as_mut().poll(cx) else {
            return Poll::Pending;
        };
        let waiting = {
            let mut outcome = self.outcome.lock().unwrap_or_else(PoisonError::into_inner);
            outcome.result = Some(result);
            outcome.waiting.take()
        };
        if let Some(waiting) = waiting {
            waiting.wake();
        }
        Poll::Ready(())
    }
}
