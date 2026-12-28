use crate::{App, PlatformDispatcher, PlatformScheduler};
use futures::FutureExt as _;
use gpui_scheduler::{Scheduler, SystemTime};
use gpui_util::TryFutureExt;
use std::{future::Future, sync::Arc, time::Duration};

pub use gpui_scheduler::{
    DedicatedBuilder, DedicatedExecutor, FallibleTask, Instant,
    LocalExecutor as SchedulerLocalExecutor, Priority, Task, Timer,
};

/// A pointer to the executor that is currently running,
/// for spawning background tasks.
#[derive(Clone)]
pub struct BackgroundExecutor {
    inner: gpui_scheduler::BackgroundExecutor,
    dispatcher: Arc<dyn PlatformDispatcher>,
}

/// A pointer to the executor that is currently running,
/// for spawning tasks on the main thread.
#[derive(Clone)]
pub struct ForegroundExecutor {
    inner: gpui_scheduler::LocalExecutor,
    dispatcher: Arc<dyn PlatformDispatcher>,
    // CresoEdit patch: see `fast::misc::overdue_tasks`.
    overdue_tasks: Option<Arc<crate::fast::misc::overdue_tasks::OverdueTasks>>,
    #[cfg(feature = "profiler")]
    foreground_runnables: Option<crate::profiler::journal::ForegroundRunnableCounter>,
}

/// A thread-safe handle for spawning `Send` futures on the main thread.
#[derive(Clone)]
pub struct SendForegroundExecutor {
    inner: gpui_scheduler::SendLocalExecutor,
}

impl SendForegroundExecutor {
    /// Enqueues a future to run on the main thread, even when submitted from another thread.
    #[track_caller]
    pub fn spawn<R>(&self, future: impl Future<Output = R> + Send + 'static) -> Task<R>
    where
        R: Send + 'static,
    {
        self.inner.spawn(future)
    }
}

/// Extension trait for `Task<Result<T, E>>` that adds `detach_and_log_err` with an `&App` context.
///
/// This trait is automatically implemented for all `Task<Result<T, E>>` types.
pub trait TaskExt<T, E> {
    /// Run the task to completion in the background and log any errors that occur.
    fn detach_and_log_err(self, cx: &App);
}

impl<T, E> TaskExt<T, E> for Task<Result<T, E>>
where
    T: 'static,
    E: 'static + std::fmt::Display + std::fmt::Debug,
{
    #[track_caller]
    fn detach_and_log_err(self, cx: &App) {
        let location = core::panic::Location::caller();
        cx.foreground_executor()
            .spawn(self.log_tracked_err(*location))
            .detach();
    }
}

impl AsRef<gpui_scheduler::BackgroundExecutor> for BackgroundExecutor {
    fn as_ref(&self) -> &gpui_scheduler::BackgroundExecutor {
        &self.inner
    }
}

impl From<BackgroundExecutor> for gpui_scheduler::BackgroundExecutor {
    fn from(executor: BackgroundExecutor) -> Self {
        executor.inner
    }
}

impl From<&BackgroundExecutor> for gpui_scheduler::BackgroundExecutor {
    fn from(executor: &BackgroundExecutor) -> Self {
        executor.inner.clone()
    }
}

impl BackgroundExecutor {
    #[doc(hidden)]
    #[deprecated(note = "use ForegroundExecutor::background_executor() instead")]
    pub fn new(dispatcher: Arc<dyn PlatformDispatcher>) -> Self {
        ForegroundExecutor::new(dispatcher).background_executor()
    }

    /// Configures work on a dedicated thread, or a simulated session in tests.
    pub fn dedicated(&self) -> DedicatedBuilder {
        self.inner.dedicated()
    }

    /// Starts a dedicated session shared by all tasks spawned on the returned executor.
    /// For a single task or a named thread, use [`Self::dedicated`] instead.
    #[track_caller]
    pub fn dedicated_executor(&self) -> DedicatedExecutor {
        DedicatedExecutor::new(&self.inner)
    }

