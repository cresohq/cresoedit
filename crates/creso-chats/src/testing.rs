//! A program without a window that runs the chat logic in tests: one thread, and a clock that
//! only moves when a test says so.

use std::any::{Any, TypeId, type_name};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant, SystemTime};

use creso_agents::AgentProfilesConfig;
use creso_chats_client::protocol::Batch;

use crate::clients::ClientId;
use crate::context::{
    AsyncCx, AsyncHost, Background, Cx, Executor, Holds, Host, JobHandle, LocalFuture, ReadHost,
    Reads, SendFuture,
};
use crate::host::{Editor, ReadEditor};

/// A running program without an editor.
pub(crate) struct TestHost(Rc<World>);

impl TestHost {
    pub(crate) fn new() -> Self {
        Self::with_profiles(None)
    }

    pub(crate) fn with_profiles(profiles: Option<AgentProfilesConfig>) -> Self {
        Self(Rc::new_cyclic(|world| {
            let schedule = Arc::<Schedule>::default();
            World {
                program: RefCell::new(Program {
                    states: HashMap::new(),
                    deferred: VecDeque::new(),
                    profiles,
                    delivered: Vec::new(),
                    schedule: Arc::clone(&schedule),
                    world: Weak::clone(world),
                }),
                local: RefCell::default(),
                schedule,
            }
        }))
    }

    pub(crate) fn update<R>(&self, action: impl FnOnce(&mut Cx<'_>) -> R) -> R {
        self.0.update(action)
    }

    /// The batches for clients since the last call.
    pub(crate) fn take_delivered(&self) -> Vec<(ClientId, Batch)> {
        std::mem::take(&mut self.0.program.borrow_mut().delivered)
    }

    /// Runs everything that is ready, without letting time pass.
    pub(crate) fn run_until_parked(&self) {
        while self.0.poll_local() | self.0.schedule.poll() {}
    }

    /// Lets `time` pass and runs every timer that is due, in order.
    pub(crate) fn advance_clock(&self, time: Duration) {
        let end = self.0.schedule.lock().passed + time;
        loop {
            self.run_until_parked();
            let due = {
                let mut state = self.0.schedule.lock();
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

struct World {
    program: RefCell<Program>,
    local: RefCell<Vec<Job<LocalFuture>>>,
    schedule: Arc<Schedule>,
}

impl World {
    fn update<R>(&self, action: impl FnOnce(&mut Cx<'_>) -> R) -> R {
        let mut program = self.program.borrow_mut();
        let result = action(&mut *program);
        while let Some(action) = program.deferred.pop_front() {
            action(&mut *program);
        }
        result
    }

    fn poll_local(&self) -> bool {
        let jobs = self.local.take();
        let (jobs, progress) = poll_all(jobs);
        self.local.borrow_mut().extend(jobs);
        progress
    }
}

type Action = Box<dyn FnOnce(&mut Cx<'_>)>;

/// The state of the program, and its context.
struct Program {
    states: HashMap<TypeId, Box<dyn Any>>,
    deferred: VecDeque<Action>,
    profiles: Option<AgentProfilesConfig>,
    delivered: Vec<(ClientId, Batch)>,
    schedule: Arc<Schedule>,
    world: Weak<World>,
}

impl ReadEditor for Program {
    fn profiles(&self) -> Option<&AgentProfilesConfig> {
        self.profiles.as_ref()
    }
}

impl Editor for Program {
    fn save_profiles(&mut self, profiles: AgentProfilesConfig) {
        self.profiles = Some(profiles);
    }

    fn deliver(&mut self, client: ClientId, batch: Batch) {
        self.delivered.push((client, batch));
    }
}

impl<T: 'static> Reads<T> for Program {
    fn has_state(&self) -> bool {
        self.states.contains_key(&TypeId::of::<T>())
    }

    fn try_state(&self) -> Option<&T> {
        self.states.get(&TypeId::of::<T>())?.downcast_ref()
    }

    fn state(&self) -> &T {
        let state = self.try_state();
        state.unwrap_or_else(|| missing::<T>())
    }
}

impl<T: 'static> Holds<T> for Program {
    fn state_mut(&mut self) -> &mut T {
        let state = self.states.get_mut(&TypeId::of::<T>());
        let state = state.and_then(|state| state.downcast_mut());
        state.unwrap_or_else(|| missing::<T>())
    }

    fn put_state(&mut self, state: T) {
        self.states.insert(TypeId::of::<T>(), Box::new(state));
    }

    fn update_state(&mut self, change: &mut dyn FnMut(&mut T, &mut Cx<'_>)) {
        let state = self.states.remove(&TypeId::of::<T>());
        let mut state = state
            .and_then(|state| state.downcast::<T>().ok())
            .unwrap_or_else(|| missing::<T>());
        change(&mut state, self);
        self.states.insert(TypeId::of::<T>(), state);
    }
}

#[expect(clippy::panic, reason = "a test that uses a missing state is wrong")]
fn missing<T>() -> ! {
    panic!("no state of type {}", type_name::<T>())
}

impl ReadHost for Program {
    fn now(&self) -> Instant {
        let state = self.schedule.lock();
        state.start.0 + state.passed
    }

    fn time(&self) -> SystemTime {
        let state = self.schedule.lock();
        state.start.1 + state.passed
    }

    fn background_executor(&self) -> Executor {
        Executor::new(Arc::clone(&self.schedule))
    }

    fn spawn_local(&self, future: LocalFuture) -> Box<dyn JobHandle> {
        let (job, handle) = Job::new(future);
        if let Some(world) = self.world.upgrade() {
            world.local.borrow_mut().push(job);
        }
        handle
    }

    fn to_async(&self) -> AsyncCx {
        let host = Rc::new(Later(Weak::clone(&self.world)));
        AsyncCx::new(host, ReadHost::background_executor(self))
    }
}

impl Host for Program {
    fn defer_boxed(&mut self, action: Action) {
        self.deferred.push_back(action);
    }
}

struct Later(Weak<World>);

impl AsyncHost for Later {
    fn update(&self, action: &mut dyn FnMut(&mut Cx<'_>)) {
        if let Some(world) = self.0.upgrade() {
            world.update(action);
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
