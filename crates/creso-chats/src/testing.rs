//! A program without a window that runs the chat logic in tests: one thread, and a clock that
//! only moves when a test says so.

pub(crate) mod desk;

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant, SystemTime};

use creso_agents::AgentProfilesConfig;
use creso_chats_client::protocol::{Batch, ForEditor, FromLogic};

use crate::clients::ClientId;
use crate::context::{Background, Cx, Executor, JobHandle, LocalFuture, SendFuture};
use crate::editors::Editors;
use crate::program::{Program, Surroundings};

/// A running program.
pub(crate) struct TestHost {
    program: Program,
    around: Rc<TestThread>,
}

impl TestHost {
    pub(crate) fn new() -> Self {
        Self::with_profiles(None)
    }

    /// A program without an editor.
    pub(crate) fn with_profiles(profiles: Option<AgentProfilesConfig>) -> Self {
        let around = Rc::<TestThread>::default();
        let program = Program::new(Rc::clone(&around) as Rc<dyn Surroundings>);
        program.update(|cx| cx.set_global(Editors::without_editor(profiles)));
        Self { program, around }
    }

    pub(crate) fn update<R>(&self, action: impl FnOnce(&mut Cx<'_>) -> R) -> R {
        self.program.update(action)
    }

    /// The batches for clients since the last call.
    pub(crate) fn take_delivered(&self) -> Vec<(ClientId, Batch)> {
        std::mem::take(&mut self.around.delivered.borrow_mut())
    }

    /// What editors were told or asked since the last call.
    pub(crate) fn take_for_editors(&self) -> Vec<(ClientId, ForEditor)> {
        std::mem::take(&mut self.around.for_editors.borrow_mut())
    }

    /// Runs everything that is ready, without letting time pass.
    pub(crate) fn run_until_parked(&self) {
        while self.around.poll_local() | self.around.schedule.poll() {}
    }

    /// Lets `time` pass and runs every timer that is due, in order.
    pub(crate) fn advance_clock(&self, time: Duration) {
        let end = self.around.schedule.lock().passed + time;
        loop {
            self.run_until_parked();
            let due = {
                let mut state = self.around.schedule.lock();
                let next = state.timers.iter().map(|(at, _)| *at).min();
                let Some(next) = next.filter(|at| *at <= end) else {
                    state.passed = end;
                    break;
                };
                state.passed = next.max(state.passed);
                let (due, later): (Vec<_>, _) =
                    state.timers.drain(..).partition(|(at, _)| *at <= next);
                state.timers = later;
                due
            };
            for (_, waker) in due {
                waker.wake();
            }
        }
    }
}

/// The thread of a test.
#[derive(Default)]
struct TestThread {
    local: RefCell<Vec<Job<LocalFuture>>>,
    schedule: Arc<Schedule>,
    delivered: RefCell<Vec<(ClientId, Batch)>>,
    for_editors: RefCell<Vec<(ClientId, ForEditor)>>,
}

impl TestThread {
    fn poll_local(&self) -> bool {
        let jobs = self.local.take();
        let (jobs, progress) = poll_all(jobs);
        self.local.borrow_mut().extend(jobs);
        progress
    }
}

impl Surroundings for TestThread {
    fn now(&self) -> Instant {
        let state = self.schedule.lock();
        state.start.0 + state.passed
    }

    fn time(&self) -> SystemTime {
        let state = self.schedule.lock();
        state.start.1 + state.passed
    }

    fn executor(&self) -> Executor {
        Executor::new(Arc::clone(&self.schedule))
    }

    fn spawn_local(&self, future: LocalFuture) -> Box<dyn JobHandle> {
        let (job, handle) = Job::new(future);
        self.local.borrow_mut().push(job);
        handle
    }

    fn deliver(&self, client: ClientId, message: FromLogic) {
        match message {
            FromLogic::Changes(batch) => self.delivered.borrow_mut().push((client, batch)),
            FromLogic::Editor(message) => self.for_editors.borrow_mut().push((client, message)),
        }
    }
}

/// Background work and timers. Runs on the thread of the test.
#[derive(Default)]
struct Schedule(Mutex<ScheduleState>);

struct ScheduleState {
    start: (Instant, SystemTime),
    passed: Duration,
    timers: Vec<(Duration, Waker)>,
    jobs: Vec<Job<SendFuture>>,
}

impl Default for ScheduleState {
    fn default() -> Self {
        Self {
            start: (Instant::now(), SystemTime::now()),
            passed: Duration::ZERO,
            timers: Vec::new(),
            jobs: Vec::new(),
        }
    }
}

impl Schedule {
    fn lock(&self) -> MutexGuard<'_, ScheduleState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn poll(&self) -> bool {
        let jobs = std::mem::take(&mut self.lock().jobs);
        let (jobs, progress) = poll_all(jobs);
        self.lock().jobs.extend(jobs);
        progress
    }
}

impl Background for Arc<Schedule> {
    fn spawn(&self, future: SendFuture) -> Box<dyn JobHandle> {
        let (job, handle) = Job::new(future);
        self.lock().jobs.push(job);
        handle
    }

    fn timer(&self, delay: Duration) -> SendFuture {
        let at = self.lock().passed + delay;
        Box::pin(Timer {
            schedule: Self::clone(self),
            at,
        })
    }
}

struct Timer {
    schedule: Arc<Schedule>,
    at: Duration,
}

impl Future for Timer {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut state = self.schedule.lock();
        if self.at <= state.passed {
            return Poll::Ready(());
        }
        state.timers.push((self.at, cx.waker().clone()));
        Poll::Pending
    }
}

struct Job<F> {
    future: F,
    flags: Arc<Flags>,
}

struct Flags {
    woken: AtomicBool,
    cancelled: AtomicBool,
}

impl Wake for Flags {
    fn wake(self: Arc<Self>) {
        self.woken.store(true, Ordering::Release);
    }
}

impl<F> Job<F> {
    fn new(future: F) -> (Self, Box<dyn JobHandle>) {
        let flags = Arc::new(Flags {
            woken: AtomicBool::new(true),
            cancelled: AtomicBool::new(false),
        });
        let handle = Handle(Some(Arc::clone(&flags)));
        (Self { future, flags }, Box::new(handle))
    }
}

/// Polls every woken job once. Returns the jobs that go on, and whether any was woken.
fn poll_all<F: Future<Output = ()> + Unpin>(jobs: Vec<Job<F>>) -> (Vec<Job<F>>, bool) {
    let mut progress = false;
    let mut rest = Vec::with_capacity(jobs.len());
    for mut job in jobs {
        if job.flags.cancelled.load(Ordering::Acquire) {
            continue;
        }
        if job.flags.woken.swap(false, Ordering::AcqRel) {
            progress = true;
            let waker = Waker::from(Arc::clone(&job.flags));
            let polled = Pin::new(&mut job.future).poll(&mut Context::from_waker(&waker));
            if polled.is_ready() {
                continue;
            }
        }
        rest.push(job);
    }
    (rest, progress)
}

struct Handle(Option<Arc<Flags>>);

impl JobHandle for Handle {
    fn detach(mut self: Box<Self>) {
        self.0 = None;
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if let Some(flags) = &self.0 {
            flags.cancelled.store(true, Ordering::Release);
        }
    }
}