    /// Clones the background executor for use with libraries that depend on `gpui_scheduler`.
    #[doc(hidden)]
    pub fn scheduler_executor(&self) -> gpui_scheduler::BackgroundExecutor {
        self.into()
    }

    /// Enqueues the given future to be run to completion on a background thread.
    #[track_caller]
    pub fn spawn<R>(&self, future: impl Future<Output = R> + Send + 'static) -> Task<R>
    where
        R: Send + 'static,
    {
        self.inner.spawn(future.boxed())
    }

    /// Returns monotonic time, using the virtual clock in tests.
    pub fn now(&self) -> Instant {
        self.inner.now()
    }

    /// Returns UTC wall-clock time, using the virtual clock in tests.
    pub fn utc_now(&self) -> SystemTime {
        self.inner.utc_now()
    }

    /// The scheduler's clock.
    #[cfg(feature = "profiler")]
    pub(crate) fn clock(&self) -> Arc<dyn gpui_scheduler::Clock> {
        self.inner.scheduler().clock()
    }

    /// Starts a timer now. A zero duration is immediately ready.
    #[track_caller]
    pub fn timer(&self, duration: Duration) -> Timer {
        self.inner.timer(duration)
    }

    #[cfg(any(test, feature = "test-support"))]
    #[track_caller]
    fn test_scheduler(&self) -> &gpui_scheduler::TestScheduler {
        self.inner
            .scheduler()
            .as_test()
            .expect("expected a test executor")
    }

    /// In tests, run an arbitrary number of tasks (determined by the SEED environment variable)
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_random_delay(&self) -> impl Future<Output = ()> + use<> {
        self.test_scheduler().yield_random()
    }

    /// In tests, advance virtual time and run tasks as timers expire.
    #[cfg(any(test, feature = "test-support"))]
    pub fn advance_clock(&self, duration: Duration) {
        self.test_scheduler().advance_clock(duration)
    }

    /// In tests, run one task.
    #[cfg(any(test, feature = "test-support"))]
    pub fn tick(&self) -> bool {
        self.test_scheduler().tick()
    }

    /// In tests, drain runnable tasks without advancing virtual time.
    #[cfg(any(test, feature = "test-support"))]
    pub fn run_until_parked(&self) {
        self.test_scheduler().run();
    }

    /// In tests, prevents `run_until_parked` from panicking if there are outstanding tasks.
    #[cfg(any(test, feature = "test-support"))]
    pub fn allow_parking(&self) {
        self.test_scheduler().allow_parking();

        if std::env::var("GPUI_RUN_UNTIL_PARKED_LOG").ok().as_deref() == Some("1") {
            log::warn!("[gpui::executor] allow_parking: enabled");
        }
    }

    /// Sets the range of ticks to run before timing out in block_on.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_block_on_ticks(&self, range: std::ops::RangeInclusive<usize>) {
        self.test_scheduler().set_timeout_ticks(range);
    }

    /// Undoes the effect of [`Self::allow_parking`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn forbid_parking(&self) {
        self.test_scheduler().forbid_parking();
    }

    /// Override the number of CPUs reported by this executor in tests.
    /// Panics if not called on a test executor.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_num_cpus(&self, count: usize) {
        self.dispatcher
            .as_test()
            .expect("set_num_cpus can only be called on a test executor")
            .set_num_cpus(count);
    }

    /// Whether we're on the main thread.
    pub fn is_main_thread(&self) -> bool {
        self.dispatcher.is_main_thread()
    }

    /// Whether this executor runs on the deterministic test scheduler.
    ///
    /// Available in every build. Use it, rather than `cfg(feature =
    /// "test-support")`, for behavior that must differ under tests, so that
    /// compiling `test-support` into an application doesn't change it.
    pub fn is_test(&self) -> bool {
        self.inner.is_test()
    }

    #[doc(hidden)]
    pub fn dispatcher(&self) -> &Arc<dyn PlatformDispatcher> {
        &self.dispatcher
    }
}

