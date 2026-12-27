// CresoEdit patch: this file is not in the published crate.
//! Main-thread tasks run before a frame when the system left them waiting.
//!
//! On macOS a task wakes up through GCD's main queue, which the run loop only
//! serves between its other sources. While a window animates and presenting
//! takes about a whole refresh, the next display link tick is always due
//! already, and the run loop picks it again and again: the main queue then
//! waits for seconds while frames keep being drawn. Everything handed over
//! from another thread (microphone audio, agent output) stood still that long.
//!
//! Every wake-up is therefore kept in a queue of our own, and the main queue
//! only gets a turn that runs the oldest one. Before a frame,
//! [`OverdueTasks::run`] runs the wake-ups that were already waiting when the
//! frame before it began. While the main queue is served in time there are
//! none, and tasks run when and in the order they always did.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use gpui_scheduler::Instant;

use crate::{PlatformDispatcher, Priority, RunnableVariant, profiler};

/// How long waiting tasks may hold up one frame. The rest runs before the
/// next frame, or on the main queue.
const FRAME_BUDGET: Duration = Duration::from_millis(4);

#[derive(Default)]
pub(crate) struct OverdueTasks(Mutex<State>);

#[derive(Default)]
struct State {
    waiting: VecDeque<(Instant, RunnableVariant)>,
    /// When the last frame began.
    last_frame: Option<Instant>,
}

impl OverdueTasks {
    /// The queue on the platform that needs it; the others wake tasks directly.
    pub(crate) fn for_platform() -> Option<Arc<Self>> {
        cfg!(any(target_os = "macos", feature = "test-support")).then(Arc::default)
    }

    /// Queues `runnable` and asks the main queue for a turn to run it.
    pub(crate) fn dispatch(
        self: &Arc<Self>,
        runnable: RunnableVariant,
        dispatcher: &dyn PlatformDispatcher,
    ) {
        let meta = runnable.metadata().clone();
        self.lock().waiting.push_back((Instant::now(), runnable));
        let queue = self.clone();
        // As many turns as wake-ups: a turn whose task a frame already ran
        // takes the next one, or finds none.
        let (turn, task) = async_task::Builder::new().metadata(meta).spawn(
            move |_| async move {
                let next = queue.lock().waiting.pop_front();
                if let Some((_, runnable)) = next {
                    runnable.run();
                }
            },
            |_| {},
        );
        task.detach();
        dispatcher.dispatch_on_main_thread(turn, Priority::default());
    }

    /// Runs the tasks waiting since before the last frame began, oldest
    /// first. Call it on the main thread before a frame, with the app free.
    /// Returns whether any ran.
    pub(crate) fn run(&self) -> bool {
        let start = Instant::now();
        let Some(last_frame) = self.lock().last_frame.replace(start) else {
            return false;
        };
        let mut ran = false;
        // The lock is released while a task runs: it may wake others.
        while let Some(runnable) = self.next_before(last_frame) {
            let meta = runnable.metadata();
            profiler::update_running_task(meta.spawned, meta.location);
            runnable.run();
            profiler::save_task_timing();
            ran = true;
            if start.elapsed() >= FRAME_BUDGET {
                break;
            }
        }
        ran
    }

    fn next_before(&self, time: Instant) -> Option<RunnableVariant> {
        let mut state = self.lock();
        if state.waiting.front()?.0 >= time {
            return None;
        }
        state.waiting.pop_front().map(|(_, runnable)| runnable)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
