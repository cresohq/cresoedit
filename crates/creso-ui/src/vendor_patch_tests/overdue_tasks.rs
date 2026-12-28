//! Tests of the overdue task patch in `kit/creso-kit-engine` (`fast/misc/overdue_tasks.rs`).
//!
//! On macOS an animating window can keep the system's main queue from being served for seconds.
//! Tasks waiting there (microphone audio, agent output) then run before the next frame.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::sleep;
use std::time::Duration;

use creso_kit::{ForegroundExecutor, PlatformDispatcher, Priority, RunnableVariant};

/// A main queue that only runs its turns when told to.
#[derive(Default)]
struct StalledMainQueue(Mutex<Vec<RunnableVariant>>);

impl StalledMainQueue {
    fn serve(&self) {
        let turns = std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner));
        for turn in turns {
            turn.run();
        }
    }
}

impl PlatformDispatcher for StalledMainQueue {
    fn is_main_thread(&self) -> bool {
        true
    }
    fn dispatch(&self, _: RunnableVariant, _: Priority) {}
    fn dispatch_on_main_thread(&self, turn: RunnableVariant, _: Priority) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(turn);
    }
    fn dispatch_after(&self, _: Duration, _: RunnableVariant) {}
    fn spawn_realtime(&self, _: Box<dyn FnOnce() + Send>) {}
}

type Ran = Rc<RefCell<Vec<u32>>>;

fn stalled() -> (Arc<StalledMainQueue>, ForegroundExecutor, Ran) {
    let queue = Arc::new(StalledMainQueue::default());
    let executor = ForegroundExecutor::new(queue.clone());
    (queue, executor, Ran::default())
}

fn spawn(executor: &ForegroundExecutor, ran: &Ran, id: u32) {
    let ran = ran.clone();
    executor
        .spawn(async move { ran.borrow_mut().push(id) })
        .detach();
}

/// The next frame, a moment after the last one.
fn frame(executor: &ForegroundExecutor) -> bool {
    sleep(Duration::from_millis(1));
    executor.run_overdue_tasks()
}

#[test]
fn a_task_the_main_queue_left_waiting_runs_before_a_frame() {
    let (queue, executor, ran) = stalled();
    frame(&executor);
    spawn(&executor, &ran, 1);
    spawn(&executor, &ran, 2);
    assert!(!frame(&executor), "the main queue still has its chance");
    assert!(ran.borrow().is_empty());
    assert!(frame(&executor));
    assert_eq!(*ran.borrow(), [1, 2]);

    // The turns left on the main queue find nothing to run again.
    queue.serve();
    assert_eq!(*ran.borrow(), [1, 2]);
}

#[test]
fn a_served_main_queue_runs_tasks_itself_and_in_order() {
    let (queue, executor, ran) = stalled();
    frame(&executor);
    for id in 1..=3 {
        spawn(&executor, &ran, id);
    }
    queue.serve();
    assert_eq!(*ran.borrow(), [1, 2, 3]);
    frame(&executor);
    assert!(!frame(&executor), "nothing is overdue");
}

#[test]
fn tasks_keep_their_order_when_a_frame_runs_only_some() {
    let (queue, executor, ran) = stalled();
    frame(&executor);
    spawn(&executor, &ran, 1);
    frame(&executor);
    spawn(&executor, &ran, 2);
    assert!(frame(&executor));
    assert_eq!(*ran.borrow(), [1], "the second one is not overdue yet");
    queue.serve();
    assert_eq!(*ran.borrow(), [1, 2]);
}

#[test]
fn many_overdue_tasks_do_not_hold_up_one_frame() {
    let (_queue, executor, ran) = stalled();
    frame(&executor);
    for _ in 0..10 {
        let ran = ran.clone();
        executor
            .spawn(async move {
                sleep(Duration::from_millis(3));
                ran.borrow_mut().push(0);
            })
            .detach();
    }
    frame(&executor);
    assert!(frame(&executor));
    let first = ran.borrow().len();
    assert!((1..10).contains(&first), "{first} tasks before one frame");
    frame(&executor);
    assert!(ran.borrow().len() > first, "the next frame continues");
}