impl AsRef<gpui_scheduler::LocalExecutor> for ForegroundExecutor {
    fn as_ref(&self) -> &gpui_scheduler::LocalExecutor {
        &self.inner
    }
}

impl From<ForegroundExecutor> for gpui_scheduler::LocalExecutor {
    fn from(executor: ForegroundExecutor) -> Self {
        executor.inner
    }
}

impl From<&ForegroundExecutor> for gpui_scheduler::LocalExecutor {
    fn from(executor: &ForegroundExecutor) -> Self {
        executor.inner.clone()
    }
}

impl ForegroundExecutor {
    /// Returns the scheduler for this foreground session.
    fn scheduler(&self) -> &Arc<dyn Scheduler> {
        self.inner.scheduler()
    }

    /// Returns a background executor that shares this executor's scheduler and dispatcher.
    pub fn background_executor(&self) -> BackgroundExecutor {
        BackgroundExecutor {
            inner: gpui_scheduler::BackgroundExecutor::new(self.scheduler().clone()),
            dispatcher: self.dispatcher.clone(),
        }
    }

    /// Creates a thread-safe handle that submits `Send` futures to this foreground executor.
    pub fn to_send(&self) -> SendForegroundExecutor {
        SendForegroundExecutor {
            inner: self.inner.to_send(),
        }
    }

    /// Creates a new ForegroundExecutor from the given PlatformDispatcher.
    pub fn new(dispatcher: Arc<dyn PlatformDispatcher>) -> Self {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(test) = dispatcher.as_test() {
            return Self {
                inner: SchedulerLocalExecutor::for_session(
                    test.scheduler().clone(),
                    test.session_id(),
                ),
                dispatcher,
                overdue_tasks: None,
                #[cfg(feature = "profiler")]
                foreground_runnables: None,
            };
        }

        let platform_scheduler = Arc::new(PlatformScheduler::new(dispatcher.clone()));
        Self {
            inner: platform_scheduler.foreground_executor(),
            dispatcher,
            overdue_tasks: platform_scheduler.overdue_tasks.clone(),
            #[cfg(feature = "profiler")]
            foreground_runnables: Some(platform_scheduler.foreground_runnable_counter()),
        }
    }

    /// CresoEdit patch: runs the tasks that waited for the main thread since
    /// before the last call, and returns whether any did. Windows call it
    /// before each frame; see `fast::misc::overdue_tasks`.
    #[doc(hidden)]
    pub fn run_overdue_tasks(&self) -> bool {
        self.overdue_tasks.as_ref().is_some_and(|tasks| tasks.run())
    }

    /// Enqueues the given Task to run on the main thread.
    #[track_caller]
    pub fn spawn<R>(&self, future: impl Future<Output = R> + 'static) -> Task<R>
    where
        R: 'static,
    {
        self.inner.spawn(future.boxed_local())
    }

    /// Enqueues the given Task to run on the main thread with the given priority.
    #[track_caller]
    pub fn spawn_with_priority<R>(
        &self,
        _priority: Priority,
        future: impl Future<Output = R> + 'static,
    ) -> Task<R>
    where
        R: 'static,
    {
        // Priority is ignored for foreground tasks - they run in order on the main thread
        self.inner.spawn(future)
    }

    /// Used by the test harness to run an async test in a synchronous fashion.
    #[cfg(any(test, feature = "test-support"))]
    #[track_caller]
    pub fn block_test<R>(&self, future: impl Future<Output = R>) -> R {
        use std::cell::Cell;

        let scheduler = self.scheduler();

        let output = Cell::new(None);
        let future = async {
            output.set(Some(future.await));
        };
        let mut future = std::pin::pin!(future);

        // In async GPUI tests, we must allow foreground tasks scheduled by the test itself
        // (which are associated with the test session) to make progress while we block.
        // Otherwise, awaiting futures that depend on same-session foreground work can deadlock.
        scheduler.block(None, future.as_mut(), None);

        output.take().expect("block_test future did not complete")
    }

    /// Block the current thread until the given future resolves or the timeout elapses.
    pub fn block_with_timeout<R, Fut: Future<Output = R>>(
        &self,
        duration: Duration,
        future: Fut,
    ) -> Result<R, impl Future<Output = R> + use<R, Fut>> {
        self.inner.block_with_timeout(duration, future)
    }

    #[doc(hidden)]
    pub fn dispatcher(&self) -> &Arc<dyn PlatformDispatcher> {
        &self.dispatcher
    }

    /// Clones the local executor for this foreground session.
    #[doc(hidden)]
    pub fn scheduler_executor(&self) -> SchedulerLocalExecutor {
        self.into()
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::TestAppContext;
    use crate::{App, TestDispatcher, TestPlatform};
    use std::{cell::RefCell, rc::Rc};

    static_assertions::assert_not_impl_any!(ForegroundExecutor: Send, Sync);
    static_assertions::assert_impl_all!(SendForegroundExecutor: Send, Sync);

    #[gpui::test]
    async fn injected_background_executor_runs_on_the_test_scheduler(executor: BackgroundExecutor) {
        assert!(executor.is_test());
        assert_eq!(executor.spawn(async { 42 }).await, 42);
    }

    fn retain_entity_in_pending_task(cx: &mut TestAppContext, executor: &BackgroundExecutor) {
        use crate::AppContext;
        let entity = cx.new(|_| ());
        let timer = executor.timer(Duration::from_secs(60));
        executor
            .spawn(async move {
                timer.await;
                drop(entity);
            })
            .detach();
    }

    #[gpui::property_test(config = proptest::test_runner::Config { cases: 1, ..Default::default() })]
    fn sync_property_test_drains_tasks_before_checking_leaks(
        cx: &mut TestAppContext,
        other: &mut TestAppContext,
        executor: BackgroundExecutor,
    ) {
        retain_entity_in_pending_task(cx, &executor);
        retain_entity_in_pending_task(other, &executor);
    }

    #[gpui::property_test(config = proptest::test_runner::Config { cases: 1, ..Default::default() })]
    async fn async_property_test_drains_tasks_before_checking_leaks(
        cx: &mut TestAppContext,
        executor: BackgroundExecutor,
    ) {
        retain_entity_in_pending_task(cx, &executor);
        assert_eq!(executor.spawn(async { 42 }).await, 42);
    }

    /// Helper to create test infrastructure.
    /// Returns (dispatcher, background_executor, app).
    fn create_test_app() -> (TestDispatcher, BackgroundExecutor, Rc<crate::AppCell>) {
        let dispatcher = TestDispatcher::new(0);
        let foreground_executor = ForegroundExecutor::new(Arc::new(dispatcher.clone()));
        let platform = TestPlatform::new(foreground_executor);
        let asset_source = Arc::new(());

        let app = App::new_app(platform, asset_source);
        let background_executor = app.borrow().background_executor().clone();
        (dispatcher, background_executor, app)
    }

    #[test]
    fn timer_completes_at_expiration_without_a_background_task() {
        let dispatcher = Arc::new(TestDispatcher::new(0));
        let scheduler = dispatcher.scheduler();
        let executor = ForegroundExecutor::new(dispatcher.clone()).background_executor();
        assert_eq!(executor.timer(Duration::ZERO).now_or_never(), Some(()));
        assert!(!scheduler.has_pending_tasks());

        let mut timer = executor.timer(Duration::from_secs(1));
        assert_eq!(scheduler.pending_task_counts(), (0, 0));
        assert!((&mut timer).now_or_never().is_none());
        assert!(scheduler.advance_clock_to_next_timer());
        assert!(scheduler.tick());
        assert_eq!(timer.now_or_never(), Some(()));
        assert!(!scheduler.has_pending_tasks());
    }

    #[test]
    fn executor_reads_monotonic_and_utc_time_from_the_test_clock() {
        let dispatcher = TestDispatcher::new(0);
        let clock = dispatcher.scheduler().clock();
        let executor = ForegroundExecutor::new(Arc::new(dispatcher)).background_executor();
        let start = executor.now();
        clock.set_utc_now(SystemTime::UNIX_EPOCH);
        let elapsed = Duration::from_secs(10);
        executor.advance_clock(elapsed);
        assert_eq!(executor.now(), start + elapsed);
        assert_eq!(executor.utc_now(), SystemTime::UNIX_EPOCH + elapsed);
    }

    #[test]
    fn scheduler_conversions_preserve_the_executor_and_session() {
        let dispatcher = Arc::new(TestDispatcher::new(0));
        let foreground = ForegroundExecutor::new(dispatcher.clone());
        let background = foreground.background_executor();
        let scheduler: Arc<dyn Scheduler> = dispatcher.scheduler().clone();
        let session = dispatcher.session_id();

        assert!(std::ptr::eq(foreground.as_ref(), &foreground.inner));
        assert!(std::ptr::eq(background.as_ref(), &background.inner));
        let explicit_local = foreground.scheduler_executor();
        let explicit_worker = background.scheduler_executor();
        let local: gpui_scheduler::LocalExecutor = (&foreground).into();
        let worker: gpui_scheduler::BackgroundExecutor = (&background).into();
        let moved_local: gpui_scheduler::LocalExecutor = foreground.into();
        let moved_worker: gpui_scheduler::BackgroundExecutor = background.into();
        for executor in [explicit_local, local, moved_local] {
            assert!(Arc::ptr_eq(executor.scheduler(), &scheduler));
            assert_eq!(executor.session_id(), session);
        }
        for executor in [explicit_worker, worker, moved_worker] {
            assert!(Arc::ptr_eq(executor.scheduler(), &scheduler));
        }
    }

    #[test]
    fn app_executors_use_the_test_scheduler_and_dispatcher_session() {
        let (dispatcher, background, app) = create_test_app();
        let app = app.borrow();
        let foreground = app.foreground_executor();
        assert!(Arc::ptr_eq(
            background.dispatcher(),
            foreground.dispatcher()
        ));
        let scheduler: Arc<dyn Scheduler> = dispatcher.scheduler().clone();
        assert!(Arc::ptr_eq(background.inner.scheduler(), &scheduler));
        assert!(Arc::ptr_eq(foreground.scheduler(), &scheduler));
        assert_eq!(
            foreground.inner.session_id(),
            foreground.dispatcher().as_test().unwrap().session_id()
        );

        let task = background.dedicated().spawn(|local| async move {
            assert!(local.is_test());
            local.session_id()
        });
        background.run_until_parked();
        assert_ne!(task.now_or_never().unwrap(), foreground.inner.session_id());
    }

    #[test]
    fn send_foreground_executor_submits_from_worker() {
        let dispatcher = TestDispatcher::new(0);
        let foreground_executor = ForegroundExecutor::new(Arc::new(dispatcher.clone()));
        let main_thread = std::thread::current().id();
        let foreground_executor = foreground_executor.to_send();
        let task = std::thread::spawn(move || {
            foreground_executor.spawn(async move {
                assert_eq!(std::thread::current().id(), main_thread);
                42
            })
        })
        .join()
        .expect("worker must submit the foreground task");

        dispatcher.run_until_parked();
        assert_eq!(task.now_or_never(), Some(42));
    }

    #[test]
    fn sanity_test_tasks_run() {
        let (dispatcher, _background_executor, app) = create_test_app();
        let foreground_executor = app.borrow().foreground_executor.clone();

        let task_ran = Rc::new(RefCell::new(false));

        foreground_executor
            .spawn({
                let task_ran = Rc::clone(&task_ran);
                async move {
                    *task_ran.borrow_mut() = true;
                }
            })
            .detach();

        // Run dispatcher while app is still alive
        dispatcher.run_until_parked();

        // Task should have run
        assert!(
            *task_ran.borrow(),
            "Task should run normally when app is alive"
        );
    }
}
